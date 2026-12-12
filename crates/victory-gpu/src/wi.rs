//! N8 (c) — `VICTORY_WI=1` (Vorgabe **AUS**): was der Titel einen Dispatch
//! **verlangt**.
//!
//! Aus `bau-neu26/crates/victory-gpu/src/wi.rs` (F93), angepasst an diesen Baum.
//! Der Klemmen-Shader schreibt die groesste verlangte Gruppenzahl
//! (`budget.InterlockedMax(4, largest_asked)`, `indirect/batch.rs:196`) und die
//! Summe aller verlangten Gruppen (`InterlockedAdd(8, all_asked)`, `:197`) in die
//! zwei Notiz-Worte des indirekten Arbeitspuffers. Gelesen werden sie hier an
//! der einen Stelle, die es dafuer gibt: `HostList::budget` (`host.rs:11167`)
//! nimmt beim naechsten Absenden die Worte `+4` (groesste) und `+8` (Summe) und
//! nullt sie danach. Dieses Modul macht sie sichtbar, waehrend der Lauf geht —
//! damit ein Dispatch, der 2^20 Gruppen verlangt (Minuten Kartenzeit, der 60-s-
//! TDR), von einem zu unterscheiden ist, der 255 verlangt.
//!
//! ```text
//! hier bin ich: WI frame=<n> groesste_verlangt=<n> summe=<n> quelle=host
//! ```
//!
//! Hoechstens einmal je [`EVERY`] Frames und nur, wenn sich etwas bewegt hat.
//! Beobachtung nur: nichts wird anders gezeichnet, kein Cache-Schluessel
//! bewegt sich, die Worte werden so gelesen und genullt wie bisher.

use std::sync::Mutex;

/// Wie viele Frames zwischen zwei Zeilen liegen (wie in der Quelle).
const EVERY: u64 = 300;

/// `VICTORY_WI=1` (Vorgabe **AUS**).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_WI");
        if on {
            eprintln!("hier bin ich: WI an (je {EVERY} Frames die zwei Budget-Worte)");
        }
        on
    })
}

/// Die zwei Worte der letzten Absendungen: groesste verlangte Gruppen und die
/// Summe, dazu der Frame der letzten Zeile.
static SEEN: Mutex<(u64, u64, u64)> = Mutex::new((0, 0, 0));

/// Die zwei Worte des Budgets, wie `HostList::budget` sie gelesen hat
/// (`host.rs:11204`). `largest` ist die groesste verlangte Gruppenzahl, `all` die
/// Summe aller verlangten Gruppen der zuletzt abgesandten Liste.
pub(crate) fn note(largest: u32, all: u32) {
    if !on() || (largest == 0 && all == 0) {
        return;
    }
    let frame = crate::frames_begun();
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let (last_frame, sum_largest, sum_all) = *seen;
    *seen = (frame, sum_largest.saturating_add(u64::from(largest)), sum_all.saturating_add(u64::from(all)));
    if frame.saturating_sub(last_frame) < EVERY {
        return;
    }
    let (_, sum_largest, sum_all) = *seen;
    eprintln!("hier bin ich: WI frame={frame} groesste_verlangt={largest} summe={sum_all} gesamt_plus={sum_largest} quelle=host");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ohne Schalter zaehlt nichts — die Vorgabe ist AUS.
    #[test]
    fn off_by_default() {
        if std::env::var_os("VICTORY_WI").is_some() {
            eprintln!("skipping: VICTORY_WI is set in this shell");
            return;
        }
        assert!(!on());
        let before = *SEEN.lock().unwrap_or_else(|e| e.into_inner());
        note(1024, 4096);
        assert_eq!(*SEEN.lock().unwrap_or_else(|e| e.into_inner()), before);
    }
}
