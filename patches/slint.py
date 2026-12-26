#!/usr/bin/env python3
"""Makes copies of three parts of Slint (from cargo's own download) with a few changes, for the Android build:

- i-slint-core: a finger is followed from its first movement (see `touch` below);
- i-slint-backend-android-activity: one picture for every beat of the screen, drawn on time (see `beat`);
- i-slint-renderer-skia: an icon in one colour is made once and shared, instead of again for every row that comes into view.

    python3 patches/slint.py OUT      then:  the lines it prints go in .cargo/config.toml  (build.yml does this)

Slint's code itself isn't kept in this repository. A change fails loudly when a new version looks different."""
import glob, os, re, shutil, subprocess, sys

out = os.path.abspath(sys.argv[1])
here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
lock = open(os.path.join(here, "Cargo.lock")).read()
version = re.search(r'name = "i-slint-core"\nversion = "([^"]+)"', lock).group(1)
home = os.environ.get("CARGO_HOME", os.path.expanduser("~/.cargo"))

def copy(name):
    find = lambda: glob.glob(f"{home}/registry/src/*/{name}-{version}")
    if not find():
        subprocess.run(["cargo", "fetch"], cwd=here, check=True)
    to = os.path.join(out, name)
    shutil.rmtree(to, ignore_errors=True)
    shutil.copytree(find()[0], to)
    return to

def change(path, *pairs):
    s = open(path).read()
    for a, b in pairs:
        if s.count(a) != 1:
            sys.exit(f"patches/slint.py: Slint {version} looks different here ({s.count(a)} times) in {path}:\n{a}")
        s = s.replace(a, b)
    open(path, "w").write(s)

# ---------- touch: a list moves with the finger from its first movement ----------
# Slint holds a touch back for 100 ms from everything inside a part that scrolls or can be pulled ("maybe it becomes a
# swipe"), and what's inside gets no movement either. Inside another such part (every tab: pull to refresh around a list,
# every shelf: a row around the page's list) a list then stood still for a tenth of a second and jumped, and a quicker
# swipe did nothing at all.
core = copy("i-slint-core")
change(f"{core}/window.rs", ("""        let had_delay = mouse_input_state.has_delayed_event();

        let last_top_item = mouse_input_state.top_item_including_delayed();
""", """        let had_delay = mouse_input_state.has_delayed_event();

        // (Lumen) The finger moved further than a tap does: what's inside hears of it now, not only after 100 ms.
        if crate::input::past_a_tap(&mouse_input_state, &event) {
            mouse_input_state = crate::input::process_delayed_event(&window_adapter, mouse_input_state);
        }

        let last_top_item = mouse_input_state.top_item_including_delayed();
"""))
change(f"{core}/input.rs", ("""pub(crate) fn process_delayed_event(
""", """/// (Lumen) A press is being held back, and the finger has gone further than a tap does.
pub(crate) fn past_a_tap(state: &MouseInputState, event: &MouseEvent) -> bool {
    let (Some(DelayedPress { _timer: Some(_), original_event, .. }), MouseEvent::Moved { position, .. }) =
        (&state.delayed, event)
    else {
        return false;
    };
    original_event.position().is_some_and(|from| {
        let d = *position - from;
        d.x.abs() > 8 as crate::Coord || d.y.abs() > 8 as crate::Coord
    })
}

pub(crate) fn process_delayed_event(
"""))
# A finger that went somewhere wasn't a tap: a swipe over a row played its song, one over a page of a manga turned it.
change(f"{core}/items/input_items.rs", ("""                    && LogicalRect::new(LogicalPoint::default(), geometry.size).contains(*position)
                    && self.pressed()
                {
                    Self::FIELD_OFFSETS.clicked()""", """                    && LogicalRect::new(LogicalPoint::default(), geometry.size).contains(*position)
                    && self.pressed()
                    // (Lumen) a thumb may roll a bit
                    && (position.x - self.pressed_x().get()).abs() < 24 as crate::Coord
                    && (position.y - self.pressed_y().get()).abs() < 24 as crate::Coord
                {
                    Self::FIELD_OFFSETS.clicked()"""))
