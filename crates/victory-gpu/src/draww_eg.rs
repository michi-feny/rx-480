//! N8 (d) — **warum ein aufgezeichneter Draw nicht in der Karte des Frames
//! auftaucht**.
//!
//! Fast woertlich aus `bau-neu26/crates/victory-gpu/src/draww_eg.rs` (F153dj,
//! e211). Ein Draw kann mit gebautem Grafik-Zustand aufgezeichnet worden sein
//! und trotzdem fehlen: er wird nicht gezeichnet (keine Host-Pipeline fuer das
//! Paar), er wird verworfen (Arbeit ueber der Grenze, ein Binden gescheitert),
//! er hat kein Ziel, oder er wird gar nicht aufgezeichnet. Dies sagt welches,
//! eine Zeile je Draw — damit der naechste Lauf nicht raten muss.
//!
//! ```text
//! hier bin ich: DRAWWEG f=<frame> key=<programm> stufe=<vertex|mesh> weg=<…> grund=<…> n=<n>
//! ```
//!
//! Der Haken sitzt in `pipeline::note_real_drop` (`pipeline.rs:524`), also auf
//! jedem der elf Abbruchwege der Zeichenkette (`draw.rs:4363`, `:4385`,
//! `:4904`, `:4951`, `:5741`, `:5869`, `:6060`).
//!
//! `VICTORY_DRAWWEG=1` (Vorgabe **AUS**; die Quelle hatte sie an, hier ist jede
//! neue Sonde aus). Je `(key, weg)` gedrosselt: die ersten 40, danach jeder
//! 500ste. Beobachtung nur: nichts bindet, zeichnet oder aendert einen Zustand.

use std::collections::HashMap;
use std::sync::Mutex;

/// `VICTORY_DRAWWEG=1` (Vorgabe **AUS**).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_DRAWWEG");
        eprintln!("hier bin ich: DRAWWEG an={}", u8::from(on));
        on
    })
}

/// Eine Zeile, gedrosselt je `(key, weg)`.
pub(crate) fn note(key: &str, stufe: &str, weg: &str, grund: &str) {
    if !on() {
        return;
    }
    static SEEN: Mutex<Option<HashMap<(String, String), u32>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let map = seen.get_or_insert_with(HashMap::new);
    let slot = map.entry((key.to_owned(), weg.to_owned())).or_insert(0);
    *slot += 1;
    let n = *slot;
    if n > 40 && !n.is_multiple_of(500) {
        return;
    }
    let short: String = key.chars().take(40).collect();
    eprintln!(
        "hier bin ich: DRAWWEG f={} key={short} stufe={stufe} weg={weg} grund={grund} n={n}",
        crate::frames_begun()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ohne Schalter schreibt `note` nichts und zaehlt nichts.
    #[test]
    fn off_by_default() {
        if std::env::var_os("VICTORY_DRAWWEG").is_some() {
            eprintln!("skipping: VICTORY_DRAWWEG is set in this shell");
            return;
        }
        assert!(!on());
        note("key", "vertex", "verworfen", "test");
    }
}
