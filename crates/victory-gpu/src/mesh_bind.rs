//! `VICTORY_MESH_BIND=<stage>` (default **off**): the emulated mesh's compute
//! pass binds only a part of what the title's compute stage declares, one
//! step more per stage, so a run that no longer stops says which binding it
//! was.
//!
//! The compute pass of the emulated mesh (`draw.rs`,
//! `State::dispatch_emulated_mesh` and the indirect paths) binds its whole
//! stage today: the root constants, every root SRV and root CBV the
//! translator found, every root UAV, and the descriptors of every table.
//! On this card (RDNA1, no mesh shaders) the pass is the one that costs the
//! frame, and most of that set is read by the title's own draw stage, not by
//! the fallback's compute shader. The stages below bind less, from the
//! fallback's own views outward:
//!
//! | `VICTORY_MESH_BIND` | name | bound of the title's set | left out |
//! |---|---|---|---|
//! | `1` | `constants` | the root constants | root SRVs, root CBVs, root UAVs, tables |
//! | `2` | `first-srv` | + the first title root SRV | the other root SRVs, root CBVs, root UAVs, tables |
//! | `3` | `roots` | + every title root SRV and root CBV | root UAVs, tables |
//! | `4` | `all` | + the title's root UAVs and descriptor tables (today's set) | - |
//! | unset / anything else | - | today's set, unchanged | - |
//!
//! Always bound, in every stage: the host's own views of a stage, which carry
//! the translator's data, not the title's - `SLOT_MEMORY`, `SLOT_STRIDES`,
//! `SLOT_FAULTS` and `SLOT_WAVE_SCRATCH` (`victory_shader::emit`). A missing
//! one of those is not a missing title slot but a broken shader, so no stage
//! leaves them out.
//!
//! **Not** narrowed, and why: the descriptor heaps (`SetDescriptorHeaps`) are
//! set per list and the graphics pass of the same emulated mesh draw reads
//! through them right after the compute pass; a stage would have to unset and
//! reset them per draw, which costs more than it saves and can desynchronise
//! the state cache. They stay as today in every stage.
//!
//! A run bound this narrow reads only what its own views and constants point
//! at; the picture is not expected to be right - only the card's behaviour
//! (a stop, or none) counts.
//!
//! Counter, per 10 s (`crate::mesh_bind::note` + `tick`):
//! `mesh_bind: passes=<n> descriptors=<n> saved=<n>`, where `descriptors` is
//! what the narrow pass bound (root constants parameter counted once, each
//! root view, each table descriptor) and `saved` how many of the full set it
//! left out.

use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// How much of the title's binding set the mesh fallback's compute pass takes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Stage {
    /// The root constants only.
    Constants = 1,
    /// That, and the first title root SRV.
    FirstSrv = 2,
    /// That, and every title root SRV and root CBV.
    Roots = 3,
    /// That, and the title root UAVs and descriptor tables: today's set.
    All = 4,
}

impl Stage {
    /// The name the counter line and the start line use.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Stage::Constants => "constants",
            Stage::FirstSrv => "first-srv",
            Stage::Roots => "roots",
            Stage::All => "all",
        }
    }
}

/// The stage a value selects - a pure function of the value, so a test can
/// ask it without touching the process environment. `None` (unset, empty,
/// `0`, anything unknown) means "bind the whole set, as today".
pub(crate) fn parse(value: Option<&str>) -> Option<Stage> {
    let stage = match value?.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" | "min" | "constants" => Stage::Constants,
        "2" | "srv" | "first-srv" => Stage::FirstSrv,
        "3" | "roots" => Stage::Roots,
        "4" | "all" | "uavs" => Stage::All,
        _ => return None,
    };
    Some(stage)
}

/// The stage `VICTORY_MESH_BIND` selects, read once.
pub(crate) fn stage() -> Option<Stage> {
    static VALUE: OnceLock<Option<Stage>> = OnceLock::new();
    *VALUE.get_or_init(|| {
        // `crate::switch::flag_on` is this tree's rule for "on" (`1`, `on`,
        // `true`, `yes`, quotes and spaces ignored); a digit above `1` picks a
        // later stage, which [`parse`] knows.
        let stage = parse(std::env::var("VICTORY_MESH_BIND").ok().as_deref())
            .or_else(|| crate::switch::flag_on("VICTORY_MESH_BIND").then_some(Stage::Constants));
        if let Some(stage) = stage {
            eprintln!(
                "hier bin ich: MESHBIND an=1 stufe={} art={}",
                stage as u8,
                stage.name()
            );
        }
        stage
    })
}

/// Whether a stage is asked for at all.
pub(crate) fn active() -> bool {
    stage().is_some()
}

/// Whether the title's descriptor tables are bound (`4` only).
pub(crate) fn tables(stage: Stage) -> bool {
    matches!(stage, Stage::All)
}

