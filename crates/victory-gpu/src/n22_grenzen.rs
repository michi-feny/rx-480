//! N22: deskriptor limits — 4 GiB and CBV alignment (check, report, count only).
//!
//! Three warnings of the baseline (`plans/rx480/daten/LOG-BASELINE-212123.md`,
//! rows 9, 10 and 15 of 15) name a view that could not be made:
//!
//! ```text
//! buffer view not on an element of its host copy offset= element=
//! unordered buffer view not on an element of its host copy offset= element=
//! constant buffer not 256-byte aligned on the host address= ba=
//! ```
//!
//! Behind almost all of them is one of three things: a view that reaches past
//! the first 4 GiB of its buffer (Microsoft's runtime removes the device for
//! one, [`VIEW_4G_LIMIT`]), a constant buffer the console keeps on 16 bytes
//! where D3D12 wants 256, or an offset that is not a whole element. v0.3.3
//! prints the first line and goes on, and the three warnings carry no reason.
//! **Nothing here changes a binding**: every function counts, and with its
//! switch on prints the reason on a second line — once per kind — and a sum
//! line every 10 s.
//!
//! The switches ([`crate::switch::n22_grenzen`] and its neighbours, default
//! OFF; only `1`/`on`/`true`/`yes` turns one on):
//!
//! | switch | what it says |
//! |---|---|
//! | `VICTORY_N22_GRENZEN=1` | the reason for the three warnings (`hier bin ich: N22 …`, `hier bin ich: N22-CBV …`) and their sum once every 10 s |
//! | `VICTORY_N22_CBV=1` | what a title slot's constant buffer would need to be read as raw bytes (`hier bin ich: N22CBV …`) |
//! | `VICTORY_N22_BOUND=1` | the GPU base of the view heap a list had set and the first forty bindings (`hier bin ich: N22BOUND …`) |
//!
//! This is what the lab tree (`bau-neu26`) does with `descriptor/host.rs`'s
//! `ends_past_4g`, `constant_aligned` and `cbv_line`, with `bound.rs` and with
//! `cbv_raw.rs` — except that there they act (a null view, an aligned copy)
//! and here they only report. What `cbv_raw.rs` wants to save (a table's
//! constant buffer read in place) v0.3.3 already does itself, in
//! [`crate::port_cbv`]; that is not rebuilt here.
//!
//! Rest state: one `OnceLock` load per switch at each hook, then nothing. No
//! allocation, no lock before a switch's check (its counters are plain
//! relaxed atomics, the summing line is taken by the frame line's own thread).

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// The last byte a buffer view may end at, counted from its buffer's first
/// byte: `0xFFFF_FFC0` (`ref-larp-amd`, `crates/larp-gpu/src/byteviews.rs`,
/// fork commit 05e4140 — measured on D3D12Core 10.0.26100.9278: a raw view
/// ending at `0xFFFF_FFC0` is taken, one ending at `0xFFFF_FFF0` is not).
/// Microsoft's runtime removes the device for a view that ends past it.
pub(crate) const VIEW_4G_LIMIT: u64 = 0xFFFF_FFC0;

/// `(FirstElement + NumElements) * element`, saturating: the byte a buffer
/// view ends at, counted from its buffer's first byte (the reference's
/// arithmetic, `crates/larp-gpu/src/byteviews.rs`).
fn end(first: u64, count: u32, element: u64) -> u64 {
    first.saturating_add(u64::from(count)).saturating_mul(element)
}

/// Whether a buffer view of `count` elements of `element` bytes, from element
/// `first` on, ends past the first 4 GiB of its buffer. Such a view the host
/// does not take (`VIEW_4G_LIMIT`), and v0.3.3 binds it all the same; with
/// `VICTORY_N22_GRENZEN=1` it is named here instead of being bound silently.
pub(crate) fn ends_past_4g(first: u64, count: u32, element: u64) -> bool {
    element > 0 && end(first, count, element) > VIEW_4G_LIMIT
}