# Pull to refresh only watches: what's under the finger gets the touch right away. And it leaves a shelf alone that is being
# pushed sideways.
change(f"{core}/items/input_items.rs", ("""                } else if self.is_over_threshold(position) {
                    InputEventFilterResult::Intercept
""", """                } else if self.is_over_threshold(position) && !super::flickable::pushed_sideways() {
                    InputEventFilterResult::Intercept
"""), ("""                InputEventFilterResult::DelayForwarding(
                    super::flickable::FORWARD_DELAY.as_millis() as _
                )
""", """                InputEventFilterResult::ForwardAndInterceptGrab // (Lumen) was: held back for 100 ms
"""))
# Styled text (a book's paragraph with slanted words) has no say in how far its lines are apart. Lumen says it with a "most
# lines" that nobody has: a million and the factor in thousandths. (Slint as it comes: just no limit.)
change(f"{core}/items/text.rs", ("""        PlainOrStyledText::Styled(self.text())
    }

    fn max_lines(self: Pin<&Self>) -> i32 {
        Self::FIELD_OFFSETS.max_lines().apply_pin(self).get()
    }
""", """        PlainOrStyledText::Styled(self.text())
    }

    fn max_lines(self: Pin<&Self>) -> i32 {
        let n = Self::FIELD_OFFSETS.max_lines().apply_pin(self).get();
        if n >= 1_000_000 { 0 } else { n }
    }

    fn line_height_factor(self: Pin<&Self>) -> Option<f32> {
        let n = Self::FIELD_OFFSETS.max_lines().apply_pin(self).get();
        (n >= 1_000_000).then(|| (n - 1_000_000) as f32 / 1000.)
    }
"""))
change(f"{core}/items/flickable.rs",
# A finger that rested on the list for half a second couldn't scroll it any more.
("pub(super) const DURATION_THRESHOLD: Duration = Duration::from_millis(500);", "pub(super) const DURATION_THRESHOLD: Duration = Duration::from_secs(60); // (Lumen) was: 500 ms"),
# A finger on a gliding list stops it and takes it along; it doesn't open what was just passing by.
("""                if inner.capture_events.is_some() {
                    InputEventFilterResult::Intercept
                } else {
                    InputEventFilterResult::DelayForwarding(FORWARD_DELAY.as_millis() as _)
                }
""", """                // (Lumen) It was gliding: this finger is for the list.
                let glided = inner.retained_velocity.x.abs().max(inner.retained_velocity.y.abs()) > 30.;
                if inner.capture_events.is_some() || glided {
                    InputEventFilterResult::Intercept
                } else if gliding_elsewhere(flick_rc) {
                    // (perhaps a shelf inside this page: it has to know at once)
                    InputEventFilterResult::ForwardAndInterceptGrab
                } else {
                    InputEventFilterResult::DelayForwarding(FORWARD_DELAY.as_millis() as _)
                }
"""),
("""            if x_simulation.is_some() || y_simulation.is_some() {
                self.pending_flicked = true;
            }

            self.running_animation = Some(RunningSimulation {
                weak: flick_rc.downgrade(),
                x_simulation,
                y_simulation,
                source: SimulationSource::InputEvent,
            });
""", """            if x_simulation.is_some() || y_simulation.is_some() {
                self.pending_flicked = true;
                GLIDES.with(|g| *g.borrow_mut() = Some(flick_rc.downgrade()));
            }

            self.running_animation = Some(RunningSimulation {
                weak: flick_rc.downgrade(),
                x_simulation,
                y_simulation,
                source: SimulationSource::InputEvent,
            });
"""),
# The direction counts: sideways on a shelf with the arc of a thumb is for the shelf, not for the page around it…
("""            && abs(mouse_delta.x_length()) > DISTANCE_THRESHOLD;
""", """            && abs(mouse_delta.x_length()) > DISTANCE_THRESHOLD
            && mouse_delta.x.abs() > mouse_delta.y.abs() / 2 as Coord; // (Lumen)
"""),
("""            && abs(mouse_delta.y_length()) > DISTANCE_THRESHOLD;
""", """            && abs(mouse_delta.y_length()) > DISTANCE_THRESHOLD
            && mouse_delta.y.abs() > mouse_delta.x.abs() / 2 as Coord; // (Lumen)
"""),
# …and whoever moves with the finger keeps it until it lifts.
("""                        |(pressed_time, pressed_mouse_position)| {
                            let mouse_delta = *position - pressed_mouse_position;

                            crate::animations::current_tick()""", """                        |(pressed_time, pressed_mouse_position)| {
                            let mouse_delta = *position - pressed_mouse_position;

                            !dragged_elsewhere(flick_rc) && crate::animations::current_tick()"""),
("""                        inner.pending_flicked |= flicked;
                        inner.capture_events = Some(CaptureEvents::MouseMove);
""", """                        inner.pending_flicked |= flicked;
                        if inner.capture_events != Some(CaptureEvents::MouseMove) {
                            let d = *position - pressed_position;
                            DRAGS.with(|g| *g.borrow_mut() = Some((flick_rc.downgrade(), d.x.abs() > d.y.abs())));
                        }
                        inner.capture_events = Some(CaptureEvents::MouseMove);
"""),
("""#[derive(Default)]
pub struct FlickableData {
""", """std::thread_local! {
    /// (Lumen) The list that was let go last.
    static GLIDES: RefCell<Option<ItemWeak>> = const { RefCell::new(None) };
    /// (Lumen) The list that follows the finger, and whether it goes sideways.
    static DRAGS: RefCell<Option<(ItemWeak, bool)>> = const { RefCell::new(None) };
}

fn dragged() -> Option<(ItemRc, bool)> {
    let (item, sideways) = DRAGS.with(|g| g.borrow().as_ref().and_then(|(w, s)| Some((w.upgrade()?, *s))))?;
    let still = {
        let flick = item.downcast::<Flickable>()?;
        let flick = flick.as_pin_ref();
        let inner = flick.data.inner.try_borrow().ok()?;
        inner.capture_events == Some(CaptureEvents::MouseMove)
    };
    still.then_some((item, sideways))
}
/// (Lumen) Does another list than this one follow the finger?
fn dragged_elsewhere(this: &ItemRc) -> bool {
    dragged().is_some_and(|(i, _)| i != *this)
}
/// (Lumen) Is a list being pushed sideways?
pub(super) fn pushed_sideways() -> bool {
    dragged().is_some_and(|(_, sideways)| sideways)
}

/// (Lumen) Is another list than this one still gliding?
fn gliding_elsewhere(this: &ItemRc) -> bool {
    let Some(other) = GLIDES.with(|g| g.borrow().as_ref().and_then(|w| w.upgrade())) else { return false };
    if other == *this {
        return false;
    }
    let Some(flick) = other.downcast::<Flickable>() else { return false };
    let flick = flick.as_pin_ref();
    let Ok(inner) = flick.data.inner.try_borrow() else { return false };
    let now = crate::animations::current_tick();
    let fast = |s: &Option<Rc<RefCell<dyn PositionSimulation>>>| {
        s.as_ref().is_some_and(|s| s.borrow().remaining_velocity(now).abs() > 30.)
    };
    inner.running_animation.as_ref().is_some_and(|r| fast(&r.x_simulation) || fast(&r.y_simulation))
}

#[derive(Default)]
pub struct FlickableData {
"""),
)

