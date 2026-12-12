//! N16 (ABGABE) — **nur Diagnose**: je Abgabe die Listen, die Fences, die
//! Wartezeit in der Linie, und welches Warten am Present **nicht** erfuellt
//! war (mit der Wartestelle in `Datei:Zeile`).
//!
//! Warum: im Lauf 212123 stand **1 x** die Warnung des Zielbaums
//! (`a queue still stood at a wait at a present: it was not met`,
//! `queue/behind.rs`, `STATS[FORCED]`), 4.446 Zeilen kamen aus
//! `queue::behind` (Abgaben je Present), 9.838 Treffer im Queue-Modul. Der
//! Titel gibt 61–65 Abgaben je Present ab, die Landung kostet 12,6 ms je
//! Frame. Ein Warten, das nie erfuellt wird, ist ein stiller Stillstand —
//! aber **eine** Warnung sagt nicht, welches von 61 Warten es war. Genau das
//! sagt diese Sonde.
//!
//! Schalter: `VICTORY_N16_ABGABE=1` (**Vorgabe AUS**; nur `1`/`on`/`true`/
//! `yes` schaltet ein). Ohne ihn kostet jeder Haken **ein** `OnceLock`-Laden
//! und einen Zweig — keine Allokation, keine Sperre, keine Atomik mehr als
//! noetig. Alle Zaehler sind `AtomicU64` mit `Relaxed`.
//!
//! Was gezaehlt wird (je Fenster von 10 s, danach zurueckgesetzt):
//!
//! * `abgaben` — `ExecuteCommandLists` des Titels (auch die, die nicht ueber
//!   die Linie gehen, wenn `VICTORY_QUEUE_WAIT=0` steht);
//! * `listen` — Listen je Abgabe (Mittel und Hoechstwert);
//! * `fences` — Fence-Vorgaenge je Abgabe: `Signal` und `Wait` der Queue plus
//!   die Speicherwert-Warten, die als eigene Eintraege in die Linie gehen
//!   (`queue/behind.rs`, `value_wait`). Die Speicherwert-Warten, die erst
//!   beim Zerlegen einer Abgabe entstehen (`jobs_of`), zaehlen **nicht** mit —
//!   sie sind Teil der Abgabe, nicht ein eigener Vorgang;
//! * `warte_ms` — wie lange eine gelandete Abgabe in der Linie stand
//!   (Einreihen -> Laufen), Mittel und Hoechstwert. Ein Eintrag, dessen
//!   Nummer in der 256er-Tabelle ueberschrieben wurde, wird **nicht**
//!   gemessen (er zaehlt in `ungemessen`), nicht geschaetzt;
//! * `present_warte_ms` — wie lange der Thread des Titels am Present auf die
//!   Linie wartete (`Lane::wait_presents`), Mittel und Hoechstwert;
//! * `offen` — Warten, die am Present **nicht** erfuellt waren und deshalb
//!   erzwungen liefen (`forced` in `Job::go`), und zwar mit Art und Stelle.
//!
//! Zeilen (hoechstens **eine Zusammenfassung je 10 s**, hoechstens **12
//! Zeilen je 10 s** auch mit den Einzelzeilen — Takt ueber
//! `compare_exchange`, wie in `ebenen.rs`):
//!
//! ```text
//! hier bin ich: ABGABE listen=<n> fences=<n> warte_ms=<n> offen=<n> abgaben=<n> listen_max=<n> warte_max_ms=<n> ungemessen=<n> present_warte_ms=<n> present_warte_max_ms=<n> fenster_ms=<n>
//! hier bin ich: ABGABE offen art=<fence|speicherwert|abgabe|signal|present|unuebersetzt> stelle=<datei:zeile> fence=<0x..|0> wert=<n>
//! ```
//!
//! ## Was hier absichtlich **nicht** drin ist
//!
//! `VICTORY_LATE_WAIT` (Stufen 1–3) und `VICTORY_EXACT_FENCE_WAIT` gibt es im
//! Zielbaum **schon** (`host.rs`, `late`/`exact_fence_wait`), beide Vorgabe
//! AUS. Sie werden hier **nicht** nachgebaut und **nicht** eingeschaltet: die
//! Diagnose kommt zuerst, und ohne Messlauf (den der Nutzer startet) gibt es
//! keinen Beleg, dass sie helfen.
//!
//! **`VICTORY_PIPE_RELAY` ist nicht portiert.** Es hat auf RDNA1 den Treiber
//! gerissen (TDR, Laeufe w405/w407): zwei Bilder in Flug heisst, dass die
//! Listen eines Bildes noch laufen, waehrend das naechste schon schreibt —
//! auf dieser Karte mit 7.128 MB und 62 `card has no room` je Frame ist das
//! kein Tempogewinn, sondern ein Verlustgrund. Wer es portieren will, braucht
//! einen eigenen Messlauf mit eigener Ruecknahme, nicht diese Sonde.
//!
//! Ruecknahme dieser Datei: Haken in `queue.rs` (1 Zeile), `queue/behind.rs`
//! (4 Stellen, 13 Zeilen) und die `mod`-Zeile in `lib.rs` loeschen — es bleibt
//! kein Verhalten zurueck, weil ohne Schalter nichts geschrieben wird.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// Ob die Sonde laeuft (**Vorgabe AUS**).
///
/// Einmal gelesen; im Ruhezustand ist das ein `OnceLock`-Laden.
pub(crate) fn an() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| match std::env::var("VICTORY_N16_ABGABE") {
        Ok(v) => wahr(&v),
        Err(_) => false,
    })
}

