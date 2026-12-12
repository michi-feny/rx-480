//! How long a frame spends making host pipelines: the sonde that names every
//! build, and the budget that shifts builds to the next frame.
//!
//! # Why
//!
//! A run of the title spends 3,978 pipeline builds; the longest single build
//! took 606 ms. The log also has five stalls over 2 s (longest 3.1 s), four of
//! them right after a compute pipeline was made. Both numbers are measured
//! (`plans/rx480/berichte/LAUF-S-ANALYSE.md` Â§4/Â§5) and they do not fit each
//! other: no single build lasted 3 s, so the stall is the title's own thread
//! being held, while the pipeline workers â€” two thirds of the logical
//! processors, of which there are sixteen â€” are all inside builds
//! (`pipeline/make.rs`, [`super::pipeline`]).
//!
//! # The two switches
//!
//! * `VICTORY_BUILD_TIME_LOG=1` â€” one line per build while a 10 s window has
//!   fewer than [`DETAIL_LINES`] of them, then the window's summary:
//!
//!   ```text
//!   build: kind=compute hash=39f0e9aeb156a61c ms=612 cached=no
//!   build_time: n=42 longest=612 sum=4211
//!   ```
//!
//!   `cached=yes` is a host pipeline the driver's pipeline library had on
//!   disk (`pipeline/library.rs`), `cached=no` a compile.
//! * `VICTORY_BUILD_BUDGET_MS=<n>` â€” at most `n` ms of *started* build time
//!   per frame. Past it no further build begins in that frame; what is left
//!   is shifted to the next frame, never thrown away (a thrown-away build is
//!   a missing piece of the picture). A build is never cut in two: it either
//!   begins whole or begins a frame later.
//!
//! Both default **off**; without them nothing here reads a clock during a
//! build, counts one, or writes a line.
//!
//! # What the budget does not do
//!
//! It never holds back a build a draw or dispatch is waiting for
//! (`Pending::wanted`, `make::note_wanted`): the waiting thread sits in
//! `make::wait` with a budget of up to `VICTORY_LASTING_WAIT_MS` (10 s at
//! boot and for the one-time bakes, 50 ms in the world via `@lasting_wait` /
//! `VICTORY_LASTING_LIVE_WAIT_MS`), so a deferred build it waits for would
//! turn a 3 s stall into a 10 s one and drop the draw anyway. The budget therefore
//! bounds the time the workers spend on the pipelines nobody is waiting for
//! (early and slow lists), which is the CPU the title's own recording threads
//! lose during a world's first frames.
//!
//! # The always-on line
//!
//! ```text
//! build_wait: deferred=<n> deferred_ms=<n> urgent=<n>
//! ```
//!
//! once per 10 s, independent of `VICTORY_BUILD_TIME_LOG`: `deferred` builds
//! were shifted to the next frame in that window, `deferred_ms` is the build
//! time of them (their own last measured duration, else the running mean),
//! `urgent` builds went ahead although the budget was spent because a draw
//! was waiting. A run without both switches writes no line at all, so two
//! runs stay comparable (`plans/rx480/setup/log-baseline.py`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// At most this many lines per 10 s window; then the window's summary.
const DETAIL_LINES: usize = 12;

/// One window of the sonde and of the deferred counter.
const WINDOW_MS: u64 = 10_000;

/// The build time a pipeline is charged with before it was ever measured, in
/// ms. Not measured: a compromise between the 606 ms longest build of run S
/// and the many builds near zero. It only matters for the first build of a
/// pipeline in a run whose duration is still unknown.
const DEFAULT_ESTIMATE_MS: u64 = 20;

/// The switch that writes one line per build.
pub(crate) const SWITCH_LOG: &str = "VICTORY_BUILD_TIME_LOG";

/// The switch that holds back builds past a per-frame budget (ms).
pub(crate) const SWITCH_BUDGET: &str = "VICTORY_BUILD_BUDGET_MS";

/// Whether `raw` turns a switch on: only `1`/`on`/`true`/`yes` (as everywhere
/// in this crate: the variable being set is not enough).
fn switch_on(raw: Option<&str>) -> bool {
    matches!(
        raw.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("1" | "on" | "true" | "yes")
    )
}

