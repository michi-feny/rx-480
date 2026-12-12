//! `VICTORY_KOPIE_GRUND=1` (Vorgabe **AUS**): a probe on the copies the gate
//! of [`crate::kopiepruefung`] refuses — **which** destination, **why**, and
//! from which of our paths.
//!
//! ```text
//! hier bin ich: KOPIEGRUND ziel=0x<hex> grund=<subresource|format|groesse|fussabdruck> wo=<twin|alias|copy> n=<n>
//! ```
//!
//! One line per `(destination, reason)`, deduplicated: a refused copy that
//! repeats every frame is named once, and `n` counts the lines written. Purely
//! an observation — nothing here makes, refuses or fills a copy; the verdict
//! itself is the gate's (and the count of refusals is the gate's counter).

use std::sync::Mutex;

/// `VICTORY_KOPIE_GRUND=1` (Vorgabe aus).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("VICTORY_KOPIE_GRUND").is_ok_and(|v| v == "1" || v == "on");
        if on {
            eprintln!(
                "hier bin ich: KOPIEGRUND an=1 (je abgelehnter Ziel-Ressource und Grund eine Zeile, dedupliziert)"
            );
        }
        on
    })
}

/// The `(destination, reason)` pairs already named.
static SAID: Mutex<Vec<(usize, &'static str)>> = Mutex::new(Vec::new());

/// The gate refused a copy onto `destination` (`destination == 0`: the copy
/// location named no resource) for `why`, recorded by our path `wo`.
pub(crate) fn refused(destination: usize, why: &'static str, wo: &'static str) {
    if destination == 0 || !on() {
        return;
    }
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.contains(&(destination, why)) {
        return;
    }
    said.push((destination, why));
    let n = said.len();
    // Keep a long run's list bounded (the first 4096 pairs are plenty).
    if said.len() >= 4096 {
        said.clear();
    }
    drop(said);
    eprintln!("hier bin ich: KOPIEGRUND ziel=0x{destination:x} grund={why} wo={wo} n={n}");
}

#[cfg(test)]
mod tests {
    use super::{on, refused};

    /// Off by default: nothing is recorded and nothing is said.
    #[test]
    fn kopie_grund_is_off_by_default() {
        if std::env::var("VICTORY_KOPIE_GRUND").is_ok() {
            eprintln!("skipping: VICTORY_KOPIE_GRUND is set in this shell");
            return;
        }
        assert!(!on());
        refused(0x1000, "groesse", "test");
        assert!(super::SAID.lock().unwrap_or_else(|e| e.into_inner()).is_empty());
    }
}
