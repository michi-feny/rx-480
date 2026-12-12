//! `VICTORY_IE_COUNT=1` (default **OFF**): how many indirect calls a frame
//! makes, and how many of them could join the call before them into one
//! `ExecuteIndirect`.
//!
//! Lauf S counted 3,710 indirect calls per frame, and every one of them is a
//! call of its own in the recording path. Two calls can become one without
//! touching a single byte when the second is byte-contiguous with the first:
//! `ExecuteIndirect(sig, run₁, buffer, at)` followed by
//! `ExecuteIndirect(sig, run₂, buffer, at + run₁ * stride)` reads exactly the
//! same bytes in exactly the same order as `ExecuteIndirect(sig, run₁ + run₂,
//! buffer, at)`. Nothing is copied, no barrier is set, no state changes.
//!
//! This file is stage **T1 only**: it counts and prints
//!
//! ```text
//! ie_merge: calls=<n> bundleable=<n> signature=<n> groups=<n>
//! ```
//!
//! once every 10 s, followed by the reasons nothing was bundled:
//!
//! ```text
//! ie_merge: records=<n> separated=<n> apart=<n> counted=<n>
//! ```
//!
//! `groups` is what the recording would cost if every
//! bundleable call joined its predecessor (`calls - bundleable`). Bundling
//! itself (stage T2) is **not** built: it needs a run of its own to show the
//! count is worth it, and none has been made yet.
//!
//! What counts as bundleable, and what does not:
//!
//! | case | why not | counter |
//! |---|---|---|
//! | other signature (pipeline, kind or stride) | other root arguments | `signature` |
//! | the list changed in between (a barrier, a copy, a texture state) | the order on the card would change | `separated` |
//! | same signature, but the record is not where the previous one ended (a clamp copy, batch slots 32 bytes apart) | not byte-identical, so not mergeable without a copy | `apart` |
//! | the call brings its own count buffer | its number of records is decided on the card | `counted` |
//!
//! The neighbourhood test uses [`crate::host::HostList::epoch`], the list's own
//! counter for "something changed that a draw depends on". It is a proxy, and
//! on purpose a strict one: a call whose predecessor's epoch moved is not
//! counted as bundleable, so the number cannot promise a merge that would move
//! work. T2 would still need its own `flush` hooks in `draw.rs`/`list.rs` at
//! every command that can be recorded in between.
//!
//! Cost with the switch off: one `OnceLock` load per indirect call.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Whether the counter runs (`VICTORY_IE_COUNT=1`, also `on`/`true`/`yes`).
#[inline(always)]
pub(crate) fn count() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::flag_on("VICTORY_IE_COUNT"))
}

/// One indirect call as the bundling decision sees it. Plain numbers: nothing
/// here is dereferenced, and the decision is a pure function of two records
/// ([`join`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Record {
    /// The command list it was recorded on (its address; identity only).
    pub(crate) list: usize,
    /// The pipeline state it runs with (its address; identity only).
    pub(crate) pipeline: usize,
    /// Where its arguments live (the host copy's address; identity only).
    pub(crate) buffer: usize,
    /// PC numbering: 0 draw, 1 indexed draw, 2 dispatch, 10 mesh dispatch.
    pub(crate) kind: u32,
    /// Distance between two of its records, in bytes.
    pub(crate) stride: u32,
    /// Its first record, as the title addresses it.
    pub(crate) at: u64,
    /// How many records it runs.
    pub(crate) run: u32,
    /// Whether the title gave a count buffer as well.
    pub(crate) has_count: bool,
    /// The list's [`crate::host::HostList::epoch`] when the call was recorded.
    pub(crate) epoch: u64,
}

/// What a call is relative to the call recorded before it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Join {
    /// Nothing to compare against: the first call of this list on this thread.
    First,
    /// A different pipeline, kind or stride: another command signature, other
    /// root arguments.
    OtherSignature,
    /// Same signature, but the list changed in between.
    Separated,
    /// Same signature and neighbourhood, but not byte-contiguous (or one of
    /// them brings its own count).
    Apart,
    /// Byte-contiguous: one call could run both.
    Contiguous,
}

impl Join {
    /// Whether this call could join the one before it.
    pub(crate) fn bundleable(self) -> bool {
        matches!(self, Self::Contiguous)
    }