/// Whether the build-time sonde writes (`0` = not read yet, `1` off, `2` on).
static SONDE: AtomicU8 = AtomicU8::new(0);

fn sonde_on() -> bool {
    match SONDE.load(Ordering::Relaxed) {
        2 => true,
        1 => false,
        _ => {
            let on = switch_on(std::env::var(SWITCH_LOG).ok().as_deref());
            SONDE.store(if on { 2 } else { 1 }, Ordering::Relaxed);
            if on {
                eprintln!("build: the build-time sonde is on ({SWITCH_LOG}), at most {DETAIL_LINES} lines per 10 s");
            }
            on
        }
    }
}

/// The per-frame build budget in ms, `None` if the switch is off (`0`, unset
/// or unreadable: today's behaviour).
fn budget_ms() -> Option<u64> {
    static BUDGET: OnceLock<Option<u64>> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let ms = std::env::var(SWITCH_BUDGET)
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|ms| *ms > 0)?;
        let ms = ms.clamp(1, 60_000);
        eprintln!("build: at most {ms} ms of pipeline build time per frame ({SWITCH_BUDGET}); what is left is shifted to the next frame, never dropped");
        Some(ms)
    })
}

/// Whether a build budget is asked for at all (for the worker loop, which
/// then has no reason to look at a clock).
#[inline]
pub(crate) fn active() -> bool {
    budget_ms().is_some()
}

/// How much of a frame's build budget is gone.
///
/// A build is never cut in two, so the build that crosses the limit has to
/// begin: the first build of a frame always may, and past the budget no
/// further one begins. Three builds of 4 ms, 30 ms and 3 ms at a budget of
/// 10 ms therefore take one frame each â€” never 4 ms + half of 30 ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Clock {
    /// The frame the count belongs to.
    frame: u64,
    /// Build time that began in that frame (ms), from the estimates.
    spent_ms: u64,
    /// Whether a build began in that frame.
    begun: bool,
    /// A build did not fit in this frame: the rest of its work waits for the
    /// next one (the order of the queue stays as it was).
    closed: bool,
}

impl Clock {
    const NEW: Clock = Clock { frame: u64::MAX, spent_ms: 0, begun: false, closed: false };

    /// Counts `frame`'s builds (a new frame starts with an empty budget).
    fn settle(&mut self, frame: u64) {
        if self.frame != frame {
            self.frame = frame;
            self.spent_ms = 0;
            self.begun = false;
            self.closed = false;
        }
    }

    /// Whether a build of `estimate_ms` may begin in `frame`; charges it if
    /// so.
    fn allow(&mut self, frame: u64, budget_ms: u64, estimate_ms: u64) -> bool {
        self.settle(frame);
        if self.closed {
            return false;
        }
        if self.begun && self.spent_ms.saturating_add(estimate_ms) > budget_ms {
            self.closed = true;
            return false;
        }
        self.begun = true;
        self.spent_ms = self.spent_ms.saturating_add(estimate_ms);
        true
    }
}

/// What each seen pipeline last took to build, and the mean over those.
///
/// Only used to charge a frame before a build begins; a build that is charged
/// with 30 ms and takes 4 ms simply leaves budget unused, and one charged
/// with 4 ms that takes 606 ms is the crossing build of that frame.
#[derive(Debug, Default)]
struct Estimates {
    last_ms: HashMap<String, u64>,
    sum_ms: u64,
    n: u64,
}

/// Bounded so a title that creates tens of thousands of pipelines cannot grow
/// this without end; the mean takes over then.
const MAX_ESTIMATES: usize = 8_192;

impl Estimates {
    /// The build time to charge for the pipeline `key`.
    fn of(&self, key: &str) -> u64 {
        self.last_ms.get(key).copied().unwrap_or_else(|| {
            if self.n == 0 {
                DEFAULT_ESTIMATE_MS
            } else {
                self.sum_ms / self.n
            }
        })
    }

    /// The pipeline `key` took `ms`.
    fn note(&mut self, key: &str, ms: u64) {
        if self.last_ms.len() >= MAX_ESTIMATES && !self.last_ms.contains_key(key) {
            self.last_ms.clear();
        }
        self.last_ms.insert(key.to_owned(), ms);
        self.sum_ms = self.sum_ms.saturating_add(ms);
        self.n = self.n.saturating_add(1);
    }
}

