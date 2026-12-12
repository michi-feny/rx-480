//! N8 (d) — `ExecuteIndirect`s `MaxCommandCount` gegen den Argumentpuffer.
//!
//! Aus `bau-neu26/crates/victory-gpu/src/ei_max.rs` (F168). Der Titel gibt uns
//! seine „records"; wir reichen sie weiter. Ist `max * stride` groesser als der
//! Argumentpuffer, liest die Karte Argument-Records **hinter** dem Puffer —
//! Muellbefehle, die keine Klemme von uns sieht: die Host-Klemme und der
//! Klemmen-Shader arbeiten auf dem, was der Puffer haelt, nicht auf dem, was die
//! Karte danach liest.
//!
//! Der Anschluss in diesem Baum sind die zwei Stellen, an denen die Records
//! eines indirekten Aufrufs wirklich geklemmt werden: `indirect::bound`
//! (`indirect.rs:603`) und `indirect::bound_ahead` (`indirect.rs:624`) mit
//! `spec = (kind, stride, records)` und dem Puffer, aus dem gelesen wird.
//!
//! Vorgabe **AUS**, und das ist hier wichtig: die Quelle kuerzt `max` von sich
//! aus (`VICTORY_EI_CLAMP=0` schaltet das Kuerzen ab). Hier wird **nicht**
//! gekuerzt, solange der Schalter nicht gesetzt ist — ohne ihn ist
//! [`clamp`] die Identitaet, dieselben Records, dieselbe Arbeit.
//!
//! ```text
//! hier bin ich: EI max=<n> stride=<s> puffer=<b> art=<draw|indexed|dispatch|mesh|…> quelle=<titel|eigen>
//! hier bin ich: EI geklemmt max=<n> passt=<n> stride=<s> puffer=<b> art=… quelle=…
//! ```
//!
//! Die erste Zeile allein beantwortet, ob der Titel mehr verlangt, als sein
//! eigener Puffer haelt. Sie steht einmal je Aufrufform — ein Lauf mit 99
//! Aufrufen je Frame schreibt also eine Handvoll Zeilen, nicht Tausende.

use std::sync::Mutex;

/// `VICTORY_EI_CLAMP=1` (Vorgabe **AUS**): ob `max` auf das gekuerzt wird, was
/// in den Puffer passt. Ohne den Schalter wird nur gemessen.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_EI_CLAMP");
        eprintln!("hier bin ich: EI VICTORY_EI_CLAMP={} (Vorgabe aus, 1 = auch kuerzen)", u8::from(on));
        on
    })
}

/// Die Art in Worten: `0` draw, `1` indexed, `2` dispatch, `10` mesh draw.
pub(crate) fn art(kind: u32) -> &'static str {
    match kind {
        0 => "draw",
        1 => "indexed",
        2 => "dispatch",
        10 => "mesh",
        11 | 12 => "mesh-gruppen",
        _ => "andere",
    }
}

/// Kuerzt `max` auf die Records, die `bytes` bei `stride` je Stueck halten, und
/// sagt die Form (einmal) und die Kuerzung (einmal je Form). Liefert die Zahl,
/// die ausgefuehrt werden soll.
pub(crate) fn clamp(kind: u32, source: &str, max: u32, stride: u32, bytes: u64) -> u32 {
    if stride == 0 {
        return max;
    }
    let fits = (bytes / u64::from(stride)).min(u64::from(u32::MAX)) as u32;
    let cut = on() && u64::from(max) > u64::from(fits);
    let key = format!("{}|{source}|{max}|{stride}|{bytes}|{}", art(kind), u8::from(cut));
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if said.iter().any(|k| k == &key) {
            return if cut { fits } else { max };
        }
        said.push(key);
    }
    if cut {
        eprintln!(
            "hier bin ich: EI geklemmt max={max} passt={fits} stride={stride} puffer={bytes} art={} quelle={source}",
            art(kind)
        );
        fits
    } else {
        eprintln!(
            "hier bin ich: EI max={max} stride={stride} puffer={bytes} art={} quelle={source}",
            art(kind)
        );
        max
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ohne Schalter kuerzt `clamp` nichts — die Vorgabe ist AUS.
    #[test]
    fn without_the_switch_nothing_is_cut() {
        if std::env::var_os("VICTORY_EI_CLAMP").is_some() {
            eprintln!("skipping: VICTORY_EI_CLAMP is set in this shell");
            return;
        }
        assert_eq!(clamp(0, "test", 1000, 16, 1600), 1000);
    }

    /// Ein Stride von 0 laesst die Zahl, wie sie ist.
    #[test]
    fn a_zero_stride_leaves_the_count() {
        assert_eq!(clamp(0, "test", 4096, 0, 1024), 4096);
    }

    /// Die Art hat fuer die vier indirekten Aufrufe einen Namen.
    #[test]
    fn every_kind_has_a_name() {
        assert_eq!(art(0), "draw");
        assert_eq!(art(1), "indexed");
        assert_eq!(art(2), "dispatch");
        assert_eq!(art(10), "mesh");
        assert_eq!(art(99), "andere");
    }
}
