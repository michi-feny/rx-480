//! N4/Abort-Patch — das Fatal-Abort des Titels und ein Schalter, der das Fatal
//! herausnimmt (`VICTORY_ABORT_PATCH=1`, **Vorgabe AUS**).
//!
//! `+0x23cf620` schlaegt einen Namen nach (es baut `GPU Loc Sig` auf seinem
//! Stapel, jedes Byte um seinen Index verschoben), prueft ein Byte der Antwort
//! und schreibt dann — auf beiden Wegen — `0x4d8bd421` an Adresse 0, um den
//! Prozess absichtlich zu beenden (`mov dword ptr [0], 0x4d8bd421` bei
//! `+0x23cf683`). Es ist ein `__fastfail`-artiger Abbruch, kein Vergleich, der
//! den Lauf bei einer Abweichung toetet, und er wird aus einem Arbeitsthread
//! erreicht (`crash.rs`: „titles assert with int3, fatal without a debugger").
//!
//! Unser Mesh-Shader-Rueckfall loest ihn etwa fuenf Minuten nach Laufbeginn aus,
//! woraus auch immer die Pipelines des Rueckfalls gemacht sind. Dieser Schalter
//! ersetzt den `mov` durch No-Ops, so dass die Routine in ihren eigenen Epilog
//! faellt und der Aufrufer einfach zurueckkehrt: der Lauf geht mit dem Zustand
//! weiter, den der Titel beanstandet hat. Ob das harmlos ist, ist genau die
//! Frage, fuer die es diesen Schalter gibt — ein vollstaendiges Bild, das
//! weiterlaeuft, sagt, die Pruefung war ein Netz und keine Reparatur; ein
//! falsches Bild, ein Haenger oder ein Geraeteverlust sagt, sie meldete etwas
//! Echtes.
//!
//! **Bekannter Befund (w407):** mit `VICTORY_ABORT_PATCH=0` — also **ohne**
//! Patch — starb der Prozess an `+0x2215c35`, der zweiten Schreibstelle
//! ([`ABORTS`]`[1]`, „der Aufrufer schreibt 0, wenn kein Fehlermelder gesetzt
//! ist"). Wer beide Stellen patcht, nimmt auch diesen Weg heraus; wer nur die
//! erste nimmt, landet dort. Deshalb schreibt dieser Baustein **beide**, wenn
//! der Schalter an ist, und meldet je Stelle, was geworden ist.
//!
//! Unterschied zum Herkunftsbaum: dort gelten die Patches, **sofern nicht**
//! `VICTORY_ABORT_PATCH=0` gesetzt ist. Hier gelten sie nur, wenn der Schalter
//! ausdruecklich `1`/`on`/`true`/`yes` sagt — die Vorgabe eines neuen Schalters
//! ist in diesem Baum AUS, und ohne Schalter darf nichts anders sein.

use crate::frame_rate::Patched;
use crate::resolution::{Site, write};

/// `mov dword ptr [0], 0x4d8bd421` — der Abbruch selbst, und die zweite Stelle,
/// in die sein Aufrufer faellt, wenn der Fehlermelder, den er rufen will,
/// `NULL` ist (`+0x2215c27`: laden, pruefen, `je` hierher, `mov dword ptr
/// [0], 0`). Ohne die erste laeuft ein Lauf in die zweite — das ist der Stand
/// der Messung: ein Fehler wird wirklich erkannt, und es gibt keinen Melder,
/// dem man ihn geben koennte.
pub const ABORTS: [Site; 2] = [
    Site {
        at: 0x23cf683,
        what: "the fatal abort's write to address 0",
        bytes: &[0xc7, 0x04, 0x25, 0x00, 0x00, 0x00, 0x00, 0x21, 0xd4, 0x8b, 0x4d],
    },
    Site {
        at: 0x2215c35,
        what: "the caller's write to address 0 when no error reporter is set",
        // The write, then the `int3` that ends the process if the write
        // itself did not (0x80000003, which is where a run lands once only
        // the write is taken out).
        bytes: &[0xc7, 0x04, 0x25, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xcc],
    },
];

/// No-Ops von der Laenge des Abbruchs: der Epilog der Routine folgt, sie kehrt
/// also zu ihrem Aufrufer zurueck.
pub fn nops(len: usize) -> Vec<u8> {
    vec![0x90; len]
}

/// Ob der Schalter das Fatal herausnehmen soll. Vorgabe **AUS**: nur `1`, `on`,
/// `true`, `yes` (ohne Ruecksicht auf Gross- und Kleinschreibung) schalten ein;
/// alles andere — auch `0` und ein leerer Wert — laesst den Titel, wie er ist.
pub fn asked() -> bool {
    std::env::var("VICTORY_ABORT_PATCH")
        .map(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "on" | "true" | "yes"
            )
        })
        .unwrap_or(false)
}

