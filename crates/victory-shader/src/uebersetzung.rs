//! N11 probe: programs the translator leaves without a result.
//!
//! Off by default; `VICTORY_SHADERSONDE=1` turns it on. It changes nothing
//! about a translation: it only counts the containers that end at
//! [`crate::emit`]'s exit without a program the host could run, and says
//! every 10 s on stderr how many and of which family:
//!
//! ```text
//! uebersetzung: fehlt=195 familie=GS_VoxelizeGeneric_f406ea93_Wrapped:96,... erste=<hash>@0xbdcc418
//! ```
//!
//! The first program of each family is also described once, numbers only
//! (`uebersetzung-kopf:`): container and `DXIL` part sizes, the native
//! programs with stage, wave width, VGPRs and code size, the code's first
//! dwords, and whether that code decodes and how often it hands over to
//! another address (`s_setpc_b64`, `s_swappc_b64`: a wrapper that refers
//! elsewhere) — no interpretation.
//!
//! The family name comes from the caller (`with_label`, the archive record's
//! name and offset as `victory translate` reads them). Where no caller sets
//! one, the family is the stage signature the container itself carries
//! (`Gs`, `Gs+Vs`, ...), and `<hash>` is the container's own DXBC digest.
//!
//! `VICTORY_SHADERSONDE_SEKUNDEN` sets the interval (default 10).
//!
//! The order in the family list is count first, so the most frequent family
//! stands in front; the line is written again unchanged while the process
//! runs, and a run with no such program writes nothing.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::{HwStage, NativeProgram, Part};

/// Whether the probe runs (`VICTORY_SHADERSONDE=1`).
fn aktiv() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SHADERSONDE").is_some_and(|v| v == "1"))
}

/// What the caller knows about the container this thread translates.
#[derive(Clone, Default)]
pub struct Etikett {
    /// Hash the cache knows the container by (16 hex digits).
    pub hash: String,
    /// Archive record name, e.g. `GS_VoxelizeGeneric_f406ea93_Wrapped`.
    pub name: String,
    /// Record offset in the archive (what `@` in the log names).
    pub offset: Option<usize>,
}

thread_local! {
    /// The label of the container this thread translates ([`set_label`]).
    static ETIKETT: RefCell<Option<Etikett>> = const { RefCell::new(None) };
}

/// Names the container this thread translates, for [`fehlt`]: `hash` as the
/// cache knows it, the archive record's `name` and `offset` where a caller
/// has them (`victory translate` does). Sticky per thread — a caller sets it
/// before each container it hands to the translator.
pub fn set_label(hash: &str, name: &str, offset: Option<usize>) {
    if !an() {
        return;
    }
    let label = Etikett {
        hash: hash.to_owned(),
        name: name.to_owned(),
        offset,
    };
    ETIKETT.with_borrow_mut(|slot| *slot = Some(label));
}

/// Whether the probe runs (`VICTORY_SHADERSONDE=1`).
pub fn an() -> bool {
    aktiv()
}

/// Containers that ended without a program: total, per family, first.
static FEHLT: AtomicUsize = AtomicUsize::new(0);
static FAMILIEN: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());
static ERSTE: Mutex<Option<String>> = Mutex::new(None);
/// Families whose head has been written.
static KOEPFE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
static GESTARTET: AtomicBool = AtomicBool::new(false);

/// Counts one container that [`crate::emit`] leaves without a program, and
/// describes the first of its family.
pub fn fehlt(container: &[u8], part: &Part<'_>, programme: &[NativeProgram]) {
    if !aktiv() {
        return;
    }
    zaehle(container, part, programme);
}

/// [`fehlt`] without the switch, so a test can count.
fn zaehle(container: &[u8], part: &Part<'_>, programme: &[NativeProgram]) {
    let label = ETIKETT.with_borrow(Clone::clone).unwrap_or_default();
    let family = if label.name.is_empty() {
        stages(programme)
    } else {
        label.name.clone()
    };
    let hash = if label.hash.is_empty() {
        digest(container)
    } else {
        label.hash.clone()
    };
    let offset = label.offset.unwrap_or(part.offset);
    let n = FEHLT.fetch_add(1, Ordering::Relaxed) + 1;
    {
        let mut families = FAMILIEN.lock().unwrap_or_else(|e| e.into_inner());
        *families.entry(family.clone()).or_insert(0) += 1;
    }
    {
        let mut erste = ERSTE.lock().unwrap_or_else(|e| e.into_inner());
        if erste.is_none() {
            *erste = Some(format!("{hash}@{offset:#x}"));
        }
    }
    let neu = KOEPFE.lock().unwrap_or_else(|e| e.into_inner()).insert(family.clone());
    if neu {
        eprintln!("{}", kopf(&family, container, part, programme));
    }
    if n == 1 {
        start();
    }
}

/// Starts the line every `VICTORY_SHADERSONDE_SEKUNDEN` seconds (once).
fn start() {
    if GESTARTET.swap(true, Ordering::Relaxed) {
        return;
    }
    let sekunden = std::env::var("VICTORY_SHADERSONDE_SEKUNDEN")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(10)
        .max(1);
    let thread = std::thread::Builder::new()
        .name("shadersonde".into())
        .spawn(move || {
            loop {
                std::thread::sleep(std::time::Duration::from_secs(sekunden));
                eprintln!("{}", zeile());
            }
        });
    // A host without threads keeps the head lines, which carry the numbers.
    drop(thread);
}

