//! A texture that was **never written** gets a defined view instead of
//! showing what the driver left in the card's memory (`VICTORY_TEX_NEUTRAL_BIND=1`;
//! off by default).
//!
//! D3D12 leaves the content of a new resource undefined, so a texture whose
//! host copy no upload, copy, target, clear or resolve ever wrote reads as
//! white or as RGB noise. This module keeps, per title resource, whether a
//! write was recorded at all ([`written`]); the slot view of such a texture is
//! made over a 1x1 stand-in of its format class instead
//! (`descriptor/host.rs`, [`replaces`] / [`replaced`]).
//!
//! The switch changes **one** point: which resource the slot's shader view
//! names. The slot view is made as any other, only over another resource: no
//! wait, no lock, no second drawing path. With the switch off, every entry
//! point returns on one `OnceLock` load.
//!
//! One line per 10 s:
//!
//! ```text
//! tex_neutral: bound=<n> replaced=<n> late_write=<n>
//! ```
//!
//! * `bound` — slot views bound to the neutral stand-in in this window.
//! * `replaced` — textures whose view was replaced for the first time in this
//!   window (a texture, not a view).
//! * `late_write` — a write recorded **after** that texture's view was
//!   replaced: the counter that contradicts the assumption. It has to stay
//!   `0`; it is the reason the replacement sits at the view and not at the
//!   content (a later upload cannot overwrite a view that is already made).
//!
//! A collision of two addresses in the table can only make `written` true,
//! that is: make the replacement rarer, never more frequent.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};

/// Textures the table holds (address/16, fixed size: no lock, no growth).
const SLOTS: usize = 1 << 14;
const MASK: usize = SLOTS - 1;

/// One bit per texture: `1` = a write was recorded (sticky), `2` = its view
/// was replaced (sticky).
static FLAGS: [AtomicU8; SLOTS] = [const { AtomicU8::new(0) }; SLOTS];
const WROTE: u8 = 1;
const REPLACED: u8 = 2;

/// Views bound to the stand-in (per 10 s window), textures replaced for the
/// first time, and writes that came after a replacement.
static BOUND: AtomicU64 = AtomicU64::new(0);
static REPLACED_TEX: AtomicU64 = AtomicU64::new(0);
static LATE_WRITE: AtomicU64 = AtomicU64::new(0);

/// Whether the switch is on (one line says so, once).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::flag_on("VICTORY_TEX_NEUTRAL_BIND");
        if on {
            tracing::info!(
                "tex_neutral: on, a never written texture's slot view is made over a 1x1 stand-in (0.5 grey or black, by format class), one line per 10 s, no wait, no lock"
            );
        }
        on
    })
}

fn slot(key: usize) -> usize {
    (key >> 4) & MASK
}

/// A write was recorded for the texture at `key` (its title address). The
/// first call per texture sets the bit; a call after the view was replaced
/// counts as [`LATE_WRITE`].
pub(crate) fn written(key: usize) {
    if !on() || key == 0 {
        return;
    }
    note_written(key);
}

/// [`written`] without the switch: the bookkeeping the tests ask about.
fn note_written(key: usize) {
    if key == 0 {
        return;
    }
    let before = FLAGS[slot(key)].fetch_or(WROTE, Relaxed);
    if before & REPLACED != 0 {
        LATE_WRITE.fetch_add(1, Relaxed);
    }
}

/// Whether this texture was never written and its view is therefore to be
/// made over the neutral stand-in. A pure question: counted is only what was
/// really replaced ([`replaced`]). `format` is the texture's own (host) format.
pub(crate) fn replaces(key: usize, format: u32) -> bool {
    would_replace(key, format)
}

/// [`replaces`] without the switch: the rule the tests ask about.
fn would_replace(key: usize, format: u32) -> bool {
    if key == 0 {
        return false;
    }
    if FLAGS[slot(key)].load(Relaxed) & WROTE != 0 {
        return false;
    }
    // The stand-in's view is an `R8G8B8A8_UNORM` one. Any other texel layout
    // would give the shader a different format width than the one it
    // describes, so there the old path stays.
    same_texels(format)
}

