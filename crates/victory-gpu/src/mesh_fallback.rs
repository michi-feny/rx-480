//! Ordered fallbacks for emulated mesh pipelines, and the probes that bisect
//! them.
//!
//! This card has no mesh shaders (`mesh_supported=false`, `emulate_mesh=true`),
//! so every mesh pipeline of the title is rebuilt as a compute pass plus a
//! pass-through vertex stage ([`crate::pipeline::host::EmulatedMeshPipeline`]).
//! When that rebuild fails there is no ordered way to go on: the pipeline is
//! refused and every draw of it is dropped. [`failure_outcome`] is that
//! decision as one pure function, `VICTORY_MESH_FALLBACK=1` keeps the
//! pipeline alive as a stub instead (same draw count, no geometry).
//!
//! The rest is ported from the `FALLBACK_*` family of our own tree
//! (`bau-neu26`, earlier `cool_fox`; `victory-gpu/src/draw.rs`,
//! `pipeline/host.rs`, `mesh_indirect.rs`, `list.rs`), where the same work was
//! spread over thirteen separate switches (fourteen names in `bau-neu26`).
//! Only one of them was ever a decision of its own ("is our own DAG in the way,
//! or the title's?" â€” that is [`keep_on_failure`]); the others are
//! points on one path (hold the buffer only, bind only, run the compute pass
//! only, draw only), so they are one mode here:
//! `VICTORY_FALLBACK_MODE=off|bare|bindonly|compute|draw`.
//!
//! Everything in here is **off** unless a switch says otherwise, and `off`
//! is exactly the behaviour of the tree without this file.
//!
//! | switch | default | what it does |
//! |---|---|---|
//! | `VICTORY_FALLBACK_MODE` | `off` | which part of an emulated mesh draw is recorded |
//! | `VICTORY_MESH_FALLBACK` | off | keep a pipeline whose emulation failed, instead of refusing it |
//! | `VICTORY_MESH_CAP_MB` | off | ceiling for the emulation's scratch memory |
//! | `VICTORY_MESH_READBACK` | off | read back what a compute pass wrote |
//! | `VICTORY_TRACE_AFTER_MESH` | off | the title's list calls after our first command |

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Which part of an emulated mesh draw is recorded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mode {
    /// Everything, as the tree does without this file.
    Off,
    /// Nothing: no bindings and no command, only the draw counted.
    Bare,
    /// The bindings, without the compute dispatch or the draw.
    BindOnly,
    /// The compute pass that stands in for the mesh stage, without the draw.
    Compute,
    /// Both, spelled out (`off` and `draw` record the same commands; `draw`
    /// is there so a run can name what it does).
    Draw,
}

impl Mode {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Bare => "bare",
            Mode::BindOnly => "bindonly",
            Mode::Compute => "compute",
            Mode::Draw => "draw",
        }
    }
}

/// What one emulated mesh draw records.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Plan {
    /// Set the pipeline, the root signature and the root arguments.
    pub(crate) bind: bool,
    /// Record the compute dispatch that stands in for the mesh stage.
    pub(crate) compute: bool,
    /// Record the graphics draw that reads what the compute pass wrote.
    pub(crate) draw: bool,
}

/// The plan for a mode: the whole decision, without the environment.
pub(crate) fn plan_for(mode: Mode) -> Plan {
    match mode {
        Mode::Off | Mode::Draw => Plan {
            bind: true,
            compute: true,
            draw: true,
        },
        Mode::Compute => Plan {
            bind: true,
            compute: true,
            draw: false,
        },
        Mode::BindOnly => Plan {
            bind: true,
            compute: false,
            draw: false,
        },
        Mode::Bare => Plan {
            bind: false,
            compute: false,
            draw: false,
        },
    }
}

/// The mode this run was started with, read once.
pub(crate) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let Ok(value) = std::env::var("VICTORY_FALLBACK_MODE") else {
            return Mode::Off;
        };
        let mode = parse(&value);
        if mode == Mode::Off && !value.trim().is_empty() && value.trim() != "off" && value.trim() != "0" {
            tracing::warn!(
                value = value.trim(),
                "VICTORY_FALLBACK_MODE: unknown value, staying off (off|bare|bindonly|compute|draw)"
            );
        }
        mode
    })
}

/// A written mode (`""`/`off`/`0` and anything unknown: off; the comparison
/// is case-blind and trims).
pub(crate) fn parse(value: &str) -> Mode {
    match value.trim().to_ascii_lowercase().as_str() {
        "bare" => Mode::Bare,
        "bindonly" | "bind-only" => Mode::BindOnly,
        "compute" => Mode::Compute,
        "draw" => Mode::Draw,
        _ => Mode::Off,
    }
}

