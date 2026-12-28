//! Manga pages in English: the phone finds the speech bubbles on a page, reads the Japanese in them, translates it and
//! puts English in its place. All of it on the phone: a page never goes anywhere. The first time it gets the 612 MB it
//! needs.
//!
//! Four open models, one after the other, through ONNX Runtime (it comes with the app, for ears.rs too):
//! 1. where the bubbles and the words are: ascon-bubble (YOLOX-tiny, Apache-2.0)
//! 2. what a bubble looks like, and 3. the characters in it: Baberu OCR (Apache-2.0)
//! 4. Japanese to English: LFM2-350M-ENJP-MT by Liquid AI (LFM Open License 1.0)
use crate::App;
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use anyhow::{anyhow, bail, Result};
use image::{Rgb, RgbImage};
use ort::{session::{Session, SessionInputValue}, value::{DynValue, Tensor, TensorElementType, ValueType}};
use parking_lot::Mutex;
use std::{borrow::Cow, collections::HashMap, path::{Path, PathBuf}, time::{Duration, Instant}};

const HF: &str = "https://huggingface.co";
/// name here, where it is on Hugging Face, size, SHA-256
const FILES: [(&str, &str, u64, &str); 8] = [
    ("bubbles.onnx", "drmzero/ascon-bubble/resolve/main/ascon-bubble-tiny-int8.onnx", 5_591_095, "50801cf1f07cb3bdb72ef5cef946f7107004d1cddf099c3b08902e95f4038d64"),
    ("look.onnx", "genshiai-daichi/baberu-ocr/resolve/main/onnx/vision_int4.onnx", 52_293_486, "1967ecef502e4c1e1e7c512ea0a2e06396b39ded87a8a9cc77bd7db2e981a361"),
    ("read-first.onnx", "genshiai-daichi/baberu-ocr/resolve/main/onnx/decoder_prefill_int8.onnx", 35_133_596, "187a59cb61d3870f1f97c9eb027eb34ff19d023fba801cda113a13870be0b724"),
    ("read-next.onnx", "genshiai-daichi/baberu-ocr/resolve/main/onnx/decoder_step_int8.onnx", 34_715_466, "46640b0b3db77f0f0eef660bbe5dc9126a5e0fb49eb2786b2edba7b0371d9769"),
    ("characters.json", "genshiai-daichi/baberu-ocr/resolve/main/tokenizer/vocab.json", 130_761, "681de4eb83154a397af49e2ddae4705041b12a22e16fe00860b829e889e5f47c"),
    ("model_q4.onnx", "onnx-community/LFM2-350M-ENJP-MT-ONNX/resolve/main/onnx/model_q4.onnx", 177_196, "7cd45c7488c531213122908718c0014b68b9f88096c1d78bd931858f64e77c0d"),
    ("model_q4.onnx_data", "onnx-community/LFM2-350M-ENJP-MT-ONNX/resolve/main/onnx/model_q4.onnx_data", 481_030_144, "05eba43ce1c9e03553d991c9c2cd5e1c20ec60cc3c6838a4197334ad6851b530"),
    ("words.json", "onnx-community/LFM2-350M-ENJP-MT-ONNX/resolve/main/tokenizer.json", 3_296_918, "4ed7ad884a6ac7a4fea3c9deb860b087a8ac3462763e0788a54921f26f823056"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
impl Area {
    fn right(&self) -> f32 { self.x + self.w }
    fn bottom(&self) -> f32 { self.y + self.h }
    fn shared(&self, o: &Area) -> f32 { (self.right().min(o.right()) - self.x.max(o.x)).max(0.0) * (self.bottom().min(o.bottom()) - self.y.max(o.y)).max(0.0) }
    fn size(&self) -> f32 { self.w * self.h }
    fn grown(&self, by: f32, w: f32, h: f32) -> Area { let (x, y) = ((self.x - by).max(0.0), (self.y - by).max(0.0)); Area { x, y, w: (self.right() + by).min(w) - x, h: (self.bottom() + by).min(h) - y } }
    fn join(&self, o: &Area) -> Area { let (x, y) = (self.x.min(o.x), self.y.min(o.y)); Area { x, y, w: self.right().max(o.right()) - x, h: self.bottom().max(o.bottom()) - y } }
}
/// Words on the page: where, in which bubble, what they say, and in English.
#[derive(Clone, Debug)]
pub struct Said { pub words: Area, pub bubble: Option<Area>, pub text: String, pub english: String }

type Fed = Vec<(Cow<'static, str>, SessionInputValue<'static>)>;
struct Eyes { _env: ort::environment::Environment, bubbles: Session, look: Session, first: Session, next: Session, chars: Vec<char>, mt: Session, words: tokenizers::Tokenizer }

fn e(x: impl std::fmt::Display) -> anyhow::Error { anyhow!("{x}") }
fn floats(shape: Vec<i64>, data: Vec<f32>) -> Result<DynValue> { Ok(Tensor::from_array((shape, data)).map_err(e)?.into_dyn()) }
fn ints(shape: Vec<i64>, data: Vec<i64>) -> Result<DynValue> { Ok(Tensor::from_array((shape, data)).map_err(e)?.into_dyn()) }
fn best(l: &[f32]) -> usize { l.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|x| x.0).unwrap_or(0) }

impl Eyes {
    fn open(dir: &Path) -> Result<Eyes> {
        let lib = std::env::var("LUMEN_ORT_LIB").unwrap_or_else(|_| "libonnxruntime.so".into());
        let env = ort::init_from(lib).map_err(|x| anyhow!("Lumen can't look at pages on this device: {x}"))?.build().map_err(e)?;
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        let s = |f: &str| -> Result<Session> { Session::builder(&env).map_err(e)?.with_intra_threads((cores / 2).clamp(2, 4)).map_err(e)?.commit_from_file(dir.join(f)).map_err(|x| anyhow!("{f}: {x}")) };
        let chars: Vec<String> = serde_json::from_slice(&std::fs::read(dir.join("characters.json"))?)?;
        Ok(Eyes { bubbles: s("bubbles.onnx")?, look: s("look.onnx")?, first: s("read-first.onnx")?, next: s("read-next.onnx")?, mt: s("model_q4.onnx")?, _env: env,
            chars: chars.iter().filter_map(|c| c.chars().next()).collect(), words: tokenizers::from_file(dir.join("words.json")).map_err(e)? })
    }

    /// Bubbles (0), words in a bubble (1) and other words (2) in one square piece.
    fn piece(&mut self, img: &RgbImage, at: Area, out: &mut Vec<(usize, f32, Area)>) -> Result<()> {
        const N: usize = 448;
        let k = N as f32 / at.w.max(at.h);
        let part = image::imageops::crop_imm(img, at.x as u32, at.y as u32, at.w as u32, at.h as u32).to_image();
        let small = image::imageops::resize(&part, ((at.w * k) as u32).clamp(1, N as u32), ((at.h * k) as u32).clamp(1, N as u32), image::imageops::FilterType::Triangle);
        let mut d = vec![114f32; 3 * N * N];
        for (x, y, p) in small.enumerate_pixels() { for c in 0..3 { d[c * N * N + y as usize * N + x as usize] = p.0[2 - c] as f32; } } // (blue first)
        let r = self.bubbles.run(vec![(Cow::from("images"), SessionInputValue::from(floats(vec![1, 3, N as i64, N as i64], d)?))]).map_err(e)?;
        let (_, v) = r[0].try_extract_tensor::<f32>().map_err(e)?;
        for b in v.chunks_exact(8) {
            let c = best(&b[5..8]);
            let score = b[4] * b[5 + c];
            if score < 0.4 { continue; }
            out.push((c, score, Area { x: at.x + (b[0] - b[2] / 2.0) / k, y: at.y + (b[1] - b[3] / 2.0) / k, w: b[2] / k, h: b[3] / k }));
        }
        Ok(())
    }

    /// What's written in this part of the page.
    fn read(&mut self, img: &RgbImage, a: Area) -> Result<String> {
        let part = image::imageops::crop_imm(img, a.x as u32, a.y as u32, (a.w as u32).max(1), (a.h as u32).max(1)).to_image();
        let small = image::imageops::resize(&part, 224, 224, image::imageops::FilterType::CatmullRom);
        let (mean, std) = ([0.485, 0.456, 0.406], [0.229, 0.224, 0.225]);
        let mut d = vec![0f32; 3 * 224 * 224];
        for (x, y, p) in small.enumerate_pixels() { for c in 0..3 { d[c * 224 * 224 + (y * 224 + x) as usize] = (p.0[c] as f32 / 255.0 - mean[c]) / std[c]; } }
        let mut seen = self.look.run(vec![(Cow::from("pixel_values"), SessionInputValue::from(floats(vec![1, 3, 224, 224], d)?))]).map_err(e)?;
        let look = seen.remove("vision_embeds").ok_or_else(|| anyhow!("no view"))?;
        let n = look.shape().get(1).copied().unwrap_or(0);
        drop(seen);
        let names: Vec<String> = self.next.inputs().iter().map(|i| i.name().to_string()).filter(|n| n.starts_with("past")).collect();
        let mut ids: Vec<usize> = vec![1];
        let mut out = self.first.run(vec![(Cow::from("vision_embeds"), SessionInputValue::from(look)), (Cow::from("input_ids"), ints(vec![1, 1], vec![1])?.into())]).map_err(e)?;
        let mut at = n + 1;
        loop {
            let id = { let (shape, l) = out[0].try_extract_tensor::<f32>().map_err(e)?; let v = *shape.last().unwrap_or(&1) as usize; choose(&l[l.len() - v..], &ids, &self.chars) };
            if id == 2 || ids.len() > 256 { break; }
            ids.push(id);
            // What it remembers goes from one step to the next, in the same order.
            let keys: Vec<String> = out.keys().skip(1).map(String::from).collect();
            let mut fed: Fed = vec![("input_ids".into(), ints(vec![1, 1], vec![id as i64])?.into()), ("position_ids".into(), ints(vec![1, 1], vec![at])?.into())];
            for (k, p) in keys.iter().zip(&names) { fed.push((p.clone().into(), out.remove(k).ok_or_else(|| anyhow!("no memory"))?.into())); }
            drop(out);
            out = self.next.run(fed).map_err(e)?;
            at += 1;
        }
        Ok(ids.iter().filter(|i| **i >= 4).filter_map(|i| self.chars.get(i - 4)).collect())
    }

    fn translate(&mut self, text: &str) -> Result<String> {
        let ask = format!("<|startoftext|><|im_start|>system\nTranslate to English.<|im_end|>\n<|im_start|>user\n{text}<|im_end|>\n<|im_start|>assistant\n");
        let opt = tokenizers::EncodeOptions::default();
        let id = |t: &tokenizers::Tokenizer, s: &str| t.encode(s, &tokenizers::EncodeOptions::default()).wait().ok().and_then(|l| l[0].ids().last().copied());
        let mut now: Vec<i64> = self.words.encode(ask.as_str(), &opt).wait().map_err(e)?[0].ids().iter().map(|i| *i as i64).collect();
        // (its own start sign may have been added a second time)
        if now.len() > 1 && now[0] == now[1] { now.remove(0); }
        let stop = [id(&self.words, "<|im_end|>"), id(&self.words, "<|endoftext|>")];
        // An empty memory in the shape it asks for.
        let mut memory: HashMap<String, DynValue> = HashMap::new();
        let (mut positions, mut last_only) = (false, vec![]);
        for i in self.mt.inputs() {
            let ValueType::Tensor { ty, shape, dimension_symbols } = i.dtype() else { continue };
            match i.name() {
                "input_ids" | "attention_mask" => {}
                "position_ids" => positions = true,
                n if n.starts_with("past") => {
                    let dims: Vec<i64> = shape.iter().enumerate().map(|(k, d)| if *d > 0 { *d } else if dimension_symbols[k].contains("sequence") { 0 } else { 1 }).collect();
                    let len = dims.iter().product::<i64>() as usize;
                    let v = if *ty == TensorElementType::Float16 { Tensor::from_array((dims, vec![half::f16::ZERO; len])).map_err(e)?.into_dyn() } else { floats(dims, vec![0.0; len])? };
                    memory.insert(n.to_string(), v);
                }
                n => last_only.push((n.to_string(), shape.len())), // "num_logits_to_keep"
            }
        }
        let mut said: Vec<u32> = vec![];
        let mut before = 0i64;
        let most = (text.chars().count() * 3 + 24).min(220);
        while said.len() < most {
            let n = now.len() as i64;
            let mut fed: Fed = vec![("input_ids".into(), ints(vec![1, n], std::mem::take(&mut now))?.into()), ("attention_mask".into(), ints(vec![1, before + n], vec![1; (before + n) as usize])?.into())];
            if positions { fed.push(("position_ids".into(), ints(vec![1, n], (before..before + n).collect())?.into())); }
            for (k, rank) in &last_only { fed.push((k.clone().into(), ints(vec![1; *rank], vec![1])?.into())); }
            for (k, v) in memory.drain() { fed.push((k.into(), v.into())); }
            let mut out = self.mt.run(fed).map_err(e)?;
            before += n;
            let id = {
                let v = out[0].shape().last().copied().unwrap_or(1) as usize;
                if let Ok((_, l)) = out[0].try_extract_tensor::<f32>() { best(&l[l.len() - v..]) } else { let (_, l) = out[0].try_extract_tensor::<half::f16>().map_err(e)?; best(&l[l.len() - v..].iter().map(|x| x.to_f32()).collect::<Vec<_>>()) }
            } as u32;
            if stop.contains(&Some(id)) { break; }
            said.push(id);
            now = vec![id as i64];
            let keys: Vec<String> = out.keys().skip(1).map(String::from).collect();
            for k in keys { if let Some(v) = out.remove(&k) { memory.insert(k.replace("present_conv", "past_conv").replace("present.", "past_key_values."), v); } }
        }
        Ok(tidy(&self.words.decode(&said, &tokenizers::DecodeOptions::default()).map_err(e)?))
    }
}

/// The likeliest next character. What was said before is a little less likely, and nothing goes on forever.
fn choose(l: &[f32], ids: &[usize], chars: &[char]) -> usize {
    let mut l = l.to_vec();
    let mut done = ids.to_vec();
    done.sort_unstable();
    done.dedup();
    for i in done { if let Some(v) = l.get_mut(i) { *v = if *v < 0.0 { *v * 1.2 } else { *v / 1.2 }; } }
    if let Some(last) = ids.last().copied().filter(|i| *i > 3) {
        let run = ids.iter().rev().take_while(|i| **i == last).count();
        let letter = chars.get(last - 4).is_some_and(|c| c.is_alphanumeric() && !"ーｰ〜~".contains(*c));
        if run >= if letter { 12 } else { 16 } { l[last] = f32::NEG_INFINITY; }
    }
    best(&l)
}
/// Without what a translator adds around it.
fn tidy(t: &str) -> String {
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.trim().trim_matches(|c| matches!(c, '"' | '“' | '”' | '「' | '」')).trim().to_string();
    // ("- Thank you:" for a line that trailed off)
    let t = t.trim_start_matches("- ").replace("……", "…").replace("...", "…");
    match t.strip_suffix(':') { Some(x) => format!("{x}…"), None => t }
}

/// The same thing found twice (in two pieces of the page that overlap) counts once.
fn once(mut l: Vec<(usize, f32, Area)>) -> Vec<(usize, Area)> {
    l.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out: Vec<(usize, Area)> = vec![];
    for (c, _, a) in l {
        let kind = |c: usize| c.min(1); // words in a bubble or not: the same words
        match out.iter_mut().find(|o| kind(o.0) == kind(c) && o.1.shared(&a) > 0.5 * o.1.size().min(a.size())) {
            // One was cut off at the edge of its piece: together they're whole.
            Some(o) => { if c != 0 || o.1.shared(&a) < 0.9 * a.size() { o.1 = o.1.join(&a); } }
            None => out.push((c, a)),
        }
    }
    out
}
/// Square pieces as wide as the page (or a third of a double page), one under the other with some overlap.
fn squares(w: f32, h: f32) -> Vec<Area> {
    let side = if w > h { h } else { w };
    let along = |len: f32| -> Vec<f32> { if len <= side * 1.08 { return vec![0.0]; } let n = ((len - side) / (side * 0.72)).ceil() as usize; (0..=n).map(|i| (len - side) * i as f32 / n as f32).collect() };
    along(h).into_iter().flat_map(|y| along(w).into_iter().map(move |x| (x, y))).map(|(x, y)| Area { x, y, w: side.min(w), h: side.min(h) }).collect()
}
fn japanese(c: char) -> bool { matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ff66}'..='\u{ff9f}') }
/// Worth translating: words, not a sound effect drawn on the page.
fn worth(text: &str, in_bubble: bool) -> bool {
    let n = text.chars().filter(|c| japanese(*c)).count();
    let sound = text.chars().all(|c| matches!(c, '\u{3040}'..='\u{30ff}') || !c.is_alphanumeric());
    if in_bubble { n >= 1 } else { n >= 3 && !(sound && n < 7) }
}

fn look(eyes: &mut Eyes, img: &RgbImage) -> Result<Vec<Said>> {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let mut found = vec![];
    for s in squares(w, h) { eyes.piece(img, s, &mut found)?; }
    let all = once(found);
    let bubbles: Vec<Area> = all.iter().filter(|x| x.0 == 0).map(|x| x.1).collect();
    let mut out = vec![];
    for (c, a) in all.into_iter().filter(|x| x.0 > 0) {
        let bubble = bubbles.iter().filter(|b| b.shared(&a) > 0.7 * a.size()).min_by(|x, y| x.size().total_cmp(&y.size())).copied();
        let words = a.grown((a.w.min(a.h) * 0.06).max(3.0), w, h);
        if words.w < 12.0 || words.h < 12.0 { continue; }
        let text = eyes.read(img, words)?;
        if !worth(&text, bubble.is_some() || c == 1) { continue; }
        out.push(Said { words, bubble, text, english: String::new() });
    }
    // As you read them: from the top, right to left.
    out.sort_by(|a, b| ((a.words.y / (h / 6.0)) as i32).cmp(&((b.words.y / (h / 6.0)) as i32)).then(b.words.x.total_cmp(&a.words.x)));
    for s in &mut out { s.english = eyes.translate(&s.text)?; }
    out.retain(|s| !s.english.is_empty());
    Ok(out)
}

// ---------------------------------------------------------------- drawing

fn font() -> FontRef<'static> { FontRef::try_from_slice(include_bytes!("../assets/fonts/ComicNeue-Bold.ttf")).expect("the font is part of Lumen") }
fn width(f: &FontRef, size: f32, t: &str) -> f32 {
    let s = f.as_scaled(PxScale::from(size));
    let mut last = None;
    t.chars().map(|c| { let g = f.glyph_id(c); let k = last.map(|l| s.kern(l, g)).unwrap_or(0.0); last = Some(g); s.h_advance(g) + k }).sum()
}
/// The words over lines no wider than `w`; None when a word alone doesn't fit.
fn lines(f: &FontRef, size: f32, t: &str, w: f32) -> Option<Vec<String>> {
    let mut out = vec![String::new()];
    for word in t.split_whitespace() {
        if width(f, size, word) > w { return None; }
        let cur = out.last_mut().unwrap();
        let more = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if width(f, size, &more) <= w { *cur = more; } else { out.push(word.to_string()); }
    }
    Some(out)
}
fn at(img: &RgbImage, x: f32, y: f32) -> [u8; 3] { img.get_pixel((x.max(0.0) as u32).min(img.width() - 1), (y.max(0.0) as u32).min(img.height() - 1)).0 }
fn light(p: [u8; 3]) -> i32 { (p[0] as i32 * 3 + p[1] as i32 * 6 + p[2] as i32) / 10 }

/// Puts the English on the page.
pub fn draw(img: &mut RgbImage, said: &[Said]) {
    let f = font();
    let (w, h) = (img.width() as f32, img.height() as f32);
    for s in said {
        let a = s.words;
        // The colour behind the words is the most common one there. Hardly any is the same: words over a drawing.
        let mut shades = [0u32; 256];
        let mut kinds: HashMap<[u8; 3], u32> = HashMap::new();
        for y in a.y as u32..a.bottom() as u32 { for x in a.x as u32..a.right() as u32 { let p = at(img, x as f32, y as f32); shades[light(p) as usize] += 1; *kinds.entry(p.map(|v| v & 0xf8)).or_default() += 1; } }
        let main = kinds.into_iter().max_by_key(|k| k.1).map(|k| k.0).unwrap_or([255; 3]);
        // (the exact shade, not the rounded one)
        let paper = (a.y as u32..a.bottom() as u32).flat_map(|y| (a.x as u32..a.right() as u32).map(move |x| (x, y))).map(|(x, y)| at(img, x as f32, y as f32)).filter(|p| p.map(|v| v & 0xf8) == main).fold(([0u64; 3], 0u64), |(t, n), p| ([t[0] + p[0] as u64, t[1] + p[1] as u64, t[2] + p[2] as u64], n + 1));
        let paper = paper.0.map(|t| (t / paper.1.max(1)) as u8);
        let near: u32 = shades.iter().enumerate().filter(|(l, _)| (*l as i32 - light(paper)).abs() < 12).map(|x| x.1).sum();
        let even = near as f32 > a.size() * 0.45;
        let (paper, ink) = if !even { ([255; 3], [0u8; 3]) } else if light(paper) > 120 { (paper, [0; 3]) } else { (paper, [255; 3]) };
        // Room: a bubble is round, so not up to its corners.
        let room = match s.bubble { Some(b) => Area { x: b.x + b.w * 0.12, y: b.y + b.h * 0.12, w: b.w * 0.76, h: b.h * 0.76 }, None => a };
        let text = s.english.to_uppercase();
        // Vertical words are narrow: without a bubble around them the English may be a bit wider.
        let room = if s.bubble.is_none() && room.w < h * 0.12 { let by = (h * 0.12 - room.w) / 2.0; let x = (room.x - by).max(0.0); Area { x, w: (room.right() + by).min(w) - x, ..room } } else { room };
        let (small, big) = ((w.min(h) * 0.0135).max(9.0), w.min(h) * 0.036);
        let mut size = big;
        let (size, l) = loop {
            if let Some(l) = lines(&f, size, &text, room.w) { if l.len() as f32 * size * 1.02 <= room.h || size <= small { break (size, l); } }
            else if size <= small { break (size, lines(&f, size, &text, w).unwrap_or_default()); }
            size -= (size * 0.05).max(0.5);
        };
        let high = l.len() as f32 * size * 1.02;
        let wide = l.iter().map(|x| width(&f, size, x)).fold(0.0, f32::max);
        let (mx, my) = (room.x + room.w / 2.0, room.y + room.h / 2.0);
        let block = Area { x: mx - wide / 2.0, y: my - high / 2.0, w: wide, h: high }.grown(size * 0.25, w, h);
        // What was there goes away: the old words, and where the new ones come.
        // (on plain paper only the letters, so a bubble keeps its line)
        if even { letters(img, a, paper); if s.bubble.is_none() { fill(img, block, paper, size * 0.6); } } else { fill(img, a.join(&block), paper, size * 0.6); }
        for (i, line) in l.iter().enumerate() { write(img, &f, size, line, mx - width(&f, size, line) / 2.0, my - high / 2.0 + i as f32 * size * 1.02, ink); }
    }
}
/// Takes out what stands by itself in this area: letters. What goes on past its edge (the bubble's line, a drawing) stays.
fn letters(img: &mut RgbImage, a: Area, paper: [u8; 3]) {
    let (x0, y0) = (a.x.max(0.0) as usize, a.y.max(0.0) as usize);
    let (w, h) = ((a.right() as usize).min(img.width() as usize).saturating_sub(x0), (a.bottom() as usize).min(img.height() as usize).saturating_sub(y0));
    if w < 3 || h < 3 { return; }
    let ink: Vec<bool> = (0..w * h).map(|i| (light(img.get_pixel((x0 + i % w) as u32, (y0 + i / w) as u32).0) - light(paper)).abs() > 14).collect();
    let mut seen = vec![false; w * h];
    let mut todo = vec![];
    for start in 0..w * h {
        if !ink[start] || seen[start] { continue; }
        let (mut blob, mut edge) = (vec![], false);
        seen[start] = true;
        todo.push(start);
        while let Some(i) = todo.pop() {
            blob.push(i);
            let (x, y) = (i % w, i / w);
            edge |= x == 0 || y == 0 || x == w - 1 || y == h - 1;
            for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1), (x.wrapping_sub(1), y.wrapping_sub(1)), (x + 1, y + 1), (x + 1, y.wrapping_sub(1)), (x.wrapping_sub(1), y + 1)] {
                if nx < w && ny < h { let n = ny * w + nx; if ink[n] && !seen[n] { seen[n] = true; todo.push(n); } }
            }
        }
        if !edge { for i in blob { img.put_pixel((x0 + i % w) as u32, (y0 + i / w) as u32, Rgb(paper)); } }
    }
}
/// A box with round corners.
fn fill(img: &mut RgbImage, a: Area, c: [u8; 3], r: f32) {
    let r = r.min(a.w / 2.0).min(a.h / 2.0);
    for y in a.y.max(0.0) as u32..(a.bottom().ceil() as u32).min(img.height()) { for x in a.x.max(0.0) as u32..(a.right().ceil() as u32).min(img.width()) {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let (dx, dy) = ((a.x + r - px).max(px - a.right() + r).max(0.0), (a.y + r - py).max(py - a.bottom() + r).max(0.0));
        let k = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
        blend(img, x, y, c, k);
    } }
}
fn blend(img: &mut RgbImage, x: u32, y: u32, c: [u8; 3], k: f32) { if k <= 0.0 { return; } let p = img.get_pixel_mut(x, y); *p = Rgb([0, 1, 2].map(|i| (p.0[i] as f32 * (1.0 - k) + c[i] as f32 * k) as u8)); }
fn write(img: &mut RgbImage, f: &FontRef, size: f32, t: &str, mut x: f32, y: f32, ink: [u8; 3]) {
    let s = f.as_scaled(PxScale::from(size));
    let mut last = None;
    for c in t.chars() {
        let id = f.glyph_id(c);
        if let Some(l) = last { x += s.kern(l, id); }
        let g = id.with_scale_and_position(PxScale::from(size), ab_glyph::point(x, y + s.ascent()));
        if let Some(o) = f.outline_glyph(g) {
            let b = o.px_bounds();
            o.draw(|gx, gy, k| { let (px, py) = (b.min.x as i64 + gx as i64, b.min.y as i64 + gy as i64); if px >= 0 && py >= 0 && (px as u32) < img.width() && (py as u32) < img.height() { blend(img, px as u32, py as u32, ink, k.min(1.0)); } });
        }
        x += s.h_advance(id);
        last = Some(id);
    }
}

