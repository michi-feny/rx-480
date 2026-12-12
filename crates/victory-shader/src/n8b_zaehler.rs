//! N8-v2: what the title asks the translator for and what it gets, per program
//! kind, one line every 10 s. Default **OFF** (`VICTORY_SHADER_COUNT=1`, also
//! `on`/`true`/`yes`).
//!
//! [`crate::emit::translate`] hands every finished attempt here. The kind is
//! the stage of the translation that came out; a refused container is asked
//! for the program name it carries (`VS_`, `PS_`, `CS_`, `MS_`, `GS_` in its
//! printable runs) and stays `unbekannt` when it carries none. So
//! `angefragt = uebersetzt + abgelehnt` holds per kind for every program whose
//! name is found, and refusals of a nameless container are counted as
//! `art=unbekannt`.
//!
//! ```text
//! hier bin ich: SHADER angefragt=195 uebersetzt=195 abgelehnt=0 art=geom
//! ```
//!
//! The numbers are the ones of the last interval, not of the whole run: the
//! loading phase and the steady state of a run look nothing alike.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::HwStage;

/// The kinds a count is kept for, in the order the line lists them.
const ARTS: [&str; 6] = ["vertex", "pixel", "compute", "mesh", "geom", "unbekannt"];
/// Index the counts of a container or a stage nothing names go to.
const UNKNOWN: usize = 5;
/// How often the line goes out.
const PERIOD_MS: u64 = 10_000;

static ASKED: [AtomicU64; ARTS.len()] = [const { AtomicU64::new(0) }; ARTS.len()];
static TRANSLATED: [AtomicU64; ARTS.len()] = [const { AtomicU64::new(0) }; ARTS.len()];
static REFUSED: [AtomicU64; ARTS.len()] = [const { AtomicU64::new(0) }; ARTS.len()];

/// Whether the counter runs: `VICTORY_SHADER_COUNT=1` (`on`/`true`/`yes` too),
/// every other value leaves it off. One `OnceLock` load on the translation
/// path, nothing else while it is off.
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("VICTORY_SHADER_COUNT").is_some_and(|v| {
            let v = v.to_string_lossy();
            let v = v.trim();
            ["1", "on", "true", "yes"]
                .iter()
                .any(|on| v.eq_ignore_ascii_case(on))
        })
    })
}

/// One finished translation attempt for `container`; `stage` is the stage of
/// the translation that came out (`None` = refused).
pub fn done(container: &[u8], stage: Option<HwStage>) {
    if !on() {
        return;
    }
    let art = stage.map_or_else(|| art_of(container), art_of_stage);
    ASKED[art].fetch_add(1, Ordering::Relaxed);
    match stage {
        Some(_) => TRANSLATED[art].fetch_add(1, Ordering::Relaxed),
        None => REFUSED[art].fetch_add(1, Ordering::Relaxed),
    };
    tick();
}

/// The kind a translated stage is.
fn art_of_stage(stage: HwStage) -> usize {
    match stage {
        HwStage::Vs => 0,
        HwStage::Ps => 1,
        HwStage::Cs => 2,
        HwStage::Ms => 3,
        HwStage::Gs => 4,
        // Hull stages (LS/HS/ES) are parts of one program, not a kind of
        // their own: they are named as unknown rather than as geometry.
        HwStage::Ls | HwStage::Hs | HwStage::Es => UNKNOWN,
    }
}

/// The kind a container's program name says it is, `unbekannt` when its
/// printable runs carry no `VS_`/`PS_`/`CS_`/`MS_`/`GS_` word.
fn art_of(container: &[u8]) -> usize {
    const MARKS: [(&[u8; 2], usize); 5] =
        [(b"VS", 0), (b"PS", 1), (b"CS", 2), (b"MS", 3), (b"GS", 4)];
    for at in 0..container.len().saturating_sub(4) {
        // A word starts here, or it is the rest of another one.
        if at > 0 {
            let before = container[at - 1];
            if before.is_ascii_alphanumeric() || before == b'_' {
                continue;
            }
        }
        let rest = &container[at..];
        if rest[2] != b'_' || !(rest[3].is_ascii_alphanumeric() || rest[3] == b'_') {
            continue;
        }
        for (mark, art) in MARKS {
            if &rest[..2] == mark {
                return art;
            }
        }
    }
    UNKNOWN
}

/// The line once per interval; the counts start again afterwards.
fn tick() {
    static START: OnceLock<Instant> = OnceLock::new();
    static DUE: AtomicU64 = AtomicU64::new(0);
    let now = START.get_or_init(Instant::now).elapsed().as_millis() as u64;
    let due = DUE.load(Ordering::Relaxed);
    // One thread sets the next due time; the others go on translating.
    if now < due
        || DUE
            .compare_exchange(due, now + PERIOD_MS, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
    {
        return;
    }
    for (art, name) in ARTS.iter().enumerate() {
        let asked = ASKED[art].swap(0, Ordering::Relaxed);
        let translated = TRANSLATED[art].swap(0, Ordering::Relaxed);
        let refused = REFUSED[art].swap(0, Ordering::Relaxed);
        if asked == 0 && translated == 0 && refused == 0 {
            continue;
        }
        eprintln!(
            "hier bin ich: SHADER angefragt={asked} uebersetzt={translated} abgelehnt={refused} art={name}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{ARTS, art_of, art_of_stage};
    use crate::HwStage;

    /// A container's program name says which kind it is.
    #[test]
    fn the_name_names_the_kind() {
        assert_eq!(ARTS[art_of(b"\x00\x01DXBC junk GS_VoxelizeGeneric_1a2b\x00")], "geom");
        assert_eq!(ARTS[art_of(b"VS_Foliage_1a2b3c4d\x00")], "vertex");
        assert_eq!(ARTS[art_of(b"PS_Water\x00")], "pixel");
        assert_eq!(ARTS[art_of(b"CS_ScreenProbes\x00")], "compute");
        assert_eq!(ARTS[art_of(b"MS_Geometry\x00")], "mesh");
    }

    /// A container without a name is `unbekannt`, never guessed.
    #[test]
    fn no_name_is_unknown() {
        assert_eq!(ARTS[art_of(b"\x00\x00\x00\x00")], "unbekannt");
        assert_eq!(ARTS[art_of(b"ABCDEFG")], "unbekannt");
    }

    /// A translated stage is the kind it runs in; a hull stage is neither a
    /// vertex nor a geometry program.
    #[test]
    fn the_stage_names_the_kind() {
        assert_eq!(ARTS[art_of_stage(HwStage::Ps)], "pixel");
        assert_eq!(ARTS[art_of_stage(HwStage::Ms)], "mesh");
        assert_eq!(ARTS[art_of_stage(HwStage::Gs)], "geom");
        assert_eq!(ARTS[art_of_stage(HwStage::Es)], "unbekannt");
    }
}
