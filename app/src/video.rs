//! The video picture: while the player is open, mpv draws each frame straight into the window at
//! the start of Slint's render pass ("underlay"); Slint then draws the controls on top.
//! Everything here runs on the UI (GL) thread.

use crate::mpv::{Mpv, Renderer};
use crate::{AppWindow, PlayerState};
use glow::HasContext;
use slint::{ComponentHandle, GraphicsAPI, RenderingState};
use std::cell::RefCell;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;

/// Counts frames mpv has drawn. mpv must draw once before a file is loaded, or it can stay black
/// (seen with libmpv 0.37); the player waits for this to move before loading.
pub static DRAWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Counts new pictures mpv had ready (drawing the same one again doesn't count).
pub static NEW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Brightest value seen in a sample of the last drawn picture (0..255), for the player's
/// "is the picture really showing?" check.
pub static BRIGHTEST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

struct Surface {
    gl: glow::Context,
    renderer: Option<Renderer>,
    size: (u32, u32),
}

impl Surface {
    /// Lets mpv draw the current frame, leaving the GL state as Slint had it.
    unsafe fn draw(&mut self, ui: &AppWindow) {
        let Some(r) = &self.renderer else { return };
        let gl = &self.gl;
        let mut vp = [0i32; 4];
        gl.get_parameter_i32_slice(glow::VIEWPORT, &mut vp);
        let mut sc = [0i32; 4];
        gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut sc);
        let mut clear = [0f32; 4];
        gl.get_parameter_f32_slice(glow::COLOR_CLEAR_VALUE, &mut clear);
        let prev_fb = gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING);
        let prev_prog = gl.get_parameter_i32(glow::CURRENT_PROGRAM);
        let prev_active = gl.get_parameter_i32(glow::ACTIVE_TEXTURE);
        let prev_buf = gl.get_parameter_i32(glow::ARRAY_BUFFER_BINDING);
        let prev_vao = gl.get_parameter_i32(glow::VERTEX_ARRAY_BINDING);
        let prev_rb = gl.get_parameter_i32(glow::RENDERBUFFER_BINDING);
        // textures on the first 8 units
        let mut units = [0i32; 8];
        for (i, u) in units.iter_mut().enumerate() { gl.active_texture(glow::TEXTURE0 + i as u32); *u = gl.get_parameter_i32(glow::TEXTURE_BINDING_2D); }
        gl.active_texture(prev_active as u32);
        let caps = [glow::BLEND, glow::SCISSOR_TEST, glow::STENCIL_TEST, glow::DEPTH_TEST, glow::CULL_FACE, glow::DITHER];
        let enabled: Vec<bool> = caps.iter().map(|c| gl.is_enabled(*c)).collect();
        let blend_src_rgb = gl.get_parameter_i32(glow::BLEND_SRC_RGB);
        let blend_dst_rgb = gl.get_parameter_i32(glow::BLEND_DST_RGB);
        let blend_src_a = gl.get_parameter_i32(glow::BLEND_SRC_ALPHA);
        let blend_dst_a = gl.get_parameter_i32(glow::BLEND_DST_ALPHA);
        let blend_eq_rgb = gl.get_parameter_i32(glow::BLEND_EQUATION_RGB);
        let blend_eq_a = gl.get_parameter_i32(glow::BLEND_EQUATION_ALPHA);
        let unpack = gl.get_parameter_i32(glow::UNPACK_ALIGNMENT);
        let pack = gl.get_parameter_i32(glow::PACK_ALIGNMENT);

        let skip = std::env::var("LUMEN_NO_VIDEO_DRAW").is_ok();
        if !skip {
            // Hand mpv a clean state: whatever Slint drew last (clipping, blending, stencil) must not leak in.
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.use_program(None);
            for c in caps { gl.disable(c); }
            gl.color_mask(true, true, true, true);
            gl.active_texture(glow::TEXTURE0);
            // Slint's text/picture uploads can leave these set; mpv's video uploads would then read
            // the wrong memory and show black.
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            gl.pixel_store_i32(glow::UNPACK_SKIP_PIXELS, 0);
            gl.pixel_store_i32(glow::UNPACK_SKIP_ROWS, 0);
            gl.pixel_store_i32(glow::UNPACK_IMAGE_HEIGHT, 0);
            gl.pixel_store_i32(glow::UNPACK_SKIP_IMAGES, 0);
            gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
            let e0 = if std::env::var("LUMEN_VIDEO_DEBUG").is_ok() { gl.get_error() } else { 0 };
            let sample = DRAWS.load(std::sync::atomic::Ordering::Relaxed) % 12 == 0;
            // Straight into the window, under what Slint draws next (the controls).
            if let Err(e) = r.render(prev_fb, self.size.0 as i32, self.size.1 as i32, prev_fb == 0) { eprintln!("video: {e}"); }
            if std::env::var("LUMEN_VIDEO_DEBUG").is_ok() { let e1 = gl.get_error(); if e0 != 0 || e1 != 0 { eprintln!("gl error before {e0:#x} after {e1:#x}"); } }
            if sample {
                // 5×5 points over the middle of the screen
                let mut best = 0u8;
                for i in 1..=5 { for j in 1..=5 {
                    let mut px = [0u8; 4];
                    let (x, y) = ((self.size.0 * i / 6) as i32, (self.size.1 * j / 6) as i32);
                    gl.read_pixels(x, y, 1, 1, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
                    best = best.max(px[0]).max(px[1]).max(px[2]);
                } }
                BRIGHTEST.store(best as u32, std::sync::atomic::Ordering::Relaxed);
            }
            crate::fit::look(ui, gl, prev_fb, self.size);
            if SHOOT.swap(false, std::sync::atomic::Ordering::Relaxed) { shoot(ui, gl, prev_fb, self.size); }
            if std::env::var("LUMEN_VIDEO_DEBUG").is_ok() {
                let mut px = [0u8; 4];
                gl.read_pixels((self.size.0 / 4) as i32, (self.size.1 / 2) as i32, 1, 1, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
                eprintln!("video frame: centre-left pixel {:?} size {:?} fb {prev_fb} vp {vp:?}", px, self.size);
            }
        }

        gl.bind_framebuffer(glow::FRAMEBUFFER, NonZeroU32::new(prev_fb as u32).map(glow::NativeFramebuffer));
        gl.bind_renderbuffer(glow::RENDERBUFFER, NonZeroU32::new(prev_rb as u32).map(glow::NativeRenderbuffer));
        gl.viewport(vp[0], vp[1], vp[2], vp[3]);
        gl.scissor(sc[0], sc[1], sc[2], sc[3]);
        gl.clear_color(clear[0], clear[1], clear[2], clear[3]);
        gl.use_program(NonZeroU32::new(prev_prog as u32).map(glow::NativeProgram));
        gl.bind_vertex_array(NonZeroU32::new(prev_vao as u32).map(glow::NativeVertexArray));
        gl.bind_buffer(glow::ARRAY_BUFFER, NonZeroU32::new(prev_buf as u32).map(glow::NativeBuffer));
        for (i, u) in units.iter().enumerate() { gl.active_texture(glow::TEXTURE0 + i as u32); gl.bind_texture(glow::TEXTURE_2D, NonZeroU32::new(*u as u32).map(glow::NativeTexture)); }
        gl.active_texture(prev_active as u32);
        for (c, on) in caps.iter().zip(enabled) { if on { gl.enable(*c) } else { gl.disable(*c) } }
        gl.blend_func_separate(blend_src_rgb as u32, blend_dst_rgb as u32, blend_src_a as u32, blend_dst_a as u32);
        gl.blend_equation_separate(blend_eq_rgb as u32, blend_eq_a as u32);
        gl.color_mask(true, true, true, true);
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, unpack);
        gl.pixel_store_i32(glow::PACK_ALIGNMENT, pack);
        gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        r.swapped();
        DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    unsafe fn free(&mut self) {
        self.renderer = None;
        self.size = (0, 0);
    }
}

fn renderer(ui: &AppWindow, mpv: &Mpv, get_proc_address: &dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void) -> Option<Renderer> {
    match Renderer::new(mpv, get_proc_address) {
        Ok(mut r) => {
            let w = ui.as_weak();
            r.on_update(move || {
                // (testing: as if no pictures came while this file exists)
                if cfg!(target_os = "android") || !std::env::var("LUMEN_STILL").is_ok_and(|f| std::path::Path::new(&f).exists()) { NEW.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
                let w = w.clone();
                let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = w.upgrade() { ui.window().request_redraw(); } });
            });
            Some(r)
        }
        Err(e) => { eprintln!("video renderer: {e:#}"); None }
    }
}