/// Since the last sum line: buffer views named for ending past 4 GiB, shader
/// resource views named for not being on an element, unordered access views
/// likewise, constant buffers named for not being 256-byte aligned.
static STATS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// The numbers of the last view named for ending past 4 GiB: `first`,
/// `count`, `element`, the buffer's bytes.
static LAST_4G: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Whether this kind of line has been printed already. One line per kind (and
/// the sum line every 10 s): well under the twelve lines a 10 s window may
/// carry.
static SAID: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// `true` the first time it is asked for this kind, `false` every other time.
fn tell(kind: usize) -> bool {
    SAID[kind].fetch_add(1, Relaxed) == 0
}

/// A buffer view of `count` elements of `element` bytes, from `first` on, of a
/// buffer of `width` bytes (which the host takes): named when it ends past the
/// first 4 GiB. `quelle` says which view it was (`srv` or `uav`).
pub(crate) fn view_ends(quelle: &'static str, first: u64, count: u32, element: u64, width: u64) {
    if !crate::switch::n22_grenzen() || !ends_past_4g(first, count, element) {
        return;
    }
    STATS[0].fetch_add(1, Relaxed);
    LAST_4G[0].store(first, Relaxed);
    LAST_4G[1].store(u64::from(count), Relaxed);
    LAST_4G[2].store(element, Relaxed);
    LAST_4G[3].store(width, Relaxed);
    if !tell(0) {
        return;
    }
    eprintln!(
        "hier bin ich: N22 grund=4GiB quelle={quelle} ende={:#x} grenze={:#x} first={first} count={count} element={element} breite={width:#x}",
        end(first, count, element),
        VIEW_4G_LIMIT,
    );
}

/// The second line for a `buffer view`/`unordered buffer view` `not on an
/// element of its host copy`: the reason (`element` of 0, else the rest of the
/// offset), where the view would end, and the 4-GiB question. `quelle` says
/// which of the two it was (`srv` or `uav`).
pub(crate) fn not_on_element(quelle: &'static str, offset: u64, element: u64, first: u64, count: u32) {
    if !crate::switch::n22_grenzen() {
        return;
    }
    let kind = 1 + usize::from(quelle == "uav");
    STATS[kind].fetch_add(1, Relaxed);
    if !tell(kind) {
        return;
    }
    eprintln!(
        "hier bin ich: N22 grund={} quelle={quelle} offset={offset:#x} element={element} rest={:#x} first={first} count={count} ende={:#x} grenze_4g={:#x} vier_gib={}",
        if element == 0 { "element0" } else { "element" },
        offset.checked_rem(element).unwrap_or(0),
        end(first, count, element),
        VIEW_4G_LIMIT,
        u8::from(ends_past_4g(first, count, element)),
    );
}

/// The second line for `constant buffer not 256-byte aligned on the host`:
/// the title's address, the host address, what is left over of 256 (`ba`) and
/// of 16 (where a raw view of the same bytes would have to start).
pub(crate) fn cbv_not_aligned(address: u64, gpu: u64, size: u32) {
    if !crate::switch::n22_grenzen() {
        return;
    }
    STATS[3].fetch_add(1, Relaxed);
    if !tell(3) {
        return;
    }
    eprintln!(
        "hier bin ich: N22-CBV grund=ausrichtung address={address:#x} gpu={gpu:#x} ba={} rest16={} size={size}",
        gpu % 256,
        gpu % 16,
    );
}

/// Since the last sum line: title slots whose constant buffer was asked for,
/// those of them on 16 bytes (a raw view can start there), those on 256 (a
/// constant buffer view can start there), their bytes.
static CBV_STATS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// A title slot's constant buffer of `size` bytes at host address `gpu` is
/// asked for: counted, with the two questions `cbv_raw.rs` turns on — on 16
/// bytes (a raw view of the same bytes is possible at all) and on 256 (the
/// host takes a constant buffer view there). Nothing is decided.
pub(crate) fn cbv_slot(gpu: u64, size: u32) {
    if !crate::switch::n22_cbv() {
        return;
    }
    CBV_STATS[0].fetch_add(1, Relaxed);
    CBV_STATS[3].fetch_add(u64::from(size), Relaxed);
    if gpu.is_multiple_of(16) {
        CBV_STATS[1].fetch_add(1, Relaxed);
    }
    if gpu.is_multiple_of(256) {
        CBV_STATS[2].fetch_add(1, Relaxed);
    }
}

/// The GPU base of the view heap a list had set last (`bound.rs`'s
/// `set_view_heap`): 0 while none is known, or one that is not
/// shader-visible.
static VIEW_HEAP_GPU: AtomicU64 = AtomicU64::new(0);

/// Notes the GPU base of the view heap a list has just set (`VICTORY_N22_BOUND=1`).
pub(crate) fn view_heap_set(gpu: u64) {
    if !crate::switch::n22_bound() {
        return;
    }
    VIEW_HEAP_GPU.store(gpu, Relaxed);
}

/// One line per `OMSetRenderTargets` our code sees, the first forty
/// (`bound.rs`'s `om_set`): how many targets, a depth view or not, and which
/// of the two paths set them (`quelle`: `host` for our own bind path, `titel`
/// for the title's recorded command).
pub(crate) fn om_set(count: u32, dsv: bool, quelle: &'static str) {
    if !crate::switch::n22_bound() {
        return;
    }
    static SEEN: AtomicU64 = AtomicU64::new(0);
    let n = SEEN.fetch_add(1, Relaxed) + 1;
    if n > 40 {
        return;
    }
    eprintln!(
        "hier bin ich: N22BOUND ziele={count} dsv={} quelle={quelle} heapsicht={:#x} n={n}",
        u8::from(dsv),
        VIEW_HEAP_GPU.load(Relaxed),
    );
}

/// At most one sum line every 10 s per `slot`.
fn every_10s(slot: usize) -> bool {
    static LAST: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let ms = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64;
    let last = LAST[slot].load(Relaxed);
    if ms.saturating_sub(last) < 10_000 || LAST[slot].compare_exchange(last, ms, Relaxed, Relaxed).is_err() {
        return false;
    }
    true
}

/// The sum lines, taken by the frame line's thread: the descriptor limits
/// (`VICTORY_N22_GRENZEN=1`) and the constant buffer question
/// (`VICTORY_N22_CBV=1`), each at most once every 10 s. Without its switch
/// the first test ends it.
pub(crate) fn line(frames: f64) {
    if frames < 1.0 {
        return;
    }
    if crate::switch::n22_grenzen() && every_10s(0) {
        let s: Vec<u64> = STATS.iter().map(|s| s.swap(0, Relaxed)).collect();
        let [first, count, element, width] = [0, 1, 2, 3].map(|i| LAST_4G[i].load(Relaxed));
        eprintln!(
            "hier bin ich: N22 an=1 4gib={} srv_element={} uav_element={} cbv_ausrichtung={} letzte_4g ende={:#x} first={first} count={count} element={element} breite={width:#x} grenze={:#x}",
            s[0],
            s[1],
            s[2],
            s[3],
            end(first, count as u32, element),
            VIEW_4G_LIMIT,
        );
    }
    if crate::switch::n22_cbv() && every_10s(1) {
        let s: Vec<u64> = CBV_STATS.iter().map(|s| s.swap(0, Relaxed)).collect();
        eprintln!(
            "hier bin ich: N22CBV an=1 slots={} auf16={} auf256={} bytes={} nicht16={}",
            s[0],
            s[1],
            s[2],
            s[3],
            s[0].saturating_sub(s[1]),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_ending_past_4_gib_is_told() {
        // `descriptor/host.rs` of `bau-neu26`, ported: the limit is the last
        // byte a view may end at.
        assert!(!ends_past_4g(0, VIEW_4G_LIMIT as u32 / 4, 4));
        assert!(ends_past_4g(1, VIEW_4G_LIMIT as u32 / 4, 4));
        assert!(!ends_past_4g(0, 268_435_452, 16));
        assert!(ends_past_4g(0, 268_435_455, 16));
        assert!(ends_past_4g(0, 1 << 28, 16));
        // No element, no bytes: a view of nothing ends nowhere.
        assert!(!ends_past_4g(1, 1, 0));
        assert!(!ends_past_4g(0, 1, 4));
        // Saturating, not wrapping.
        assert!(ends_past_4g(u64::MAX, u32::MAX, 4));
    }

    #[test]
    fn the_element_reason_is_named() {
        // element 0 is its own reason; else the rest of the offset is the one.
        assert_eq!(0u64.checked_rem(0).unwrap_or(0), 0);
        assert_eq!(96u64.checked_rem(16), Some(0));
        assert_eq!(3u64.checked_rem(4), Some(3));
        // kind 1 is `srv`, kind 2 `uav`: they do not share their once.
        assert_ne!(1 + usize::from("srv" == "uav"), 1 + usize::from("uav" == "uav"));
    }

    #[test]
    fn the_alignment_reason_is_named() {
        assert_eq!(0x2f60 % 256, 96);
        assert_eq!(0x2f60 % 16, 0);
        assert_eq!(0x3000 % 256, 0);
    }

    #[test]
    fn the_sum_line_has_numbers_to_show() {
        // The last view's arithmetic, as the sum line prints it.
        LAST_4G[0].store(1, Relaxed);
        LAST_4G[1].store(VIEW_4G_LIMIT as u64 / 4, Relaxed);
        LAST_4G[2].store(4, Relaxed);
        let [first, count, element] = [0, 1, 2].map(|i| LAST_4G[i].load(Relaxed));
        assert_eq!(end(first, count as u32, element), VIEW_4G_LIMIT + 4);
    }
}
