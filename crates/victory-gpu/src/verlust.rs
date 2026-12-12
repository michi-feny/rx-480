//! N4/Verlust-Melder — ein Geraeteverlust wird gezaehlt (stille Beobachtung,
//! immer) und mit `VICTORY_FAIL_ONCE=1` **zentral** gemeldet, einmal, mit
//! unserem Bericht — statt ueber eine WARN-Zeile eines Subsystems zu
//! verschwinden.
//!
//! Lauf 261 starb bei Frame 17.329; im Log stand **kein** `GPUGRUND` und **kein**
//! `HAENGTAETER`, nur
//!
//! ```text
//! WARN … "no upload buffer error=Die GPU-Geräteinstanz wurde angehalten"
//! WARN … no mesh fallback command signatures error=…
//! ```
//!
//! `host::fail` wurde **nie** erreicht. Dieses Modul ist die eine Stelle, die
//! einen Verlust-HRESULT aus **irgendeinem** Aufruf erkennt.
//!
//! ```text
//! hier bin ich: VERLUST gesehen-bei=<upload-buffer|cmd-signature|fence|present> hr=<hex>
//! ```
//!
//! **Zwei Teile, zwei Vorgaben (Auftrag N4, Punkt 1):**
//!
//! * die **Zaehlung** laeuft immer und kostet nichts: sie steht nur auf dem
//!   Fehlerweg (ein Aufruf, der ohnehin mit einem `HRESULT` zurueckkam) und ist
//!   ein `AtomicU64::fetch_add` auf einer `Relaxed`-Zelle. Sie aendert keinen
//!   Ablauf, keine Reihenfolge, kein Warten;
//! * das **Melden und Beenden** haengt an `VICTORY_FAIL_ONCE=1` (Vorgabe
//!   **AUS**) — derselbe Weg wie die Wache am Fence (`host::fail`), nur mit
//!   unserer Zeile davor.
//!
//! Kein `Mutex`, kein Stempel, keine eigene Allokation vor dem Bericht: nur ein
//! `AtomicBool::swap` und `Copy`-Werte. Die Meldezeile kommt **hoechstens
//! einmal** je Prozess; spaeter gesehene Verluste sind still.
//!
//! Unterschied zum Herkunftsbaum: dort gab es `host::gpugrund` (die
//! `GPUGRUND`-Zeile). Diesen Baum kennt sie nicht, deshalb steht hier nur die
//! `VERLUST`-Zeile vor `host::fail`; die Zaehlung ist neu.

#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// `VICTORY_FAIL_ONCE=1` (Vorgabe aus).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_FAIL_ONCE");
        if on {
            eprintln!("hier bin ich: VERLUST an (einmal melden, dann beenden; Vorgabe aus)");
        }
        on
    })
}

/// Die drei HRESULTs, die ein Geraet verloren melden. `0x887A0004`
/// (`DXGI_ERROR_UNSUPPORTED`) gehoert **nicht** dazu — er kommt bei uns von
/// DREDs Abfrage.
const LOST: [u32; 3] = [0x887A_0005, 0x887A_0006, 0x887A_0007];

/// Wie viele Geraeteverluste dieser Lauf gesehen hat (stille Beobachtung).
static LOSSES: AtomicU64 = AtomicU64::new(0);
/// Wie viele Fehler-HRESULTS ueberhaupt zurueckkamen.
static ERRORS: AtomicU64 = AtomicU64::new(0);

/// Ein Aufruf kam mit `e` zurueck: war es ein Geraeteverlust?
pub(crate) fn err(site: &'static str, e: &windows::core::Error) {
    seen(site, e.code().0 as u32);
}

/// Wie [`err`], fuer ein blankes `HRESULT` (`SwapChain::Present` liefert eins).
pub(crate) fn hresult(site: &'static str, code: i32) {
    seen(site, code as u32);
}

/// Ein Fehler-HRESULT wurde gesehen: zaehlen, und mit dem Schalter melden.
fn seen(site: &'static str, code: u32) {
    ERRORS.fetch_add(1, Ordering::Relaxed);
    if !LOST.contains(&code) {
        return;
    }
    LOSSES.fetch_add(1, Ordering::Relaxed);
    if !on() {
        return;
    }
    static SAID: AtomicBool = AtomicBool::new(false);
    if SAID.swap(true, Ordering::SeqCst) {
        return;
    }
    // Vor dem Bericht: die eine Zeile, die sagt, **wer** den Verlust zuerst sah.
    eprintln!("hier bin ich: VERLUST gesehen-bei={site} hr={code:#010x}");
    // Und genau einmal der vorhandene Ausfallpfad.
    crate::host::fail(format_args!(
        "the device was lost at {site} hr={code:#010x} (VICTORY_FAIL_ONCE=1)"
    ));
}

/// Die Zaehlung: (Fehler, Verluste). Kostet nichts und laeuft immer mit.
pub(crate) fn totals() -> (u64, u64) {
    (ERRORS.load(Ordering::Relaxed), LOSSES.load(Ordering::Relaxed))
}

/// Die Schlusszeile — nur, wenn es etwas zu sagen gibt (ein Lauf ohne Fehler
/// schreibt keine Zeile).
pub(crate) fn summary() {
    let (errors, losses) = totals();
    if losses > 0 {
        eprintln!("hier bin ich: VERLUST summe fehler={errors} verluste={losses} gemeldet={}", u8::from(on()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The three codes are the three, and `UNSUPPORTED` is not one of them.
    #[test]
    fn the_loss_codes_are_the_three() {
        assert!(LOST.contains(&0x887A_0005));
        assert!(LOST.contains(&0x887A_0006));
        assert!(LOST.contains(&0x887A_0007));
        assert!(!LOST.contains(&0x887A_0004));
    }

    /// Without the switch a loss is counted and nothing is acted on, and a code
    /// that is not a loss is not counted as one.
    #[test]
    fn without_the_switch_a_loss_is_counted_only() {
        if std::env::var_os("VICTORY_FAIL_ONCE").is_some() {
            eprintln!("skipping: VICTORY_FAIL_ONCE is set in this shell");
            return;
        }
        assert!(!on());
        let (errors, losses) = totals();
        seen("upload-buffer", 0x887A_0006);
        assert_eq!(totals(), (errors + 1, losses + 1));
        seen("present", 0x887A_0004);
        assert_eq!(totals(), (errors + 2, losses + 1), "UNSUPPORTED is not a loss");
        seen("fence", 0x8000_4005);
        assert_eq!(totals(), (errors + 3, losses + 1), "no horror code either");
    }
}
