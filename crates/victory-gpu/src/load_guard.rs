//! N4/Lade-Waechter — `VICTORY_LOAD_GUARD=<n>` (Vorgabe **AUS**).
//!
//! Warum: der Titel kann im Ladezustand stehen bleiben und dabei **weiter**
//! praesentieren. `w134` zeigt 73.380 `PRESENT`-Zeilen in 23 Minuten, 18–27 fps
//! im Ladeschirm, und `PHASE … draws=0` — kein Weltframe, kein Ende, kein
//! Absturz. `w119` verliess denselben Zustand nach 37.210 Praesentationen von
//! selbst. Ohne Waechter kostet die Unterscheidung „langsam" / „haengt" einen
//! halben Tag oder eine Nacht (`w136`: sechs Stunden).
//!
//! Was hier gezaehlt wird: **Praesentationen ohne Weltframe**. Ein Weltframe ist
//! eine Praesentation, in deren Frame mindestens [`WORLD_DRAWS`] Draws und
//! Dispatches aufgezeichnet wurden (`w119`: 106–229 je Frame, Ladeschirm: 0).
//! Uebersteigt der Zaehler die Grenze `n`, endet der Prozess **sauber** mit
//! Rueckgabecode 3 und schreibt vorher seinen Zustand:
//!
//! ```text
//! hier bin ich: LADEWAECHTER aus praesentationen=<n> ohne-welt=<n> grenze=<n> welt-draws=100 …
//! hier bin ich: LADEWAECHTER draws-verlauf=[0 0 0 … 10 10] (je Praesentation, aeltestes zuerst)
//! hier bin ich: LADEWAECHTER phase N: hier bin ich: PHASE f=…
//! ```
//!
//! Kein `abort`, kein `panic`, kein `exit!`-Umweg: `std::process::exit(3)` nach
//! dem Bericht, damit die Wache des Hauptagenten den Rueckgabecode sieht.
//!
//! Ohne den Schalter laeuft keine Zeile davon: [`presented`] beginnt mit einem
//! Zweig auf [`limit`].
//!
//! **Nicht angeschlossen in diesem Baum:** das Arbeitsmass eines Frames
//! (`draw::presented_work` im Herkunftsbaum) gibt es hier nicht; [`presented`]
//! nimmt es als Wert entgegen. Die beiden Zeilen, die dort Speicher und
//! letzte Schritte nannten (`host::mem_state_line`, `host::trail_steps`), fehlen
//! hier ebenfalls und sind im Bericht als „-" vermerkt.

#![allow(dead_code)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Ein Frame zaehlt als Weltframe, wenn so viele Draws und Dispatches in ihm
/// aufgezeichnet wurden. `w119` (Welt): 106–229. `w134` (Ladeschirm): 0.
pub(crate) const WORLD_DRAWS: u64 = 100;

/// Die Vorgabe fuer die Grenze, wenn `VICTORY_LOAD_GUARD` ohne Wert gesetzt ist.
pub(crate) const DEFAULT_LIMIT: u64 = 60_000;

/// Praesentationen im Verlauf, die der Bericht zeigt.
const HISTORY: usize = 32;

/// `VICTORY_LOAD_GUARD=<n>`: `Some(n)` wenn gesetzt und nicht `0`/`aus`.
/// `1`/`on`/`true` heisst *an mit der Vorgabe* (60.000) — eine Grenze von einer
/// Praesentation wuerde jeden Lauf sofort beenden.
pub(crate) fn limit() -> Option<u64> {
    static LIMIT: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *LIMIT.get_or_init(|| {
        let raw = std::env::var("VICTORY_LOAD_GUARD").ok();
        let n = limit_value(raw.as_deref())?;
        eprintln!(
            "hier bin ich: LADEWAECHTER an=1 grenze={n} welt-draws={WORLD_DRAWS} (VICTORY_LOAD_GUARD, Rueckgabecode 3)"
        );
        Some(n)
    })
}

/// Ob der Waechter laeuft.
pub(crate) fn on() -> bool {
    limit().is_some()
}

/// Die Grenze aus dem Wert der Variablen — **rein**, damit sie ohne Umfeld
/// pruefbar ist. `None` heisst: aus.
pub(crate) fn limit_value(value: Option<&str>) -> Option<u64> {
    let raw = value?;
    let text = raw.trim().to_ascii_lowercase();
    if text.is_empty() || matches!(text.as_str(), "0" | "off" | "aus" | "nein" | "false" | "no") {
        return None;
    }
    if matches!(text.as_str(), "1" | "on" | "an" | "true" | "yes" | "ja") {
        return Some(DEFAULT_LIMIT);
    }
    match text.parse::<u64>() {
        Ok(0) | Err(_) => Some(DEFAULT_LIMIT),
        Ok(n) => Some(n),
    }
}

