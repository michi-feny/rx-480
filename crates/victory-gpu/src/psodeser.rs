//! N8 (a) — **welches Feld** einer Graphik-Beschreibung die Ablehnung
//! verursacht hat.
//!
//! Uebertragen aus `bau-neu26/crates/victory-gpu/src/pipeline/host.rs`
//! (`pso_refused_reason`, F153au) und `vrefuse`/`vrefuse_bisect` (F178,
//! Paket N1) sowie `bau-neu26/crates/victory-gpu/src/psodeser.rs` (F185, die
//! Zaehl- und Zeilenform). `psodeser.rs` in der Quelle zaehlt die Ankuenfte am
//! Slot `0x58` (`DeserializeComputePipelineStateX`); **diesen Slot gibt es in
//! diesem Baum nicht** — die Deserialisierung fehlt hier ganz. Was hier
//! dieselbe Frage stellt, ist die Stelle, an der eine Graphik-Pipeline
//! wirklich abgelehnt wird: `CreateGraphicsPipelineState` antwortet mit
//! `E_INVALIDARG` (`pipeline/host.rs:1523`, und im
//! Emulations-Mesh-Weg `:1022`). `E_INVALIDARG` sagt nur „eine Beschreibung
//! ist unzulaessig", nicht welche.
//!
//! Deshalb wird die Beschreibung **geprueft**: jede Variante aendert genau ein
//! Feld, und das erste, das das Geraet annimmt, benennt die Ursache. Die
//! Objekte der Pruefung werden sofort wieder freigegeben; sie aendern nichts
//! als die Zeile.
//!
//! Vorgabe **AUS** (`VICTORY_PSODESER=1` schaltet sie ein): ohne den Schalter
//! gibt es keinen einzigen zusaetzlichen `CreateGraphicsPipelineState`-Aufruf.
//! Je Beschreibungsform wird hoechstens einmal geprueft ([`SHAPES`]), und
//! hoechstens [`LINES`] Zeilen werden geschrieben.
//!
//! ```text
//! hier bin ich: PSODESER f=<f> hr=<0x…> feld=<…> prog=<hash> rt=[…] dsv=<0x…> smp=<n>/<q> topo=<n> stufen=<…> akzeptiert=[…]
//! ```
//!
//! `akzeptiert` sind die Varianten, die das Geraet annahm (eine je Feld); ist
//! die Liste leer, ist keine der geprueften Felder die Ursache — dann steht
//! `feld=sonstiges`.

#[cfg(windows)]
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

/// Die Felder, die die Sonde unterscheiden kann. `0` heisst „keins": es wurde
/// nichts abgelehnt oder noch nichts geprueft.
pub(crate) const KEINS: u8 = 0;
pub(crate) const SAMPLE: u8 = 1;
pub(crate) const FORMAT: u8 = 2;
pub(crate) const BLEND: u8 = 3;
pub(crate) const DSV: u8 = 4;
pub(crate) const SIGNATUR: u8 = 5;
pub(crate) const GEOMETRIE: u8 = 6;
pub(crate) const PIXEL: u8 = 7;
pub(crate) const EINGANG: u8 = 8;
pub(crate) const SONSTIGES: u8 = 9;
pub(crate) const STREAM: u8 = 10;
const FELDER: usize = 11;

/// Die Namen der Felder, in der Reihenfolge der Konstanten oben.
const NAMEN: [&str; FELDER] = [
    "keins",
    "sample",
    "format",
    "blend",
    "dsv",
    "signatur",
    "geometrie",
    "pixel",
    "eingang",
    "sonstiges",
    "stream",
];

/// Der Name eines Feldes.
pub(crate) fn name(index: u8) -> &'static str {
    NAMEN.get(usize::from(index)).copied().unwrap_or("sonstiges")
}

/// Wie viele Zeilen hoechstens geschrieben werden.
const LINES: u64 = 400;
/// Wie viele Beschreibungsformen hoechstens geprueft werden.
const SHAPES: usize = 48;

#[cfg(windows)]
static CALLS: AtomicU64 = AtomicU64::new(0);
#[cfg(windows)]
static WRITTEN: AtomicU64 = AtomicU64::new(0);
#[cfg(windows)]
static LAST: AtomicU8 = AtomicU8::new(KEINS);
/// Die Beschreibungsformen, die schon geprueft wurden, mit ihrer Antwort.
#[cfg(windows)]
static PROBED: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Das zuletzt benannte Feld (`keins`, solange nichts abgelehnt wurde).
pub(crate) fn last_field() -> u8 {
    #[cfg(windows)]
    {
        LAST.load(Ordering::Relaxed)
    }
    #[cfg(not(windows))]
    {
        KEINS
    }
}

/// Der Name des zuletzt benannten Feldes.
pub(crate) fn last_field_name() -> &'static str {
    name(last_field())
}

/// Setzt das zuletzt benannte Feld (aus [`crate::nopipe::feld`]).
pub(crate) fn set_last_field(index: u8) {
    #[cfg(windows)]
    {
        LAST.store(index.min(FELDER as u8 - 1), Ordering::Relaxed);
    }
    #[cfg(not(windows))]
    {
        let _ = index;
    }
}

