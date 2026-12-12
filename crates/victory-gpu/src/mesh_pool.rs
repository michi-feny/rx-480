//! `VICTORY_MESH_POOL=1` (default **off**): the emulated-mesh output comes from
//! a scratch pool **of the list**, and what a list used goes back only when the
//! list is reset - not as soon as one draw is done.
//!
//! Two separate things live here, in this order:
//!
//! 1. **The boundary checks** ([`dispatch_check`], [`dispatch_mesh_check`],
//!    [`dispatch_range_check`], `VICTORY_DISPATCH_CHECK=1`, default **off**).
//!    They compare the group counts of an indirect mesh dispatch against the
//!    size of the buffer that dispatch writes into and **report only**
//!    (`mesh_pool: check groups=... need=... have=... ok=yes|no`). A failed
//!    check never drops a dispatch and never refuses a draw: whether a record
//!    is skipped stays where it was (`n12a_fix.rs`, `pipeline::is_skipped`).
//!
//! 2. **The pool** ([`on`], [`Pool`]). A chunk is filled with regions while the
//!    list records and the whole chunk is handed back at the list's reset. D3D12
//!    only lets a command allocator be reset after its lists have completed, so
//!    at that point no submission can still read the bytes. What a chunk held
//!    before is not zero - only the first delivery of a buffer is - so a region
//!    that overlaps what the chunk held is zeroed before the compute pass writes
//!    it ([`clear_region`], `VICTORY_MESH_POOL_CLEAR=1`).
//!
//! With every switch off nothing in the pool part is called, no buffer is made
//! and no counter is read beyond the one atomic add. The buffer a mesh fallback
//! takes today (`MeshEmuBuffers` slots, `n18_meshclear`) is unchanged.
//!
//! **Where the pool is used.** The wave scratch of a dispatch
//! (`victory_shader::emit::SLOT_WAVE_SCRATCH`, `draw.rs`) is a temporary the
//! host used to create per dispatch; with the switch on it is a region of this
//! list's chunks. Every dispatch gets its own bytes, so the semantics are the
//! ones the fresh buffer had; what the list used goes back in
//! [`crate::host::HostList::reset`], after the list's last submission finished
//! (D3D12 only lets an allocator be reset once its lists ran). A chunk that was
//! just made comes back in `COMMON` and the caller records the barrier to
//! `UNORDERED_ACCESS` ([`Region::fresh`]).
//!
//! There is deliberately **no** give-back inside a list: the compute pass reads
//! what it writes, and this tree has no barrier that would order a reuse. The
//! list reset is the one place we can prove.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

/// A chunk's size; a bigger region gets a chunk of its own (a power of two,
/// kept for later draws).
const CHUNK: u64 = 16 << 20;
/// What one zeroing copy moves at a time (the upload buffer is this big).
const BLOCK: u64 = 1 << 20;
/// The pool size without `VICTORY_MESH_POOL_MIB`, in MiB.
const FREE_MAX_MIB: u64 = 64;
/// How often the counter line is written.
const REPORT_EVERY_MS: u64 = 10_000;

/// `VICTORY_MESH_POOL_MIB` (default 64): how many bytes of chunks the free list
/// keeps between lists. Read once; the arithmetic is [`free_max_of`].
fn free_max() -> u64 {
    static VALUE: OnceLock<u64> = OnceLock::new();
    *VALUE.get_or_init(|| {
        let given = std::env::var("VICTORY_MESH_POOL_MIB").ok();
        free_max_of(given.as_deref())
    })
}

/// The free list's cap from a `VICTORY_MESH_POOL_MIB` value: MiB, and
/// [`FREE_MAX_MIB`] for a missing, unparsable or zero value (0 MiB would free
/// every chunk at once and make the pool a no-op).
fn free_max_of(given: Option<&str>) -> u64 {
    given
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|mib| *mib > 0)
        .unwrap_or(FREE_MAX_MIB)
        << 20
}

/// `VICTORY_MESH_POOL=1` (default **off**): the pool is used.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::flag_on("VICTORY_MESH_POOL");
        if on {
            eprintln!(
                "mesh_pool: on chunk_mib={} free_max_mib={}",
                CHUNK >> 20,
                free_max() >> 20
            );
        }
        on
    })
}

