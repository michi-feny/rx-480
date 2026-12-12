//! N4/Titel-Watchdog — der eigene Haenge-Waechter des Titels, ausgeschaltet
//! (`VICTORY_NO_WATCHDOG=1`; Vorgabe **AUS**, der Waechter bleibt also an).
//!
//! Ein Thread des Titels prueft jede Sekunde einen Herzschlag je Frame und
//! schreibt nach etwa 30 s ohne einen absichtlich an Adresse 0 (ein Absturz, den
//! sein Absturzmelder dann hochlaedt). Auf einem langsamen Wirt hat ein
//! Weltladen Frames dieser Laenge: die Pipelines, auf die ein Frame wartet,
//! waehrend eine Welt laedt. Die beiden Patches sind ScarlettPorts
//! (`VICTORY_NO_WATCHDOG`, GPL-3), uebernommen aus dem rx580-Baum (`74086b9`)
//! fuer den einen Build, fuer den sie gefunden wurden: der Sprung der Pruefung
//! ueber den Countdown, und der Speicher nach 0 im GPU-Lost-Handler zu einem
//! No-Op gemacht. Jeder wird nur dort geschrieben, wo die Bytes des Titels die
//! erwarteten sind.
//!
//! Unterschied zum rx580-Baum: dort gelten die Patches, **sofern nicht**
//! `VICTORY_NO_WATCHDOG=0` gesetzt ist; hier gelten sie nur, wenn der Schalter
//! ausdruecklich einschaltet — die Vorgabe eines neuen Schalters ist in diesem
//! Baum AUS, und ohne Schalter darf nichts anders sein.
//!
//! `threads.rs:130` (die Schleife) und `:142` (`end_other_threads` in
//! `detach_all`) sind unser **eigener** Warte- und Abbauweg beim Prozessende;
//! dieser Baustein fasst ihn nicht an — er gehoert dem Loader und schuetzt davor,
//! dass ein Titelthread beim Beenden den Heap- oder Loader-Lock haelt.

use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Der Build, fuer den die Patches sind (der Anfang seines Hashes).
const BUILD: &str = "b99f876b74d4a77f";

/// (rva, die Bytes des Titels, unsere).
const PATCHES: [(usize, &[u8], &[u8]); 2] = [
    (
        0x221_5c27,
        &[0x48, 0x8B, 0x05, 0x1A, 0x07, 0xFA, 0x04],
        &[0xEB, 0x18, 0x90, 0x90, 0x90, 0x90, 0x90],
    ),
    (
        0x23c_f683,
        &[0xC7, 0x04, 0x25, 0x00, 0x00, 0x00, 0x00, 0x21, 0xD4, 0x8B, 0x4D],
        &[0x66, 0x66, 0x2E, 0x0F, 0x1F, 0x84, 0x00, 0x00, 0x00, 0x00, 0x00],
    ),
];

/// Die Zeile, die sagt, dass der Schalter an ist.
const MARKER: &str = "hier bin ich: HANG watchdog=aus";

/// Ob der Schalter einschaltet (`VICTORY_NO_WATCHDOG=1`). Vorgabe **AUS**: nur
/// `1`, `yes`, `on`, `true` schalten ein.
pub fn no_watchdog() -> bool {
    std::env::var("VICTORY_NO_WATCHDOG")
        .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "yes" | "on" | "true"))
}

/// Druckt die Marke einmal je Prozess (auch ohne abgebildeten Titel).
fn mark() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| eprintln!("{MARKER}"));
}

/// Druckt die Marke des Schalters, ohne einen abgebildeten Titel zu brauchen
/// (ein Trockenlauf).
pub fn note_switch() {
    if no_watchdog() {
        mark();
    }
}

/// Schaltet den Waechter im abgebildeten Titel bei `base` (`size` Bytes) ab,
/// wenn der Schalter an ist und es der Build aus [`BUILD`] ist (`hash`: der des
/// Originals, hexadezimal). Gibt zurueck, wie viele Patches geschrieben wurden.
pub fn disable_title_watchdog(base: usize, size: usize, hash: &str) -> usize {
    if !no_watchdog() || !hash.starts_with(BUILD) {
        return 0;
    }
    mark();
    let mut done = 0;
    for (rva, theirs, ours) in PATCHES {
        if rva + theirs.len() > size {
            continue;
        }
        let at = (base + rva) as *mut u8;
        // SAFETY: inside the mapped image (checked above).
        let now = unsafe { std::slice::from_raw_parts(at, theirs.len()) };
        if now == ours {
            done += 1;
            continue;
        }
        if now != theirs {
            eprintln!("VIctory: title watchdog: unexpected bytes at title+{rva:#x}, left alone");
            continue;
        }
        let mut old = 0;
        // SAFETY: our own process's mapped image; the protection is put back.
        unsafe {
            if VirtualProtect(at.cast(), ours.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                eprintln!("VIctory: title watchdog: title+{rva:#x} could not be made writable");
                continue;
            }
            std::ptr::copy_nonoverlapping(ours.as_ptr(), at, ours.len());
            VirtualProtect(at.cast(), ours.len(), old, &mut old);
            let _ = FlushInstructionCache(GetCurrentProcess(), at.cast(), ours.len());
        }
        done += 1;
    }
    // F56: how many of the two sites carry our bytes, and where the first is.
    eprintln!(
        "hier bin ich: W3 watchdog geschrieben={done}/{} bei title+{:#x} (Abbild {base:#x})",
        PATCHES.len(),
        PATCHES[0].0,
    );
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    /// N4: ohne Schalter schaltet nichts ein — und ohne Schalter wird auch kein
    /// Byte angefasst, selbst wenn Bild und Hash passen.
    #[test]
    fn the_switch_is_off_by_default() {
        if std::env::var_os("VICTORY_NO_WATCHDOG").is_some() {
            eprintln!("skipping: VICTORY_NO_WATCHDOG is set in this shell");
            return;
        }
        assert!(!no_watchdog());
        note_switch();
        // A copy of the title's own bytes: nothing may change in it.
        let mut image = PATCHES[0].1.to_vec();
        let base = image.as_mut_ptr() as usize;
        let size = image.len();
        assert_eq!(disable_title_watchdog(base, size, BUILD), 0);
        assert_eq!(image, PATCHES[0].1);
    }

    /// The patches are as long as the bytes they replace, and ours differ.
    #[test]
    fn the_patches_fit_their_sites() {
        assert_eq!(PATCHES[0].1.len(), PATCHES[0].2.len());
        assert_eq!(PATCHES[1].1.len(), PATCHES[1].2.len());
        for (_, theirs, ours) in PATCHES {
            assert_ne!(theirs, ours);
        }
    }
}
