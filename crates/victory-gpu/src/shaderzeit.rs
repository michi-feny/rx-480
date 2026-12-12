//! N8 (c) — **welches Programm kostet**: die Zeit je Pipeline-Bau, die Top 8.
//!
//! Uebertragen aus `bau-neu26/crates/victory-gpu/src/shaderzeit.rs` (die
//! Zeitseite; deren Cache-Seite `VICTORY_SHADERCACHE` gibt es hier schon als
//! `shader_cache.rs`, und sie wird nicht angefasst).
//!
//! Die Zeit wird dort genommen, wo gebaut wird: um den `create`-Verschluss von
//! `library::pipeline` (`pipeline/library.rs:551`), also inclusive
//! `CreateGraphicsPipelineState`/`CreateComputePipelineState` im Treiber.
//! Gezaehlt wird je Programmlabel (`library::label`, der Shader-Text eines
//! Programms, gesetzt in `pipeline/host.rs` `HostPipeline::new`).
//!
//! Vorgabe **AUS** (`VICTORY_SHADERZEIT=1`). Einmal je 10 s hoechstens acht
//! Zeilen, absteigend nach Summe:
//!
//! ```text
//! hier bin ich: SHADERZEIT nummer=<n> n=<n> summe_ms=<n> max_ms=<n> anteil=<%> name=<…>
//! ```
//!
//! und eine Summenzeile:
//!
//! ```text
//! hier bin ich: SHADERZEIT summe bauten=<n> ms=<n> kalt=<n> namen=<n>
//! ```
//!
//! `anteil` ist der Anteil an allen gemessenen Bauzeiten (ganzzahlig).
//! Beobachtung nur: nichts wird umsortiert, nichts wird schneller gebaut.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Ein Programmlabel und seine Zeiten.
#[derive(Default, Clone)]
struct Entry {
    name: String,
    n: u64,
    sum_ms: u64,
    max_ms: u64,
}

static ENTRIES: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
static TOTAL_MS: AtomicU64 = AtomicU64::new(0);
static BUILDS: AtomicU64 = AtomicU64::new(0);
static LAST_MS: AtomicU64 = AtomicU64::new(0);
/// Wie viele Namen hoechstens gefuehrt werden (die anderen fallen unter
/// `andere`).
const NAMES: usize = 256;

/// `VICTORY_SHADERZEIT=1` (Vorgabe **AUS**).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_SHADERZEIT");
        if on {
            eprintln!("hier bin ich: SHADERZEIT an (je 10 s die {0} teuersten Programme, hoechstens 8 Zeilen)", NAMES);
        }
        on
    })
}

/// Ein Bau hat `us` Mikrosekunden gedauert; `name` ist das Programmlabel.
pub(crate) fn took(name: &str, us: u64) {
    if !on() {
        return;
    }
    let ms = us / 1000;
    BUILDS.fetch_add(1, Ordering::Relaxed);
    TOTAL_MS.fetch_add(ms, Ordering::Relaxed);
    {
        let mut entries = ENTRIES.lock().unwrap_or_else(|e| e.into_inner());
        match entries.iter().position(|e| e.name == name) {
            Some(at) => {
                let entry = &mut entries[at];
                entry.n += 1;
                entry.sum_ms += ms;
                entry.max_ms = entry.max_ms.max(ms);
            }
            None if entries.len() < NAMES => entries.push(Entry {
                name: name.to_owned(),
                n: 1,
                sum_ms: ms,
                max_ms: ms,
            }),
            None => {}
        }
    }
    roll();
}

/// Einmal je 10 s die Zeilen.
fn roll() {
    let now = crate::host::now_ms();
    let last = LAST_MS.load(Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) < 10_000 {
        return;
    }
    if LAST_MS.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return;
    }
    let total = TOTAL_MS.load(Ordering::Relaxed);
    let builds = BUILDS.load(Ordering::Relaxed);
    if builds == 0 {
        return;
    }
    let mut entries = {
        let entries = ENTRIES.lock().unwrap_or_else(|e| e.into_inner());
        entries.clone()
    };
    entries.sort_unstable_by(|a, b| b.sum_ms.cmp(&a.sum_ms).then_with(|| a.name.cmp(&b.name)));
    for (nummer, entry) in entries.iter().take(8).enumerate() {
        let anteil = if total == 0 { 0 } else { entry.sum_ms * 100 / total };
        eprintln!(
            "hier bin ich: SHADERZEIT nummer={} n={} summe_ms={} max_ms={} anteil={anteil}% name={}",
            nummer + 1,
            entry.n,
            entry.sum_ms,
            entry.max_ms,
            entry.name.chars().take(60).collect::<String>()
        );
    }
    eprintln!(
        "hier bin ich: SHADERZEIT summe bauten={builds} ms={total} namen={}",
        entries.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ohne Schalter zaehlt nichts — die Vorgabe ist AUS.
    #[test]
    fn off_by_default() {
        if std::env::var_os("VICTORY_SHADERZEIT").is_some() {
            eprintln!("skipping: VICTORY_SHADERZEIT is set in this shell");
            return;
        }
        let before = BUILDS.load(Ordering::Relaxed);
        took("test", 5_000);
        assert_eq!(BUILDS.load(Ordering::Relaxed), before);
    }
}