# ---------- icons: made once and shared ----------
skia = copy("i-slint-renderer-skia")
change(f"{skia}/itemrenderer.rs", ("""                let image = item.source();
                super::cached_image::as_skia_image(""", """                let image = item.source();
                // (Lumen) Known already in this size and colour?
                let known = {
                    let size = item.target_size() * scale_factor;
                    let inner = <&i_slint_core::ImageInner>::from(&image);
                    match (inner, item.colorize(), self.canvas.direct_context()) {
                        (i_slint_core::ImageInner::Svg(_), Brush::SolidColor(c), Some(gr)) if !c.eq(&Color::default()) => {
                            i_slint_core::graphics::ImageCacheKey::new(inner)
                                .filter(|k| !matches!(k, i_slint_core::graphics::ImageCacheKey::Invalid))
                                .map(|k| (gr.id(), (k, size.width as u32, size.height as u32, (transform_scale * 100.) as u32, c.as_argb_encoded())))
                        }
                        _ => None,
                    }
                };
                if let Some((ctx, key)) = &known {
                    if let Some(i) = ICONS.with_borrow(|i| (i.0 == Some(*ctx)).then(|| i.1.get(key).cloned()).flatten()) {
                        return Some(i);
                    }
                }
                let made = super::cached_image::as_skia_image("""))