/// `VICTORY_PSODESER=1` (Vorgabe **AUS**).
#[cfg(windows)]
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_PSODESER");
        if on {
            eprintln!("hier bin ich: PSODESER an (Feldpruefung je Beschreibungsform, hoechstens {LINES} Zeilen)");
        }
        on
    })
}

/// Eine Graphik-Beschreibung, die das Geraet mit `hr` abgelehnt hat: das Feld
/// benennen und die Zeile schreiben. `wheel` heisst `create` fuer den
/// gewoehnlichen Weg (`pipeline/host.rs:1523`), `emu-mesh-gfx` fuer den
/// Emulations-Mesh-Weg (`:1022`).
#[cfg(windows)]
pub(crate) fn refused(
    device: &windows::Win32::Graphics::Direct3D12::ID3D12Device,
    desc: &windows::Win32::Graphics::Direct3D12::D3D12_GRAPHICS_PIPELINE_STATE_DESC,
    hr: i32,
    programm: u64,
    wheel: &'static str,
) {
    if !on() {
        return;
    }
    let n = CALLS.fetch_add(1, Ordering::Relaxed) + 1;
    let shape = shape(desc);
    // Eine Form wird einmal geprueft; die Antwort gilt fuer alle ihre Shader.
    let probed = {
        let mut seen = PROBED.lock().unwrap_or_else(|e| e.into_inner());
        match seen.iter().find(|(key, _)| *key == shape) {
            Some((_, found)) => Some(found.clone()),
            None if seen.len() < SHAPES => {
                let (field, accepted) = bisect(device, desc);
                set_last_field(field);
                seen.push((shape.clone(), accepted.clone()));
                Some(accepted)
            }
            None => None,
        }
    };
    let written = WRITTEN.fetch_add(1, Ordering::Relaxed);
    if written < LINES {
        let akzeptiert = probed.unwrap_or_else(|| "spaeter".to_owned());
        eprintln!(
            "hier bin ich: PSODESER f={} hr={hr:#010x} feld={} prog={programm:016x} {shape} akzeptiert=[{akzeptiert}] weg={wheel}",
            crate::frames_begun(),
            last_field_name(),
        );
    } else if written == LINES {
        eprintln!("hier bin ich: PSODESER deckel={LINES} erreicht, ab hier nur die Zahl");
    }
    if n.is_multiple_of(100) {
        let seen = PROBED.lock().unwrap_or_else(|e| e.into_inner());
        eprintln!(
            "hier bin ich: PSODESER summe n={n} formen={} feld={}",
            seen.len(),
            last_field_name()
        );
    }
}

/// Die Form einer Beschreibung, wie die Zeile sie nennt: die Felder, die eine
/// Ablehnung tragen koennen.
#[cfg(windows)]
fn shape(desc: &windows::Win32::Graphics::Direct3D12::D3D12_GRAPHICS_PIPELINE_STATE_DESC) -> String {
    use windows::Win32::Graphics::Direct3D12::*;
    let rt: Vec<String> =
        (0..(desc.NumRenderTargets as usize).min(8)).map(|i| format!("{:#x}", desc.RTVFormats[i].0)).collect();
    let stufen = [
        ("VS", desc.VS.BytecodeLength > 0),
        ("PS", desc.PS.BytecodeLength > 0),
        ("GS", desc.GS.BytecodeLength > 0),
        ("HS", desc.HS.BytecodeLength > 0),
        ("DS", desc.DS.BytecodeLength > 0),
    ]
    .iter()
    .filter(|(_, there)| *there)
    .map(|(stage, _)| *stage)
    .collect::<Vec<_>>()
    .join(":");
    let blend: Vec<String> = (0..(desc.NumRenderTargets as usize).clamp(1, 8))
        .map(|i| {
            let b: D3D12_RENDER_TARGET_BLEND_DESC = desc.BlendState.RenderTarget[i];
            format!(
                "{}{}/{}/{}w{:x}",
                if b.BlendEnable.as_bool() { "an:" } else { "aus:" },
                b.SrcBlend.0,
                b.DestBlend.0,
                b.BlendOp.0,
                b.RenderTargetWriteMask,
            )
        })
        .collect();
    format!(
        "rt=[{}] dsv={:#x} smp={}/{} topo={} blend=[{}] tiefe={}{} eingang={} maske={:#x} stufen={stufen}",
        rt.join(","),
        desc.DSVFormat.0,
        desc.SampleDesc.Count,
        desc.SampleDesc.Quality,
        desc.PrimitiveTopologyType.0,
        blend.join(","),
        u8::from(desc.DepthStencilState.DepthEnable.as_bool()),
        if desc.DepthStencilState.StencilEnable.as_bool() { "s1" } else { "s0" },
        desc.InputLayout.NumElements,
        desc.SampleMask,
    )
}