/// The line: how many, of which family (most frequent first), and the first
/// container as `hash@offset`.
pub fn zeile() -> String {
    let n = FEHLT.load(Ordering::Relaxed);
    let mut rows: Vec<(String, usize)> = FAMILIEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(k, v)| (k.clone(), *v))
        .collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let familie = if rows.is_empty() {
        "-".to_owned()
    } else {
        rows.iter()
            .map(|(name, n)| format!("{name}:{n}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    let erste = ERSTE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| "-".to_owned());
    format!("uebersetzung: fehlt={n} familie={familie} erste={erste}")
}

/// The stage signature of a container's native programs, e.g. `Gs` or `Gs+Vs`.
fn stages(programme: &[NativeProgram]) -> String {
    if programme.is_empty() {
        return "ohne-programm".to_owned();
    }
    let mut seen = BTreeSet::new();
    for p in programme {
        seen.insert(p.stage);
    }
    seen.iter()
        .map(|s| format!("{s:?}"))
        .collect::<Vec<_>>()
        .join("+")
}

/// The container's own DXBC digest, 16 hex digits ([`Container::digest`]).
///
/// [`Container::digest`]: crate::Container
fn digest(container: &[u8]) -> String {
    container
        .get(4..20)
        .map(|d| d.iter().map(|b| format!("{b:02x}")).collect::<String>()[..16].to_owned())
        .unwrap_or_else(|| "-".to_owned())
}

/// One family's head, numbers only.
fn kopf(family: &str, container: &[u8], part: &Part<'_>, programme: &[NativeProgram]) -> String {
    let mut out = format!(
        "uebersetzung-kopf: familie={family} container={}B dxil={}B@0x{:x} programme={}",
        container.len(),
        part.data.len(),
        part.offset,
        programme.len()
    );
    for p in programme {
        out.push_str(&format!(
            " | {} code={}B wellen={} vgprs={} layout={} genutzt={} anfang={}",
            format!("{:?}", p.stage),
            p.code.len(),
            if p.wave64 { 64 } else { 32 },
            p.vgprs,
            p.layout.len(),
            p.used.len(),
            anfang(&p.code)
        ));
        out.push_str(&abgabe(&p.code));
    }
    out
}

/// The code's first four dwords, hex.
fn anfang(code: &[u8]) -> String {
    if code.is_empty() {
        return "keiner".to_owned();
    }
    code.chunks_exact(4)
        .take(4)
        .map(|w| format!("{:08x}", u32::from_le_bytes(w.try_into().expect("4 bytes"))))
        .collect::<Vec<_>>()
        .join(" ")
}

/// How the code ends in another address, counted from the decoder.
fn abgabe(code: &[u8]) -> String {
    if code.is_empty() {
        return " befehle=0 abgabe=0".to_owned();
    }
    let Ok(instructions) = crate::gfx10::decode(code) else {
        return " befehle=decode-fehler abgabe=-".to_owned();
    };
    let count = |name: &str| instructions.iter().filter(|i| i.name() == Some(name)).count();
    format!(
        " befehle={} abgabe={} swappc={} branch={}",
        instructions.len(),
        count("s_setpc_b64"),
        count("s_swappc_b64"),
        count("s_branch")
    )
}

/// The stages the host can run, for callers that ask why one is missing.
pub fn gastgeber_stages() -> [HwStage; 4] {
    [HwStage::Vs, HwStage::Ps, HwStage::Cs, HwStage::Ms]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_names_what_was_counted() {
        assert!(zeile().starts_with("uebersetzung: fehlt="));
        assert_eq!(digest(&[0u8; 0]), "-");
        assert_eq!(digest(&[0u8; 20]), "0000000000000000");

        // A container with only a geometry program: counted, and the line
        // names it by the stage signature (no archive name here) and by the
        // offset of its DXIL part.
        let program = NativeProgram {
            stage: HwStage::Gs,
            wave64: true,
            vgprs: 25,
            layout: Vec::new(),
            used: Vec::new(),
            io: crate::native::StageIo::None,
            code: vec![0x02; 1024],
        };
        let container = vec![0u8; 0x400];
        let part = Part {
            fourcc: crate::FourCC::DXIL,
            offset: 0x310,
            data: &container[0x310..],
        };
        // Round the counter so the assertion does not depend on test order.
        let before = FEHLT.load(Ordering::Relaxed);
        zaehle(&container, &part, std::slice::from_ref(&program));
        assert_eq!(FEHLT.load(Ordering::Relaxed), before + 1);
        let line = zeile();
        assert!(line.contains("Gs:"), "{line}");
        assert!(line.contains("erste="), "{line}");
        assert!(line.contains("@0x310"), "{line}");
        let head = kopf("Xs", &container, &part, std::slice::from_ref(&program));
        assert!(head.contains("Gs code=1024B wellen=64"), "{head}");
    }
}
