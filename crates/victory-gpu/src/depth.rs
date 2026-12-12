//! Ein Tiefenwächter gegen endlose Rekursion (F153m).
//!
//! Der Stapelüberlauf `0xc00000fd` in `copystat::own` / `btree::map::next` war
//! kein Problem der Karte oder des Zuweisers, sondern eine Schleife in unserem
//! Code: die Anzeige der rohen Szene (`VICTORY_PRESENT_RAW_SCENE`) rief
//! `present_planes`, das wieder `present_raw_scene` rief — und `instead()` fand
//! jedes Mal die *nächste* Textur mit dem gewünschten Format, bis der Stapel
//! voll war. Jede Stufe allokiert (Namen, `Instant`, Formatierungen), deshalb
//! stand im Bericht der Zuweiser (`copystat::own`), nicht die Ursache.
//!
//! Dieser Wächter macht aus jeder künftigen Schleife eine Diagnose: ab
//! [`LIMIT`] Stufen wird **einmal** gesagt
//! `hier bin ich: REKURSION tiefe=<n> bei <stelle>` und die Stufe gibt auf,
//! statt den Stapel zu füllen. Er zählt je Thread und ist ohne Schalter
//! (kostet einen `Cell`-Zugriff; aus der Zählung folgt keine Änderung, solange
//! die Tiefe unter der Grenze bleibt).

use std::cell::Cell;

/// The most levels any guarded call may take. A real call tree in this layer is
/// shallow (present → compose → draw), so 64 is far above anything legitimate.
pub(crate) const LIMIT: u32 = 64;

thread_local! {
    /// Levels entered on this thread (not the same as the stack: a guard counts
    /// only its own kind).
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// One guarded level. Dropping it gives the level back, also on an early
/// return.
pub(crate) struct Level {
    counted: bool,
}

impl Drop for Level {
    fn drop(&mut self) {
        if self.counted {
            DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
        }
    }
}

/// Enters one guarded level; `None` when the limit is reached - the caller then
/// does **nothing** instead of recursing. Says the line once per process.
pub(crate) fn enter(stelle: &'static str) -> Option<Level> {
    let depth = DEPTH.with(|d| {
        let now = d.get();
        d.set(now.saturating_add(1));
        now + 1
    });
    if depth <= LIMIT {
        return Some(Level { counted: true });
    }
    DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
        eprintln!("hier bin ich: REKURSION tiefe={depth} bei {stelle} (gestoppt)");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{LIMIT, enter};

    /// F153m: the guard stops at the limit instead of filling the stack, and
    /// gives every level back when it goes.
    #[test]
    fn the_guard_stops_at_the_limit() {
        fn down(n: u32, stelle: &'static str) -> u32 {
            let Some(_level) = enter(stelle) else {
                return 0;
            };
            if n == 0 { 1 } else { 1 + down(n - 1, stelle) }
        }
        let taken = down(1000, "test");
        assert!(taken <= LIMIT + 1, "took {taken} levels");
        // Every level was given back: a fresh descent starts from zero again.
        assert!(enter("danach").is_some());
        drop(enter("danach"));
        assert!(enter("danach").is_some());
    }
}
