//! Which texture the host brings up to date when, and why it uploads one
//! again though nothing announced a change (`texture_order`).
//!
//! Lauf S (145 min, 508,507 log lines) wrote 203 lines of
//! `a texture picked by index changed after its upload with nothing to tell
//! of it: uploaded again` (`draw.rs`, `heap_textures`). A texture picked by
//! index is uploaded whole and looked at again a few frames later
//! (`TextureQueue::recheck`). The look compares the fingerprint of the title
//! memory the upload read with the memory now. A different fingerprint means
//! the title filled the texture after its view was written, with no
//! descriptor write and nothing from the runtime to tell of it, so the queue
//! could not have known; it uploads again, and the host copy is right.
//!
//! What the run did not say is *which* textures those were (format, size,
//! slot, how long after their upload) and whether the slot was used right
//! after. That is what the switches here add. All of them default OFF and
//! none changes what is uploaded:
//!
//! - `VICTORY_TEXTURE_ORDER_LOG` (`1`/`on`/`true`/`yes`): one line per
//!   re-upload, at most 12 in 10 s, then one `(more suppressed)` line for
//!   the rest of the window.
//! - `VICTORY_TEX_SLOT_SOON`: the same information once more, printed at the
//!   fingerprint mismatch, before `texture::staged` reads the memory (a
//!   warning before the upload rather than a note after it, so a log shows
//!   whether the slot is used right afterwards).
//! - `VICTORY_TABKEY_NEAR`: how near a table key's span lies to the entries
//!   a shadow run actually copies. Counted only, one line every 10 s.
//!
//! One counter line is written with every switch off, once every 10 s, so
//! `plans/rx480/setup/log-baseline.py` sees the run:
//!
//! ```text
//! texture_order: reuploads=<n> slots=<n> frames=<n>
//! ```
//!
//! There is no `VICTORY_TEXTURE_ORDER_FIX`: the cause (a title fill that
//! nothing announces) is known, a cheap fix is not, and a fix on suspicion is
//! not wanted. The report `OFFEN-A-TEXTURE-ORDER.md` is the result.
//!
//! The decision itself is [`classify`], a pure function: same fingerprint
//! means nothing to do, a different one means upload, and a generation that
//! moved alone (the queue was told something) is still nothing to upload.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// What to do with a texture the queue is looking at again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// The memory holds what the upload read: nothing to do.
    Skip,
    /// The memory changed: upload it again. `unannounced` is the case the
    /// report is about - the fingerprint moved and the generation did not,
    /// so nothing told the queue of the change.
    Upload { unannounced: bool },
}

/// Compare what an upload read (`fingerprint_old`, `generation_old`) with
/// what the memory holds now (`fingerprint_new`, `generation_new`).
///
/// The fingerprint is over the bytes the upload read; the generation is the
/// queue's own count of writes that were announced for the slot. A texture
/// whose bytes changed without an announced write is the one that was
/// uploaded again "with nothing to tell of it".
pub(crate) fn classify(fingerprint_old: u64, fingerprint_new: u64, generation_old: u64, generation_new: u64) -> Decision {
    if fingerprint_old == fingerprint_new {
        // The bytes are the same. A generation that moved alone tells of a
        // write that did not change what is sampled: still nothing to do.
        Decision::Skip
    } else {
        Decision::Upload {
            unannounced: generation_old == generation_new,
        }
    }
}

/// Total texture re-uploads from a changed fingerprint after the upload.
static REUPLOADS: AtomicU64 = AtomicU64::new(0);
/// Slots in the texture queues when the pass last looked (the counter line).
static SLOTS: AtomicU64 = AtomicU64::new(0);
/// The frame the counter line last saw.
static FRAMES: AtomicU64 = AtomicU64::new(0);
/// Table keys with their span close to the copied entries (`near`).
static TABKEY_NEAR: AtomicU64 = AtomicU64::new(0);
/// Table keys whose span is wider than what the shadow run copies (`far`).
static TABKEY_FAR: AtomicU64 = AtomicU64::new(0);

/// Milliseconds since this process first asked.
fn now_ms() -> u64 {
    static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
    EPOCH.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// The 10 s window of the per-line swarms: when it began and how many lines
/// it has taken.
struct Window {
    began: AtomicU64,
    taken: AtomicU64,
}
static LINES: Window = Window {
    began: AtomicU64::new(0),
    taken: AtomicU64::new(0),
};

/// Lines a 10 s window may hold before it says `(more suppressed)`.
const LINES_PER_WINDOW: u64 = 12;

/// Whether a switch is `1`/`on`/`true`/`yes`, read once. Every new switch
/// here is off by default, so a run with and a run without stay comparable.
fn switched_on(name: &'static str) -> bool {
    static LOG: OnceLock<bool> = OnceLock::new();
    static SOON: OnceLock<bool> = OnceLock::new();
    static TABKEY: OnceLock<bool> = OnceLock::new();
    match name {
        "VICTORY_TEXTURE_ORDER_LOG" => *LOG.get_or_init(|| crate::switch::flag_on(name)),
        "VICTORY_TEX_SLOT_SOON" => *SOON.get_or_init(|| crate::switch::flag_on(name)),
        "VICTORY_TABKEY_NEAR" => *TABKEY.get_or_init(|| crate::switch::flag_on(name)),
        _ => false,
    }
}

/// One line of the `texture_order` swarm, if the 10 s window still has room.
/// `Err(())` means "suppress"; the first suppressed line of a window is
/// announced once by [`suppressed`].
fn take_line() -> Result<(), ()> {
    let now = now_ms();
    let mut began = LINES.began.load(Ordering::Relaxed);
    if now.saturating_sub(began) >= 10_000 {
        // Always take the window over, even when a racing thread just did:
        // at worst one extra line.
        LINES.began.store(now, Ordering::Relaxed);
        LINES.taken.store(0, Ordering::Relaxed);
        began = now;
    }
    let _ = began;
    let taken = LINES.taken.fetch_add(1, Ordering::Relaxed) + 1;
    if taken <= LINES_PER_WINDOW { Ok(()) } else { Err(()) }
}

/// Whether the caller of [`take_line`] should write the once-per-window
/// `(more suppressed)` note.
fn suppressed() -> bool {
    LINES.taken.load(Ordering::Relaxed) == LINES_PER_WINDOW + 1
}

/// The reason word of a [`Decision::Upload`].
pub(crate) fn reason(unannounced: bool) -> &'static str {
    if unannounced { "title-filled-memory" } else { "announced-write" }
}