/// "Screenshot": the next picture that's drawn is kept (before the buttons are drawn over it).
pub static SHOOT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
unsafe fn shoot(ui: &AppWindow, gl: &glow::Context, fb: i32, size: (u32, u32)) {
    let (x, y, w, h) = crate::fit::seen(size);
    if w < 16 || h < 16 { return; }
    let mut px = vec![0u8; (w * h * 4) as usize];
    gl.read_pixels(x as i32, if fb == 0 { (size.1 - y - h) as i32 } else { y as i32 }, w as i32, h as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
    crate::player::keep_shot(ui.as_weak(), px, w, h, fb == 0);
}

/// Hooks the player's picture into the window's rendering. Call once, after the window exists.
pub fn install(ui: &AppWindow, mpv: Arc<Mpv>) {
    let surface: Rc<RefCell<Option<Surface>>> = Rc::new(RefCell::new(None));
    let weak = ui.as_weak();
    let res = ui.window().set_rendering_notifier(move |state, api| {
        let Some(ui) = weak.upgrade() else { return };
        match state {
            RenderingState::RenderingSetup => {
                crate::smooth::new_window();
                if let GraphicsAPI::NativeOpenGL { get_proc_address } = api {
                    let gl = unsafe { glow::Context::from_loader_function_cstr(|s| get_proc_address(s)) };
                    // mpv's renderer must exist before a file loads, so it is made as soon as GL is ready.
                    let renderer = renderer(&ui, &mpv, *get_proc_address);
                    *surface.borrow_mut() = Some(Surface { gl, renderer, size: (0, 0) });
                    crate::player::window_back(&ui);
                }
            }
            RenderingState::BeforeRendering => {
                crate::smooth::before();
                let mut s = surface.borrow_mut();
                let Some(s) = s.as_mut() else { return };
                // Testing: as if Android took the window away while this file exists (the preview's window never goes).
                #[cfg(not(target_os = "android"))]
                if let (Ok(f), GraphicsAPI::NativeOpenGL { get_proc_address }) = (std::env::var("LUMEN_NO_WINDOW"), api) {
                    match (std::path::Path::new(&f).exists(), s.renderer.is_some()) {
                        (true, true) => { crate::player::window_gone(); s.renderer = None; }
                        (false, false) => { s.renderer = renderer(&ui, &mpv, *get_proc_address); crate::player::window_back(&ui); }
                        _ => {}
                    }
                }
                let ps = ui.global::<PlayerState>();
                if !ps.get_open() { return; }
                if s.renderer.is_none() { return; }
                let size = ui.window().size();
                s.size = (size.width.max(2), size.height.max(2));
                unsafe { s.draw(&ui) };
            }
            RenderingState::AfterRendering => { crate::mark("first picture"); crate::smooth::after(); crate::look::FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
            RenderingState::RenderingTeardown => {
                // First: mpv turns the picture off for good when its renderer goes.
                crate::player::window_gone();
                if let Some(mut s) = surface.borrow_mut().take() { unsafe { s.free() }; }
            }
            _ => {}
        }
    });
    if let Err(e) = res { eprintln!("video can't be shown here: {e:?}"); }
}
