//! N3 / X232: `VICTORY_ALIAS_PAARE=1` (Vorgabe **AUS**) — **nur messen**.
//!
//! Wozu: der Titel schiebt seine komprimierten Texturen aus einem R32_UINT-
//! Puffer in BC2-Texturen; auf der Konsole ist das dieselbe Textur, auf dem
//! Host sind es zwei. [`crate::resource::alias_of`] verknuepft beide nur, wenn
//! `element()` beider Formate gleich ist — und `element(42)` (R32_UINT) und
//! `element(67)` (BC2_TYPELESS) sind **beide `(4, 1)`** (`resource.rs:145`),
//! also kommt das Paar bis in [`crate::texture::alias`] und wird dort von der
//! Footprint-Pruefung (`alike`) abgewiesen. Genau dort — und **nur** dort —
//! zaehlt diese Sonde, wie viele solcher Paare es gibt und wie sie aussehen.
//!
//! Sie aendert **nichts**: kein Kopieren, kein Layout, keine Entscheidung. Ohne
//! den Schalter ist jeder Aufruf ein `OnceLock`-Blick, sonst nichts. Mit dem
//! Schalter: eine Zeile je 10 s (kumulativ, je (Ziel,Quelle)-Paar nur einmal
//! gezaehlt), sonst keine Ausgabe.
//!
//! ```text
//! hier bin ich: aliaspaare gesamt=<n> formatfremd=<n> bctarget=<n> roh=<n>
//! ```
//!
//! - `gesamt` — verschiedene (Ziel,Quelle)-Paare, die `texture::alias` erreicht.
//! - `formatfremd` — davon Paare, deren Format-**Familie** oder Blockgroesse
//!   abweicht (dieselbe Regel, mit der der Schwesterbaum `alias_raw` begruendet:
//!   `family_differs || size_differs`).
//! - `bctarget` — davon Paare, deren **Ziel** blockkomprimiert ist (BCx).
//! - `roh` — davon Paare, deren **Byte-Zahl** auf beiden Seiten gleich ist:
//!   eine rohe 1:1-Byte-Kopie waere byteweise vollstaendig (das ist der Fall,
//!   den `VICTORY_ALIAS_RAW` ausfuehren wuerde; hier nur gezaehlt).
//!
//! Die Byte-Zahl je Seite wird aus ihrer eigenen Beschreibung ueber **alle**
//! Mips und Schichten gerechnet (`bytes_of`), wie in der Quelle `alias_paare.rs`
//! (bau-neu26). `roh` behauptet nur etwas, wenn beide Formate in der Tabelle
//! stehen — sonst bleibt es ungezaehlt.

use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER, D3D12_RESOURCE_DIMENSION_TEXTURE3D,
};

use crate::object::This;

/// `VICTORY_ALIAS_PAARE=1` (Vorgabe aus). Also `VICTORY_ALIAS_PROBE=1` turns
/// this census on (Auftrag H): the probe's line reads these very counters, so
/// the pairs are not counted a second time.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        crate::switch::on("VICTORY_ALIAS_PAARE") || crate::switch::flag_on("VICTORY_ALIAS_PROBE")
    })
}

/// Die schon gezaehlten Paare: (Ziel, Quelle). Ein Paar zaehlt einmal.
static SEEN: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
static GESAMT: AtomicU64 = AtomicU64::new(0);
static FORMATFREMD: AtomicU64 = AtomicU64::new(0);
static BCTARGET: AtomicU64 = AtomicU64::new(0);
static ROH: AtomicU64 = AtomicU64::new(0);
static LAST_SUM_MS: AtomicU64 = AtomicU64::new(0);

/// Eine Zeile hoechstens alle `ms` (`host::now_ms`), und nur einer schreibt.
fn once_per(stamp: &AtomicU64, ms: u64) -> bool {
    let now = crate::host::now_ms();
    let prev = stamp.load(Relaxed);
    if prev != 0 && now.saturating_sub(prev) < ms {
        return false;
    }
    stamp
        .compare_exchange(prev, now.max(1), Relaxed, Relaxed)
        .is_ok()
}

/// Blockmasse `(Bx, By)` und Bytes je Block (`B`) eines Formats — die Tabelle
/// der Quelle `alias_paare.rs` (bau-neu26), wortgleich. `67` (BC2_TYPELESS)
/// steht als 4x4/16 darin; die Luecke der Tabelle in `texture.rs` ist der
/// Gegenstand der Frage, nicht ihre Antwort.
pub(crate) fn block_of(format: i32) -> Option<((u64, u64), u64)> {
    Some(match format {
        // BC1, BC4 (8 B je 4x4-Block), typeless eingeschlossen.
        70..=72 | 79..=81 => ((4, 4), 8),
        // BC2 (auch 67), BC3, BC5, BC6H, BC7: 16 B je 4x4-Block.
        67 | 73..=78 | 82..=84 | 94..=99 => ((4, 4), 16),
        // Unkomprimiert: Bytes je Texel.
        28..=32 | 41..=49 | 87..=93 => ((1, 1), 4),
        34..=37 | 51..=56 | 85 | 86 => ((1, 1), 2),
        61..=66 => ((1, 1), 1),
        2..=4 | 10..=13 | 26 | 27 | 57..=60 => ((1, 1), 8),
        6..=9 | 14..=17 | 24 | 25 => ((1, 1), 16),
        _ => return None,
    })
}

/// Ist `format` blockkomprimiert (BCx)? `67` ist BC2_TYPELESS.
pub(crate) fn is_bc(format: i32) -> bool {
    matches!(format, 67 | 70..=72 | 73..=78 | 79..=84 | 94..=99)
}