    /// Whether it uses the same command signature as the call before it: the
    /// upper bound of every merge, before any byte check.
    pub(crate) fn same_signature(self) -> bool {
        matches!(self, Self::Separated | Self::Apart | Self::Contiguous)
    }
}

/// The bundling decision, as a pure function: `before` is the call recorded
/// last on this thread, `now` the one about to be recorded.
pub(crate) fn join(before: Option<Record>, now: Record) -> Join {
    let Some(before) = before else {
        return Join::First;
    };
    if before.list != now.list {
        return Join::First;
    }
    if before.pipeline != now.pipeline || before.kind != now.kind || before.stride != now.stride {
        return Join::OtherSignature;
    }
    if before.has_count || now.has_count || now.run == 0 || before.run == 0 {
        return Join::Apart;
    }
    if before.epoch != now.epoch {
        return Join::Separated;
    }
    let expected = before.at.wrapping_add(u64::from(before.run) * u64::from(now.stride));
    if before.buffer == now.buffer && now.at == expected {
        Join::Contiguous
    } else {
        Join::Apart
    }
}

// --- the counters ----------------------------------------------------------

static CALLS: AtomicU64 = AtomicU64::new(0);
/// Records of those calls, summed.
static RECORDS: AtomicU64 = AtomicU64::new(0);
/// Calls whose signature is the one of the call before (`Join::same_signature`).
static SIGNATURE: AtomicU64 = AtomicU64::new(0);
/// Calls that could join the call before (`Join::bundleable`).
static BUNDLEABLE: AtomicU64 = AtomicU64::new(0);
static SEPARATED: AtomicU64 = AtomicU64::new(0);
static APART: AtomicU64 = AtomicU64::new(0);
static COUNTED: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// The call this thread recorded last, for "can the next one join it".
    static PREV: Cell<Option<Record>> = const { Cell::new(None) };
}

/// One indirect call was recorded on `list`.
///
/// `at` is where the title's first record sits, `run` how many there are and
/// `buffer` which host copy they are read from — all identity only.
#[allow(clippy::too_many_arguments)]
pub(crate) fn note(
    list: usize,
    epoch: u64,
    pipeline: usize,
    (kind, stride, run): (u32, u32, u32),
    buffer: usize,
    at: u64,
    has_count: bool,
) {
    if !count() {
        return;
    }
    let now = Record { list, pipeline, buffer, kind, stride, at, run, has_count, epoch };
    let before = PREV.with(|prev| prev.replace(Some(now)));
    let join = join(before, now);
    CALLS.fetch_add(1, Ordering::Relaxed);
    RECORDS.fetch_add(u64::from(run), Ordering::Relaxed);
    if join.same_signature() {
        SIGNATURE.fetch_add(1, Ordering::Relaxed);
    }
    if join.bundleable() {
        BUNDLEABLE.fetch_add(1, Ordering::Relaxed);
    }
    match join {
        Join::Separated => SEPARATED.fetch_add(1, Ordering::Relaxed),
        Join::Apart => APART.fetch_add(1, Ordering::Relaxed),
        _ => 0,
    };
    if has_count {
        COUNTED.fetch_add(1, Ordering::Relaxed);
    }
}

/// The line of one 10 s window: the four numbers of the report, and the three
/// reasons nothing was bundled.
fn line(calls: u64, bundleable: u64, signature: u64) -> String {
    let groups = calls.saturating_sub(bundleable);
    format!("ie_merge: calls={calls} bundleable={bundleable} signature={signature} groups={groups}")
}

/// Once every 10 s: [`line`] with this window's numbers, then they start
/// again. A window without a single indirect call stays silent.
pub(crate) fn tick() {
    if !count() {
        return;
    }
    {
        static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let now = std::time::Instant::now();
        if let Some(before) = *last
            && now.duration_since(before).as_millis() < 10_000
        {
            return;
        }
        *last = Some(now);
    }
    let calls = CALLS.swap(0, Ordering::Relaxed);
    let records = RECORDS.swap(0, Ordering::Relaxed);
    let bundleable = BUNDLEABLE.swap(0, Ordering::Relaxed);
    let signature = SIGNATURE.swap(0, Ordering::Relaxed);
    let separated = SEPARATED.swap(0, Ordering::Relaxed);
    let apart = APART.swap(0, Ordering::Relaxed);
    let counted = COUNTED.swap(0, Ordering::Relaxed);
    PREV.with(|prev| prev.set(None));
    if calls == 0 {
        return;
    }
    eprintln!("{}", line(calls, bundleable, signature));
    eprintln!(
        "ie_merge: records={records} separated={separated} apart={apart} counted={counted}"
    );
}