/// Praesentationen ohne Weltframe in Folge.
static WITHOUT: AtomicU64 = AtomicU64::new(0);
/// Praesentationen in diesem Lauf (fuer den Bericht).
static PRESENTED: AtomicU64 = AtomicU64::new(0);
/// Das Arbeitsmass der letzten Praesentation.
static LAST_WORK: AtomicU64 = AtomicU64::new(0);
/// Die letzten `draws` je Praesentation.
static DRAW_HISTORY: Mutex<Option<Vec<u64>>> = Mutex::new(None);

/// Eine Praesentation ist zu Ende, mit dem Arbeitsmass (`work_total`: die
/// aufgezeichnete Arbeit des Laufs **insgesamt**, wie sie der Zeichenweg
/// zaehlt). Zaehlt, und beendet den Prozess bei Ueberschreitung.
pub(crate) fn presented(work_total: u64) {
    let Some(limit) = limit() else { return };
    let before = LAST_WORK.swap(work_total, Ordering::Relaxed);
    let draws = work_total.saturating_sub(before);
    PRESENTED.fetch_add(1, Ordering::Relaxed);
    if let Some(history) = DRAW_HISTORY.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        if history.len() >= HISTORY {
            history.remove(0);
        }
        history.push(draws);
    }
    if draws >= WORLD_DRAWS {
        WITHOUT.store(0, Ordering::Relaxed);
        return;
    }
    let n = WITHOUT.fetch_add(1, Ordering::Relaxed) + 1;
    if n > limit {
        end(n, limit);
    }
}

/// Der Bericht, dann Rueckgabecode 3. `n` ist die Zahl der Praesentationen ohne
/// Weltframe, die die Grenze ueberschritt.
fn end(n: u64, limit: u64) -> ! {
    static ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if ONCE.swap(true, Ordering::Relaxed) {
        // A second thread that got here waits for the exit below instead of
        // writing the report twice.
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
    eprintln!(
        "hier bin ich: LADEWAECHTER aus praesentationen={} ohne-welt={n} grenze={limit} welt-draws={WORLD_DRAWS} \
         grund=kein-weltframe rueckgabe=3",
        PRESENTED.load(Ordering::Relaxed)
    );
    if let Some(history) = DRAW_HISTORY.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let list: Vec<String> = history.iter().map(u64::to_string).collect();
        eprintln!(
            "hier bin ich: LADEWAECHTER draws-verlauf=[{}] (je Praesentation, aeltestes zuerst)",
            list.join(" ")
        );
    }
    // The work is in the log; the exit code is what the watch reads.
    let _ = std::io::Write::flush(&mut std::io::stderr());
    std::process::exit(3);
}

/// Die Schalterzeile, wenn ein Lauf beginnt (damit ein abgebrochener Lauf sie
/// hat).
pub(crate) fn announce() {
    if on() {
        eprintln!(
            "hier bin ich: LADEWAECHTER stand praesentationen={} ohne-welt={} grenze={}",
            PRESENTED.load(Ordering::Relaxed),
            WITHOUT.load(Ordering::Relaxed),
            limit().unwrap_or(0)
        );
    }
}

/// Die Zaehlung: (Praesentationen, ohne Weltframe). Kostet nichts.
pub(crate) fn totals() -> (u64, u64) {
    (
        PRESENTED.load(Ordering::Relaxed),
        WITHOUT.load(Ordering::Relaxed),
    )
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_LIMIT, WORLD_DRAWS, limit, limit_value};

    /// The switch is off without the variable and falls back to 60,000 when it
    /// is set without a usable number.
    #[test]
    fn the_switch_is_off_by_default() {
        if std::env::var_os("VICTORY_LOAD_GUARD").is_none() {
            assert_eq!(limit(), None);
            assert!(!super::on());
        }
        assert_eq!(DEFAULT_LIMIT, 60_000);
        assert_eq!(WORLD_DRAWS, 100);
    }

    /// The value reader: off for `0`/`off`/empty, the default for `1`/`on`, the
    /// number itself otherwise (and the default for a number it cannot read).
    #[test]
    fn the_value_reader_is_pure() {
        assert_eq!(limit_value(None), None);
        for off in ["", " ", "0", "off", "aus", "nein", "false", "no"] {
            assert_eq!(limit_value(Some(off)), None, "{off:?}");
        }
        for on in ["1", "on", "an", "true", "yes", "ja", " 1 "] {
            assert_eq!(limit_value(Some(on)), Some(DEFAULT_LIMIT), "{on:?}");
        }
        assert_eq!(limit_value(Some("250")), Some(250));
        assert_eq!(limit_value(Some(" 250 ")), Some(250));
        assert_eq!(limit_value(Some("viele")), Some(DEFAULT_LIMIT));
    }
}
