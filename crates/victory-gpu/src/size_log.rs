//! Stufe 2 (N5, `VICTORY_SIZE_LOG=1`, Vorgabe **AUS**): die Groessen, aus
//! denen das Bild gemacht wird, einmal je Sekunde.
//!
//! ```text
//! hier bin ich: GROESSE titel=<w>x<h> ziel=<w>x<h> composer=<w>x<h> swapchain=<w>x<h> kosten=<x.y> Mpx/Frame
//! ```
//!
//! * `titel`    - die Groesse, in der der Titel zeichnet (die praesentierte
//!   Textur, `host.rs`, `present_planes`: `desc.Width/Height`).
//! * `ziel`     - `VICTORY_OUTPUT=WxH` in diesem Prozess, sonst `titel`.
//! * `composer` - die Flaeche, die der Zwei-Ebenen-Composer beschreibt. In
//!   diesem Baum zeichnet er **direkt in die Rueckwand**, es gibt kein eigenes
//!   Ziel; die Zahl ist deshalb die der Rueckwand.
//! * `swapchain`- die Rueckwand, die wir anzeigen.
//! * `kosten`   - Pixel der Rueckwand je Frame in Millionen.
//!
//! **Was die Zeile in diesem Baum zeigt:** `titel` und `swapchain` sind hier
//! gleich, weil der Presenter mit der Groesse der praesentierten Textur
//! gemacht wird (`host.rs`, `self.presenter(width, height, format)` in
//! `present_planes`) - ein Unterschied waere ein Fehler, und genau das sagt
//! die Zeile. Die Hochskalierung 1920x1080 -> 3840x2160, die X216/w434 als
//! senkrechte Streifen gemessen hat, liegt **im Titel** bzw. in
//! `VICTORY_HDRSTUFE` (`hdrstufe.rs`) und nicht in einem kleineren
//! Swapchain; `kosten` ist die Zahl, die entscheidet, was eine kleinere
//! Rueckwand sparen wuerde.
//!
//! Portiert aus `bau-neu26` (`crates/victory-gpu/src/size_log.rs`, 102 Zeilen,
//! F153ao), Anschluss an die Stellen dieses Baumes; ohne den Schalter kostet
//! die Datei einen `OnceLock`-Blick je Present.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

static TITLE: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
static SWAPCHAIN: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
static COMPOSER: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

/// `VICTORY_SIZE_LOG=1` (Vorgabe AUS).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_SIZE_LOG");
        if on {
            eprintln!("hier bin ich: GROESSE log an=1 (eine Zeile je Sekunde)");
        }
        on
    })
}

fn set(which: &[AtomicU32; 2], w: u32, h: u32) {
    which[0].store(w, Ordering::Relaxed);
    which[1].store(h, Ordering::Relaxed);
}

fn get(which: &[AtomicU32; 2]) -> Option<(u32, u32)> {
    let (w, h) = (which[0].load(Ordering::Relaxed), which[1].load(Ordering::Relaxed));
    (w != 0 && h != 0).then_some((w, h))
}

/// Die Groesse, in der der Titel zeichnet.
pub(crate) fn note_title(w: u32, h: u32) {
    set(&TITLE, w, h);
}

/// Die Rueckwand, die wir anzeigen.
pub(crate) fn note_swapchain(w: u32, h: u32) {
    set(&SWAPCHAIN, w, h);
}

/// Die Flaeche des Composers (hier: die Rueckwand, siehe Modulkopf).
pub(crate) fn note_composer(w: u32, h: u32) {
    set(&COMPOSER, w, h);
}

/// `VICTORY_OUTPUT=WxH` in diesem Prozess, sonst die Groesse des Titels.
fn wanted() -> Option<(u32, u32)> {
    if let Ok(spec) = std::env::var("VICTORY_OUTPUT")
        && let Some((w, h)) = spec.trim().split_once(['x', 'X'])
        && let (Ok(w), Ok(h)) = (w.trim().parse::<u32>(), h.trim().parse::<u32>())
    {
        return Some((w, h));
    }
    get(&TITLE)
}

fn show(size: Option<(u32, u32)>) -> String {
    size.map_or_else(|| "-".to_owned(), |(w, h)| format!("{w}x{h}"))
}

/// Einmal je Sekunde die Zeile. Wird aus `present_planes` gerufen.
pub(crate) fn tick() {
    if !on() {
        return;
    }
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let now = std::time::Instant::now();
        if let Some(before) = *last
            && now.duration_since(before).as_millis() < 1000
        {
            return;
        }
        *last = Some(now);
    }
    let swapchain = get(&SWAPCHAIN);
    let kosten = swapchain
        .or_else(|| get(&COMPOSER))
        .map_or_else(|| "-".to_owned(), |(w, h)| format!("{:.1}", f64::from(w) * f64::from(h) / 1e6));
    eprintln!(
        "hier bin ich: GROESSE titel={} ziel={} composer={} swapchain={} kosten={kosten} Mpx/Frame",
        show(get(&TITLE)),
        show(wanted()),
        show(get(&COMPOSER)),
        show(swapchain),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_remembered_and_shown() {
        note_title(1920, 1080);
        note_swapchain(3840, 2160);
        note_composer(3840, 2160);
        assert_eq!(get(&TITLE), Some((1920, 1080)));
        assert_eq!(get(&SWAPCHAIN), Some((3840, 2160)));
        assert_eq!(show(get(&COMPOSER)), "3840x2160");
        assert_eq!(show(None), "-");
        assert_eq!(get(&[AtomicU32::new(0), AtomicU32::new(0)]), None);
    }
}