change(f"{skia}/itemrenderer.rs", ("""                    } else {
                        Some(skia_image)
                    }
                })
            },""", """                    } else {
                        Some(skia_image)
                    }
                });
                if let (Some((ctx, key)), Some(i)) = (known, &made) {
                    ICONS.with_borrow_mut(|icons| {
                        // A new window has a new context: the old pictures belong to the old one.
                        if icons.0 != Some(ctx) || icons.1.len() > 600 {
                            icons.1.clear();
                            icons.0 = Some(ctx);
                        }
                        icons.1.insert(key, i.clone());
                    });
                }
                made
            },"""))
change(f"{skia}/itemrenderer.rs", ("""pub struct SkiaItemRenderer<'a> {""", """type IconKey = (i_slint_core::graphics::ImageCacheKey, u32, u32, u32, u32);
thread_local! {
    /// (Lumen) Icons in one colour, for the context they were made in.
    static ICONS: std::cell::RefCell<(Option<skia_safe::gpu::ganesh::DirectContextId>, std::collections::HashMap<IconKey, skia_safe::Image>)> = std::cell::RefCell::new((None, Default::default()));
}

pub struct SkiaItemRenderer<'a> {"""))
# …and they're let go together with everything else on the graphics chip. (Kept longer, they would be thrown out of the
# next window's memory, and take its pictures with them: a black video after going to another app and back.)
change(f"{skia}/itemrenderer.rs", ("""pub struct SkiaItemRenderer<'a> {""", """pub(crate) fn forget_icons() {
    ICONS.with_borrow_mut(|i| { i.1.clear(); i.0 = None; });
}

pub struct SkiaItemRenderer<'a> {"""))
change(f"{skia}/lib.rs", ("""        self.image_cache.clear_all();
        self.layer_cache.clear_all();""", """        itemrenderer::forget_icons();
        self.image_cache.clear_all();
        self.layer_cache.clear_all();"""))

# A list's edge that falls between two pixels: Skia then draws everything that crosses it with a soft edge, in a way of its
# own that the graphics chip first has to learn (see below), while you scroll. On whole pixels it just cuts.
change(f"{skia}/itemrenderer.rs", ("""        self.canvas.clip_rrect(rounded_rect, None, true);
        self.canvas.local_clip_bounds().is_some()
""", """        if radius.is_zero() && self.canvas.local_to_device_as_3x3().is_translate() {
            self.canvas.clip_rect(rounded_rect.rect(), None, false);
        } else {
            self.canvas.clip_rrect(rounded_rect, None, true);
        }
        self.canvas.local_clip_bounds().is_some()
"""))
# "Is every dot of this picture solid?", asked while it's drawn for the first time: 1 million dots, one by one. In pieces, the
# processor does 16 at once.
change(f"{skia}/cached_image.rs", ("""        if rgba_bytes.as_chunks::<4>().0.iter().all(|px| px[3] == 255) {
""", """        if rgba_bytes.chunks(16384).all(|c| c.as_chunks::<4>().0.iter().fold(255u8, |a, px| a & px[3]) == 255) {
"""))

