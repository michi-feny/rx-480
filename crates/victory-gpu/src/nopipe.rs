//! N8 (a) — **warum** fehlt die Host-Pipeline, und **welches Feld** hat die
//! Ablehnung verursacht.
//!
//! Uebertragen aus `bau-neu26/crates/victory-gpu/src/nopipe.rs` (F185/F186),
//! angepasst an diesen Baum: hier gibt es weder `pipeline::stage_of` noch
//! `pipeline::library_counts_now`; die Zaehlung haengt deshalb an den drei
//! Stellen, die es hier **gibt**:
//!
//! * [`miss`] — ein Draw oder Dispatch ohne Host-Pipeline. Gerufen aus
//!   `pipeline::note_real_drop` (`pipeline.rs:531`), das jeder der elf
//!   Abbruchwege der Zeichenkette aufruft (`draw.rs:4363`, `:4385`, `:4904`,
//!   `:4951`, `:5741`, `:5869`, `:6060`). Der Haken liegt damit **einmal je
//!   wirklich verlorenem Draw**, nicht je Abfrage.
//! * [`refused`] — eine **Ablehnung** beim Bau: `pipeline::host::refuse`
//!   (`pipeline/host.rs:483`), die eine Stelle, an der eine Pipeline
//!   verweigert wird, samt ihren Aufrufern.
//! * `feld` — das Feld, das die Sonde in [`crate::psodeser`] als Ursache
//!   einer `E_INVALIDARG`-Ablehnung von `CreateGraphicsPipelineState` benannt
//!   hat (`pipeline/host.rs:1523`).
//!
//! # Was dieses Paket **nicht** mitbringt
//!
//! `pipeline/bremse.rs` (`VICTORY_PSO_BUDGET`), `pipeline/hang.rs` und
//! `pso_fix.rs` bleiben draussen: v0.3.4 deckelt den Bau selbst
//! (`LASTING_PIPEWAIT`, `NONLASTING_WAIT_MS`, siehe `n15_pipebau.rs`) und
//! korrigiert abgelehnte Beschreibungen in `n12a_fix` unter demselben Schalter
//! `VICTORY_PSO_FIX`. Ein zweiter Deckel und ein zweiter Fixsatz waeren eine
//! Verhaltensaenderung. Die Klasse `bremse` hier zaehlt deshalb die Wartenden,
//! die der Rahmen ohnehin fuehrt (`make::waiting()`).
//!
//! Vorgabe **AUS**. Ohne die Schalter ist jeder Haken ein `OnceLock`-Load und
//! ein `bool`-Test — dieselben Zeilen, dieselben Werte, derselbe Takt wie
//! vorher. Keine Sperre, kein Warten, kein Stempel im Zeichenweg; die Zeile
//! schreibt der Thread, der gerade ablehnt beziehungsweise fallenlaesst.
//!
//! ## Die Zeile, die man im Log liest (`VICTORY_NOPIPEWHY=1`)
//!
//! ```text
//! pso: abgelehnt=<n> grund=<…> prog=<hash> feld=<…>
//! ```
//!
//! hoechstens einmal je 10 s, und nur wenn sich die Zahl bewegt hat.
//!
//! * `abgelehnt` — Draws und Dispatches seit dem Start, die keine Host-Pipeline
//!   fanden ([`miss`]), **plus** die Verweigerungen beim Bau ([`refused`]);
//! * `grund` — die Klasse mit den meisten Faellen: `kein-handle` (kein
//!   Pipeline-Handle gesetzt), `bremse` (ein Bau wartete,
//!   `make::waiting()` > 0), `lib-leer` (die
//!   Bibliothek hat gebaut, aber nie etwas geladen, `library::LOADED == 0`),
//!   `uebersetzung` (mindestens ein Shader des Programms uebersetzt nicht),
//!   `bau-abgelehnt` (`CreateGraphicsPipelineState`/`refuse` hat verweigert),
//!   `wird-gemacht` (noch nicht entschieden);
//! * `prog` — der Programm-Hash (die ersten 16 Hexziffern ueber die
//!   Shader-Hashes eines Programms, wie `make::Pending::key` sie bildet) mit
//!   den meisten Faellen, `0` wenn keiner gezaehlt wurde;
//! * `feld` — das zuletzt von [`crate::psodeser`] benannte Feld
//!   (`sample`/`format`/`blend`/`dsv`/`signatur`/`sonstiges`) oder `keins`.
//!
//! `VICTORY_NOPIPE_ART=1` (Vorgabe **AUS**) schaltet eine zweite Zeile je 10 s
//! dazu, die Klassen einzeln:
//!
//! ```text
//! pso: klassen kein-handle=<n> bremse=<n> lib-leer=<n> uebersetzung=<n> bau-abgelehnt=<n> wird-gemacht=<n>
//! ```
//!
//! `VICTORY_NOPIPE_BAU=1` (Vorgabe **AUS**) nennt die Verweigerungsgruende
//! selbst, je Grund eine Zahl:
//!
//! ```text
//! pso: bau verweigert=<n> grund=<…> n=<n> prog=<hash>
//! ```
//!
//! `grund` ist hier der Text von `refuse` (`"no vertex or mesh shader"`,
//! `"the host GPU has no mesh shaders (or no shader model 6.6)"`, …), `n` seine
//! Anzahl, `prog` das Programm des letzten Falls.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