/// Die Bytes, die eine Seite nach ihrer eigenen Beschreibung braucht: ueber
/// alle Mips und Schichten, Block fuer Block (Quelle `alias_paare.rs`).
/// `None`: ein Format steht in keiner Tabelle, oder die Masse sind 0.
pub(crate) fn bytes_of(format: i32, width: u64, height: u32, depth: u32, mips: u32, volume: bool) -> Option<u64> {
    let ((bw, bh), bytes) = block_of(format)?;
    if width == 0 || height == 0 {
        return None;
    }
    let levels = u64::from(mips.max(1));
    let mut total = 0u64;
    for level in 0..levels {
        let w = (width >> level).max(1);
        let h = u64::from((height >> level).max(1));
        let blocks_w = w.div_ceil(bw);
        let blocks_h = h.div_ceil(bh);
        let slices = if volume {
            u64::from(depth.max(1) >> level).max(1)
        } else {
            1
        };
        total = total.saturating_add(blocks_w.saturating_mul(blocks_h).saturating_mul(bytes).saturating_mul(slices));
    }
    Some(total)
}

fn bytes_of_desc(desc: &D3D12_RESOURCE_DESC) -> Option<u64> {
    if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        return Some(desc.Width.max(1));
    }
    bytes_of(
        desc.Format.0,
        desc.Width,
        desc.Height,
        u32::from(desc.DepthOrArraySize),
        u32::from(desc.MipLevels),
        desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D,
    )
}

/// Ein Paar, das `texture::alias` erreicht hat. `to` ist die gelegte Sicht
/// (Ziel), `from` die vom Host beschriebene Textur (Quelle).
pub(crate) fn pair(placed: This, source: This, from_desc: &D3D12_RESOURCE_DESC, to_desc: &D3D12_RESOURCE_DESC) {
    if !on() {
        return;
    }
    let key = (placed as usize, source as usize);
    {
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        if seen.contains(&key) {
            return;
        }
        seen.push(key);
    }
    GESAMT.fetch_add(1, Relaxed);
    let (from_f, to_f) = (from_desc.Format.0, to_desc.Format.0);
    let family_differs = crate::resource::family(from_f as u32) != crate::resource::family(to_f as u32);
    let size_differs = match (block_of(from_f), block_of(to_f)) {
        (Some((_, a)), Some((_, b))) => a != b,
        _ => false,
    };
    if family_differs || size_differs {
        FORMATFREMD.fetch_add(1, Relaxed);
    }
    if is_bc(to_f) {
        BCTARGET.fetch_add(1, Relaxed);
    }
    if let (Some(a), Some(b)) = (bytes_of_desc(from_desc), bytes_of_desc(to_desc))
        && a != 0
        && a == b
    {
        ROH.fetch_add(1, Relaxed);
    }
    sum();
}

/// The two numbers the plan's `alias_probe` line asks for: `pairs`, the pairs
/// whose formats differ, and `raw_rowmajor`, of those the ones whose byte count
/// matches on both sides - the case a raw row-major copy would complete.
pub(crate) fn counts_foreign() -> (u64, u64) {
    (FORMATFREMD.load(Relaxed), ROH.load(Relaxed))
}

/// Die Summenzeile, hoechstens einmal je 10 s.
pub(crate) fn sum() {
    if !on() || !once_per(&LAST_SUM_MS, 10_000) {
        return;
    }
    eprintln!(
        "hier bin ich: aliaspaare gesamt={} formatfremd={} bctarget={} roh={}",
        GESAMT.load(Relaxed),
        FORMATFREMD.load(Relaxed),
        BCTARGET.load(Relaxed),
        ROH.load(Relaxed)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BC2 (67) ist 4x4/16 — dieselbe Annahme wie in der Quelle.
    #[test]
    fn bc2_ist_sechzehn_bytes_je_block() {
        assert_eq!(block_of(67), Some(((4, 4), 16)));
        assert_eq!(block_of(73), Some(((4, 4), 16)));
        assert_eq!(block_of(71), Some(((4, 4), 8)));
        assert_eq!(block_of(42), Some(((1, 1), 4)));
    }

    /// 1920x1080 BC2 mit vollem Mip-Kegel: 16 B je 4x4-Block, 480x270 Bloecke.
    #[test]
    fn bc2_bytes_mit_mipkegel() {
        let eine_ebene = bytes_of(67, 1920, 1080, 1, 1, false).unwrap();
        assert_eq!(eine_ebene, 480u64 * 270 * 16);
        let zwei = bytes_of(67, 1920, 1080, 1, 2, false).unwrap();
        assert_eq!(zwei, 480u64 * 270 * 16 + 240 * 135 * 16);
    }

    /// R32_UINT ist linear 4 B je Texel; derselbe Speicher braucht 1920x270
    /// Texel, nicht 1920x1080.
    #[test]
    fn r32uint_ist_vier_bytes_je_texel() {
        assert_eq!(bytes_of(42, 1920, 270, 1, 1, false).unwrap(), 1920u64 * 270 * 4);
        assert_eq!(
            bytes_of(42, 1920, 270, 1, 1, false).unwrap(),
            bytes_of(67, 1920, 1080, 1, 1, false).unwrap()
        );
    }

    /// Unbekannte Formate behaupten nichts.
    #[test]
    fn unbekanntes_format_ist_unbekannt() {
        assert_eq!(block_of(1), None);
        assert_eq!(bytes_of(1, 64, 64, 1, 1, false), None);
    }
}