#[cfg(test)]
mod tests {
    use super::{Join, Record, join};

    /// A call of one record at `at`, on list 1 with pipeline 7.
    fn one(at: u64) -> Record {
        Record { list: 1, pipeline: 7, buffer: 0x1000, kind: 0, stride: 16, at, run: 1, has_count: false, epoch: 3 }
    }

    /// The case the whole file is about: the next call starts where the first
    /// one ended.
    #[test]
    fn a_call_that_starts_where_the_last_one_ended_is_bundleable() {
        let mut second = one(16);
        second.at = 16;
        assert_eq!(join(Some(one(0)), second), Join::Contiguous);
        let third = one(32);
        assert_eq!(join(Some(second), third), Join::Contiguous);
    }

    /// Several records at once: the next call has to start behind all of them.
    #[test]
    fn a_call_of_several_records_ends_behind_its_last_one() {
        let mut first = one(0);
        first.run = 4;
        assert_eq!(join(Some(first), one(64)), Join::Contiguous);
        assert_eq!(join(Some(first), one(16)), Join::Apart);
    }

    /// The cases that must not be bundled, one reason each.
    #[test]
    fn a_call_that_does_not_fit_is_apart_or_separated() {
        // one byte off: not the same bytes
        assert_eq!(join(Some(one(0)), one(15)), Join::Apart);
        // another buffer, even at the right place
        let mut elsewhere = one(16);
        elsewhere.buffer = 0x2000;
        assert_eq!(join(Some(one(0)), elsewhere), Join::Apart);
        // another stride: another signature
        let mut wide = one(16);
        wide.stride = 20;
        assert_eq!(join(Some(one(0)), wide), Join::OtherSignature);
        // another pipeline
        let mut other = one(16);
        other.pipeline = 8;
        assert_eq!(join(Some(one(0)), other), Join::OtherSignature);
        // another list
        let mut other_list = one(16);
        other_list.list = 2;
        assert_eq!(join(Some(one(0)), other_list), Join::First);
        // something was recorded in between
        let mut later = one(16);
        later.epoch = 4;
        assert_eq!(join(Some(one(0)), later), Join::Separated);
        // its own count buffer: the card decides how many records it runs
        let mut counted = one(16);
        counted.has_count = true;
        assert_eq!(join(Some(one(0)), counted), Join::Apart);
        let mut counted_before = one(0);
        counted_before.has_count = true;
        assert_eq!(join(Some(counted_before), one(16)), Join::Apart);
        // nothing before it
        assert_eq!(join(None, one(0)), Join::First);
    }

    /// The borderline case: exactly at the end of the previous record is
    /// bundleable, one byte past it is not.
    #[test]
    fn the_end_of_the_previous_record_is_the_border() {
        let mut first = one(0);
        first.stride = 12;
        first.run = 3;
        // the follower has to use the same stride (else another signature)
        let follower = |at: u64| {
            let mut r = one(at);
            r.stride = 12;
            r
        };
        // its three records end at 36
        assert_eq!(join(Some(first), follower(36)), Join::Contiguous);
        assert_eq!(join(Some(first), follower(35)), Join::Apart);
        assert_eq!(join(Some(first), follower(37)), Join::Apart);
        // a record of no length cannot be followed in any defined way
        let mut empty = first;
        empty.run = 0;
        assert_eq!(join(Some(empty), follower(0)), Join::Apart);
    }

    /// The line the acceptance run greps for.
    #[test]
    fn the_line_names_the_four_numbers() {
        assert_eq!(
            super::line(3710, 2100, 2600),
            "ie_merge: calls=3710 bundleable=2100 signature=2600 groups=1610"
        );
        // nothing bundleable: as many groups as calls
        assert_eq!(super::line(99, 0, 0), "ie_merge: calls=99 bundleable=0 signature=0 groups=99");
    }
}