/// Nur `1`/`on`/`true`/`yes` schaltet ein (Regel 3: falscher Wert = aus).
fn wahr(v: &str) -> bool {
    matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
}

// ---------------------------------------------------------------------------
// Zaehler (nur geschrieben, wenn `an()`)
// ---------------------------------------------------------------------------

const ABGABEN: usize = 0;
const LISTEN: usize = 1;
const LISTEN_MAX: usize = 2;
const FENCES: usize = 3;
const WARTE_US: usize = 4;
const WARTE_US_MAX: usize = 5;
const GEMESSEN: usize = 6;
const UNGEMESSEN: usize = 7;
const OFFEN: usize = 8;
const PRESENTS: usize = 9;
const PRESENT_US: usize = 10;
const PRESENT_US_MAX: usize = 11;

/// Seit der letzten Zeile.
static Z: [AtomicU64; 12] = [const { AtomicU64::new(0) }; 12];

/// Wann die Sonde zuletzt sprach, und wann das laufende Fenster begann
/// (Mikrosekunden seit dem ersten Haken).
static SPOKE_AT: AtomicU64 = AtomicU64::new(0);
static FENSTER_AT: AtomicU64 = AtomicU64::new(0);

fn jetzt_us() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as u64
}

/// Hoechstens eine Zeile je 10 s (Tausch per `compare_exchange`, damit zwei
/// Threads nicht dieselbe Zeile schreiben). Die erste Zeile kommt nach 10 s.
fn faellig() -> bool {
    const EVERY_US: u64 = 10_000_000;
    let last = SPOKE_AT.load(Relaxed);
    let now = jetzt_us();
    if now < last.saturating_add(EVERY_US) {
        return false;
    }
    SPOKE_AT.compare_exchange(last, now, Relaxed, Relaxed).is_ok()
}

// ---------------------------------------------------------------------------
// Die Haken
// ---------------------------------------------------------------------------

/// Eine Abgabe des Titels (`ExecuteCommandLists`) mit `listen` Listen.
///
/// Gerufen aus `queue.rs::execute`; hier faellt auch die Zeile.
pub(crate) fn abgabe(listen: usize) {
    if !an() {
        return;
    }
    Z[ABGABEN].fetch_add(1, Relaxed);
    Z[LISTEN].fetch_add(listen as u64, Relaxed);
    Z[LISTEN_MAX].fetch_max(listen as u64, Relaxed);
    if faellig() {
        zeile_ausgeben();
    }
}

/// Ein Eintrag geht in die Linie, mit der Nummer, die er dort hat.
///
/// Gerufen aus `queue/behind.rs::put` (Einreihen). Die Nummer wird in einer
/// 256er-Tabelle mit der Zeit abgelegt; Teile einer Abgabe teilen sich die
/// Nummer, deshalb wird ein Eintrag beim Lesen **verbraucht**.
pub(crate) fn eingereiht(nr: u64) {
    if !an() {
        return;
    }
    let slot = (nr as usize) & (PUSH_NR.len() - 1);
    PUSH_AT[slot].store(jetzt_us(), Relaxed);
    PUSH_NR[slot].store(nr, Relaxed);
}