/// `VICTORY_MESH_POOL_CLEAR=1` (default **off**): a region that still carries
/// the previous list's bytes is zeroed before the compute pass writes it.
pub(crate) fn clear_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::flag_on("VICTORY_MESH_POOL_CLEAR"))
}

/// `VICTORY_DISPATCH_CHECK=1` (default **off**): the arithmetic checks of (1)
/// are made. They report, they do not decide.
pub(crate) fn dispatch_check_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::flag_on("VICTORY_DISPATCH_CHECK"))
}

// ---------------------------------------------------------------------------
// Counters (one line every 10 s, and the first immediately)
// ---------------------------------------------------------------------------

static USED: AtomicU64 = AtomicU64::new(0);
static MADE: AtomicU64 = AtomicU64::new(0);
static BACK: AtomicU64 = AtomicU64::new(0);
static OVERRUNS: AtomicU64 = AtomicU64::new(0);
static CHECKS: AtomicU64 = AtomicU64::new(0);
static LINES: AtomicU64 = AtomicU64::new(0);
static LAST_MS: AtomicU64 = AtomicU64::new(0);

/// Milliseconds since the process started, for the report's clock.
fn since_start() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// Counts a failed boundary check (`overruns`). Reporting only.
fn note_overrun() {
    OVERRUNS.fetch_add(1, Relaxed);
}

/// Whether the next line is due: [`REPORT_EVERY_MS`] after the last one. `0`
/// for "never written" counts as due, so the first line comes at once.
fn due(now: u64, last: u64) -> bool {
    last == 0 || now.saturating_sub(last) >= REPORT_EVERY_MS
}

/// `mesh_pool: used=<n> free=<n> bytes=<n> overruns=<n>` - at most one line per
/// 10 s, and never more than 12 lines per minute even if a caller hammers this.
fn report(free: usize, bytes: u64) {
    let now = since_start();
    let last = LAST_MS.load(Relaxed);
    if !due(now, last) {
        return;
    }
    if LAST_MS
        .compare_exchange(last, now, Relaxed, Relaxed)
        .is_err()
    {
        return;
    }
    LINES.fetch_add(1, Relaxed);
    eprintln!(
        "mesh_pool: used={} free={} bytes={} overruns={} chunks_made={} chunks_back={} checks={}",
        USED.load(Relaxed),
        free,
        bytes,
        OVERRUNS.load(Relaxed),
        MADE.load(Relaxed),
        BACK.load(Relaxed),
        CHECKS.load(Relaxed),
    );
}

// ---------------------------------------------------------------------------
// 1 · The boundary checks (report only)
// ---------------------------------------------------------------------------

/// Whether a dispatch of `need` bytes fits into `have` bytes. The one place the
/// fits / exactly / too-big decision is made, so the tests can pin it.
fn fits(need: u64, have: u64) -> bool {
    need <= have
}

/// The verdict plus the one log line: `mesh_pool: check site=... groups=...
/// need=... have=... ok=yes|no`. `true` when the check passed **or** when it is
/// switched off - a caller may read it, none of them skips a dispatch on it.
fn check_line(site: u32, groups: [u32; 3], need: u64, have: u64) -> bool {
    if !dispatch_check_on() {
        return true;
    }
    CHECKS.fetch_add(1, Relaxed);
    let ok = fits(need, have);
    if !ok {
        note_overrun();
    }
    eprintln!(
        "mesh_pool: check site={site} groups=<{},{},{}> need={need} have={have} ok={}",
        groups[0],
        groups[1],
        groups[2],
        if ok { "yes" } else { "no" }
    );
    ok
}

/// A mesh dispatch's groups against the slot that holds its output: `groups`
/// records of `emu.group_bytes()` each, in a slot of `slot_bytes`. Checked in
/// `u128` before the multiply can wrap, and each record's own part against
/// 32-bit byte counts (a `ByteAddressBuffer` offset is 32 bits wide, and the
/// draw counts that follow are 32-bit too). Reports only.
pub(crate) fn dispatch_mesh_check(
    site: u32,
    groups: u32,
    emu: &crate::pipeline::host::EmulatedMeshPipeline,
    slot_bytes: u64,
) -> bool {
    if !dispatch_check_on() {
        return true;
    }
    let record = emu.group_bytes();
    let need = u128::from(groups) * u128::from(record);
    // A group count above 65,535 or a record part above 4 GiB does not fit
    // even in an endless slot, so it is reported as "does not fit" against
    // that slot - the line then shows both numbers and looks the same.
    let counts_fit = groups <= 65_535
        && record > 0
        && u128::from(record) <= u128::from(u32::MAX)
        && u128::from(emu.max_primitives) * 12 <= u128::from(u32::MAX);
    let bytes = u64::try_from(need).unwrap_or(u64::MAX);
    let have = if counts_fit { slot_bytes } else { 0 };
    check_line(site, [groups, 1, 1], bytes, have)
}