/// The view of the texture at `key` **was** replaced by the stand-in: the bit
/// (for the counter in [`note_written`]) and the counters.
pub(crate) fn replaced(key: usize, format: u32) {
    if note_replaced(key, format) {
        BOUND.fetch_add(1, Relaxed);
    }
}

/// [`replaced`] without the switch. Answers whether a new view was bound.
fn note_replaced(key: usize, _format: u32) -> bool {
    if key == 0 {
        return false;
    }
    let before = FLAGS[slot(key)].fetch_or(REPLACED, Relaxed);
    if before & REPLACED == 0 {
        REPLACED_TEX.fetch_add(1, Relaxed);
    }
    true
}

/// 0.5 grey for colour formats, black (opaque) for data and depth formats:
/// the class of the stand-in a replaced view is made over. Today only
/// [`same_texels`]' `R8G8B8A8_UNORM` (28) gets there, so the grey one runs;
/// the list keeps the classes apart for the formats that may follow.
pub(crate) fn grey(format: u32) -> bool {
    matches!(
        format,
        // R8G8B8A8_UNORM/SRGB, B8G8R8A8_UNORM/SRGB, R8G8_UNORM, R8_UNORM,
        // R16G16B16A16_FLOAT/UNORM and the 10-bit ones: colour.
        10 | 11 | 24 | 25 | 26 | 27 | 28 | 29 | 49 | 50 | 61..=65 | 85..=91
    )
}

/// Whether the neutral `R8G8B8A8_UNORM` view shows the same texel width as the
/// texture: only then is the swap a plain value for the shader.
fn same_texels(format: u32) -> bool {
    format == 28
}

/// The line of the running window, one per 10 s (`f` = frame).
pub(crate) fn line(frame: u64) {
    if !on() {
        return;
    }
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    let due = last.as_ref().is_none_or(|at| now.duration_since(*at).as_secs_f64() >= 10.0);
    if !due {
        return;
    }
    *last = Some(now);
    let bound = BOUND.swap(0, Relaxed);
    let replaced = REPLACED_TEX.swap(0, Relaxed);
    let late = LATE_WRITE.swap(0, Relaxed);
    tracing::info!("tex_neutral: bound={bound} replaced={replaced} late_write={late} f={frame}");
}

#[cfg(test)]
mod tests {
    use super::*;

    // Distinct slots, so the tests do not see each other in the table.
    const A: usize = 0x10_0000;
    const B: usize = 0x20_0000;
    const C: usize = 0x30_0000;

    fn clear(key: usize) {
        FLAGS[slot(key)].store(0, Relaxed);
    }

    #[test]
    fn a_texture_never_written_is_replaced() {
        clear(A);
        assert!(would_replace(A, 28), "nothing was written: the view is to be replaced");
        assert!(would_replace(A, 28), "the question alone changes nothing");
        assert!(!would_replace(A, 29), "another texel layout keeps the old path");
        assert!(!would_replace(A, 0), "an unknown format keeps the old path");
    }

    #[test]
    fn a_texture_written_once_is_never_replaced() {
        clear(B);
        note_written(B);
        assert!(!would_replace(B, 28), "a write was recorded: the view stays");
        note_written(B);
        assert!(!would_replace(B, 28), "a second write changes nothing");
    }

    #[test]
    fn a_write_after_a_replacement_is_a_late_write_and_stops_it() {
        clear(C);
        assert!(would_replace(C, 28));
        assert!(note_replaced(C, 28), "a stand-in view was bound");
        assert!(would_replace(C, 28), "the stand-in alone does not write the texture");
        let late = LATE_WRITE.load(Relaxed);
        note_written(C);
        assert_eq!(LATE_WRITE.load(Relaxed), late + 1, "the write came after the replacement");
        assert!(!would_replace(C, 28), "a written texture is not replaced any more");
    }

    #[test]
    fn the_null_resource_is_never_replaced() {
        assert!(!would_replace(0, 28));
        assert!(!note_replaced(0, 28));
        note_written(0);
    }

    #[test]
    fn the_format_class_says_grey_or_black() {
        assert!(grey(28), "R8G8B8A8_UNORM is colour");
        assert!(!grey(45), "R32_FLOAT is data");
        assert!(!grey(40), "D32_FLOAT is depth");
    }
}