// ---------------------------------------------------------------- for the reader

pub const TAG: &str = "eyes:";
/// Open while pages are being translated; closed a while after the last one (it takes a good part of the memory).
static EYES: Mutex<Option<Eyes>> = Mutex::new(None);
static USED: Mutex<Option<Instant>> = Mutex::new(None);

pub fn folder(app: &App) -> PathBuf { std::env::var("LUMEN_EYES").map(PathBuf::from).unwrap_or_else(|_| crate::ears::folder(app).with_file_name("eyes")) }
pub fn ready(app: &App) -> bool { let d = folder(app); FILES.iter().all(|f| std::fs::metadata(d.join(f.0)).is_ok_and(|m| m.len() > 0 && (f.2 == 0 || m.len() == f.2))) }
pub fn size() -> u64 { FILES.iter().map(|f| f.2).sum() }
pub fn delete(app: &App) { *EYES.lock() = None; let _ = std::fs::remove_dir_all(folder(app)); let _ = std::fs::remove_dir_all(app.data.join("pages-en")); }
/// The job that gets what's needed, if one is going.
pub fn job(app: &App) -> Option<crate::jobs::Job> { app.jobs.snapshot().into_iter().find(|j| j.finished == 0 && j.preset == TAG) }
pub fn prepare(app: &App) -> Result<u64> {
    if let Some(j) = job(app) { return Ok(j.id); }
    if crate::jobs::held(app) { bail!("The first time Lumen gets {} MB for this. Connect to Wi-Fi first", size() / 1_000_000); }
    Ok(app.jobs.add(crate::jobs::Job { kind: "export".into(), preset: TAG.into(), title: "Translating manga: what Lumen needs for it".into(), ..Default::default() }))
}
pub async fn run(app: &App, jid: u64, cancel: tokio::sync::oneshot::Receiver<()>) -> Result<()> {
    let a = app.clone();
    let say = move |n: u64| a.jobs.update(jid, |j| { j.progress = (n as f64 / size().max(1) as f64 * 100.0).min(100.0) as f32; j.stage = format!("only this once ({} of {} MB)", n / 1_000_000, size() / 1_000_000); });
    let files: Vec<(&str, String, u64, &str)> = FILES.iter().map(|f| (f.0, format!("{HF}/{}", f.1), f.2, f.3)).collect();
    let dir = folder(app);
    tokio::select! { r = crate::ears::fetch(app, &dir, &files, &say) => r, _ = async { if cancel.await.is_err() { std::future::pending::<()>().await } } => bail!("Stopped") }
}

