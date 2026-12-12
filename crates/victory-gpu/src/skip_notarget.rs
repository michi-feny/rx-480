//! N4/Programm-Skip — `VICTORY_SKIP_NOTARGET=1` (Vorgabe **AUS**).
//!
//! Ein indizierter Draw, dem im Moment der Aufzeichnung **keine** RTV gebunden
//! ist, schreibt kein Pixel in ein Bild. `draww_eg` sagt das als
//! `weg=kein-ziel grund=keine-rtv-gebunden` (w409: 53 Zeilen, 2 Programme, je
//! Frame einer) — bisher wird der Draw trotzdem aufgezeichnet und auf der Karte
//! ausgefuehrt.
//!
//! Der Schalter nimmt genau diese Aufzeichnung weg: kein Pixel kann sich
//! aendern (die RTV-Menge ist leer), und ohne ihn laeuft der alte Weg Zeile fuer
//! Zeile weiter — ein Zweig, kein zweiter Pfad.
//!
//! Grenze, ehrlich gesagt: ein RTV-leerer Draw koennte in einem Pixelshader in
//! eine **UAV** schreiben. Diese Kette fuehrt UAV-Bindungen nicht mit, der Beleg
//! gilt also fuer das Bild, nicht fuer Seiteneffekte. Deshalb Vorgabe AUS und
//! eine Zeile je 10 s mit der Zahl daneben.
//!
//! ```text
//! hier bin ich: SKIPNOTARGET an=<0|1> uebersprungen=<n> gespart=<n> (1 Zeile je 10 s)
//! ```
//!
//! **Nicht angeschlossen in diesem Baum:** [`skipped`] hat hier keinen Aufrufer
//! — die Bedingung „keine RTV gebunden" kennt in diesem Baum nur `draww_eg`,
//! und der Auftrag baut den Zeichenweg nicht um.

#![allow(dead_code)]

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Whether the switch is on (`VICTORY_SKIP_NOTARGET=1`).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_SKIP_NOTARGET");
        eprintln!("hier bin ich: SKIPNOTARGET an={} (Vorgabe AUS)", u8::from(on));
        on
    })
}

static SKIPPED: AtomicU64 = AtomicU64::new(0);

/// One draw left out because no render target was bound.
pub(crate) fn skipped() {
    let n = SKIPPED.fetch_add(1, Ordering::Relaxed) + 1;
    let sec = crate::frames_begun() / 60;
    static LAST: AtomicU64 = AtomicU64::new(u64::MAX);
    if LAST.swap(sec, Ordering::Relaxed) != sec {
        eprintln!("hier bin ich: SKIPNOTARGET an=1 uebersprungen={n} gespart={n}");
    }
}

/// Wie viele Draws der Schalter bisher weggelassen hat.
pub(crate) fn count() -> u64 {
    SKIPPED.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    /// N4: ohne `VICTORY_SKIP_NOTARGET` ist der Schalter aus und der Zaehler
    /// bleibt stehen.
    #[test]
    fn without_the_switch_nothing_is_skipped() {
        if std::env::var_os("VICTORY_SKIP_NOTARGET").is_some() {
            eprintln!("skipping: VICTORY_SKIP_NOTARGET is set in this shell");
            return;
        }
        assert!(!super::on());
        assert_eq!(super::count(), 0);
    }
}