/// Wendet an, was `VICTORY_ABORT_PATCH` verlangt; eine Zeile im Log und auf der
/// Standardausgabe. Ohne den Schalter wird nichts angefasst.
///
/// # Safety
/// Das Abbild von `size` Bytes bei `base` bleibt abgebildet, und kein Thread
/// fuehrt seinen Code aus.
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize) {
    if !asked() {
        return;
    }
    for site in ABORTS {
        // SAFETY: the caller's promise.
        let done = unsafe { write(base, size, &site, &nops(site.bytes.len())) };
        match done {
            Patched::Done => {
                tracing::info!(
                    site = %format_args!("{:#x}", site.at),
                    what = site.what,
                    "abort patch: the fatal write is a return now; a run that keeps going says the check was a net"
                );
                println!(
                    "abort patch: the fatal abort at title+{:#x} returns instead of ending the process ({})",
                    site.at, site.what
                );
            }
            Patched::Differs => {
                tracing::warn!(
                    site = %format_args!("{:#x}", site.at),
                    "abort patch: another build of the title (its bytes differ) - left alone"
                );
            }
            Patched::Failed(why) => {
                tracing::warn!(site = %format_args!("{:#x}", site.at), why, "abort patch: not applied");
            }
        }
    }
}

/// Die `GPU Loc Sig`-Probe und ihr Wiederholungs-Test (`+0x23cf0fa`):
/// `test al, al; jne` ueberspringt die Wiederholung, wenn die Probe Erfolg
/// meldet. Gegen unseren Mesh-Shader-Rueckfall gelingt die Probe nie, also
/// fragt der Titel sie endlos und gibt nichts mehr ab. `VICTORY_PROBE_PATCH=1`
/// macht aus dem `jne` ein `jmp`, so dass der Titel seinen eigenen Erfolgsweg
/// nimmt.
pub const PROBE: Site = Site {
    at: 0x23cf0fa,
    what: "the GPU Loc Sig probe's retry branch",
    bytes: &[0x75, 0x0a],
};

/// Ob `VICTORY_PROBE_PATCH` die Probe auf ihren Erfolgsweg schicken soll.
/// Vorgabe **AUS**, wie [`asked`].
pub fn probe_asked() -> bool {
    std::env::var("VICTORY_PROBE_PATCH")
        .map(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "on" | "true" | "yes"
            )
        })
        .unwrap_or(false)
}

/// Wendet `VICTORY_PROBE_PATCH` an; eine Zeile im Log in jedem Fall.
///
/// # Safety
/// Wie [`apply_asked`].
#[cfg(windows)]
pub unsafe fn apply_probe_asked(base: usize, size: usize) {
    if !probe_asked() {
        return;
    }
    // SAFETY: the caller's promise.
    match unsafe { write(base, size, &PROBE, &[0xeb, 0x0a]) } {
        Patched::Done => {
            tracing::info!(
                "probe patch: the GPU Loc Sig retry becomes its success path (title+{:#x})",
                PROBE.at
            );
            println!(
                "probe patch: the GPU Loc Sig probe takes its success path (title+{:#x})",
                PROBE.at
            );
        }
        Patched::Differs => tracing::warn!("probe patch: another build of the title - left alone"),
        Patched::Failed(why) => tracing::warn!(why, "probe patch: not applied"),
    }
}

#[cfg(test)]
mod tests {
    use super::{ABORTS, nops};

    /// N4: ohne Schalter sagt `asked` nein — auch bei `0`, leer oder Unsinn.
    #[test]
    fn the_switch_is_off_without_a_yes() {
        // The tests read the same environment the run does; if a shell sets the
        // switch, the assertion would only test the shell.
        if std::env::var_os("VICTORY_ABORT_PATCH").is_some() || std::env::var_os("VICTORY_PROBE_PATCH").is_some() {
            eprintln!("skipping: an abort/probe switch is set in this shell");
            return;
        }
        assert!(!super::asked());
        assert!(!super::probe_asked());
    }

    /// The no-ops are as long as the bytes they replace, and the two sites are
    /// the two the abort is written at.
    #[test]
    fn the_patches_are_as_long_as_their_sites() {
        for site in ABORTS {
            let n = nops(site.bytes.len());
            assert_eq!(n.len(), site.bytes.len(), "{}", site.what);
            assert!(n.iter().all(|b| *b == 0x90));
        }
        assert_eq!(ABORTS[0].at, 0x23cf683);
        assert_eq!(ABORTS[1].at, 0x2215c35);
    }
}