/// The budget's state: one clock for the frame being built in, the estimates,
/// and the deferred counter of the current window.
struct Budget {
    clock: Clock,
    estimates: Estimates,
    /// Builds shifted to the next frame since the last line, and their build
    /// time.
    deferred: u64,
    deferred_ms: u64,
    /// Builds that went ahead past the budget because a draw was waiting.
    urgent: u64,
    /// When the deferred line was last written.
    said_ms: u64,
}

static BUDGET: Mutex<Option<Budget>> = Mutex::new(None);

/// Milliseconds since this module was first used (the windows' clock).
fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn with_budget<R>(f: impl FnOnce(&mut Budget) -> R) -> R {
    let mut guard = BUDGET.lock().unwrap_or_else(|e| e.into_inner());
    let budget = guard.get_or_insert_with(|| Budget {
        clock: Clock::NEW,
        estimates: Estimates::default(),
        deferred: 0,
        deferred_ms: 0,
        urgent: 0,
        said_ms: 0,
    });
    f(budget)
}

/// Whether another build may begin in `frame` at all.
///
/// A worker asks this before it takes a pipeline from the queue, so a frame
/// whose budget is spent costs it no queue lock and no deferral count.
#[inline]
pub(crate) fn open(frame: u64) -> bool {
    if !active() {
        return true;
    }
    with_budget(|b| {
        b.clock.settle(frame);
        !b.clock.closed
    })
}

/// Whether a build of `key` may begin now; `waited_for` says a draw or
/// dispatch is waiting for it.
///
/// Charges the frame's budget with the build's estimate when it may begin.
/// Returns `true` whenever no budget is asked for, so the call site needs no
/// test of its own.
pub(crate) fn begin_build(key: &str, waited_for: bool) -> bool {
    let Some(budget_ms) = budget_ms() else {
        return true;
    };
    let frame = crate::frame::current();
    let (may, lines) = with_budget(|b| {
        let estimate = b.estimates.of(key);
        let may = b.begin(frame, budget_ms, estimate, waited_for);
        (may, if may { Vec::new() } else { b.line(now_ms()) })
    });
    say(lines);
    may
}

impl Budget {
    /// Whether a build of `estimate_ms` may begin in `frame`: while the frame
    /// has budget left, and always when a draw or dispatch waits for it.
    fn begin(&mut self, frame: u64, budget_ms: u64, estimate_ms: u64, waited_for: bool) -> bool {
        if self.clock.allow(frame, budget_ms, estimate_ms) {
            return true;
        }
        if waited_for {
            // A draw is waiting for this one: deferring it would only lengthen
            // the stall (see the module comment) and drop the draw anyway.
            self.urgent += 1;
            return true;
        }
        self.deferred += 1;
        self.deferred_ms = self.deferred_ms.saturating_add(estimate_ms);
        false
    }

    /// The deferred line at most once per [`WINDOW_MS`], and only when the
    /// budget is in use (a run without the switch writes nothing).
    fn line(&mut self, now: u64) -> Vec<String> {
        if now < self.said_ms.saturating_add(WINDOW_MS) {
            return Vec::new();
        }
        if self.deferred == 0 && self.urgent == 0 {
            self.said_ms = now;
            return Vec::new();
        }
        self.said_ms = now;
        let line = format!(
            "build_wait: deferred={} deferred_ms={} urgent={}",
            self.deferred, self.deferred_ms, self.urgent
        );
        self.deferred = 0;
        self.deferred_ms = 0;
        self.urgent = 0;
        vec![line]
    }
}

/// One window of the sonde.
struct Sondes {
    /// Lines written in this window.
    lines: usize,
    /// Builds seen in this window.
    n: u64,
    sum_ms: u64,
    longest_ms: u64,
    /// When this window opened.
    opened_ms: u64,
}

static SONDE_STATE: Mutex<Sondes> = Mutex::new(Sondes {
    lines: 0,
    n: 0,
    sum_ms: 0,
    longest_ms: 0,
    opened_ms: 0,
});

