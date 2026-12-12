//! `VICTORY_INDIRECT_WHY` (default **off**): why indirect executions are
//! dropped, counted apart by cause.
//!
//! An indirect draw or dispatch arrives once in [`crate::draw::State::execute_indirect`]
//! and either runs, or is dropped on one of the ways out of that function. The
//! once-a-minute host line already says **how many** were dropped per frame
//! (`crate::list::take_indirect`); it does not say why. A frame with 3,710 of
//! them is either missing geometry or missing effects, and the two need
//! different work, so this probe counts the causes apart:
//!
//! ```text
//! indirect_drops: total=<n> by_reason=<reason>:<n>,<reason>:<n>
//! ```
//!
//! One line per ten seconds, only when something was counted in that window,
//! only with the switch on. `total` is the sum of the counters since the last
//! line - not since the start. The causes, in the order the line lists them:
//!
//! * `skip` - dropped on purpose: the diagnosis skip (`pipeline::is_skipped`),
//!   the ray-tracing builder being off, `skip.txt`'s draw skip and half-rate
//!   shadows (`draw_map::skip_draw`, `@half_shadow`), the mesh skip
//!   (`VICTORY_MESH_TEST=skip`). Expected; these calls return "handled", so
//!   they are **not** in the once-a-minute `indirect` figure either.
//! * `nopipe` - no host pipeline for the pair (refused, or still being made).
//! * `mismatch` - a host pipeline exists but does not fit the call's kind,
//!   topology, compute or mesh nature.
//! * `signature` - no host command signature for the pair (kind, stride).
//! * `buffer` - the arguments or the record count are not in title memory, or
//!   the record could not be clamped.
//! * `cap` - the emulated-mesh scratch is missing or too small
//!   (`no mesh emulation buffers`, group stride past the scratch, no meta
//!   shader).
//! * `bind` - binding a stage of the pipeline failed, or the final
//!   `prepare`/`bind` refused.
//!
//! Every one of these except `skip` is a genuine loss: the title asked for
//! work that never reached the host GPU.
//!
//! Without the switch the probe is a single `OnceLock` load per call - no
//! counter, no time read, no line - so a run with it and a run without it stay
//! comparable. Observation only.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Dropped on purpose; see the module documentation.
pub(crate) const SKIP: &str = "skip";
/// No host pipeline for the pair.
pub(crate) const NOPIPE: &str = "nopipe";
/// The host pipeline does not fit the call.
pub(crate) const MISMATCH: &str = "mismatch";
/// No host command signature for the pair.
pub(crate) const SIGNATURE: &str = "signature";
/// Arguments or count not in title memory, or not clampable.
pub(crate) const BUFFER: &str = "buffer";
/// No room in the emulated-mesh scratch.
pub(crate) const CAP: &str = "cap";
/// Binding a stage failed.
pub(crate) const BIND: &str = "bind";

/// The causes, in the order the line lists them.
const REASONS: [&str; 7] = [SKIP, NOPIPE, MISMATCH, SIGNATURE, BUFFER, CAP, BIND];

/// One counter per cause, in the order of [`REASONS`].
static COUNTS: [AtomicU64; REASONS.len()] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];

/// The 10 s window of the last line (`u64::MAX`: none yet).
static LAST: AtomicU64 = AtomicU64::new(u64::MAX);

/// `VICTORY_INDIRECT_WHY=1` (default **off**): read once, silent while off.
pub(crate) fn why_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::flag_on("VICTORY_INDIRECT_WHY");
        if on {
            eprintln!(
                "indirect_drops: on=1 (one line per 10 s, by reason: {})",
                REASONS.join(" ")
            );
        }
        on
    })
}

/// An indirect execution of `reason` was dropped: counted, and - with
/// `VICTORY_INDIRECT_WHY=1` - written out once per ten seconds.
pub(crate) fn note(reason: &'static str) {
    if !why_on() {
        return;
    }
    // A name that is not one of the causes is not guessed at, it is ignored.
    let Some(at) = REASONS.iter().position(|name| *name == reason) else {
        return;
    };
    COUNTS[at].fetch_add(1, Ordering::Relaxed);
    report();
}

/// The line, at most once per ten seconds, and only if something moved.
fn report() {
    let now = crate::host::now_ms() / 10_000;
    if LAST.swap(now, Ordering::Relaxed) == now {
        return;
    }
    let mut total = 0u64;
    let mut parts: Vec<String> = Vec::with_capacity(REASONS.len());
    for (name, counter) in REASONS.iter().zip(COUNTS.iter()) {
        let n = counter.swap(0, Ordering::Relaxed);
        if n > 0 {
            total += n;
            parts.push(format!("{name}:{n}"));
        }
    }
    if total > 0 {
        eprintln!(
            "indirect_drops: total={total} by_reason={}",
            parts.join(",")
        );
    }
}

/// The line one window's counters make, without printing it (`counts` in the
/// order of [`REASONS`]): `None` when nothing was counted.
#[cfg(test)]
fn line(counts: &[u64; REASONS.len()]) -> Option<String> {
    let mut total = 0u64;
    let mut parts: Vec<String> = Vec::with_capacity(REASONS.len());
    for (name, n) in REASONS.iter().zip(counts.iter()) {
        if *n > 0 {
            total += *n;
            parts.push(format!("{name}:{n}"));
        }
    }
    (total > 0).then(|| {
        format!(
            "indirect_drops: total={total} by_reason={}",
            parts.join(",")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{BUFFER, CAP, NOPIPE, SKIP, line};

    /// Nothing counted, nothing printed: a run without drops stays silent.
    #[test]
    fn an_empty_window_writes_no_line() {
        assert_eq!(line(&[0; 7]), None);
    }

    /// The shape the report and the run scripts search for.
    #[test]
    fn a_window_lists_its_causes_in_order() {
        let text = line(&[2, 1, 0, 0, 3, 0, 0]).expect("a line");
        assert_eq!(
            text, "indirect_drops: total=6 by_reason=skip:2,nopipe:1,buffer:3",
            "counters in the order of REASONS, empty causes left out"
        );
    }

    /// The names are the ones the reasons table in the report uses.
    #[test]
    fn cause_names_are_the_reported_ones() {
        assert_eq!(
            [SKIP, NOPIPE, "mismatch", "signature", BUFFER, CAP, "bind"],
            super::REASONS
        );
    }
}