/// [`mode`] already turned into the recording plan.
pub(crate) fn plan() -> Plan {
    static PLAN: OnceLock<Plan> = OnceLock::new();
    *PLAN.get_or_init(|| plan_for(mode()))
}

/// How many emulated mesh draws went through, and how many of their commands
/// the mode kept out of the list.
static USED: AtomicU64 = AtomicU64::new(0);
static SAVED: AtomicU64 = AtomicU64::new(0);

/// One emulated mesh draw went through the emulated path; `saved` is the
/// number of its commands this call already kept out of the list.
///
/// Every ten seconds the totals go out as one line
/// (`fallback: used=â€¦ kind=â€¦ saved=â€¦`), so a run without any probe still says
/// whether the fallback is in use at all. The clock is only looked at every
/// 256th draw: a frame carries a few thousand of these.
pub(crate) fn used(saved: u64) {
    let count = USED.fetch_add(1, Ordering::Relaxed) + 1;
    saved_commands(saved);
    if count % 256 == 0 {
        report_if_due();
    }
}

/// Commands of a draw already counted by [`used`] that the mode kept out of
/// the list (a batch, or the second half of a draw recorded later).
pub(crate) fn saved_commands(commands: u64) {
    if commands == 0 {
        return;
    }
    SAVED.fetch_add(commands, Ordering::Relaxed);
    if USED.load(Ordering::Relaxed) % 256 == 0 {
        report_if_due();
    }
}

fn report_if_due() {
    static LAST: OnceLock<std::sync::Mutex<std::time::Instant>> = OnceLock::new();
    if USED.load(Ordering::Relaxed) == 0 {
        return;
    }
    let last = LAST.get_or_init(|| std::sync::Mutex::new(std::time::Instant::now()));
    let now = std::time::Instant::now();
    {
        let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
        if now.duration_since(*last).as_secs() < 10 {
            return;
        }
        *last = now;
    }
    readback_drain();
    let used = USED.load(Ordering::Relaxed);
    let saved = SAVED.load(Ordering::Relaxed);
    tracing::info!(
        "fallback: used={used} kind={} saved={saved}",
        mode().as_str()
    );
}

/// A switch that is on only for `1`, `on`, `true` or `yes`; every other
/// value leaves it off. The same four words the rest of this tree reads
/// (`crate::switch::flag_on`, N19/N20), kept here so this file carries its own
/// switch reading and nothing else has to change with it.
fn switch_on(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| {
        let text = value.to_string_lossy();
        let text = text
            .trim()
            .trim_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace());
        ["1", "on", "true", "yes"]
            .iter()
            .any(|on| text.eq_ignore_ascii_case(on))
    })
}

/// `VICTORY_MESH_FALLBACK=1`: a mesh pipeline whose emulation failed is kept
/// with a stub pipeline instead of being refused (`docs/mesh-fallback-guard.md`
/// in the `cool_fox` tree). Default off: refused, as before.
pub(crate) fn keep_on_failure() -> bool {
    switch_on("VICTORY_MESH_FALLBACK")
}

/// Which step of the emulated mesh rebuild failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BuildFailure {
    /// The translator produced no mesh emulation for this shader, so there is
    /// nothing to run as compute.
    Lowering,
    /// The compute pipeline that stands in for the mesh stage was refused.
    Compute,
    /// The graphics pipeline that draws what the compute pass wrote. Nothing
    /// can be kept without it, so only [`failure_outcome`] and its test name
    /// this case.
    #[cfg_attr(not(test), allow(dead_code))]
    Graphics,
}

/// What becomes of the pipeline.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Outcome {
    /// No host pipeline: the title's draws are dropped, as before.
    Refuse,
    /// The pipeline exists, draws are counted and record nothing: the title
    /// keeps its own path instead of taking its fallback.
    KeepWithoutCompute,
}

/// The decision for a failed emulated mesh rebuild (`VICTORY_MESH_FALLBACK`).
///
/// A failure of the graphics stage cannot be kept: without it there is no
/// host pipeline to keep, and a stub would draw into a state nobody made.
pub(crate) fn failure_outcome(failure: BuildFailure, keep: bool) -> Outcome {
    match (failure, keep) {
        (BuildFailure::Graphics, _) => Outcome::Refuse,
        (BuildFailure::Lowering | BuildFailure::Compute, true) => Outcome::KeepWithoutCompute,
        (BuildFailure::Lowering | BuildFailure::Compute, false) => Outcome::Refuse,
    }
}

