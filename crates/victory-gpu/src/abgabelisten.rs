//! N4 (ABGABELISTEN) — wie viele Listen **eine** `ExecuteCommandLists`-Abgabe
//! traegt, und woher diese Zahl kommt.
//!
//! Warum: `host.rs` gibt an fuenf Stellen Listen an die Warteschlange ab
//! (`host.rs:446`, `:6298`, `:6690`, `:6702`, `:7083`). Windows zaehlt den
//! 2000-ms-TDR **je Abgabe-Puffer**; ein Schwall von Listen in einer Abgabe
//! kann ihn ausloesen (unsere Verluste w451/w452). Der Schalter
//! `VICTORY_LISTS_PER_SUBMISSION` schneidet die Listen deshalb in Gruppen.
//!
//! **In diesem Baum ist der Schalter nur eingetragen, nicht aktiv.** Ohne ihn
//! (nicht gesetzt, leer, keine Zahl, `0`) gibt es **keinen** Schnitt: jede
//! Stelle sieht genau eine Gruppe `0..len`, also Byte fuer Byte den Weg von
//! heute. Mit `1` faellt jede Liste in ihre eigene Abgabe, mit `2`..`8`
//! entsprechend mehr je Abgabe, ueber `8` wird auf 8 gedeckelt (der Schalter
//! schuetzt vor dem 2-s-TDR, er darf ihn nicht abstellen).
//!
//! Die Startzeile kommt **immer** (kein Schalter) und genau einmal je Prozess,
//! beim ersten `ExecuteCommandLists` des Titels:
//!
//! ```text
//! hier bin ich: SUBMISSION listen_je_abgabe=<n> quelle=<schalter|vorgabe>
//! ```
//!
//! Die Sonde `VICTORY_LISTS_SEHEN=1` (Vorgabe **AUS**) sagt eine Zeile je 10 s:
//!
//! ```text
//! hier bin ich: LISTS je_abgabe=<n> abgaben=<n> listen_gesamt=<n> max_je_abgabe=<n> quelle=<schalter|vorgabe>
//! ```
//!
//! Kein Warten, keine Sperre im Zeichenweg (F187): [`schneiden`] ist ein
//! Zweig auf die einmal gelesene Zahl; ohne Schalter allokiert es nichts und
//! liefert genau eine Spanne.

use std::ops::Range;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// Die Vorgabe dieses Baums: **kein** Schnitt — eine Abgabe je Aufruf, wie
/// seit jeher. `0` heisst „nicht schneiden".
pub(crate) const VORGABE: usize = 0;

/// Die hoechste Grenze, die der Schalter nennen darf.
pub(crate) const HOECHSTE: usize = 8;

/// Woher die Grenze kommt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Quelle {
    /// `VICTORY_LISTS_PER_SUBMISSION` stand im Umfeld (auch wenn gedeckelt).
    Schalter,
    /// Nichts gesetzt (oder unbrauchbar): kein Schnitt, wie bisher.
    Vorgabe,
}

impl Quelle {
    /// Der Name in der Zeile.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Quelle::Schalter => "schalter",
            Quelle::Vorgabe => "vorgabe",
        }
    }
}

/// Die Grenze aus dem **Wert** des Schalters — reine Rechnung, ohne Umfeld und
/// ohne Zustand, damit sie ohne Titel pruefbar ist.
///
/// `None` heisst: die Variable ist nicht gesetzt. `0` als Grenze heisst:
/// **kein** Schnitt (eine Gruppe).
pub(crate) fn teiler(wert: Option<&str>) -> (usize, Quelle) {
    let Some(text) = wert else {
        return (VORGABE, Quelle::Vorgabe);
    };
    let Ok(n) = text.trim().parse::<usize>() else {
        return (VORGABE, Quelle::Vorgabe);
    };
    match n {
        0 => (VORGABE, Quelle::Vorgabe),
        1 => (1, Quelle::Schalter),
        n if n <= HOECHSTE => (n, Quelle::Schalter),
        _ => (HOECHSTE, Quelle::Schalter),
    }
}