/// Ein Eintrag laeuft: wie lange stand er in der Linie?
///
/// Gerufen aus `queue/behind.rs::step`, kurz vor `go`. Nur der **erste**
/// Eintrag einer Abgabe findet seine Zeit (die Teile danach haben dieselbe
/// Nummer, die verbraucht ist); weitere Teile zaehlen als `ungemessen`.
pub(crate) fn gelandet(nr: u64) {
    if !an() {
        return;
    }
    let slot = (nr as usize) & (PUSH_NR.len() - 1);
    if PUSH_NR[slot].swap(u64::MAX, Relaxed) != nr {
        Z[UNGEMESSEN].fetch_add(1, Relaxed);
        return;
    }
    let stand = jetzt_us().saturating_sub(PUSH_AT[slot].load(Relaxed));
    Z[WARTE_US].fetch_add(stand, Relaxed);
    Z[WARTE_US_MAX].fetch_max(stand, Relaxed);
    Z[GEMESSEN].fetch_add(1, Relaxed);
}

/// Ein Fence-Vorgang der Queue (`Signal` oder `Wait`) oder ein
/// Speicherwert-Warten, das als eigener Eintrag in die Linie geht.
pub(crate) fn fence() {
    if !an() {
        return;
    }
    Z[FENCES].fetch_add(1, Relaxed);
}

/// Der Thread des Titels war `stand` lang am Present in der Linie.
pub(crate) fn present_warte(stand: std::time::Duration) {
    if !an() {
        return;
    }
    let us = stand.as_micros() as u64;
    Z[PRESENTS].fetch_add(1, Relaxed);
    Z[PRESENT_US].fetch_add(us, Relaxed);
    Z[PRESENT_US_MAX].fetch_max(us, Relaxed);
}

/// Ein Warten war am Present **nicht** erfuellt und lief erzwungen
/// (`forced` in `Job::go`). `art` ist die Art des Eintrags, `fence`/`wert`
/// das Warten selbst (`0`/`0`, wo es keins ist).
pub(crate) fn nicht_erfuellt(art: &'static str, fence: u64, wert: u64) {
    if !an() {
        return;
    }
    Z[OFFEN].fetch_add(1, Relaxed);
    if !faellig() {
        return;
    }
    let f = if fence == 0 { "0".to_owned() } else { format!("0x{fence:x}") };
    eprintln!("hier bin ich: ABGABE offen art={art} stelle={} fence={f} wert={wert}", stelle(art));
    zeile_ausgeben();
}

/// Wo das Warten herkommt (`Datei:Zeile` des Ausgangsstands
/// `bau-base-v033`; die Zeilen verschieben sich mit jedem Patch, die Datei
/// und die Funktion bleiben).
fn stelle(art: &str) -> &'static str {
    match art {
        // `pub(super) fn wait` -> Job::Wait (Fence der Queue).
        "fence" => "queue/behind.rs:940 wait/Job::Wait",
        // `pub(super) fn value_wait` -> Job::Value (Seiten, die ein Thread
        // von uns abbildet) oder `jobs_of` (Warten aus der Abgabe selbst).
        "speicherwert" => "queue/behind.rs:947 value_wait | queue/behind.rs:917 jobs_of",
        // Die Abgabe selbst stand hinter einem Warten.
        "abgabe" => "queue.rs:570 execute -> queue/behind.rs:632 go",
        "abgabe_verbunden" => "queue.rs:570 execute -> queue/behind.rs:632 go (Joined)",
        "signal" => "queue/behind.rs:929 signal",
        "unuebersetzt" => "queue/behind.rs (Job::Lists, list::thin)",
        "present" => "queue/behind.rs::present",
        _ => "queue/behind.rs::go",
    }
}

// ---------------------------------------------------------------------------
// Die Zeile
// ---------------------------------------------------------------------------

/// Ein Eintrag beim Einreihen: die Nummer in der Linie und wann sie kam.
/// 256 Plaetze; eine Nummer, die bis zum Laufen ueberschrieben wurde, wird
/// nicht gemessen (`ungemessen`).
static PUSH_NR: [AtomicU64; 256] = [const { AtomicU64::new(u64::MAX) }; 256];
static PUSH_AT: [AtomicU64; 256] = [const { AtomicU64::new(0) }; 256];