/// Whether the title's root CBVs are bound (`3` and up).
pub(crate) fn cbvs(stage: Stage) -> bool {
    matches!(stage, Stage::Roots | Stage::All)
}

/// Whether the title's root SRV at `index` is bound: the first one from
/// stage `2` on, every one from stage `3` on.
pub(crate) fn srvs(stage: Stage, index: usize) -> bool {
    match stage {
        Stage::Constants => false,
        Stage::FirstSrv => index == 0,
        Stage::Roots | Stage::All => true,
    }
}

/// Whether the title's root UAVs (past the host's own) are bound (`4` only).
pub(crate) fn uavs(stage: Stage) -> bool {
    matches!(stage, Stage::All)
}

/// A mesh draw that ended before its compute pass was bound: counted per
/// reason and said once per reason. Without it a stage can be set and its
/// line never appear - "no fallback draw bound anything" looks the same as
/// "the switch is off".
pub(crate) fn early(reason: &'static str) {
    if !active() {
        return;
    }
    static SEEN: Mutex<Option<Vec<(&'static str, u64)>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let list = seen.get_or_insert_with(Vec::new);
    match list.iter_mut().find(|(name, _)| *name == reason) {
        Some((_, count)) => *count += 1,
        None => {
            list.push((reason, 1));
            eprintln!("hier bin ich: MESHBIND vorzeitig={reason}");
        }
    }
}

/// Passes bound, descriptors bound, and descriptors the full set would have
/// bound beyond them. Printed (and reset) by [`tick`].
static PASSES: AtomicU64 = AtomicU64::new(0);
static DESCRIPTORS: AtomicU64 = AtomicU64::new(0);
static SAVED: AtomicU64 = AtomicU64::new(0);

/// One narrow compute pass: what it bound and what it left out.
pub(crate) fn note(descriptors: u64, saved: u64) {
    PASSES.fetch_add(1, Relaxed);
    DESCRIPTORS.fetch_add(descriptors, Relaxed);
    SAVED.fetch_add(saved, Relaxed);
}

/// The counter line, at most once per 10 s (`passes=<n> descriptors=<n>
/// saved=<n>` of the window that ends here). Called after every narrow pass.
pub(crate) fn tick() {
    if !active() {
        return;
    }
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let now = std::time::Instant::now();
        if let Some(before) = *last
            && now.duration_since(before).as_millis() < 10_000
        {
            return;
        }
        *last = Some(now);
    }
    let passes = PASSES.swap(0, Relaxed);
    let descriptors = DESCRIPTORS.swap(0, Relaxed);
    let saved = SAVED.swap(0, Relaxed);
    eprintln!("hier bin ich: mesh_bind: passes={passes} descriptors={descriptors} saved={saved}");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The selection is a pure function of the value: three inputs, three
    /// results, no environment and no state.
    #[test]
    fn the_value_picks_the_stage() {
        assert_eq!(parse(Some("1")), Some(Stage::Constants));
        assert_eq!(parse(Some("3")), Some(Stage::Roots));
        assert_eq!(parse(Some("4")), Some(Stage::All));
        assert_eq!(parse(Some(" 2 ")), Some(Stage::FirstSrv));
        assert_eq!(parse(Some("min")), Some(Stage::Constants));
        assert_eq!(parse(Some("on")), Some(Stage::Constants));
        assert_eq!(parse(Some("0")), None);
        assert_eq!(parse(Some("")), None);
        assert_eq!(parse(Some("5")), None);
        assert_eq!(parse(Some("heaps")), None);
        assert_eq!(parse(None), None);
    }

    /// Every stage keeps what the one below it took and adds to it.
    #[test]
    fn every_stage_adds_a_binding() {
        assert!(!tables(Stage::Constants));
        assert!(tables(Stage::All));
        assert!(!cbvs(Stage::FirstSrv));
        assert!(cbvs(Stage::Roots));
        assert!(!srvs(Stage::Constants, 0));
        assert!(srvs(Stage::FirstSrv, 0));
        assert!(!srvs(Stage::FirstSrv, 1));
        assert!(srvs(Stage::Roots, 1));
        assert!(!uavs(Stage::Roots));
        assert!(uavs(Stage::All));
    }

    /// The counter line adds up what the passes noted, and only while a stage
    /// is set; `tick` resets the window.
    #[test]
    fn the_counter_adds_up() {
        note(7, 3);
        note(5, 2);
        assert_eq!(PASSES.load(Relaxed), 2);
        assert_eq!(DESCRIPTORS.load(Relaxed), 12);
        assert_eq!(SAVED.load(Relaxed), 5);
        // Without a stage `tick` prints nothing and keeps the numbers.
        tick();
        assert_eq!(PASSES.load(Relaxed), 2);
    }
}