/// Die Grenze dieses Laufs, einmal gelesen (die Umgebung aendert sich im Lauf
/// nicht mehr; ein `OnceLock` haelt sie fest).
pub(crate) fn grenze() -> (usize, Quelle) {
    static N: OnceLock<(usize, Quelle)> = OnceLock::new();
    *N.get_or_init(|| {
        let wert = std::env::var("VICTORY_LISTS_PER_SUBMISSION").ok();
        teiler(wert.as_deref())
    })
}

/// Die Startzeile, genau einmal je Prozess (`quelle` sagt, woher die Zahl
/// kommt — der Schalter selbst wird nie gedruckt, nur seine Wirkung).
pub(crate) fn startzeile() {
    static GESAGT: AtomicBool = AtomicBool::new(false);
    if GESAGT.swap(true, Relaxed) {
        return;
    }
    let (n, quelle) = grenze();
    eprintln!(
        "hier bin ich: SUBMISSION listen_je_abgabe={n} quelle={}",
        quelle.name()
    );
}

/// `VICTORY_LISTS_SEHEN=1` (Vorgabe **AUS**): die Summenzeile je 10 s.
pub(crate) fn sehen() -> bool {
    static SEHEN: OnceLock<bool> = OnceLock::new();
    *SEHEN.get_or_init(|| crate::switch::on("VICTORY_LISTS_SEHEN"))
}

/// Wie oft die Zeile hoechstens kommt.
const ZEILE_MS: u64 = 10_000;

static ABGABEN: AtomicU64 = AtomicU64::new(0);
static LISTEN: AtomicU64 = AtomicU64::new(0);
static MAX: AtomicU64 = AtomicU64::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);
static ANFANG: OnceLock<std::time::Instant> = OnceLock::new();