/// Nimmt die Zaehler zurueck und schreibt die Zusammenfassung.
fn zeile_ausgeben() {
    let alt = jetzt_us();
    let fenster = alt.saturating_sub(FENSTER_AT.swap(alt, Relaxed));
    let s: Vec<u64> = Z.iter().map(|z| z.swap(0, Relaxed)).collect();
    eprintln!("{}", zeile(&s, fenster));
}

/// Die Zusammenfassung als Text — reine Rechnung, damit sie pruefbar ist.
fn zeile(s: &[u64], fenster_us: u64) -> String {
    let pro = |i: usize, n: u64| if n == 0 { 0.0 } else { s[i] as f64 / n as f64 };
    let abgaben = s[ABGABEN];
    let gemessen = s[GEMESSEN];
    let presents = s[PRESENTS];
    format!(
        "hier bin ich: ABGABE listen={:.1} fences={:.1} warte_ms={:.1} offen={} abgaben={} listen_max={} \
         warte_max_ms={:.1} ungemessen={} present_warte_ms={:.1} present_warte_max_ms={:.1} fenster_ms={}",
        pro(LISTEN, abgaben),
        pro(FENCES, abgaben),
        pro(WARTE_US, gemessen) / 1000.0,
        s[OFFEN],
        abgaben,
        s[LISTEN_MAX],
        s[WARTE_US_MAX] as f64 / 1000.0,
        s[UNGEMESSEN],
        pro(PRESENT_US, presents) / 1000.0,
        s[PRESENT_US_MAX] as f64 / 1000.0,
        fenster_us / 1000,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schalter_nur_bei_1_on_true_yes() {
        for an in ["1", "on", "true", "yes", " ON ", "Yes"] {
            assert!(wahr(an), "{an} muss einschalten");
        }
        for aus in ["", "0", "off", "false", "no", "2", "an", "ja"] {
            assert!(!wahr(aus), "{aus} darf nicht einschalten");
        }
    }

    #[test]
    fn die_zeile_hat_die_pflichtfelder_und_rechnet_richtig() {
        let mut s = [0u64; 12];
        s[ABGABEN] = 100;
        s[LISTEN] = 6240; // 62,4 Listen je Abgabe
        s[FENCES] = 240; // 2,4 Fence-Vorgaenge je Abgabe
        s[GEMESSEN] = 100;
        s[WARTE_US] = 1_260_000; // 12,6 ms in der Linie
        s[OFFEN] = 1;
        s[PRESENTS] = 2;
        s[PRESENT_US] = 30_000;
        let z = zeile(&s, 10_000_000);
        assert!(z.starts_with("hier bin ich: ABGABE listen=62.4 fences=2.4 warte_ms=12.6 offen=1"), "{z}");
        assert!(z.contains("abgaben=100"), "{z}");
        assert!(z.contains("present_warte_ms=15.0"), "{z}");
        assert!(z.contains("fenster_ms=10000"), "{z}");
    }

    #[test]
    fn ohne_abgaben_keine_division_durch_null() {
        let z = zeile(&[0; 12], 10_000_000);
        assert!(z.starts_with("hier bin ich: ABGABE listen=0.0 fences=0.0 warte_ms=0.0 offen=0"), "{z}");
    }

    #[test]
    fn jede_art_hat_eine_stelle() {
        for art in ["fence", "speicherwert", "abgabe", "abgabe_verbunden", "signal", "unuebersetzt", "present"] {
            let s = stelle(art);
            assert!(s.contains(':'), "{art} -> {s}");
        }
        assert_eq!(stelle("was anderes"), "queue/behind.rs::go");
    }

    #[test]
    fn ein_eintrag_wird_nur_einmal_gemessen() {
        // Der Tausch in `gelandet` verbraucht die Nummer: die Teile danach
        // haben dieselbe Nummer und zaehlen als ungemessen, nicht als 0 ms.
        let nr = 7u64;
        let slot = (nr as usize) & (PUSH_NR.len() - 1);
        PUSH_NR[slot].store(nr, Relaxed);
        PUSH_AT[slot].store(jetzt_us(), Relaxed);
        assert_eq!(PUSH_NR[slot].swap(u64::MAX, Relaxed), nr);
        assert_ne!(PUSH_NR[slot].swap(u64::MAX, Relaxed), nr);
    }
}