/// Die Pruefung: jede Variante aendert ein Feld. Zurueck kommt das Feld, das
/// die Annahme bewirkt hat, und die Liste der angenommenen Varianten.
#[cfg(windows)]
fn bisect(
    device: &windows::Win32::Graphics::Direct3D12::ID3D12Device,
    desc: &windows::Win32::Graphics::Direct3D12::D3D12_GRAPHICS_PIPELINE_STATE_DESC,
) -> (u8, String) {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;
    // SAFETY: plain attempts with a live description; every object made here is
    // dropped at once.
    let accepts = |d: &D3D12_GRAPHICS_PIPELINE_STATE_DESC| -> bool {
        unsafe { device.CreateGraphicsPipelineState::<ID3D12PipelineState>(d) }.is_ok()
    };
    let mut variants: Vec<(u8, &'static str, D3D12_GRAPHICS_PIPELINE_STATE_DESC)> = Vec::new();
    {
        let mut push = |field: u8,
                        label: &'static str,
                        change: &dyn Fn(&mut D3D12_GRAPHICS_PIPELINE_STATE_DESC) -> bool| {
            let mut d: D3D12_GRAPHICS_PIPELINE_STATE_DESC = desc.clone();
            if change(&mut d) {
                variants.push((field, label, d));
            }
        };
        push(SAMPLE, "sample1", &|d| {
            if d.SampleDesc.Count == 1 && d.SampleDesc.Quality == 0 {
                return false;
            }
            d.SampleDesc.Count = 1;
            d.SampleDesc.Quality = 0;
            true
        });
        push(FORMAT, "rt-unknown", &|d| {
            let count = (d.NumRenderTargets as usize).min(8);
            let past = d.RTVFormats.iter().skip(count).any(|f| f.0 != 0);
            if !past && d.NumRenderTargets <= 8 {
                return false;
            }
            d.NumRenderTargets = count as u32;
            for f in d.RTVFormats.iter_mut().skip(count) {
                *f = DXGI_FORMAT_UNKNOWN;
            }
            true
        });
        push(BLEND, "blend-aus", &|d| {
            let mut changed = false;
            for rt in d.BlendState.RenderTarget.iter_mut() {
                if rt.BlendEnable.as_bool() {
                    rt.BlendEnable = false.into();
                    changed = true;
                }
            }
            changed
        });
        push(DSV, "dsv-aus", &|d| {
            if d.DSVFormat.0 == 0 && !d.DepthStencilState.DepthEnable.as_bool() {
                return false;
            }
            d.DSVFormat = DXGI_FORMAT_UNKNOWN;
            d.DepthStencilState.DepthEnable = false.into();
            d.DepthStencilState.StencilEnable = false.into();
            true
        });
        push(GEOMETRIE, "gs-weg", &|d| {
            if d.GS.BytecodeLength == 0 {
                return false;
            }
            d.GS = D3D12_SHADER_BYTECODE::default();
            true
        });
        push(PIXEL, "ps-weg", &|d| {
            if d.PS.BytecodeLength == 0 {
                return false;
            }
            d.PS = D3D12_SHADER_BYTECODE::default();
            true
        });
        push(EINGANG, "eingang-weg", &|d| {
            if d.InputLayout.NumElements == 0 {
                return false;
            }
            d.InputLayout = D3D12_INPUT_LAYOUT_DESC::default();
            true
        });
        push(STREAM, "stream-aus", &|d| {
            if d.StreamOutput.NumEntries == 0 {
                return false;
            }
            d.StreamOutput = D3D12_STREAM_OUTPUT_DESC::default();
            true
        });
        push(SONSTIGES, "flanken-aus", &|d| {
            if d.Flags.0 == 0 {
                return false;
            }
            d.Flags = D3D12_PIPELINE_STATE_FLAGS(0);
            true
        });
    }
    let mut accepted: Vec<&'static str> = Vec::new();
    let mut field = SONSTIGES;
    for (index, label, d) in &variants {
        if accepts(d) {
            accepted.push(*label);
            if field == SONSTIGES {
                field = *index;
            }
        }
    }
    if field == SONSTIGES && desc.pRootSignature.is_none() {
        field = SIGNATUR;
    }
    let list = if accepted.is_empty() {
        "keine".to_owned()
    } else {
        accepted.join(",")
    };
    (field, list)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jedes Feld hat einen Namen, `0` ist `keins`, und ein Wert ausserhalb
    /// der Tabelle faellt auf `sonstiges` zurueck.
    #[test]
    fn every_field_has_a_name() {
        assert_eq!(name(KEINS), "keins");
        assert_eq!(name(SAMPLE), "sample");
        assert_eq!(name(SONSTIGES), "sonstiges");
        assert_eq!(name(200), "sonstiges");
        for index in 0..FELDER as u8 {
            assert!(!name(index).is_empty(), "field {index}");
        }
    }

    /// Das zuletzt benannte Feld ist lesbar und benannt.
    #[test]
    fn the_last_field_is_named() {
        let before = last_field();
        set_last_field(FORMAT);
        assert_eq!(last_field(), FORMAT);
        assert_eq!(last_field_name(), "format");
        set_last_field(before);
    }
}