/// Millisekunden seit dem ersten Ruf (eigene Uhr: dieser Baustein soll auch
/// ohne `crate::host` uebersetzen).
fn jetzt_ms() -> u64 {
    ANFANG.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

fn einmal_je(stamp: &AtomicU64, ms: u64) -> bool {
    let now = jetzt_ms();
    let prev = stamp.load(Relaxed);
    if prev != 0 && now.saturating_sub(prev) < ms {
        return false;
    }
    stamp
        .compare_exchange(prev, now.max(1), Relaxed, Relaxed)
        .is_ok()
}

/// Die Listen einer Abgabe, in Gruppen geschnitten: `(m, quelle)` aus
/// [`grenze`] als Grenze, `m == 0` heisst **eine** Gruppe ueber alles.
///
/// Die Reihenfolge bleibt: die Gruppen sind aufeinanderfolgende Spannen, die
/// zusammen `0..len` ergeben — keine Liste faellt weg, keine kommt zweimal.
pub(crate) fn schneiden(len: usize) -> Schneiden {
    let (n, _) = grenze();
    Schneiden { len, n, at: 0, done: false }
}

/// Der Iterator aus [`schneiden`]: allokiert nichts, haelt nur drei Zahlen.
#[derive(Debug, Clone)]
pub(crate) struct Schneiden {
    len: usize,
    /// `0` = kein Schnitt (eine Gruppe), sonst die Listen je Abgabe.
    n: usize,
    at: usize,
    done: bool,
}

impl Iterator for Schneiden {
    type Item = Range<usize>;

    fn next(&mut self) -> Option<Range<usize>> {
        if self.done || self.at >= self.len {
            self.done = true;
            return None;
        }
        let step = if self.n == 0 { self.len - self.at } else { self.n };
        let to = (self.at + step).min(self.len);
        let group = self.at..to;
        self.at = to;
        Some(group)
    }
}

/// Eine Abgabe an die Karte mit `listen` Listen — zaehlt mit, wenn die Sonde an
/// ist (ohne sie: ein `OnceLock`-Blick in [`sehen`], sonst nichts).
pub(crate) fn abgabe(listen: usize) {
    if !sehen() {
        return;
    }
    ABGABEN.fetch_add(1, Relaxed);
    LISTEN.fetch_add(listen as u64, Relaxed);
    MAX.fetch_max(listen as u64, Relaxed);
    if einmal_je(&LAST, ZEILE_MS) {
        zeile();
    }
}

/// Die Summenzeile (auch von aussen, damit ein Test sie ausloesen kann).
pub(crate) fn zeile() {
    let (n, quelle) = grenze();
    eprintln!(
        "hier bin ich: LISTS je_abgabe={n} abgaben={} listen_gesamt={} max_je_abgabe={} quelle={}",
        ABGABEN.load(Relaxed),
        LISTEN.load(Relaxed),
        MAX.load(Relaxed),
        quelle.name()
    );
}

#[cfg(test)]
mod tests {
    use super::{HOECHSTE, Quelle, Schneiden, VORGABE, teiler};
    use std::ops::Range;

    /// Die Spannen eines [`Schneiden`] mit festen Zahlen (ohne Umfeld).
    fn spannen(len: usize, n: usize) -> Vec<Range<usize>> {
        Schneiden { len, n, at: 0, done: false }.collect()
    }

    /// N4 (a): ohne Schalter ist es wie heute — **eine** Abgabe ueber alles.
    #[test]
    fn ohne_schalter_bleibt_es_eine_abgabe() {
        assert_eq!(teiler(None), (VORGABE, Quelle::Vorgabe));
        assert_eq!(VORGABE, 0);
        assert_eq!(spannen(4, VORGABE), vec![0..4]);
        assert_eq!(spannen(1, VORGABE), vec![0..1]);
        assert_eq!(spannen(40, VORGABE), vec![0..40]);
        // Unbrauchbare Werte bleiben bei der Vorgabe (kein stiller Sonderweg).
        for wert in ["", " ", "0", "zwei", "-1"] {
            assert_eq!(teiler(Some(wert)), (VORGABE, Quelle::Vorgabe), "{wert:?}");
        }
    }

    /// N4 (b): `=1` heisst genau eine Liste je Abgabe — nie mehr.
    #[test]
    fn mit_eins_geht_genau_eine_liste_je_abgabe() {
        let (grenze, quelle) = teiler(Some("1"));
        assert_eq!((grenze, quelle), (1, Quelle::Schalter));
        let groups = spannen(4, grenze);
        assert_eq!(groups, vec![0..1, 1..2, 2..3, 3..4]);
        assert!(groups.iter().all(|g| g.len() == 1));
        // Auch ein Aufruf mit 20 Listen bleibt bei einer je Abgabe.
        assert_eq!(spannen(20, grenze).len(), 20);
    }

    /// N4 (c): 2..8 sind die Grenze selbst, mehr wird auf 8 gedeckelt.
    #[test]
    fn der_schalter_deckelt_bei_acht() {
        for n in 2..=HOECHSTE {
            assert_eq!(teiler(Some(&n.to_string())), (n, Quelle::Schalter));
            assert!(spannen(9, n).iter().all(|g| g.len() <= n));
        }
        assert_eq!(teiler(Some("9")), (HOECHSTE, Quelle::Schalter));
        assert_eq!(teiler(Some(" 3 ")), (3, Quelle::Schalter));
    }

    /// N4 (d): der Schnitt haelt die Reihenfolge und verliert nichts — die
    /// Spannen sind aufeinanderfolgend und decken `0..len` genau einmal.
    #[test]
    fn der_schnitt_haelt_die_reihenfolge() {
        for (len, n) in [(0usize, 0usize), (0, 3), (1, 0), (1, 3), (7, 0), (7, 1), (7, 3), (7, 7), (7, 8)] {
            let groups = spannen(len, n);
            let mut at = 0;
            for g in &groups {
                assert_eq!(g.start, at, "len={len} n={n}: {groups:?}");
                assert!(g.end > g.start, "len={len} n={n}: {groups:?}");
                at = g.end;
            }
            assert_eq!(at, len, "len={len} n={n}: {groups:?}");
            assert_eq!(groups.iter().map(|g| g.len()).sum::<usize>(), len);
        }
    }
}