# How long the graphics chip takes to learn a new way of drawing (a "shader"): on a phone 5 to 30 ms each, the first time after
# installing. The slow ones are in the log, on a computer with LUMEN_FRAMES=1 all of them. (warm.slint draws them ahead of time.)
change(f"{skia}/opengl_surface.rs", ("""        let gl_interface = skia_safe::gpu::gl::Interface::new_load_with_cstr(|name| {
            current_glutin_context.display().get_proc_address(name) as *const _
        })
""", """        let gl_interface = skia_safe::gpu::gl::Interface::new_load_with_cstr(|name| {
            let f = current_glutin_context.display().get_proc_address(name) as *const std::ffi::c_void;
            learning::watch(name, f)
        })
"""), ("""/// This surface type renders into the given window with OpenGL""", """/// (Lumen) Measures compiling and linking.
mod learning {
    use std::ffi::{CStr, c_void};
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
    static COMPILE: AtomicUsize = AtomicUsize::new(0);
    static LINK: AtomicUsize = AtomicUsize::new(0);
    static TOOK: AtomicU64 = AtomicU64::new(0);
    static N: AtomicU64 = AtomicU64::new(0);
    pub fn watch(name: &CStr, f: *const c_void) -> *const c_void {
        let (keep, ours) = match name.to_bytes() {
            b"glCompileShader" => (&COMPILE, compile as *const c_void),
            b"glLinkProgram" => (&LINK, link as *const c_void),
            _ => return f,
        };
        if f.is_null() {
            return f;
        }
        keep.store(f as usize, Relaxed);
        ours
    }
    unsafe fn call(f: &AtomicUsize, id: u32) -> u64 {
        let t = std::time::Instant::now();
        unsafe { std::mem::transmute::<usize, extern "system" fn(u32)>(f.load(Relaxed))(id) };
        t.elapsed().as_micros() as u64
    }
    extern "system" fn compile(id: u32) {
        TOOK.fetch_add(unsafe { call(&COMPILE, id) }, Relaxed);
    }
    extern "system" fn link(id: u32) {
        let took = unsafe { call(&LINK, id) } + TOOK.swap(0, Relaxed);
        let n = N.fetch_add(1, Relaxed) + 1;
        static ALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if took > 12_000 || *ALL.get_or_init(|| std::env::var("LUMEN_FRAMES").is_ok()) {
            eprintln!("drawing: way {n} took {:.1} ms to learn", took as f64 / 1000.);
        }
    }
}

/// This surface type renders into the given window with OpenGL"""))

# ---------- beat: one picture for every beat of the screen ----------
# (android/beat.rs and android/fingers.rs say why)
android = copy("i-slint-backend-android-activity")
for f in ("beat.rs", "fingers.rs", "zoom.rs"):
    shutil.copy(os.path.join(here, "patches", "android", f), android)