/// The page in English (a JPEG), or None when there's nothing Japanese on it. Remembered, so the second time is quick.
pub async fn page(app: &App, page: Vec<u8>) -> Result<Option<Vec<u8>>> {
    use sha2::{Digest, Sha256};
    let key: String = Sha256::digest(&page).iter().take(12).map(|x| format!("{x:02x}")).collect();
    let dir = app.data.join("pages-en");
    let (file, none) = (dir.join(format!("{key}.jpg")), dir.join(format!("{key}.none")));
    if let Ok(b) = std::fs::read(&file) { return Ok(Some(b)); }
    if none.exists() { return Ok(None); }
    std::fs::create_dir_all(&dir)?;
    let models = folder(app);
    let (tx, rx) = tokio::sync::oneshot::channel();
    // (a thread of its own that lets the screen go first)
    std::thread::Builder::new().name("eyes".into()).spawn(move || {
        #[cfg(unix)]
        // SAFETY: only lowers this thread's priority.
        unsafe { libc::setpriority(libc::PRIO_PROCESS as _, 0, 10); }
        let _ = tx.send((|| -> Result<Option<Vec<u8>>> {
            let mut img = image::load_from_memory(&crate::reader::known_kind(&page))?.to_rgb8();
            let mut e = EYES.lock();
            if e.is_none() { *e = Some(Eyes::open(&models)?); }
            let said = look(e.as_mut().unwrap(), &img)?;
            *USED.lock() = Some(Instant::now());
            drop(e);
            if said.is_empty() { return Ok(None); }
            draw(&mut img, &said);
            let mut out = vec![];
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&img)?;
            Ok(Some(out))
        })());
    })?;
    let r = rx.await.map_err(|_| anyhow!("Translating stopped unexpectedly"))??;
    match &r { Some(b) => crate::write_whole(&file, b)?, None => std::fs::write(&none, b"")? }
    tokio::spawn(async {
        tokio::time::sleep(Duration::from_secs(185)).await;
        if USED.lock().is_some_and(|t| t.elapsed() > Duration::from_secs(180)) { if let Some(mut e) = EYES.try_lock() { *e = None; } }
    });
    Ok(r)
}