/// Plaetze der Programm-Tabelle (ein Platz je Hash & 63, wie in der Quelle).
const PLAETZE: usize = 64;

/// Die Klassen, je eine gemessene Bedingung. Die Zahlen stehen im Log nicht,
/// nur ihre Namen ([`name`]).
pub(crate) const KEIN_HANDLE: u8 = 0;
pub(crate) const BREMSE: u8 = 1;
pub(crate) const LIB_LEER: u8 = 2;
pub(crate) const UEBERSETZUNG: u8 = 3;
pub(crate) const BAU_ABGELEHNT: u8 = 4;
pub(crate) const WIRD_GEMACHT: u8 = 5;
const KLASSEN: usize = 6;

/// Die Namen der Klassen, in der Reihenfolge der Konstanten oben.
const NAMEN: [&str; KLASSEN] = [
    "kein-handle",
    "bremse",
    "lib-leer",
    "uebersetzung",
    "bau-abgelehnt",
    "wird-gemacht",
];

/// Der Name einer Klasse.
pub(crate) fn name(klasse: u8) -> &'static str {
    NAMEN.get(usize::from(klasse)).copied().unwrap_or("unbekannt")
}

/// `VICTORY_NOPIPEWHY=1` (Vorgabe **AUS**): die Summenzeile.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_NOPIPEWHY"))
}

/// `VICTORY_NOPIPE_ART=1` (Vorgabe **AUS**): die Klassen einzeln.
pub(crate) fn classes_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on() && crate::switch::on("VICTORY_NOPIPE_ART"))
}

/// `VICTORY_NOPIPE_BAU=1` (Vorgabe **AUS**): die Verweigerungsgruende.
pub(crate) fn build_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on() && crate::switch::on("VICTORY_NOPIPE_BAU"))
}

/// Wie viele Faelle je Klasse gezaehlt wurden.
static KLASSE: [AtomicU64; KLASSEN] = [const { AtomicU64::new(0) }; KLASSEN];
/// Draws und Dispatches ohne Host-Pipeline seit dem Start.
static MISSES: AtomicU64 = AtomicU64::new(0);
/// Verweigerungen beim Bau seit dem Start ([`refused`]).
static REFUSED: AtomicU64 = AtomicU64::new(0);
/// Die Programm-Tabelle: Platz `hash & 63` haelt `tag` (den Hash) und `n`.
static TAG: [AtomicU64; PLAETZE] = [const { AtomicU64::new(0) }; PLAETZE];
static N: [AtomicU64; PLAETZE] = [const { AtomicU64::new(0) }; PLAETZE];
/// Die letzte Zeile in ms (`crate::host::now_ms`), damit nur alle 10 s eine
/// geschrieben wird.
static LAST_MS: AtomicU64 = AtomicU64::new(0);
/// Ob die Schalterzeile schon stand.
static SAID: AtomicU8 = AtomicU8::new(0);
/// Der Programm-Hash des letzten Falls, fuer die Bau-Zeile.
static LAST_PROG: AtomicU64 = AtomicU64::new(0);

