//! N4/Live-Datei — `VICTORY_LIVE_FILE=<pfad>` (Vorgabe **AUS**: ohne die
//! Variable wird keine Datei angefasst).
//!
//! Eine schlichte `schluessel=wert`-Textdatei, hoechstens einmal je Sekunde
//! gelesen, und nur wenn sich `mtime` oder Groesse geaendert haben. Damit laesst
//! sich ein Schalter in einem **laufenden** Titel probieren, statt fuer jede
//! Probe 15–20 Minuten Ladezeit zu zahlen.
//!
//! Hier stehen **nur Laufzeit-Schalter**. Ein Schalter, der den Schluessel des
//! Shader-Caches aendert, gehoert nicht in diese Datei: der braucht einen
//! Neustart, und eine Live-Aenderung saehe nur so aus, als haette sie gewirkt.
//!
//! ```text
//! # Kommentar
//! lists_per_submission=1
//! %>
//! ```
//!
//! Jede uebernommene Aenderung schreibt **eine** Zeile, damit ein Log sagt,
//! unter welchen Einstellungen ein Frame aufgezeichnet wurde:
//!
//! ```text
//! hier bin ich: L1 live-datei <pfad> (nur laufzeit-schalter)
//! hier bin ich: L1 uebernommen lists_per_submission=1
//! hier bin ich: L1 ungueltig <name>=<wert> (bleibt)
//! ```
//!
//! **Vorgabe AUS heisst: `on()` ist falsch, [`poll`] liest nichts, [`wert`] gibt
//! `None`.** Erst `VICTORY_LIVE_FILE=<pfad>` schaltet den Leser ein — ein
//! ausdruecklicher Wunsch, keine stille Aenderung.
//!
//! **Nicht angeschlossen in diesem Baum:** die N4-Schalter werden je Prozess
//! **einmal** gelesen (ein `OnceLock`, damit der Zeichenweg nicht bei jedem
//! Aufruf die Umgebung abfragt). Ein Live-Wert kann sie deshalb nicht mehr
//! bewegen; das waere eine Luege im Log. Der Leser ist fertig, der Anschluss
//! braucht je Schalter eine zweite, atomare Abfrage — der naechste Schritt.

#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime};

/// Wie oft hoechstens gelesen wird.
const JEDE: Duration = Duration::from_secs(1);

/// Der Pfad aus `VICTORY_LIVE_FILE`, oder `None` (Vorgabe AUS).
pub(crate) fn path() -> Option<PathBuf> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| {
        let raw = std::env::var_os("VICTORY_LIVE_FILE")?;
        if raw.is_empty() || raw == "0" {
            return None;
        }
        let path = PathBuf::from(raw);
        eprintln!(
            "hier bin ich: L1 live-datei {} (nur laufzeit-schalter)",
            path.display()
        );
        Some(path)
    })
    .clone()
}

/// Ob der Leser laeuft.
pub(crate) fn on() -> bool {
    path().is_some()
}

/// Der Stand der Datei: was zuletzt gelesen wurde, und wann.
pub(crate) struct Stand {
    last_check: Option<Instant>,
    last_stamp: Option<(SystemTime, u64)>,
    werte: Vec<(String, String)>,
}

static STAND: Mutex<Option<Stand>> = Mutex::new(None);
/// Wird bei jeder uebernommenen Aenderung erhoeht; wer eine Einstellung
/// zwischenspeichert, merkt sich die Generation, fuer die er sie gelesen hat.
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// Die Generation der zuletzt uebernommenen Aenderung (0: noch keine).
pub(crate) fn generation() -> u32 {
    GENERATION.load(Relaxed)
}

/// Liest die Datei, hoechstens einmal je Sekunde, und nur bei geaendertem
/// `mtime`/Groesse. Ohne `VICTORY_LIVE_FILE` kostet der Ruf einen
/// `OnceLock`-Blick.
pub(crate) fn poll() {
    let Some(path) = path() else { return };
    let Ok(mut stand) = STAND.try_lock() else { return };
    let stand = stand.get_or_insert_with(|| Stand {
        last_check: None,
        last_stamp: None,
        werte: Vec::new(),
    });
    let now = Instant::now();
    if stand.last_check.is_some_and(|t| now.duration_since(t) < JEDE) {
        return;
    }
    stand.last_check = Some(now);
    let Ok(meta) = std::fs::metadata(&path) else {
        return;
    };
    let Ok(mtime) = meta.modified() else {
        return;
    };
    let stamp = (mtime, meta.len());
    if stand.last_stamp == Some(stamp) {
        return;
    }
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    stand.last_stamp = Some(stamp);
    uebernehmen(stand, &text);
}

