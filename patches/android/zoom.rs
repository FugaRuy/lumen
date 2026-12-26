//! (Lumen) How big everything is, on top of the phone's own density: 1.0 is as Slint does it.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

static ZOOM: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static NEW: AtomicBool = AtomicBool::new(false);

pub fn set(zoom: f32) {
    if ZOOM.swap(zoom.to_bits(), Relaxed) != zoom.to_bits() { NEW.store(true, Relaxed); }
}
pub(crate) fn get() -> f32 { f32::from_bits(ZOOM.load(Relaxed)) }
pub(crate) fn changed() -> bool { NEW.swap(false, Relaxed) }