/// A host pipeline was built: `kind` is `pixel`, `compute` or `mesh`, `ms`
/// how long it took, `cached` whether the driver's library had it on disk.
pub(crate) fn note_build(key: &str, kind: &'static str, ms: u64, cached: bool) {
    // The estimate is kept whenever a budget may be used, so its first frames
    // have numbers to charge with.
    if active() {
        with_budget(|b| b.estimates.note(key, ms));
    }
    if !sonde_on() {
        return;
    }
    let now = now_ms();
    let hash: String = key.chars().take(16).collect();
    let lines = {
        let mut state = SONDE_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let state = &mut *state;
        if now >= state.opened_ms.saturating_add(WINDOW_MS) {
            state.opened_ms = now;
            state.lines = 0;
            state.n = 0;
            state.sum_ms = 0;
            state.longest_ms = 0;
        }
        state.n += 1;
        state.sum_ms = state.sum_ms.saturating_add(ms);
        state.longest_ms = state.longest_ms.max(ms);
        let mut lines = Vec::new();
        if state.lines < DETAIL_LINES {
            state.lines += 1;
            lines.push(format!(
                "build: kind={kind} hash={hash} ms={ms} cached={}",
                if cached { "yes" } else { "no" }
            ));
        }
        if state.lines == DETAIL_LINES {
            lines.push(format!(
                "build_time: n={} longest={} sum={}",
                state.n, state.longest_ms, state.sum_ms
            ));
        }
        lines
    };
    say(lines);
}

/// Writes the module's lines to the log (`eprintln!`, as the other sondes of
/// this crate: the launcher keeps stderr in the run log).
fn say(lines: Vec<String>) {
    for line in lines {
        eprintln!("{line}");
    }
}

/// The longest a worker sleeps before it looks at the frame again.
const MAX_DEFER_WAIT: Duration = Duration::from_millis(100);