/// Der Wert eines Schluessels, wie ihn die Datei zuletzt nannte (`None`: die
/// Datei sagt nichts — der Aufrufer behaelt seine Vorgabe).
pub(crate) fn wert(key: &str) -> Option<String> {
    if !on() {
        return None;
    }
    poll();
    let stand = STAND.lock().unwrap_or_else(|e| e.into_inner());
    stand
        .as_ref()?
        .werte
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
}

/// Ein Schalterwert der Datei als `0|1`, wenn sie ihn nennt.
pub(crate) fn flag(key: &str) -> Option<bool> {
    parse_bool(&wert(key)?)
}

/// Uebernimmt `schluessel=wert`-Zeilen. Unbekannte Schluessel werden
/// uebergangen; ein unbrauchbarer Wert wird gemeldet und laesst den alten
/// stehen. Gibt die uebernommenen Aenderungen zurueck (fuer den Test).
pub(crate) fn uebernehmen(stand: &mut Stand, text: &str) -> Vec<String> {
    let mut applied: Vec<String> = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        if key.is_empty()
            || !key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            eprintln!("hier bin ich: L1 ungueltig {key}={} (bleibt)", v.trim());
            continue;
        }
        let value = v.trim();
        if value.is_empty() || value.len() > 64 {
            eprintln!("hier bin ich: L1 ungueltig {key}={value} (bleibt)");
            continue;
        }
        match stand.werte.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) if slot.1 == value => {}
            Some(slot) => {
                slot.1 = value.to_owned();
                applied.push(format!("{key}={value}"));
            }
            None => {
                stand.werte.push((key.clone(), value.to_owned()));
                applied.push(format!("{key}={value}"));
            }
        }
    }
    if !applied.is_empty() {
        GENERATION.fetch_add(1, Relaxed);
        eprintln!("hier bin ich: L1 uebernommen {}", applied.join(" "));
    }
    applied
}

/// `1`/`on`/`true`/`yes` und `0`/`off`/`false`/`no`, sonst `None`. **Rein**,
/// damit ein Test sie ohne Umfeld fragen kann.
pub(crate) fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Stand, parse_bool, uebernehmen};

    fn leer() -> Stand {
        Stand {
            last_check: None,
            last_stamp: None,
            werte: Vec::new(),
        }
    }

    /// Booleans lesen beide Richtungen, alles andere ist unbrauchbar.
    #[test]
    fn booleans_parse_both_ways() {
        assert_eq!(parse_bool("1"), Some(true));
        assert_eq!(parse_bool(" off "), Some(false));
        assert_eq!(parse_bool("ja"), None);
        assert_eq!(parse_bool("maybe"), None);
    }

    /// Ohne `VICTORY_LIVE_FILE` ist der Leser aus und die Abfrage sagt nichts.
    #[test]
    fn without_the_switch_nothing_is_read() {
        if std::env::var_os("VICTORY_LIVE_FILE").is_some() {
            eprintln!("skipping: VICTORY_LIVE_FILE is set in this shell");
            return;
        }
        assert!(!super::on());
        super::poll();
        assert_eq!(super::wert("lists_per_submission"), None);
        assert_eq!(super::flag("lists_per_submission"), None);
        assert_eq!(super::path(), None);
    }

    /// Kommentare und Leerzeilen zaehlen nicht; eine Aenderung wird einmal
    /// uebernommen, ein gleicher Wert kein zweites Mal.
    #[test]
    fn a_change_is_applied_once() {
        let mut stand = leer();
        let text = "# ein Kommentar\n\nlists_per_submission=1   # dahinter\n%\n";
        assert_eq!(uebernehmen(&mut stand, text), vec!["lists_per_submission=1".to_owned()]);
        assert_eq!(stand.werte, vec![("lists_per_submission".to_owned(), "1".to_owned())]);
        // Dieselbe Datei noch einmal: nichts ist neu.
        assert!(uebernehmen(&mut stand, text).is_empty());
        // Ein anderer Wert: eine Aenderung.
        assert_eq!(
            uebernehmen(&mut stand, "lists_per_submission=2\n"),
            vec!["lists_per_submission=2".to_owned()]
        );
        assert_eq!(stand.werte[0].1, "2");
    }

    /// Ein unbrauchbarer Wert laesst den alten stehen.
    #[test]
    fn a_bad_value_keeps_the_old_one() {
        let mut stand = leer();
        uebernehmen(&mut stand, "lists_per_submission=1\n");
        assert!(uebernehmen(&mut stand, "lists_per_submission=\n").is_empty());
        assert!(uebernehmen(&mut stand, "=1\n").is_empty());
        assert!(uebernehmen(&mut stand, "kein gleichheitszeichen\n").is_empty());
        assert!(uebernehmen(&mut stand, "liste$=1\n").is_empty());
        assert_eq!(stand.werte, vec![("lists_per_submission".to_owned(), "1".to_owned())]);
    }
}