/// Gets what's needed (a job), and one page in English (the picture itself is sent): for the check on the test phone.
pub async fn post(axum::extract::State(app): axum::extract::State<App>) -> std::result::Result<axum::Json<serde_json::Value>, crate::api::ApiErr> { Ok(axum::Json(serde_json::json!({ "job": prepare(&app)? }))) }
pub async fn try_page(axum::extract::State(app): axum::extract::State<App>, body: axum::body::Bytes) -> std::result::Result<axum::response::Response, crate::api::ApiErr> {
    use axum::response::IntoResponse;
    Ok(match page(&app, body.to_vec()).await? { Some(b) => ([("content-type", "image/jpeg")], b).into_response(), None => axum::http::StatusCode::NO_CONTENT.into_response() })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_things() {
        assert_eq!(squares(1000.0, 1000.0).len(), 1);
        let s = squares(1000.0, 1450.0);
        assert_eq!((s.len(), s[0].y, s[1].bottom()), (2, 0.0, 1450.0));
        assert_eq!(squares(2000.0, 1400.0).len(), 2);
        assert!(squares(800.0, 9000.0).windows(2).all(|p| p[1].y < p[0].bottom() - 100.0));
        let a = |x, y, w, h| Area { x, y, w, h };
        assert_eq!(once(vec![(1, 0.9, a(10.0, 10.0, 50.0, 100.0)), (1, 0.8, a(12.0, 60.0, 50.0, 80.0)), (0, 0.9, a(0.0, 0.0, 90.0, 160.0))]).len(), 2);
        assert!(worth("行く！", true) && !worth("ドドド", false) && !worth("HELLO", true) && worth("昨日の夜、駅で", false));
        assert_eq!(tidy("\"I don't want to go...\" "), "I don't want to go…");
        assert_eq!(tidy("- Thank you, Senpai:"), "Thank you, Senpai…");
        let chars = ['あ', 'ー'];
        assert_eq!(choose(&[0.0, 0.0, 0.0, 0.0, 9.0, 1.0], &[1, 4], &chars), 4);
        assert_eq!(choose(&[0.0, 0.0, 0.0, 0.0, 9.0, 1.0], &[[1].as_slice(), &[4; 12]].concat(), &chars), 5);
    }
    #[test]
    fn writes_on_a_page() {
        let mut img = RgbImage::from_pixel(800, 1150, Rgb([200, 180, 160]));
        fill(&mut img, Area { x: 100.0, y: 100.0, w: 300.0, h: 260.0 }, [255; 3], 120.0);
        for y in 160..300 { for x in 220..280 { if (x / 6 + y / 6) % 2 == 0 { img.put_pixel(x, y, Rgb([0; 3])); } } }
        let said = [Said { words: Area { x: 214.0, y: 154.0, w: 72.0, h: 152.0 }, bubble: Some(Area { x: 100.0, y: 100.0, w: 300.0, h: 260.0 }), text: "x".into(), english: "I really don't want to go to school today, you know.".into() },
            Said { words: Area { x: 600.0, y: 700.0, w: 40.0, h: 200.0 }, bubble: None, text: "x".into(), english: "Meanwhile, at the harbour…".into() }];
        draw(&mut img, &said);
        if let Ok(p) = std::env::var("LUMEN_EYES_OUT") { img.save(format!("{p}/drawn.png")).unwrap(); }
        let mut b = RgbImage::from_pixel(60, 60, Rgb([255; 3]));
        for i in 0..60 { b.put_pixel(i, 5, Rgb([0; 3])); }
        for (x, y) in [(30, 30), (31, 30), (30, 31)] { b.put_pixel(x, y, Rgb([0; 3])); }
        letters(&mut b, Area { x: 2.0, y: 2.0, w: 55.0, h: 55.0 }, [255; 3]);
        assert!(b.get_pixel(30, 30).0 == [255; 3] && b.get_pixel(30, 5).0 == [0; 3]);
        let dark = |a: Area| (a.y as u32..a.bottom() as u32).flat_map(|y| (a.x as u32..a.right() as u32).map(move |x| (x, y))).filter(|(x, y)| light(img.get_pixel(*x, *y).0) < 60).count();
        assert!(dark(Area { x: 130.0, y: 130.0, w: 240.0, h: 200.0 }) > 1500);
    }
    /// With the real models (LUMEN_EYES, LUMEN_ORT_LIB) and a page (LUMEN_EYES_PAGE): what it reads and says, and how long it takes.
    #[tokio::test]
    async fn really() {
        let Ok(page) = std::env::var("LUMEN_EYES_PAGE") else { return };
        let app = crate::test_app();
        if !ready(&app) { let (_tx, rx) = tokio::sync::oneshot::channel(); run(&app, 0, rx).await.unwrap(); }
        for f in FILES { let b = std::fs::read(folder(&app).join(f.0)).unwrap(); use sha2::{Digest, Sha256}; println!("EYES file {} {} {}", f.0, b.len(), Sha256::digest(&b).iter().map(|x| format!("{x:02x}")).collect::<String>()); }
        let t = Instant::now();
        let mut e = Eyes::open(&folder(&app)).unwrap();
        println!("EYES open {:.1} s", t.elapsed().as_secs_f32());
        for (n, s) in [("bubbles", &e.bubbles), ("look", &e.look), ("first", &e.first), ("next", &e.next), ("mt", &e.mt)] { println!("EYES {n} in {:?} out {:?}", s.inputs().iter().take(6).map(|i| format!("{} {:?}", i.name(), i.dtype())).collect::<Vec<_>>(), s.outputs().iter().take(4).map(|i| i.name().to_string()).collect::<Vec<_>>()); }
        for p in page.split(':') {
            let mut img = image::open(p).unwrap().to_rgb8();
            let t = Instant::now();
            let said = look(&mut e, &img).unwrap();
            println!("EYES page {p}: {:.1} s", t.elapsed().as_secs_f32());
            for s in &said { println!("EYES   {:?} bubble {} | {} | {}", (s.words.x as i32, s.words.y as i32, s.words.w as i32, s.words.h as i32), s.bubble.is_some(), s.text, s.english); }
            draw(&mut img, &said);
            img.save(format!("{p}.en.jpg")).unwrap();
        }
    }
}