/// A worker that has just shifted a build to the next frame waits here until
/// that frame has begun (or [`MAX_DEFER_WAIT`] has passed, in case the title
/// itself stands still).
pub(crate) fn wait_for_next_frame(frame: u64) {
    let began = Instant::now();
    while crate::frame::current() == frame && began.elapsed() < MAX_DEFER_WAIT {
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_are_only_on_for_1_on_true_yes() {
        for raw in [None, Some(""), Some("0"), Some("off"), Some("false"), Some("no"), Some("2")] {
            assert!(!switch_on(raw), "{raw:?} must not switch on");
        }
        for raw in [Some("1"), Some("on"), Some("true"), Some("yes"), Some(" YES ")] {
            assert!(switch_on(raw), "{raw:?} must switch on");
        }
    }

    /// The case the task names: builds of 4 ms, 30 ms and 3 ms at a budget of
    /// 10 ms take one frame each â€” the 30 ms build is not cut in two.
    #[test]
    fn three_builds_are_spread_over_three_frames() {
        let budget = 10u64;
        let builds = [4u64, 30, 3];
        let mut clock = Clock::NEW;
        let mut frames: Vec<Vec<u64>> = Vec::new();
        let mut deferred = 0;
        let mut next = 0;
        // Five frames are enough for three builds at one a frame.
        for frame in 0..5 {
            let mut began = Vec::new();
            // A frame whose build did not fit takes no further build.
            while next < builds.len() && !clock.closed {
                if !clock.allow(frame, budget, builds[next]) {
                    deferred += 1;
                    // The rest of this frame's work moves to the next one.
                    break;
                }
                began.push(builds[next]);
                next += 1;
            }
            clock.settle(frame + 1);
            assert!(!clock.closed, "the next frame starts open");
            frames.push(began);
        }
        assert_eq!(frames[0], vec![4]);
        assert_eq!(frames[1], vec![30]);
        assert_eq!(frames[2], vec![3]);
        assert!(frames[3].is_empty() && frames[4].is_empty());
        assert_eq!(deferred, 2);
    }

    /// Inside one frame the budget is what decides; a build that fits still
    /// begins after a smaller one.
    #[test]
    fn builds_that_fit_share_a_frame() {
        let mut clock = Clock::NEW;
        assert!(clock.allow(7, 10, 4));
        assert!(clock.allow(7, 10, 3));
        // 4 + 3 + 4 = 11 > 10: the next one waits, and with it the rest.
        assert!(!clock.allow(7, 10, 4));
        assert!(clock.closed);
        assert!(!clock.allow(7, 10, 0), "a closed frame takes nothing more");
        // The next frame has its own budget.
        assert!(clock.allow(8, 10, 4));
        assert!(!clock.closed);
    }

    /// A frame that asks nothing keeps its budget for the next one.
    #[test]
    fn an_idle_frame_does_not_close_the_next() {
        let mut clock = Clock::NEW;
        clock.settle(3);
        assert!(!clock.closed);
        clock.settle(4);
        assert!(clock.allow(4, 10, 9));
        assert_eq!(clock.spent_ms, 9);
    }

    #[test]
    fn a_frame_without_a_build_spends_nothing() {
        let mut clock = Clock::NEW;
        assert!(clock.allow(0, 1, 600));
        assert_eq!(clock.spent_ms, 600);
        // A new frame resets the count even when the budget was overrun.
        assert!(clock.allow(1, 1, 2));
        assert_eq!(clock.spent_ms, 2);
    }

    #[test]
    fn estimates_start_from_the_mean_and_follow_the_measurement() {
        let mut est = Estimates::default();
        // Nothing measured yet: the assumed default.
        assert_eq!(est.of("a"), DEFAULT_ESTIMATE_MS);
        est.note("a", 100);
        assert_eq!(est.of("a"), 100);
        // An unseen pipeline is charged with the mean of the seen ones.
        assert_eq!(est.of("b"), 100);
        est.note("b", 0);
        assert_eq!(est.of("c"), 50);
        assert_eq!(est.of("b"), 0);
    }

    #[test]
    fn the_deferred_line_is_written_once_a_window_and_only_when_something_happened() {
        let mut b = Budget {
            clock: Clock::NEW,
            estimates: Estimates::default(),
            deferred: 0,
            deferred_ms: 0,
            urgent: 0,
            said_ms: 0,
        };
        // Nothing deferred: no line at all, and the window moves on.
        assert!(b.line(20_000).is_empty());
        assert!(b.line(20_001).is_empty(), "the window just opened");
        b.deferred = 3;
        b.deferred_ms = 90;
        b.urgent = 1;
        // A line after the window, then the counters start over.
        assert_eq!(b.line(40_000), vec!["build_wait: deferred=3 deferred_ms=90 urgent=1".to_owned()]);
        assert_eq!((b.deferred, b.deferred_ms, b.urgent), (0, 0, 0));
        assert!(b.line(41_000).is_empty());
    }

    /// A build a draw waits for goes ahead past the budget; nothing is counted
    /// as deferred then.
    #[test]
    fn a_waited_for_build_is_never_deferred() {
        let mut b = Budget {
            clock: Clock::NEW,
            estimates: Estimates::default(),
            deferred: 0,
            deferred_ms: 0,
            urgent: 0,
            said_ms: 0,
        };
        assert!(b.begin(1, 10, 4, false));
        assert!(!b.begin(1, 10, 30, false), "past the budget a background build waits");
        assert_eq!((b.deferred, b.deferred_ms), (1, 30));
        assert!(b.begin(1, 10, 30, true), "a waited-for build begins");
        assert_eq!((b.deferred, b.deferred_ms, b.urgent), (1, 30, 1));
    }

    /// The default: no switch, no gate, no count â€” exactly today's behaviour.
    #[test]
    fn without_the_switch_every_build_begins_and_nothing_is_counted() {
        if std::env::var(SWITCH_BUDGET).ok().and_then(|v| v.trim().parse::<u64>().ok()).is_some_and(|ms| ms > 0) {
            eprintln!("{SWITCH_BUDGET} is set in this test run: skipping the off case");
            return;
        }
        assert!(budget_ms().is_none());
        for key in ["a", "b", "c"] {
            assert!(begin_build(key, false));
            assert!(open(0));
        }
        assert_eq!(with_budget(|b| (b.deferred, b.deferred_ms, b.urgent)), (0, 0, 0));
        assert_eq!(with_budget(|b| b.estimates.n), 0, "nothing is estimated without a budget");
    }
}