/// Sagt einmal, dass die Sonde laeuft (vor dem ersten Fall, damit auch ein Lauf
/// ohne Ablehnung sie zeigt).
fn announce() {
    if SAID.swap(1, Ordering::Relaxed) != 0 {
        return;
    }
    let mut names = Vec::new();
    if on() {
        names.push("VICTORY_NOPIPEWHY=1");
    }
    if classes_on() {
        names.push("VICTORY_NOPIPE_ART=1");
    }
    if build_on() {
        names.push("VICTORY_NOPIPE_BAU=1");
    }
    eprintln!("hier bin ich: NOPIPEWHY an [{}]", names.join(" "));
}

/// Ein Programm in die Tabelle: Platz `hash & 63`; ein anderer Hash nimmt den
/// Platz und faengt bei 1 an. Nie eine Schleife, nie eine Sperre.
fn note_program(hash: u64) {
    if hash == 0 {
        return;
    }
    let slot = (hash & (PLAETZE as u64 - 1)) as usize;
    LAST_PROG.store(hash, Ordering::Relaxed);
    if TAG[slot].load(Ordering::Relaxed) != hash {
        TAG[slot].store(hash, Ordering::Relaxed);
        N[slot].store(1, Ordering::Relaxed);
    } else {
        N[slot].fetch_add(1, Ordering::Relaxed);
    }
}

/// Das Programm mit den meisten Faellen, `0` wenn keines gezaehlt wurde.
fn top_program() -> u64 {
    let mut best = (0u64, 0u64);
    for slot in 0..PLAETZE {
        let n = N[slot].load(Ordering::Relaxed);
        if n > best.1 {
            best = (TAG[slot].load(Ordering::Relaxed), n);
        }
    }
    best.0
}

/// Der Programm-Hash aus den Shader-Hashes eines Programms: die ersten 16
/// Hexziffern je Hash, ineinander gedreht — dieselbe Form, die
/// `make::program_word` fuer ein `Pending` bildet.
pub(crate) fn program_of(shaders: &[std::sync::Arc<crate::pipeline::Shader>]) -> u64 {
    let mut word = 0u64;
    for s in shaders {
        let digits: String = s.hash.chars().filter(|c| c.is_ascii_hexdigit()).take(16).collect();
        let part = u64::from_str_radix(&digits, 16).unwrap_or(0);
        word = word.rotate_left(7) ^ part;
    }
    word
}

/// Ein Draw oder Dispatch ohne Host-Pipeline, mit seiner Klasse und seinem
/// Programm-Hash. Gerufen aus `pipeline::note_real_drop` (`pipeline.rs:516`).
pub(crate) fn miss(klasse: u8, programm: u64) {
    if !on() {
        return;
    }
    announce();
    MISSES.fetch_add(1, Ordering::Relaxed);
    let slot = usize::from(klasse).min(KLASSEN - 1);
    KLASSE[slot].fetch_add(1, Ordering::Relaxed);
    note_program(programm);
    roll();
}

/// Eine Verweigerung beim Bau (`reason` ist der Text von `refuse`).
/// Gerufen aus `pipeline::host::refuse` (`pipeline/host.rs:421`).
pub(crate) fn refused(klasse: u8, programm: u64) {
    if !on() {
        return;
    }
    announce();
    REFUSED.fetch_add(1, Ordering::Relaxed);
    let slot = usize::from(klasse).min(KLASSEN - 1);
    KLASSE[slot].fetch_add(1, Ordering::Relaxed);
    note_program(programm);
    roll();
}

