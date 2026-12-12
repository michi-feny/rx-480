//! F188 (TEXTURE RACE): the copy that was only announced is made again
//! (`VICTORY_TEXNACH=1`; off by default).
//!
//! Seen from outside: the title **announces** a texture (it makes it, names it
//! to a view) and writes the pixels frames later. Whoever copies at the
//! announcement copies an empty picture. The fix there: copy again after 4, 12,
//! 40, 120 and 400 frames.
//!
//! Here the copy already lies as late within a frame as it can: it is recorded
//! at the first need ([`crate::texture::upload_from`]), and title memory is
//! read at submission (`Staging::refresh`). Between announcement and filling
//! lie frames, not steps - and for those frames there is only the **passive**
//! watch so far (the write watch: if the memory is written later, the next
//! refresh tells). A texture never bound again, one already done through
//! `VICTORY_UPLOAD_AHEAD` (`Staging::once`), and one whose pages are filled
//! quietly, stays empty.
//!
//! This switch makes an **active** track of it, without a second drawing path
//! and without waiting in the drawing path: if one of the distances in
//! [`OFFSETS`] has passed since the first copy,
//! [`crate::texture::upload_from`] drops the staging buffer
//! ([`crate::texture::unstage`]); the step then reads title memory **now** and
//! records the copy again into the list that carries it anyway. With the
//! switch off, every call costs one `OnceLock` look ([`on`]).
//!
//! Counter (one line every 10 s, and only with the switch on):
//! `TEXNACH an=<ja|nein> leer=<n> nachgeholt=<n> texte=<n>`
//! * `leer` - textures whose copied content (the digest of the refresh) was
//!   all zeros: "texture copied without content", counted once per texture.
//! * `nachgeholt` - copies made again because this switch found one due.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// The distances of the source, in frames after the first copy.
pub(crate) const OFFSETS: [u64; 5] = [4, 12, 40, 120, 400];
/// The same five distances in SECONDS. A distance is due when FRAMES or
/// SECONDS are reached - at 0.2 fps the frame plan is 2000 times too slow
/// (400 frames = 33 min).
pub(crate) const OFFSETS_SEK: [f64; 5] = [1.0, 3.0, 10.0, 30.0, 120.0];
/// How often the standing line is said, in ms.
const SAY_EVERY: u64 = 10_000;
/// At most this many textures are counted (then it starts over).
const MOST: usize = 1 << 16;

/// Whether the switch is on.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_TEXNACH").is_some_and(|v| v != "0"))
}

/// A texture whose first copy is counted.
struct Nach {
    /// The frame of the first copy.
    frame: u64,
    /// The moment of the first copy. The second scale of [`OFFSETS_SEK`]:
    /// between 0.2 and 0.9 fps per world frame, 400 FRAMES take half an hour,
    /// and the textures are to be made again after seconds, not after frames.
    t0: std::time::Instant,
    /// Which distances from [`OFFSETS`] are made again already (one bit each).
    done: u8,
}

static LIST: Mutex<Option<HashMap<usize, Nach>>> = Mutex::new(None);
/// Textures whose copied content was all zeros.
static EMPTY: Mutex<Option<std::collections::HashSet<usize>>> = Mutex::new(None);
static EMPTY_N: AtomicU64 = AtomicU64::new(0);
static RETRIED: AtomicU64 = AtomicU64::new(0);
static SAID_AT: AtomicU64 = AtomicU64::new(0);

/// The first copy of `texture` is noted: that frame is the mark the distances
/// are counted from. (From [`crate::texture::record_with_keep`]; only with the
/// switch.)
pub(crate) fn first_copy(texture: usize) {
    if !on() {
        return;
    }
    let mut list = LIST.lock().unwrap_or_else(|e| e.into_inner());
    list.get_or_insert_with(HashMap::new)
        .entry(texture)
        .or_insert(Nach { frame: crate::frame::current(), t0: std::time::Instant::now(), done: 0 });
}

/// Whether a distance from [`OFFSETS`] is due for `texture`: then the copy is
/// made again now (once per distance). One step, no waiting.
pub(crate) fn due(texture: usize) -> bool {
    if !on() {
        return false;
    }
    let frame = crate::frame::current();
    let due = {
        let mut list = LIST.lock().unwrap_or_else(|e| e.into_inner());
        match list.as_mut().and_then(|map| map.get_mut(&texture)) {
            Some(n) => {
                let mut due = false;
                let sek = n.t0.elapsed().as_secs_f64();
                for (i, off) in OFFSETS.iter().enumerate() {
                    if n.done & (1 << i) == 0 && (frame >= n.frame.saturating_add(*off) || sek >= OFFSETS_SEK[i]) {
                        n.done |= 1 << i;
                        due = true;
                    }
                }
                due
            }
            None => false,
        }
    };
    if due {
        RETRIED.fetch_add(1, Relaxed);
        say();
    }
    due
}

/// A copy of `texture` was recorded; `hash` is the digest of the memory read
/// (`size` bytes). If it is the digest of a block of zeros, the texture stood
/// there without content when it was copied: counted once per texture. (From
/// `Staging::refresh_unlocked`; with the switch off this is one `OnceLock`
/// look.)
pub(crate) fn saw(texture: usize, size: usize, hash: crate::texture::Digest) {
    if !on() {
        return;
    }
    if size == 0 || hash != zero(size) {
        return;
    }
    let mut set = EMPTY.lock().unwrap_or_else(|e| e.into_inner());
    let set = set.get_or_insert_with(std::collections::HashSet::new);
    if set.len() >= MOST {
        set.clear();
    }
    if set.insert(texture) {
        EMPTY_N.fetch_add(1, Relaxed);
        say();
    }
}

/// The digest of `size` bytes of zeros, computed once per size (the sizes
/// repeat). Only the digest is kept, not the buffer: a texture's read can be
/// tens of megabytes, and the buffer would sit there for the rest of the run.
fn zero(size: usize) -> crate::texture::Digest {
    static ZERO: Mutex<Option<Vec<(usize, crate::texture::Digest)>>> = Mutex::new(None);
    let mut cache = ZERO.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(Vec::new);
    if let Some((_, d)) = cache.iter().find(|(n, _)| *n == size) {
        return *d;
    }
    let d = crate::texture::digest(&vec![0u8; size]);
    if cache.len() < 64 {
        cache.push((size, d));
    }
    d
}

/// The standing line, at most once every 10 s.
fn say() {
    let at = crate::host::now_ms();
    let last = SAID_AT.load(Relaxed);
    if at.saturating_sub(last) < SAY_EVERY || SAID_AT.compare_exchange(last, at, Relaxed, Relaxed).is_err() {
        return;
    }
    let texte = LIST.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, |map| map.len());
    eprintln!(
        "TEXNACH an={} leer={} nachgeholt={} texte={}",
        if on() { "ja" } else { "nein" },
        EMPTY_N.load(Relaxed),
        RETRIED.load(Relaxed),
        texte
    );
}