os.remove(f"{android}/vsync.rs")
s = open(f"{android}/lib.rs").read()
a, b = s.index("        let vsync = vsync::VsyncDriver::new("), s.index("    fn new_event_loop_proxy(&self)")
s = s[:a] + """        let beat = beat::Beat::new(self.app.create_waker());
        let mut effort = beat::Effort::new();
        // Since when a picture is wanted.
        let mut since = beat::now();
        loop {
            // Without a window (another app is in front) nothing is drawn, and nobody has to wake up for it.
            let window = self.app.native_window().is_some();
            if !window {
                self.window.pending_redraw.set(false);
            }
            let wanted = window
                && (self.window.window.has_active_animations()
                    || self.window.pending_redraw.get()
                    || self.window.fingers.borrow().waiting());
            let mut timeout = ctx.duration_until_next_timer_update();
            if wanted {
                beat.want();
                timeout = Some(timeout.map_or(beat.patience(), |t| t.min(beat.patience())));
            }
            let mut r = Ok(ControlFlow::Continue(()));
            self.app.poll_events(timeout, |e| {
                // (when the beat is there, it says what time it is: below)
                if !beat.there() {
                    self.window.tick(&ctx, beat::now());
                }
                r = self.window.process_event(&e);
                if let Some(event_listener) = &self.event_listener {
                    event_listener(&e)
                }
            });
            if r?.is_break() {
                break;
            }
            if !wanted {
                since = beat::now();
            }
            let at = match beat.take() {
                Some(at) => at.max(beat::now() - 4_000_000),
                None if wanted && beat::now() - since > beat.patience().as_nanos() as i64 => beat::now(),
                None => continue,
            };
            since = beat::now();
            // The next beat is asked for now: if this picture takes long, the one after it isn't late as well.
            if wanted {
                beat.want();
            }
            // Touches that came in at the same moment still come along.
            let mut r = Ok(ControlFlow::Continue(()));
            self.app.poll_events(Some(Duration::ZERO), |e| {
                r = self.window.process_event(&e);
                if let Some(event_listener) = &self.event_listener {
                    event_listener(&e)
                }
            });
            if r?.is_break() {
                break;
            }
            // (a video's own pictures don't need a faster core)
            let moves = self.window.window.has_active_animations() || self.window.fingers.borrow().waiting();
            effort.begin();
            self.window.tick(&ctx, at);
            let steps = self.window.fingers.borrow_mut().at(at - fingers::BEHIND);
            self.window.tell(steps);
            if self.window.pending_redraw.take() {
                self.window.do_render()?;
                if moves {
                    effort.end();
                }
            }
        }
        Ok(())
    }

    fn duration_since_start(&self) -> Duration {
        self.window.time()
    }

""" + s[b:]
open(f"{android}/lib.rs", "w").write(s)
change(f"{android}/lib.rs", ("mod vsync;\n", "mod beat;\nmod fingers;\npub mod zoom;\n"))
change(f"{android}/androidwindowadapter.rs",
("""    pending_dead_key: Cell<Option<char>>,
}

impl WindowAdapter for""", """    pending_dead_key: Cell<Option<char>>,
    /// (Lumen) See fingers.rs, and the time for `duration_since_start` while a beat is handled.
    pub(crate) fingers: RefCell<crate::fingers::Fingers>,
    clock: Cell<Option<i64>>,
    ticked: Cell<i64>,
}

/// (Lumen) When it all began, on the phone's clock.
fn beginning() -> i64 {
    static B: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *B.get_or_init(|| crate::beat::now() - 1_000_000_000)
}

impl WindowAdapter for"""),
("""            pending_dead_key: Cell::new(None),
""", """            pending_dead_key: Cell::new(None),
            fingers: Default::default(),
            clock: Cell::new(None),
            ticked: Cell::new(0),
"""),
("""    pub fn process_event(&self, event: &PollEvent<'_>)""", """    /// (Lumen) Everything that moves, moves to this moment (never back).
    pub fn tick(&self, ctx: &i_slint_core::SlintContext, at: i64) {
        let at = at.max(self.ticked.get());
        self.ticked.set(at);
        self.clock.set(Some(at));
        ctx.update_timers_and_animations();
        self.clock.set(None);
    }
    pub fn time(&self) -> core::time::Duration {
        let t = self.clock.get().unwrap_or_else(crate::beat::now);
        core::time::Duration::from_nanos((t - beginning()).max(0) as u64)
    }
    /// (Lumen) The fingers went there.
    pub fn tell(&self, steps: Vec<crate::fingers::Step>) {
        let (offset, scale) = (self.offset.get(), self.window.scale_factor());
        let place = |s: &crate::fingers::Sample| {
            i_slint_core::lengths::LogicalPoint::new((s.x - offset.x as f32) / scale, (s.y - offset.y as f32) / scale)
        };
        let time = |t: i64| {
            i_slint_core::animations::Instant::from(core::time::Duration::from_nanos((t - beginning()).max(0) as u64))
        };
        for s in steps {
            self.window.dispatch_event(WindowEvent::internal(InternalEvent::Touch {
                id: s.id,
                position: place(&s.at),
                phase: TouchPhase::Moved,
                event_time: Some(time(s.at.t)),
                history: TouchHistory { history: s.before.iter().map(|b| (place(b), time(b.t))).collect() },
            }));
        }
    }

    pub fn process_event(&self, event: &PollEvent<'_>)"""),
("""                    match motion_event.action() {
                        MotionAction::ButtonPress => {""", """                    // (Lumen) Anything else than moving: first everything up to here.
                    if motion_event.action() != MotionAction::Move {
                        let steps = self.fingers.borrow_mut().all();
                        self.tell(steps);
                        let mut fingers = self.fingers.borrow_mut();
                        let which = motion_event.pointers().nth(motion_event.pointer_index());
                        match (motion_event.action(), which) {
                            (MotionAction::Down | MotionAction::PointerDown, Some(p)) => {
                                fingers.down(p.pointer_id(), crate::fingers::Sample { t: motion_event.event_time(), x: p.x(), y: p.y() })
                            }
                            (MotionAction::PointerUp, Some(p)) => fingers.up(p.pointer_id()),
                            _ => fingers.none(),
                        }
                    }

                    match motion_event.action() {
                        MotionAction::ButtonPress => {"""),
)
s = open(f"{android}/androidwindowadapter.rs").read()
a = s.index("                            // Get high frequency move samples")
b = s.index("                            InputStatus::Handled", a)
s = s[:a] + """                            // (Lumen) Kept until the beat.
                            let mut fingers = self.fingers.borrow_mut();
                            for p in motion_event.pointers() {
                                let id = p.pointer_id();
                                for h in p.history() {
                                    fingers.saw(id, crate::fingers::Sample { t: h.event_time(), x: h.x(), y: h.y() });
                                }
                                fingers.saw(id, crate::fingers::Sample { t: motion_event.event_time(), x: p.x(), y: p.y() });
                            }
""" + s[b:]
a = s.index("                    // android-activity 0.5's native-activity backend has no API for coalesced")
b = s.index("                    // (Lumen) Anything else than moving", a)
s = s[:a] + s[b:]
# How big everything is (app/src/size.rs): on top of the phone's own density, and it can change while Lumen is open.
density = ".map(|dpi| dpi as f32 / 160.0).unwrap_or(1.0)"
if s.count(density) != 2: sys.exit("patches/slint.py: the density is read in another way")
s = s.replace(density, density + " * crate::zoom::get()")
a = s.index("            PollEvent::Main(MainEvent::ConfigChanged { .. }) => {")
b = s.index("            PollEvent::Main(MainEvent::Destroy) => {")
again = s[a:b].split("=> {", 1)[1].rstrip()
assert again.endswith("}")
s = s[:a] + "            PollEvent::Main(MainEvent::ConfigChanged { .. }) => self.scale_again()?,\n" + s[b:]
s = s.replace("    fn resize(&self) -> Result<(), PlatformError> {", "    fn scale_again(&self) -> Result<(), PlatformError> {\n                if self.app.native_window().is_none() { return Ok(()); } // (it takes the size when it comes)" + again[:-1] + "        Ok(())\n    }\n\n    fn resize(&self) -> Result<(), PlatformError> {", 1)
loop_start = "        #[cfg_attr(slint_nightly_test, allow(non_exhaustive_omitted_patterns))]\n        match event {\n            PollEvent::Main(MainEvent::InputAvailable)"
if s.count(loop_start) != 1: sys.exit("patches/slint.py: process_event looks different")
s = s.replace(loop_start, "        if crate::zoom::changed() { self.scale_again()?; }\n" + loop_start)
open(f"{android}/androidwindowadapter.rs", "w").write(s)

print("[patch.crates-io]")
for name in ("i-slint-core", "i-slint-renderer-skia", "i-slint-backend-android-activity"):
    print(f'{name} = {{ path = "{out}/{name}" }}')