/// A byte range inside a live resource: `offset + len` must not run past the
/// resource's `Width`. Reports only; `buffer` is only read (`GetDesc`).
pub(crate) fn dispatch_range_check(
    site: u32,
    groups: [u32; 3],
    buffer: &ID3D12Resource,
    offset: u64,
    len: u64,
) -> bool {
    if !dispatch_check_on() {
        return true;
    }
    // SAFETY: the caller holds a live resource; `GetDesc` only reads its
    // description and does not keep a reference.
    let size = unsafe { buffer.GetDesc().Width };
    let end = offset.checked_add(len);
    check_line(site, groups, offset.saturating_add(len), size)
        && end.is_some_and(|end| end <= size)
}

// ---------------------------------------------------------------------------
// 2 · The pool
// ---------------------------------------------------------------------------

/// One piece of a chunk for one draw: the buffer, where the region starts, and
/// how many bytes of it still hold the previous list's data (to be zeroed
/// before the compute pass - 0 for a fresh region).
pub(crate) struct Region {
    pub(crate) buffer: ID3D12Resource,
    pub(crate) offset: u64,
    pub(crate) clear_len: u64,
    /// A chunk that was just made and is in `COMMON` (`true`), or one that came
    /// back from another list and is in `UNORDERED_ACCESS` (`false`). The
    /// caller has to record a transition for the first use of a fresh chunk.
    pub(crate) fresh: bool,
}

struct Chunk {
    buffer: ID3D12Resource,
    size: u64,
    used: u64,
    /// Up to here the chunk held an earlier list's bytes when it was taken.
    dirty_until: u64,
    /// Whether the chunk's bytes were never written (a chunk from the free list
    /// keeps the previous list's records).
    fresh: bool,
}

/// Chunks no list holds, with how far they were used (the bytes up to there are
/// not zero).
static FREE: Mutex<Vec<(ID3D12Resource, u64, u64)>> = Mutex::new(Vec::new());

/// The size a region of `len` bytes takes: at least 16 and a multiple of 256
/// (a buffer copy needs four bytes; the compute pass reads in blocks).
fn region_len(len: u64) -> u64 {
    len.max(16).next_multiple_of(256)
}

/// The chunk size for a region of `len` bytes: [`CHUNK`], or a power of two that
/// holds a bigger region (so a 32 MiB region never lands in a 16 MiB chunk).
fn chunk_size(len: u64) -> u64 {
    CHUNK.max(len.next_power_of_two())
}

/// A list's chunks, filled while it records.
#[derive(Default)]
pub(crate) struct Pool {
    chunks: Vec<Chunk>,
    current: usize,
}

impl Pool {
    /// A region of `len` bytes, from the chunk being filled, the next unused
    /// one, or a new (or freed) chunk. `None` when no buffer could be made -
    /// the caller then takes its old path.
    pub(crate) fn region(&mut self, len: u64) -> Option<Region> {
        let len = region_len(len);
        let mut at = self.current;
        while at < self.chunks.len() {
            if self.chunks[at].used + len <= self.chunks[at].size {
                break;
            }
            at += 1;
        }
        if at == self.chunks.len() {
            let size = chunk_size(len);
            let (buffer, dirty_until, fresh) = {
                let mut free = FREE.lock().unwrap_or_else(|e| e.into_inner());
                // Any chunk that still holds the region is taken, even a bigger
                // one (else 32 MiB chunks would never come back for the 16 MiB
                // regions that follow).
                match free.iter().position(|&(_, s, _)| s >= size) {
                    Some(i) => {
                        let (buffer, _, used) = free.swap_remove(i);
                        BACK.fetch_add(1, Relaxed);
                        (buffer, used, false)
                    }
                    None => {
                        let host = crate::host::host()?;
                        (host.uav_buffer(size)?, 0, true)
                    }
                }
            };
            MADE.fetch_add(1, Relaxed);
            self.chunks.push(Chunk { buffer, size, used: 0, dirty_until, fresh });
        }
        self.current = at;
        let chunk = &mut self.chunks[at];
        let offset = chunk.used;
        chunk.used += len;
        // The part of this region that still carries the previous list's bytes.
        let end = (offset + len).min(chunk.dirty_until);
        let clear_len = if offset < end { end - offset } else { 0 };
        let region = Region { buffer: chunk.buffer.clone(), offset, clear_len, fresh: chunk.fresh };
        chunk.fresh = false;
        USED.fetch_add(1, Relaxed);
        let (held, free_len) = (self.chunks.iter().map(|c| c.size).sum(), free_len_now());
        report(free_len, held);
        Some(region)
    }