/// What the rebuild of this pipeline should become (`None`: refused as
/// before, the caller logs its own reason).
pub(crate) fn build_outcome(failure: BuildFailure) -> Option<Outcome> {
    match failure_outcome(failure, keep_on_failure()) {
        Outcome::Refuse => None,
        kept => Some(kept),
    }
}

/// `VICTORY_MESH_CAP_MB=<n>`: a ceiling for one emulated mesh slot on the
/// card, in MiB (1 at least, 4096 at most; the total is the slot times
/// `VICTORY_MESH_BATCH`). A run with it says whether the title survives with
/// less scratch ("the card has no room" 582 times in run S). Default: no
/// ceiling.
///
/// It can hide geometry: a draw whose groups no longer fit its slot is
/// dropped without a word (`host.rs`, `mesh_slot_bytes`), which is exactly
/// what the older tree measured at 8 MB (`bau-neu26`, `mesh_indirect.rs`:
/// `F153bo` raised the cap to 32 MB because a list needed 32.8 MB). A knob
/// for a measurement, not a setting.
pub(crate) fn cap_bytes() -> Option<u64> {
    static CAP: OnceLock<Option<u64>> = OnceLock::new();
    *CAP.get_or_init(|| {
        let mb = std::env::var("VICTORY_MESH_CAP_MB")
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()?;
        Some(mb.clamp(1, 4096) << 20)
    })
}

/// `VICTORY_MESH_READBACK=1`: what the compute pass wrote is read back and
/// logged, so a run can say whether the scratch buffer holds geometry at all.
pub(crate) fn readback_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_on("VICTORY_MESH_READBACK"))
}

/// Bytes one read back copies (the start of the scratch buffer).
#[cfg(windows)]
const READBACK_WINDOW: u64 = 4096;

/// One read back waiting for the card.
#[cfg(windows)]
struct Pending {
    groups: u32,
    buffer: windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    at: std::time::Instant,
    /// The fence value the card has to have finished beyond.
    want: u64,
}

#[cfg(windows)]
static PENDING: std::sync::Mutex<Vec<Pending>> = std::sync::Mutex::new(Vec::new());

/// Records a copy of the start of `source` into a read-back buffer and keeps
/// it for [`readback_drain`]; nothing is recorded when
/// `VICTORY_MESH_READBACK` is off.
#[cfg(windows)]
pub(crate) fn readback_keep(
    list: &crate::host::HostList,
    source: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    bytes: u64,
    groups: u32,
) {
    if !readback_on() {
        return;
    }
    let Some(host) = crate::host::host() else {
        return;
    };
    // SAFETY: an open list, a default-heap source in a readable state and a
    // read-back destination, both alive while the list runs.
    unsafe {
        let Some(back) = host.read_back_buffer(READBACK_WINDOW) else {
            return;
        };
        list.keep(&back);
        // Never past what the buffer really has: a copy over its end reads
        // unmapped memory.
        list.list
            .CopyBufferRegion(&back, 0, source, 0, bytes.min(READBACK_WINDOW));
        // Read only once the card is two submissions on: before that, a
        // read-back buffer holds zeros, which reads like "nothing written".
        let want = host.submitted_value() + 2;
        PENDING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Pending {
                groups,
                buffer: back,
                at: std::time::Instant::now(),
                want,
            });
    }
}

#[cfg(not(windows))]
pub(crate) fn readback_keep(_list: &(), _source: &(), _bytes: u64, _groups: u32) {}

/// Maps every pending read back the card has finished and logs what arrived.
#[cfg(windows)]
pub(crate) fn readback_drain() {
    use windows::Win32::Graphics::Direct3D12::D3D12_RANGE;
    if !readback_on() {
        return;
    }
    let Some(host) = crate::host::host() else {
        return;
    };
    let now = std::time::Instant::now();
    let completed = host.completed();
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    let mut keep = Vec::new();
    for entry in pending.drain(..) {
        let age = now.duration_since(entry.at).as_secs();
        // The card has run the copy, or the title stopped submitting and it
        // has to be said anyway (else a stalled run never reports).
        let ran = completed >= entry.want;
        if (age < 4 || !ran) && age < 90 {
            keep.push(entry);
            continue;
        }
        // SAFETY: a read-back buffer the card has finished copying into.
        unsafe {
            let mut range = D3D12_RANGE { Begin: 0, End: 0 };
            let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
            if entry.buffer.Map(0, Some(&mut range), Some(&mut ptr)).is_ok() && !ptr.is_null() {
                let words = std::slice::from_raw_parts(
                    ptr as *const u32,
                    (READBACK_WINDOW / 4) as usize,
                );
                let first_nonzero = words.iter().position(|w| *w != 0);
                let first: Vec<u32> = words.iter().take(6).copied().collect();
                tracing::info!(
                    groups = entry.groups,
                    ran,
                    age_s = age,
                    first_nonzero,
                    first = ?first,
                    "mesh readback"
                );
                let written = D3D12_RANGE { Begin: 0, End: 0 };
                entry.buffer.Unmap(0, Some(&written));
            }
        }
    }
    let left = !keep.is_empty();
    *pending = keep;
    drop(pending);
    if left {
        // The first look usually finds the copy not yet run; keep looking.
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(10));
            readback_drain();
        });
    }
}

