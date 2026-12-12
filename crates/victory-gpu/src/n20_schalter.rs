//! N20: the switches this process really sees, and where each value comes
//! from — one line at start, default **OFF** (`VICTORY_SWITCH_REPORT=1`, also
//! `on`/`true`/`yes`).
//!
//! The launcher sets `VICTORY_*` values of its own and can contradict the code
//! (`CARD_ROOM_FOR_BUFFERS`, `RECOMP`, `RENDER_SCALE`); nobody could see what
//! was in force. The line names every `VICTORY_*` variable the process carries
//! and, for the live `skip.txt` list of `switch.rs`, the value that wins:
//!
//! ```text
//! hier bin ich: SCHALTER gesetzt=3 [VICTORY_BARY_COUNT=1@env VICTORY_PRECISE_BARRIERS=0@skip]
//! ```
//!
//! `@env` is the process' environment — whether the launcher or the shell put a
//! value there is not visible from inside the process, so it is not claimed.
//! `@skip` is an `@<name>=0|1` line of `skip.txt`, which wins over the
//! environment (`switch.rs`, `resolve_live`). The value reported is the one
//! that is in force, not the one that was written.
//!
//! **Why this got a second version (Nachtrag N20).** In the runs
//! `victory_simo_133628` and `victory_simo_150327` the line was missing with
//! "`VICTORY_SWITCH_REPORT=1` in the ExtraEnv". The cause was not the gate and
//! not the timing: `run.log:122` of 133628 carries the `fps-wave defaults` line
//! of `switch::log_startup_defaults`, which runs *one line before* this one, so
//! stderr was live at that moment; and none of the launcher's settings files
//! (`settings.json`, `.vor-audit`, `.vor-v034`, `.bak-0812`) ever carried the
//! variable — the run's ExtraEnv held 7 (resp. 8) other switches, this one was
//! not among them. The gate was right, the switch was simply not set.
//!
//! Two things follow, and both are here:
//!
//! * the check is fault tolerant about the free-text ExtraEnv field
//!   (`switch::flag_on_loose`: a stray space or quote in the name or the value
//!   no longer switches the counter off silently);
//! * the line also goes out when one of the other two counters of this package
//!   is on (`VICTORY_SHADER_COUNT`, `VICTORY_BARY_COUNT`) — a run that wants
//!   numbers wants the switch list too, and that is exactly the run in which
//!   the line was missing. A run with none of the three switches stays silent.

use std::sync::Mutex;
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};

/// How many lines went out (at most one a run; the test reads it).
static PRINTED: AtomicU64 = AtomicU64::new(0);
/// The line as written, kept for the test (one small string a run).
static LAST: Mutex<Option<String>> = Mutex::new(None);

/// The one line, at the first host device (the same moment the fps-wave
/// defaults are logged). One `Once` for the whole run.
pub(crate) fn report() {
    // Erst fragen, dann einmalig schreiben: ein `Once`, das bei ausgeschalteten
    // Schaltern verbraucht wird, verschluckt die Zeile in einem spaeteren
    // Aufruf (im Test: erst `report()`, dann der Schalter).
    if PRINTED.load(Ordering::Relaxed) > 0 {
        return;
    }
    let Some(line) = report_line() else {
        return;
    };
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        eprintln!("{line}");
        PRINTED.fetch_add(1, Ordering::Relaxed);
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(line);
    });
}

/// The line this process' switches make; `None` while no switch of this
/// package asks for numbers (`VICTORY_SWITCH_REPORT`, or one of the two
/// counters that want the list anyway).
fn report_line() -> Option<String> {
    let asked = crate::switch::flag_on_loose("VICTORY_SWITCH_REPORT");
    let counting = crate::switch::flag_on_loose("VICTORY_SHADER_COUNT")
        || crate::switch::flag_on_loose("VICTORY_BARY_COUNT");
    if !asked && !counting {
        return None;
    }
    let (count, list) = crate::switch::set_switch_report();
    Some(format!("hier bin ich: SCHALTER gesetzt={count} [{list}]"))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    /// N20/Nachtrag: with the switch set, the line exists, names the switch as
    /// `@env`, and is written **exactly once** — the run's evidence is the
    /// written line, not the function's existence.
    #[test]
    fn the_line_is_written_once_when_the_switch_is_set() {
        // SAFETY: a name no other test of this crate reads.
        unsafe { std::env::set_var("VICTORY_SWITCH_REPORT", "1") };
        let line = super::report_line().expect("the switch is set");
        assert!(line.starts_with("hier bin ich: SCHALTER gesetzt="), "{line}");
        assert!(line.contains("VICTORY_SWITCH_REPORT=1@env"), "{line}");

        super::report();
        super::report();
        assert_eq!(
            super::PRINTED.load(Ordering::Relaxed),
            1,
            "the line must be written exactly once"
        );
        let written = super::LAST
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or_default();
        assert!(written.contains("SCHALTER gesetzt="), "{written}");
        assert!(written.contains("VICTORY_SWITCH_REPORT=1@env"), "{written}");

        // SAFETY: as above, and the name is gone again.
        unsafe { std::env::remove_var("VICTORY_SWITCH_REPORT") };
    }

    /// N20: a name nothing sets is off (the gate itself never turns a line on).
    #[test]
    fn the_switch_stays_off_by_default() {
        assert!(!crate::switch::flag_on_loose("VICTORY_SWITCH_REPORT_UNSET_TEST_NAME"));
        assert!(!crate::switch::flag_on_loose(
            "VICTORY_SHADER_COUNT_UNSET_TEST_NAME"
        ));
    }
}