    /// Hands every chunk back (the list is being reset, its work has completed).
    pub(crate) fn recycle(&mut self) {
        if self.chunks.is_empty() {
            return;
        }
        let mut free = FREE.lock().unwrap_or_else(|e| e.into_inner());
        let mut held: u64 = free.iter().map(|&(_, s, _)| s).sum();
        for chunk in self.chunks.drain(..) {
            held += chunk.size;
            // What it ever held, not only this life's high water: a later
            // region may grow into an earlier life's bytes.
            free.push((
                chunk.buffer,
                chunk.size,
                chunk.used.max(chunk.dirty_until),
            ));
        }
        while held > free_max() {
            if let Some((_, size, _)) = free.first() {
                held -= *size;
                free.remove(0);
            } else {
                break;
            }
        }
        self.current = 0;
        let bytes = free.iter().map(|&(_, s, _)| s).sum();
        report(free.len(), bytes);
    }
}

/// The chunks in the free list right now (for the counter line).
fn free_len_now() -> usize {
    FREE.lock().unwrap_or_else(|e| e.into_inner()).len()
}

/// Zeroes `[offset, offset+len)` of `buffer` before the compute pass writes it:
/// a copy from an upload buffer of zeros. `ClearUnorderedAccessViewUint` can
/// only clear a whole resource, and this is a region of a chunk. The buffer is
/// left in `UNORDERED_ACCESS`, where the compute pass expects it.
pub(crate) fn clear_region(
    host: &crate::host::Host,
    list: &crate::host::HostList,
    buffer: &ID3D12Resource,
    offset: u64,
    len: u64,
) {
    if len == 0 {
        return;
    }
    let Some((zeros, data)) = host.upload_buffer(BLOCK.min(len)) else {
        eprintln!("mesh_pool: clear no upload buffer bytes={len}");
        return;
    };
    // SAFETY: an upload buffer mapped for writing, `BLOCK.min(len)` bytes.
    unsafe { std::ptr::write_bytes(data, 0, BLOCK.min(len) as usize) };
    list.keep(&zeros);
    let state = windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let copy = windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_STATE_COPY_DEST;
    // SAFETY: an open list; both resources are alive while it runs, the
    // destination was left in UNORDERED_ACCESS by the compute pass before.
    unsafe {
        list.list.ResourceBarrier(&[crate::host::transition(buffer, state, copy)]);
        let mut done = 0;
        while done < len {
            let n = (len - done).min(BLOCK);
            // SAFETY: destination is ours and in COPY_DEST, source in
            // GENERIC_READ; the range was checked against the buffer before.
            list.list.CopyBufferRegion(buffer, offset + done, &zeros, 0, n);
            done += n;
        }
        list.list.ResourceBarrier(&[crate::host::transition(buffer, copy, state)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default pool size, and a value that parses. A value that does not
    /// must not make the pool a no-op (0 MiB).
    #[test]
    fn the_free_list_is_sixty_four_mib_by_default() {
        assert_eq!(free_max_of(None), 64 << 20);
        assert_eq!(free_max_of(Some("128")), 128 << 20);
        assert_eq!(free_max_of(Some(" 16 ")), 16 << 20);
        assert_eq!(free_max_of(Some("0")), 64 << 20);
        assert_eq!(free_max_of(Some("")), 64 << 20);
        assert_eq!(free_max_of(Some("much")), 64 << 20);
        assert_eq!(free_max_of(Some("-4")), 64 << 20);
    }

    /// A region: at least 16 bytes, a multiple of 256, and never smaller than
    /// what was asked for.
    #[test]
    fn a_region_is_rounded_up_to_256_and_at_least_16() {
        assert_eq!(region_len(0), 256);
        assert_eq!(region_len(1), 256);
        assert_eq!(region_len(16), 256);
        assert_eq!(region_len(256), 256);
        assert_eq!(region_len(257), 512);
        assert_eq!(region_len(4097), 4352);
        for want in [0u64, 1, 15, 16, 255, 256, 257, 100_000] {
            let got = region_len(want);
            assert!(got >= want, "{got} < {want}");
            assert_eq!(got % 256, 0, "{got} is not a multiple of 256");
            assert!(got >= 16);
        }
    }

    /// A chunk holds the region it was made for: 16 MiB by default, and a
    /// power of two above that.
    #[test]
    fn a_chunk_is_sixteen_mib_or_the_power_of_two_that_holds_the_region() {
        assert_eq!(chunk_size(0), CHUNK);
        assert_eq!(chunk_size(CHUNK), CHUNK);
        assert_eq!(chunk_size(CHUNK + 1), 32 << 20);
        assert_eq!(chunk_size(32 << 20), 32 << 20);
        assert_eq!(chunk_size((32 << 20) + 1), 64 << 20);
        for want in [1u64, 4096, CHUNK, CHUNK + 1, 40 << 20] {
            let got = chunk_size(want);
            assert!(got >= want, "{got} < {want}");
            assert!(got.is_power_of_two(), "{got} is not a power of two");
        }
    }

    /// The boundary decision: fits, exactly, too big.
    #[test]
    fn the_boundary_check_says_fits_exactly_and_too_big() {
        assert!(fits(0, 0), "nothing into nothing fits");
        assert!(fits(1024, 4096), "a small dispatch fits");
        assert!(fits(4096, 4096), "exactly the buffer fits");
        assert!(!fits(4097, 4096), "one byte over must not fit");
        assert!(!fits(0, 0) || !fits(1, 0), "nothing into nothing, but not one");
        assert!(!fits(u64::MAX, 0));
    }

    /// With the switch off the checks say yes and write nothing: without
    /// `VICTORY_DISPATCH_CHECK` a run must behave exactly as it did.
    #[test]
    fn without_the_switch_a_check_never_says_no() {
        if dispatch_check_on() {
            // The suite may run with the variable set; the "off" reading can
            // then only be shown to be consistent, not to be taken.
            return;
        }
        assert!(check_line(1, [65535, 1, 1], u64::MAX, 0));
        assert!(check_line(2, [1, 1, 1], 4 << 20, 0));
        assert!(check_line(3, [0, 0, 0], u64::MAX, 0));
    }

    /// The report line is due only once per window, so a hot caller cannot
    /// flood the log. Checked on the decision itself (the clock is not a
    /// controllable input here).
    #[test]
    fn the_counter_line_is_due_once_per_window() {
        assert!(due(0, 0), "the first line comes at once");
        assert!(due(REPORT_EVERY_MS, 0), "never written counts as due");
        assert!(!due(REPORT_EVERY_MS - 1, 1), "inside the window");
        assert!(due(REPORT_EVERY_MS + 1, 1), "one ms past the window");
        assert!(due(1_000_000, 1));
        assert!(!due(1_000_000, 1_000_000));
        // A clock that appears to run backwards must not turn the line off for
        // ever: `saturating_sub` gives 0, which is inside the window, and the
        // next tick past it writes again.
        assert!(!due(5, 10));
        assert!(due(10 + REPORT_EVERY_MS, 10));
    }

    /// A line is written and counted, and a second one right after it is not.
    #[test]
    fn a_report_line_is_written_and_then_held_back() {
        let before = LINES.load(Relaxed);
        // A last line just now (`+REPORT_EVERY_MS`, so the reading is inside the
        // window even when `since_start` is still 0 ms: the process may have
        // started less than a millisecond ago).
        LAST_MS.store(since_start() + REPORT_EVERY_MS, Relaxed);
        report(1, 2);
        assert_eq!(LINES.load(Relaxed), before, "a line inside the window");
        LAST_MS.store(0, Relaxed);
        report(1, 2);
        assert_eq!(LINES.load(Relaxed), before + 1, "no line although due");
    }
}