#[cfg(not(windows))]
pub(crate) fn readback_drain() {}

/// Lines left of the title-call trace after our first emulated mesh command.
static TRACE_LEFT: AtomicU64 = AtomicU64::new(0);

/// `VICTORY_TRACE_AFTER_MESH=1`: the title's list calls are logged for a
/// while after the first command the emulated mesh path records, so a run
/// that stops there says which call it stops in.
pub(crate) fn trace_after_mesh() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_on("VICTORY_TRACE_AFTER_MESH"))
}

/// Arms the trace at the first command the emulated mesh path records.
pub(crate) fn trace_arm() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !trace_after_mesh() {
        return;
    }
    ONCE.call_once(|| {
        TRACE_LEFT.store(400, Ordering::Relaxed);
        tracing::info!(
            thread = ?std::thread::current().id(),
            "mesh command recorded: tracing the title's list calls from here"
        );
    });
}

/// One line's worth of the trace, if any is left.
pub(crate) fn trace_take() -> Option<u64> {
    if !trace_after_mesh() {
        return None;
    }
    let Ok(left) = TRACE_LEFT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
        (n > 0).then_some(n - 1)
    }) else {
        return None;
    };
    Some(left)
}

/// One line of the trace, for a list call the title makes.
pub(crate) fn trace_call(what: &str) {
    if let Some(left) = trace_take() {
        tracing::info!(
            left,
            thread = ?std::thread::current().id(),
            "after our first mesh command: the title calls {what}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_mode_records_everything() {
        assert_eq!(
            plan_for(Mode::Off),
            Plan {
                bind: true,
                compute: true,
                draw: true
            }
        );
        // `draw` names what `off` does; the two must not drift apart.
        assert_eq!(plan_for(Mode::Draw), plan_for(Mode::Off));
    }

    #[test]
    fn bare_records_no_command() {
        let plan = plan_for(Mode::Bare);
        assert!(!plan.bind && !plan.compute && !plan.draw);
    }

    #[test]
    fn bindonly_sets_the_bindings_only() {
        let plan = plan_for(Mode::BindOnly);
        assert!(plan.bind);
        assert!(!plan.compute && !plan.draw);
    }

    #[test]
    fn compute_leaves_out_the_draw() {
        let plan = plan_for(Mode::Compute);
        assert!(plan.bind && plan.compute);
        assert!(!plan.draw);
    }

    #[test]
    fn a_failed_lowering_or_compute_stage_is_kept_only_with_the_switch() {
        assert_eq!(
            failure_outcome(BuildFailure::Lowering, true),
            Outcome::KeepWithoutCompute
        );
        assert_eq!(
            failure_outcome(BuildFailure::Compute, true),
            Outcome::KeepWithoutCompute
        );
        assert_eq!(
            failure_outcome(BuildFailure::Lowering, false),
            Outcome::Refuse
        );
        assert_eq!(
            failure_outcome(BuildFailure::Compute, false),
            Outcome::Refuse
        );
    }

    #[test]
    fn a_failed_graphics_stage_is_refused_even_with_the_switch() {
        assert_eq!(
            failure_outcome(BuildFailure::Graphics, true),
            Outcome::Refuse
        );
    }

    #[test]
    fn the_trace_hands_out_lines_only_while_armed() {
        // The trace is off in a test process, so nothing is handed out.
        assert_eq!(trace_take(), None);
    }

    #[test]
    fn a_written_mode_is_read_case_blind_and_anything_else_is_off() {
        assert_eq!(parse(""), Mode::Off);
        assert_eq!(parse("off"), Mode::Off);
        assert_eq!(parse("0"), Mode::Off);
        assert_eq!(parse("bare"), Mode::Bare);
        assert_eq!(parse(" BINDONLY "), Mode::BindOnly);
        assert_eq!(parse("compute"), Mode::Compute);
        assert_eq!(parse("Draw"), Mode::Draw);
        // A typo leaves the tree as it is, it does not pick a path.
        assert_eq!(parse("barely"), Mode::Off);
    }
}