/// Eine Verweigerung mit ihrem Text: gezaehlt je Text, fuer die Bau-Zeile.
/// Gerufen aus `pipeline::host::refuse`, wo der Text ein `&'static str` ist.
pub(crate) fn refused_reason(reason: &'static str, programm: u64) {
    if !build_on() {
        return;
    }
    static GRUENDE: std::sync::Mutex<Vec<(&'static str, u64)>> = std::sync::Mutex::new(Vec::new());
    let mut gruende = GRUENDE.lock().unwrap_or_else(|e| e.into_inner());
    let found = gruende.iter().position(|(name, _)| *name == reason);
    match found {
        Some(at) => gruende[at].1 += 1,
        None if gruende.len() < 32 => gruende.push((reason, 1)),
        None => {}
    }
    LAST_PROG.store(programm, Ordering::Relaxed);
    drop(gruende);
    roll();
}

/// Ob seit dem letzten Mal 10 s vergangen sind; wenn ja, die Zeilen.
fn roll() {
    let now = crate::host::now_ms();
    let last = LAST_MS.load(Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) < 10_000 {
        return;
    }
    if LAST_MS.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return;
    }
    let misses = MISSES.load(Ordering::Relaxed);
    let refused = REFUSED.load(Ordering::Relaxed);
    if misses == 0 && refused == 0 {
        return;
    }
    let mut zaehler: Vec<(u8, u64)> =
        (0..KLASSEN as u8).map(|k| (k, KLASSE[usize::from(k)].load(Ordering::Relaxed))).collect();
    zaehler.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let grund = zaehler.first().map_or("keins", |(k, _)| name(*k));
    let prog = top_program();
    let feld = crate::psodeser::last_field_name();
    eprintln!("pso: abgelehnt={} grund={grund} prog={prog:016x} feld={feld}", misses + refused);
    if classes_on() {
        let teil: Vec<String> = (0..KLASSEN)
            .map(|k| format!("{}={}", NAMEN[k], KLASSE[k].load(Ordering::Relaxed)))
            .collect();
        eprintln!("pso: klassen {}", teil.join(" "));
    }
    if build_on() {
        let gruende = {
            static GRUENDE: std::sync::Mutex<Vec<(&'static str, u64)>> = std::sync::Mutex::new(Vec::new());
            let mut g = GRUENDE.lock().unwrap_or_else(|e| e.into_inner());
            g.sort_unstable_by(|a, b| b.1.cmp(&a.1));
            g.clone()
        };
        if let Some((name, n)) = gruende.first() {
            eprintln!(
                "pso: bau verweigert={refused} grund={name} n={n} prog={:016x}",
                LAST_PROG.load(Ordering::Relaxed)
            );
        }
    }
}

/// Die Summenzeile von Hand (fuer einen Test und fuer das Laufende).
#[cfg(test)]
pub(crate) fn line() -> String {
    let misses = MISSES.load(Ordering::Relaxed);
    let refused = REFUSED.load(Ordering::Relaxed);
    let mut zaehler: Vec<(u8, u64)> =
        (0..KLASSEN as u8).map(|k| (k, KLASSE[usize::from(k)].load(Ordering::Relaxed))).collect();
    zaehler.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let grund = zaehler.first().map_or("keins", |(k, _)| name(*k));
    format!(
        "pso: abgelehnt={} grund={grund} prog={:016x} feld={}",
        misses + refused,
        top_program(),
        crate::psodeser::last_field_name()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Zeile hat die vier Felder, die der Auftrag verlangt, in dieser
    /// Reihenfolge.
    #[test]
    fn the_line_names_count_reason_program_and_field() {
        let line = line();
        let rest = line.strip_prefix("pso: abgelehnt=").expect("begins with the count");
        let rest = rest.split_once(" grund=").expect("then the reason").1;
        let rest = rest.split_once(" prog=").expect("then the program").1;
        let (prog, rest) = rest.split_once(" feld=").expect("then the field");
        assert_eq!(prog.len(), 16, "16 hex digits: {prog}");
        assert!(prog.chars().all(|c| c.is_ascii_hexdigit()), "{prog}");
        assert!(!rest.is_empty(), "the field is named");
    }

    /// Jede Klasse hat einen Namen, keiner ist `unbekannt`.
    #[test]
    fn every_class_has_a_name() {
        for k in 0..KLASSEN as u8 {
            assert_ne!(name(k), "unbekannt", "class {k}");
        }
        assert_eq!(name(200), "unbekannt");
    }

    /// Ein Programm nimmt seinen Platz, und ein neuer Hash faengt bei 1 an.
    #[test]
    fn a_program_keeps_its_slot() {
        note_program(0x1234_5678_9abc_def0);
        assert_eq!(top_program(), 0x1234_5678_9abc_def0);
        let before = N[0xdef0 & (PLAETZE - 1)].load(Ordering::Relaxed);
        note_program(0x1234_5678_9abc_def0);
        assert_eq!(N[0xdef0 & (PLAETZE - 1)].load(Ordering::Relaxed), before + 1);
    }
}