/// A texture picked by index was found changed after its upload. Counted
/// with every switch off; named when `VICTORY_TEXTURE_ORDER_LOG` is on.
#[allow(clippy::too_many_arguments)]
pub(crate) fn note_reupload(
    index: u32,
    format: u32,
    size: u64,
    frame: u64,
    print_old: u64,
    print_new: u64,
    generation_old: u64,
    generation_new: u64,
    looks: u8,
    uploaded: u64,
) {
    let Decision::Upload { unannounced } = classify(print_old, print_new, generation_old, generation_new) else {
        return;
    };
    REUPLOADS.fetch_add(1, Ordering::Relaxed);
    if !switched_on("VICTORY_TEXTURE_ORDER_LOG") || take_line().is_err() {
        if suppressed() && switched_on("VICTORY_TEXTURE_ORDER_LOG") {
            eprintln!("texture_order: (more suppressed until the 10 s window ends)");
        }
        return;
    }
    eprintln!(
        "texture_order: slot={index} index={index} format={format} size={size} frame={frame} \
generation_old={print_old} generation_new={print_new} reason={} \
phase=reupload looks={looks} frames_after_upload={}",
        reason(unannounced),
        frame.saturating_sub(uploaded)
    );
}

/// The same information at the fingerprint mismatch, before the upload reads
/// the memory again (`VICTORY_TEX_SLOT_SOON`). Counted not at all: this is a
/// warning, not the re-upload itself.
#[allow(clippy::too_many_arguments)]
pub(crate) fn note_slot_soon(
    index: u32,
    format: u32,
    size: u64,
    frame: u64,
    print_old: u64,
    print_new: u64,
    generation_old: u64,
    generation_new: u64,
    looks: u8,
    uploaded: u64,
) {
    let Decision::Upload { unannounced } = classify(print_old, print_new, generation_old, generation_new) else {
        return;
    };
    if !switched_on("VICTORY_TEX_SLOT_SOON") {
        return;
    }
    if take_line().is_err() {
        if suppressed() {
            eprintln!("texture_order: (more suppressed until the 10 s window ends)");
        }
        return;
    }
    eprintln!(
        "texture_order: slot={index} index={index} format={format} size={size} frame={frame} \
generation_old={print_old} generation_new={print_new} reason={} \
phase=soon looks={looks} frames_after_upload={}",
        reason(unannounced),
        frame.saturating_sub(uploaded)
    );
}

/// A table key was made over `span` entries, of which a shadow run copies
/// `copied`. Counted only, and only with `VICTORY_TABKEY_NEAR` on: "near"
/// means the key reads no more than twice the entries that are copied.
pub(crate) fn note_tabkey_span(span: u64, copied: u64) {
    if !switched_on("VICTORY_TABKEY_NEAR") {
        return;
    }
    if copied.saturating_mul(2) >= span {
        TABKEY_NEAR.fetch_add(1, Ordering::Relaxed);
    } else {
        TABKEY_FAR.fetch_add(1, Ordering::Relaxed);
    }
}

/// One counter line every 10 s, with every switch off: `reuploads`, the
/// slots the last pass saw in the queues, and the frame. With
/// `VICTORY_TABKEY_NEAR` on, the same line carries the table-key counts.
pub(crate) fn tick(frame: u64, slots: u64) {
    FRAMES.store(frame, Ordering::Relaxed);
    SLOTS.store(slots, Ordering::Relaxed);
    // A separate window so the counter line never eats a swarm line.
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = now_ms();
    let last = LAST.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 10_000 {
        return;
    }
    if LAST.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return;
    }
    let reuploads = REUPLOADS.load(Ordering::Relaxed);
    let slots = SLOTS.load(Ordering::Relaxed);
    let frames = FRAMES.load(Ordering::Relaxed);
    if switched_on("VICTORY_TABKEY_NEAR") {
        eprintln!(
            "texture_order: reuploads={reuploads} slots={slots} frames={frames} tabkey_near={} tabkey_far={}",
            TABKEY_NEAR.load(Ordering::Relaxed),
            TABKEY_FAR.load(Ordering::Relaxed),
        );
    } else {
        eprintln!("texture_order: reuploads={reuploads} slots={slots} frames={frames}");
    }
}

#[cfg(test)]
mod tests {
    use super::{Decision, classify};

    /// Unchanged memory: nothing to upload, whatever the generation says.
    #[test]
    fn unchanged_memory_is_not_uploaded() {
        assert_eq!(classify(0x1234, 0x1234, 7, 7), Decision::Skip);
    }

    /// The memory really changed: upload, and it was not announced.
    #[test]
    fn changed_memory_is_uploaded_again() {
        assert_eq!(classify(0x1234, 0x9999, 7, 7), Decision::Upload { unannounced: true });
    }

    /// Only the generation moved, the bytes did not: no upload.
    #[test]
    fn a_bumped_generation_alone_is_not_uploaded() {
        assert_eq!(classify(0x1234, 0x1234, 7, 8), Decision::Skip);
    }
}
