//! N8 (c) — `VICTORY_TRACE_PROGRAMS=<hash>[,<hash>…]` (Vorgabe **AUS**): die
//! Zeichnen-Spur wird fuer **jeden** Draw geschrieben, dessen Vertex- oder
//! Pixel-Programm hier genannt ist — unabhaengig davon, ob die ersten 64 Draws
//! des Laufs schon durch sind (`draw.rs` `trace`, `:5621`, `logged`).
//!
//! Uebertragen aus `bau-neu26/crates/victory-gpu/src/trace_programs.rs`. Die
//! Spur selbst (`draw.rs` `trace`) nennt die Zielformate und -groessen und jede
//! Bindung, die ein Draw liest. Ungenannt kostet sie eine Zeile je Draw (ein
//! Lauf mit `VICTORY_LOG=debug` schrieb 30 MB in vier Minuten), und die ersten
//! 64 Draws eines Laufs sind selten die, nach denen gefragt wird. Die Programme
//! zu nennen haelt das Log klein und legt die Zeilen dorthin, wo die Frage ist.
//!
//! Ein Programm ist hier das, was `pipeline::host::HostPipeline::name` fuehrt:
//! die Shader `stage hash` mit `+` verbunden (zum Beispiel
//! `vertex c5310733a1b2c3d4+pixel 5460ce5f99887766`). Verglichen wird klein
//! geschrieben, ein Name genuegt.
//!
//! Beobachtung nur: nichts wird anders gezeichnet, kein Cache-Schluessel
//! bewegt sich.

use std::sync::OnceLock;

/// Die Programme eines Schalterwerts, klein geschrieben. **Rein**, damit ein
/// Test nicht den Einmal-Cache von [`programs`] braucht.
pub(crate) fn programs_value(value: Option<&str>) -> Vec<String> {
    value
        .unwrap_or_default()
        .split(',')
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect()
}

/// Die Programme des Schalters, klein geschrieben.
fn programs() -> &'static Vec<String> {
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    LIST.get_or_init(|| programs_value(std::env::var("VICTORY_TRACE_PROGRAMS").ok().as_deref()))
}

/// `VICTORY_TRACE_PROGRAMS=<hash>[,…]` (Vorgabe **AUS**).
pub(crate) fn on() -> bool {
    !programs().is_empty()
}

/// Ob eines der Programme in `label` steht. Verglichen wird klein geschrieben.
pub(crate) fn label_matches(list: &[String], label: &str) -> bool {
    if list.is_empty() {
        return false;
    }
    let label = label.to_ascii_lowercase();
    list.iter().any(|want| label.contains(want.as_str()))
}

/// Ob das Programm dieses Pipelines-Handles in der Liste steht.
pub(crate) fn wants(this: crate::object::This) -> bool {
    if this.is_null() || !on() {
        return false;
    }
    let Some(p) = crate::pipeline::host_pipeline(this) else {
        return false;
    };
    label_matches(programs(), &p.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Liste wird getrimmt, klein geschrieben und leere Stuecke fallen weg.
    #[test]
    fn the_list_is_clean() {
        let list = programs_value(Some("C5310733A1B2C3D4, 2fa687db11223344"));
        assert_eq!(list, vec!["c5310733a1b2c3d4".to_owned(), "2fa687db11223344".to_owned()]);
        assert!(programs_value(None).is_empty());
        assert!(programs_value(Some(" , ,")).is_empty());
    }

    /// Ein Wort der Liste in einem Programmlabel trifft; ein fremdes nicht.
    #[test]
    fn a_name_in_the_label_matches() {
        let list = programs_value(Some("c5310733a1b2c3d4,2fa687db11223344"));
        assert!(label_matches(&list, "vertex c5310733a1b2c3d4+pixel 5460ce5f99887766"));
        assert!(label_matches(&list, "pixel aaaaaaaa_bbbbbbbb+vertex 2fa687db11223344"));
        assert!(!label_matches(&list, "vertex aaaaaaaa+bbbbbbbb"));
        assert!(!label_matches(&[], "vertex aaaaaaaa+pixel bbbbbbbb"));
    }
}
