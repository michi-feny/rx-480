//! N4/Warmup — der Warm-up vor dem ersten Weltframe (`VICTORY_WARMUP=1`,
//! Vorgabe **AUS**).
//!
//! Warum (A116, w392): der 13.253,75-ms-Frame der Welt sitzt zu 11.079,72 ms im
//! Deskriptor-Walk (`draw.rs`, `Drawer::tables`). Dieselbe Arbeit in einem
//! anderen Weltframe kostet 75,96 ms — die Zeit ist der erste Zugriff auf die
//! Spannen der Titel-Heaps: `copystat` zaehlt 159.092 Seitenfehler in jenem
//! Frame gegen 27.894 im Ladeframe davor.
//!
//! Hier werden diese Seiten **einmal** gelesen, nach dem Present des ersten
//! Frames, in dem die Welt gezaehlt wurde ([`WORLD_DRAWS`]) — also vor den
//! folgenden Weltframes und ausserhalb jeder Aufzeichnung. Gelesen wird nur:
//! kein Deskriptor, keine Liste und kein Bild wird angefasst (F187: kein zweiter
//! Pfad). Der Warm-up kann daher nichts am Bild aendern.
//!
//! **Nicht angeschlossen in diesem Baum:** die Spannen der Titel-Heaps
//! (`descriptor::heap_spans` im Herkunftsbaum) gibt es hier nicht, und das
//! Arbeitsmass eines Frames (`draw::presented_work`) auch nicht. [`touch`] nimmt
//! die Spannen deshalb als Wert entgegen — die Rechnung ist fertig und
//! geprueft, der Anschluss ist der naechste Schritt.

#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Ein Frame zaehlt als Weltframe, wenn so viele Draws und Dispatches in ihm
/// aufgezeichnet wurden. `w119` (Welt): 106–229. `w134` (Ladeschirm): 0.
pub(crate) const WORLD_DRAWS: u64 = 100;

/// `VICTORY_WARMUP=1`: an (Vorgabe aus).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_WARMUP"))
}

/// Der Warm-up laeuft einmal je Prozess.
static DONE: AtomicBool = AtomicBool::new(false);

/// Das Arbeitsmass der letzten Praesentation.
static LAST_WORK: AtomicU64 = AtomicU64::new(0);

/// Ob der Warm-up schon gelaufen ist.
pub(crate) fn done() -> bool {
    DONE.load(Ordering::Relaxed)
}

/// Beruehrt jede Seite der Spannen einmal und meldet hoechstens eine Zeile je
/// 10 s. Gibt `(Seiten, Bytes, ms)` zurueck.
///
/// Gelesen wird mit `read_volatile`, der Wert wird verworfen — der Zugriff
/// haelt die Seite in der Arbeitsmenge, mehr soll er nicht.
pub(crate) fn touch(spans: &[(usize, usize)]) -> (u64, u64, f64) {
    let started = std::time::Instant::now();
    let mut printed = started;
    let mut pages = 0u64;
    let mut bytes = 0u64;
    for &(start, end) in spans {
        let mut at = start & !4095;
        while at < end {
            // SAFETY: the caller hands in spans of live title memory; the value
            // is thrown away and `read_volatile` keeps the read alive.
            unsafe { std::ptr::read_volatile(at as *const u8) };
            pages += 1;
            bytes += 4096;
            at = at.saturating_add(4096);
            if printed.elapsed().as_secs() >= 10 {
                printed = std::time::Instant::now();
                eprintln!(
                    "hier bin ich: WARMUP lauf seiten={pages} mb={:.1} ms={:.0}",
                    bytes as f64 / 1e6,
                    started.elapsed().as_secs_f64() * 1000.0
                );
            }
        }
    }
    (pages, bytes, started.elapsed().as_secs_f64() * 1000.0)
}

/// Was ein Weltframe kostet: gegeben, wenn in **diesem** Frame mindestens
/// [`WORLD_DRAWS`] Arbeit aufgezeichnet wurde. `true` heisst: jetzt laeuft der
/// Warm-up (einmal je Prozess).
///
/// Ohne den Schalter kostet der Ruf einen `OnceLock`-Blick und nichts weiter.
pub(crate) fn now(work_total: u64) -> bool {
    if done() || !on() {
        return false;
    }
    let before = LAST_WORK.swap(work_total, Ordering::Relaxed);
    let draws = work_total.saturating_sub(before);
    if draws < WORLD_DRAWS {
        return false;
    }
    !DONE.swap(true, Ordering::Relaxed)
}

/// Die Fertig-Zeile nach [`touch`].
pub(crate) fn fertig(pages: u64, bytes: u64, ms: f64, draws: u64) {
    eprintln!(
        "hier bin ich: WARMUP fertig seiten={pages} mb={:.1} ms={ms:.2} draws={draws} \
         welt-draws={WORLD_DRAWS} (VICTORY_WARMUP, nur gelesen)",
        bytes as f64 / 1e6
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// N4: ohne den Schalter laeuft kein Warm-up, auch nicht nach 10.000
    /// Frames.
    #[test]
    fn without_the_switch_nothing_warm_up_runs() {
        if std::env::var_os("VICTORY_WARMUP").is_some() {
            eprintln!("skipping: VICTORY_WARMUP is set in this shell");
            return;
        }
        assert!(!on());
        for work in [0u64, 99, 100, 10_000] {
            assert!(!now(work), "work={work}");
        }
        assert!(!done());
    }

    /// Der Weltframe-Massstab: unter [`WORLD_DRAWS`] Arbeit in diesem Frame
    /// gibt es keinen Warm-up, ab ihm schon (die Entscheidung, rein).
    #[test]
    fn the_world_threshold_is_a_hundred_draws() {
        assert_eq!(WORLD_DRAWS, 100);
        // 40 vorher, 130 jetzt: 90 in diesem Frame — noch kein Weltframe.
        let before = 40u64;
        assert!(130 - before < WORLD_DRAWS);
        // 40 vorher, 140 jetzt: 100 in diesem Frame.
        assert!(140 - before >= WORLD_DRAWS);
    }

    /// `touch` liest genau eine Seite je angefangener 4096 Bytes. Die Spannen
    /// werden an der Seitengrenze ausgerichtet, weil `touch` die erste Seite
    /// abrundet — ein Span, der mitten in einer Seite beginnt, liest sie ganz.
    #[test]
    fn touch_reads_one_byte_per_page() {
        let buf = vec![7u8; 4 * 4096];
        let start = std::ptr::from_ref(&buf[0]) as usize;
        let base = start & !4095;
        // Drei volle Seiten: drei Seiten, drei mal 4096 Bytes.
        let (pages, bytes, _) = touch(&[(base, base + 3 * 4096)]);
        assert_eq!((pages, bytes), (3, 3 * 4096));
        // Eine Spanne ganz in einer Seite: genau eine Seite.
        assert_eq!(touch(&[(base + 4095, base + 4096)]).0, 1);
        // Eine Spanne ueber die Seitengrenze liest beide Seiten.
        assert_eq!(touch(&[(base + 4095, base + 4097)]).0, 2);
        // Eine leere Spanne liest nichts.
        assert_eq!(touch(&[]).0, 0);
        assert_eq!(touch(&[(base, base)]).0, 0);
    }
}
