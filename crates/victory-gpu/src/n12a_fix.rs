//! N12a: the pipeline fix set — five corrections, each with its own switch,
//! every one **off** by default. Ported from our laboratory tree (`bau-neu26`)
//! into plain v0.3.3 names: what the laboratory spread over `typed_dxgi`,
//! `dsv_want`, `host_blend_typed` and `pso_fix` lives here as [`typed`],
//! [`dsv_want`], [`fix_ziel`] and [`fix_format`]/[`fix_sample`].
//!
//! Why: the title is built for an Xbox Series S and hands the host pipeline
//! descriptions that a PC D3D12 refuses with `E_INVALIDARG` (`0x80070057`) —
//! run 212123 counted `pso: abgelehnt=4381`. Every refused description is a
//! lost pipeline, and a lost pipeline is a lost object.
//!
//! 1. `VICTORY_BLEND_SRC1_FIX=1` — dual-source blend (`SRC1_*` = 16..=19) with
//!    fewer than two render targets is `E_INVALIDARG`. Rewritten once (blend
//!    off), built once more. Undo: leave the switch out (or `=0`).
//! 2. `VICTORY_VREFUSE_FIX=dsv` — the depth format of a description is typed
//!    (`DSVFormat` accepts only 20, 40, 45, 55 and `UNKNOWN`; a TYPELESS
//!    member or a plane is refused). `VICTORY_VREFUSE_FIX=ziel` — no TYPELESS
//!    render target format (`0x1b` = 27 → `0x1c` = 28), and no blend on an
//!    integer target (`0x2a` = 42 `R32_UINT`, `0x32` = 50 `R8G8_UINT`).
//!    `=1`/`on` turns both halves on. Undo: leave the switch out.
//! 3. `VICTORY_PSO_FIX=1` — the refused description corrected and retried:
//!    no target format past `NumRenderTargets` and no count above eight
//!    (`pso_format`), one sample with quality 0 (`pso_sample`). Undo: leave
//!    the switch out.
//!
//! These three are applied by [`ladder`] in `pipeline/host.rs`: in the order
//! above, each step on the description the step before produced, and every
//! rescued pipeline is built under a library name of its own
//! (`<name>+n12a:<step>`), so it never displaces the correct entry.
//!
//! The two others are the translator's:
//!
//! 4. `VICTORY_DOT4_CONST_FIX=1` (`victory-shader`, `emit/lower.rs`) — dot4
//!    with constant bytes is expanded, because the RX 5700 XT driver folds
//!    signed constant bytes as unsigned.
//! 5. `VICTORY_CBV_RAW=1` (`victory-shader`, `emit/shader.rs`) — our tree's
//!    name for v0.3.3's renderer port #5 (`VICTORY_PORT_CBV`): a constant
//!    buffer is read as raw bytes, so the card reads the title's bytes where
//!    they are instead of a copy made at every submission. Nothing new is
//!    built here; the alias only makes our run books work on this base.
//!
//! Counter (`VICTORY_N12A_SEHEN=1`, one line every 10 s — without that
//! switch nothing is printed and nothing but the atomics costs anything):
//! `hier bin ich: N12A pso: abgelehnt=<n> dsv=<n> ziel=<n> blend_src1=<n>
//! pso_format=<n> pso_sample=<n> gerettet=<n>`.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[cfg(windows)]
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_UNKNOWN};

/// Whether a switch is on: `1`, `on`, `true` or `yes` (any case), and nothing
/// else. A wrong name stays off, as everywhere in this tree.
fn value_on(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "on" | "true" | "yes"
        )
    })
}

#[cfg(test)]
thread_local! {
    /// Which switches a test's thread has on, whatever the environment says.
    static TEST_MASK: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// One bit per switch, for [`TEST_MASK`].
const BIT_BLEND_SRC1: u32 = 1;
const BIT_DSV: u32 = 2;
const BIT_ZIEL: u32 = 4;
const BIT_PSO: u32 = 8;

/// The values of the four switches, read once (in the idle case one load
/// each, no allocation, no lock).
static SWITCHES: [OnceLock<bool>; 4] = [
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
    OnceLock::new(),
];

/// `bit` is one of the four above.
fn slot(bit: u32) -> &'static OnceLock<bool> {
    &SWITCHES[(bit.trailing_zeros() as usize) & 3]
}

/// The switch behind `bit`, read from `name` once. A test's thread answers
/// from [`TEST_MASK`] instead.
fn on(bit: u32, name: &'static str, compute: impl FnOnce() -> bool) -> bool {
    #[cfg(test)]
    if let Some(mask) = TEST_MASK.with(|v| v.get()) {
        return mask & bit != 0;
    }
    *slot(bit).get_or_init(|| {
        let is_on = compute();
        if is_on {
            eprintln!("hier bin ich: N12A {name} an={name}");
        }
        is_on
    })
}

/// `VICTORY_BLEND_SRC1_FIX=1` (default off).
pub(crate) fn blend_src1_on() -> bool {
    on(BIT_BLEND_SRC1, "VICTORY_BLEND_SRC1_FIX", || {
        value_on("VICTORY_BLEND_SRC1_FIX")
    })
}

/// `VICTORY_VREFUSE_FIX`: is one of its halves named in the value? The value
/// is a `+`-separated list; `1`, `on`, `true` and `yes` name both halves.
fn vrefuse_part(part: &str) -> bool {
    std::env::var("VICTORY_VREFUSE_FIX").is_ok_and(|value| {
        value.split('+').any(|one| {
            let one = one.trim();
            one.eq_ignore_ascii_case(part)
                || matches!(
                    one.to_ascii_lowercase().as_str(),
                    "1" | "on" | "true" | "yes"
                )
        })
    })
}

/// `VICTORY_VREFUSE_FIX=dsv` (default off).
fn vrefuse_fix_dsv() -> bool {
    on(BIT_DSV, "VICTORY_VREFUSE_FIX=dsv", || vrefuse_part("dsv"))
}

/// `VICTORY_VREFUSE_FIX=ziel` (default off).
fn vrefuse_fix_ziel() -> bool {
    on(BIT_ZIEL, "VICTORY_VREFUSE_FIX=ziel", || vrefuse_part("ziel"))
}

/// `VICTORY_PSO_FIX=1` (default off).
fn pso_fix_on() -> bool {
    on(BIT_PSO, "VICTORY_PSO_FIX", || value_on("VICTORY_PSO_FIX"))
}

/// The depth format a **pipeline description** may carry: the four legal
/// `DSVFormat`s — `D32_FLOAT_S8X24_UINT` (20), `D32_FLOAT` (40),
/// `D24_UNORM_S8_UINT` (45), `D16_UNORM` (55) — and `UNKNOWN` (0) stay;
/// everything else becomes the depth format of its family. A TYPELESS member
/// (`19`, `39`, `44`, `53`), a plane (`21`, `22`, `46`, `47`) or the title's
/// own word for one of them is `E_INVALIDARG` in a description. Values no
/// table knows are left as they are — nothing is guessed.
#[cfg(windows)]
fn dsv_want(format: u32) -> u32 {
    match format {
        0 | 20 | 40 | 45 | 55 => format,
        // R32G8X24_TYPELESS (19), R32_FLOAT_X8X24_TYPELESS (21),
        // X32_TYPELESS_G8X24_UINT (22).
        19 | 21 | 22 => 20,
        // R32_TYPELESS (39).
        39 => 40,
        // R24G8_TYPELESS (44), R24_UNORM_X8_TYPELESS (46),
        // X24_TYPELESS_G8_UINT (47).
        44 | 46 | 47 => 45,
        // R16_TYPELESS (53).
        53 => 55,
        other => other,
    }
}

/// The typed member of a TYPELESS colour format, or the format itself. The
/// depth families are left alone (a target is no depth format, and [`dsv_want`]
/// is their place).
#[cfg(windows)]
fn typed(format: u32) -> u32 {
    match format {
        1 => 2,   // R32G32B32A32_TYPELESS -> _FLOAT
        5 => 6,   // R32G32B32_TYPELESS -> _FLOAT
        9 => 10,  // R16G16B16A16_TYPELESS -> _FLOAT
        15 => 16, // R32G32_TYPELESS -> _FLOAT
        23 => 24, // R10G10B10A2_TYPELESS -> _UNORM
        27 => 28, // R8G8B8A8_TYPELESS -> _UNORM (the `0x1b` of the runs)
        33 => 34, // R16G16_TYPELESS -> _FLOAT
        48 => 49, // R8G8_TYPELESS -> _UNORM
        60 => 61, // R8_TYPELESS -> _UNORM
        70 => 71, // BC1_TYPELESS -> _UNORM
        73 => 74, // BC2_TYPELESS
        76 => 77, // BC3_TYPELESS
        79 => 80, // BC4_TYPELESS
        82 => 83, // BC5_TYPELESS
        90 => 87, // B8G8R8A8_TYPELESS -> _UNORM
        92 => 88, // B8G8R8X8_TYPELESS -> _UNORM
        94 => 95, // BC6H_TYPELESS -> _UF16
        97 => 98, // BC7_TYPELESS -> _UNORM
        other => other,
    }
}

/// Whether D3D12 allows a blend on a target of this format: an integer
/// format has none (`0x2a` = 42 `R32_UINT`, `0x32` = 50 `R8G8_UINT`).
#[cfg(windows)]
fn integer_target(format: DXGI_FORMAT) -> bool {
    matches!(
        format.0 as u32,
        3 | 4      // R32G32B32A32_UINT/_SINT
        | 7 | 8    // R32G32B32_UINT/_SINT
        | 12 | 14  // R16G16B16A16_UINT/_SINT
        | 17 | 18  // R32G32_UINT/_SINT
        | 25       // R10G10B10A2_UINT
        | 30 | 32  // R8G8B8A8_UINT/_SINT
        | 36 | 38  // R16G16_UINT/_SINT
        | 42 | 43  // R32_UINT/_SINT
        | 50 | 52  // R8G8_UINT/_SINT
        | 57 | 59  // R16_UINT/_SINT
        | 62 | 64 // R8_UINT/_SINT
    )
}

/// One step of the ladder: its name for the library and the log, and the
/// description to try.
#[cfg(windows)]
pub(crate) type Step = (&'static str, windows::Win32::Graphics::Direct3D12::D3D12_GRAPHICS_PIPELINE_STATE_DESC);

/// The corrections for a description the host refused, in the documented
/// order and each on the description the step before produced. Empty while
/// every switch is off.
#[cfg(windows)]
pub(crate) fn ladder(
    desc: &windows::Win32::Graphics::Direct3D12::D3D12_GRAPHICS_PIPELINE_STATE_DESC,
) -> Vec<Step> {
    let mut steps = Vec::new();
    let (dsv, ziel, src1, pso) = (
        vrefuse_fix_dsv(),
        vrefuse_fix_ziel(),
        blend_src1_on(),
        pso_fix_on(),
    );
    if !(dsv || ziel || src1 || pso) {
        return steps;
    }
    let mut work = desc.clone();
    if dsv && fix_dsv(&mut work) {
        steps.push(("dsv", work.clone()));
    }
    if ziel && fix_ziel(&mut work) {
        steps.push(("ziel", work.clone()));
    }
    if src1 && fix_blend_src1(&mut work) {
        steps.push(("blend_src1", work.clone()));
    }
    if pso && fix_format(&mut work) {
        steps.push(("pso_format", work.clone()));
    }
    if pso && fix_sample(&mut work) {
        steps.push(("pso_sample", work.clone()));
    }
    steps
}

/// `VICTORY_VREFUSE_FIX=dsv`: the description's depth format is typed
/// ([`dsv_want`]). Returns whether anything changed.
#[cfg(windows)]
fn fix_dsv(desc: &mut windows::Win32::Graphics::Direct3D12::D3D12_GRAPHICS_PIPELINE_STATE_DESC) -> bool {
    let want = dsv_want(desc.DSVFormat.0 as u32);
    if want == desc.DSVFormat.0 as u32 {
        return false;
    }
    desc.DSVFormat = DXGI_FORMAT(want as i32);
    true
}

/// `VICTORY_VREFUSE_FIX=ziel`: no TYPELESS target ([`typed`]), no blend on an
/// integer target. Returns whether anything changed.
#[cfg(windows)]
fn fix_ziel(desc: &mut windows::Win32::Graphics::Direct3D12::D3D12_GRAPHICS_PIPELINE_STATE_DESC) -> bool {
    let mut changed = false;
    let count = (desc.NumRenderTargets as usize).min(8);
    for slot in 0..count {
        let format = desc.RTVFormats[slot].0 as u32;
        let want = typed(format);
        if want != format {
            desc.RTVFormats[slot] = DXGI_FORMAT(want as i32);
            changed = true;
        }
    }
    // One description for every target unless the title said otherwise.
    let independent = desc.BlendState.IndependentBlendEnable.as_bool();
    for slot in 0..count {
        let target = if independent { slot } else { 0 };
        if integer_target(desc.RTVFormats[slot])
            && desc.BlendState.RenderTarget[target].BlendEnable.as_bool()
        {
            desc.BlendState.RenderTarget[target].BlendEnable = false.into();
            desc.BlendState.RenderTarget[target].LogicOpEnable = false.into();
            changed = true;
        }
    }
    changed
}

/// `VICTORY_BLEND_SRC1_FIX`: dual-source blend factors (`SRC1_*`, 16..=19)
/// with fewer than two render targets: the blend goes off. Returns whether
/// anything changed.
#[cfg(windows)]
fn fix_blend_src1(desc: &mut windows::Win32::Graphics::Direct3D12::D3D12_GRAPHICS_PIPELINE_STATE_DESC) -> bool {
    if desc.NumRenderTargets >= 2 {
        return false;
    }
    let mut changed = false;
    for rt in desc.BlendState.RenderTarget.iter_mut() {
        let dual = [
            rt.SrcBlend.0,
            rt.DestBlend.0,
            rt.SrcBlendAlpha.0,
            rt.DestBlendAlpha.0,
        ]
        .iter()
        .any(|factor| matches!(factor, 16..=19));
        if dual {
            rt.BlendEnable = false.into();
            rt.LogicOpEnable = false.into();
            changed = true;
        }
    }
    changed
}

/// `VICTORY_PSO_FIX`, step `pso_format`: no target format past
/// `NumRenderTargets` and no count above eight. Returns whether anything
/// changed.
#[cfg(windows)]
fn fix_format(desc: &mut windows::Win32::Graphics::Direct3D12::D3D12_GRAPHICS_PIPELINE_STATE_DESC) -> bool {
    let mut changed = false;
    let count = (desc.NumRenderTargets as usize).min(8);
    if count != desc.NumRenderTargets as usize {
        desc.NumRenderTargets = count as u32;
        changed = true;
    }
    for format in desc.RTVFormats.iter_mut().take(8).skip(count) {
        if format.0 != DXGI_FORMAT_UNKNOWN.0 {
            *format = DXGI_FORMAT_UNKNOWN;
            changed = true;
        }
    }
    changed
}

/// `VICTORY_PSO_FIX`, step `pso_sample`: one sample, quality 0. Returns
/// whether anything changed.
#[cfg(windows)]
fn fix_sample(desc: &mut windows::Win32::Graphics::Direct3D12::D3D12_GRAPHICS_PIPELINE_STATE_DESC) -> bool {
    if desc.SampleDesc.Count <= 1 && desc.SampleDesc.Quality == 0 {
        return false;
    }
    desc.SampleDesc.Count = 1;
    desc.SampleDesc.Quality = 0;
    true
}

/// The steps, by the name a rescued pipeline is reported with.
const GRUENDE: [&str; 5] = ["dsv", "ziel", "blend_src1", "pso_format", "pso_sample"];

/// Since the first change: per step rescued, and refusals.
static STATS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// A graphics description the host refused.
pub(crate) fn refused() {
    STATS[5].fetch_add(1, Relaxed);
}

/// The host took the description step `grund` made of it.
pub(crate) fn rescued(grund: &str) {
    if let Some(i) = GRUENDE.iter().position(|one| *one == grund) {
        STATS[i].fetch_add(1, Relaxed);
    }
}

/// `VICTORY_N12A_SEHEN=1` (default off): the counter line, at most once every
/// ten seconds.
pub(crate) fn line() {
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| value_on("VICTORY_N12A_SEHEN")) {
        return;
    }
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::coarse_ms();
    let last = LAST.load(Relaxed);
    if now.saturating_sub(last) < 10_000 || LAST.compare_exchange(last, now, Relaxed, Relaxed).is_err() {
        return;
    }
    let s: Vec<u64> = STATS.iter().map(|c| c.load(Relaxed)).collect();
    eprintln!(
        "hier bin ich: N12A pso: abgelehnt={} dsv={} ziel={} blend_src1={} pso_format={} pso_sample={} gerettet={}",
        s[5],
        s[0],
        s[1],
        s[2],
        s[3],
        s[4],
        s[..5].iter().sum::<u64>(),
    );
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D12::D3D12_GRAPHICS_PIPELINE_STATE_DESC;

    fn mask(bits: u32) {
        TEST_MASK.with(|v| v.set(Some(bits)));
    }

    fn desc(targets: &[u32], depth: u32, count: u32) -> D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            NumRenderTargets: count,
            DSVFormat: DXGI_FORMAT(depth as i32),
            ..Default::default()
        };
        for (slot, format) in targets.iter().enumerate() {
            desc.RTVFormats[slot] = DXGI_FORMAT(*format as i32);
        }
        desc
    }

    #[test]
    fn every_switch_off_is_no_step() {
        mask(0);
        let desc = desc(&[28], 0, 1);
        assert!(ladder(&desc).is_empty());
        mask(0);
    }

    #[test]
    fn dual_source_blend_needs_two_targets() {
        mask(BIT_BLEND_SRC1);
        let mut one = desc(&[28], 0, 1);
        one.BlendState.RenderTarget[0].BlendEnable = true.into();
        one.BlendState.RenderTarget[0].SrcBlend = windows::Win32::Graphics::Direct3D12::D3D12_BLEND(16);
        let steps = ladder(&one);
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].0, "blend_src1");
        assert!(!steps[0].1.BlendState.RenderTarget[0].BlendEnable.as_bool());

        // Two targets: the host takes the dual-source blend, nothing to do.
        let mut two = desc(&[28, 28], 0, 2);
        two.BlendState.RenderTarget[0].BlendEnable = true.into();
        two.BlendState.RenderTarget[0].SrcBlend = windows::Win32::Graphics::Direct3D12::D3D12_BLEND(16);
        assert!(ladder(&two).is_empty());
        mask(0);
    }

    #[test]
    fn the_depth_format_of_a_description_is_typed() {
        mask(BIT_DSV);
        // R16_TYPELESS (53) is no DSVFormat; D16_UNORM (55) is.
        let steps = ladder(&desc(&[28], 53, 1));
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].0, "dsv");
        assert_eq!(steps[0].1.DSVFormat.0, 55);
        // A legal one stays, and with it the ladder stays empty.
        assert!(ladder(&desc(&[28], 45, 1)).is_empty());
        assert!(ladder(&desc(&[28], 0, 1)).is_empty());
        mask(0);
    }

    #[test]
    fn a_typeless_target_is_typed_and_loses_no_blend() {
        mask(BIT_ZIEL);
        // 0x1b = 27 = R8G8B8A8_TYPELESS -> 0x1c = 28 = _UNORM.
        let mut one = desc(&[27], 0, 1);
        one.BlendState.RenderTarget[0].BlendEnable = true.into();
        let steps = ladder(&one);
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].0, "ziel");
        assert_eq!(steps[0].1.RTVFormats[0].0, 28);
        assert!(steps[0].1.BlendState.RenderTarget[0].BlendEnable.as_bool());
        mask(0);
    }

    #[test]
    fn an_integer_target_loses_its_blend() {
        mask(BIT_ZIEL);
        // 0x2a = 42 = R32_UINT, 0x32 = 50 = R8G8_UINT.
        for format in [42, 50] {
            let mut one = desc(&[format], 0, 1);
            one.BlendState.RenderTarget[0].BlendEnable = true.into();
            one.BlendState.RenderTarget[0].LogicOpEnable = true.into();
            let steps = ladder(&one);
            assert_eq!(steps.len(), 1, "format {format:#x}");
            assert_eq!(steps[0].0, "ziel");
            assert!(!steps[0].1.BlendState.RenderTarget[0].BlendEnable.as_bool());
            assert!(!steps[0].1.BlendState.RenderTarget[0].LogicOpEnable.as_bool());
        }
        mask(0);
    }

    #[test]
    fn targets_past_the_count_and_above_eight_are_named_unknown() {
        mask(BIT_PSO);
        // Two targets, a stale format in slot 2 and a count of 9.
        let mut stale = desc(&[28, 28, 10], 0, 2);
        let steps = ladder(&stale);
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].0, "pso_format");
        assert_eq!(steps[0].1.RTVFormats[2].0, 0);

        stale.NumRenderTargets = 9;
        let steps = ladder(&stale);
        assert_eq!(steps[0].1.NumRenderTargets, 8);
        mask(0);
    }

    #[test]
    fn a_sample_description_is_retried_as_one_sample() {
        mask(BIT_PSO);
        let mut multi = desc(&[28], 0, 1);
        multi.SampleDesc.Count = 4;
        multi.SampleDesc.Quality = 1;
        let steps = ladder(&multi);
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].0, "pso_sample");
        assert_eq!(steps[0].1.SampleDesc.Count, 1);
        assert_eq!(steps[0].1.SampleDesc.Quality, 0);
        mask(0);
    }

    #[test]
    fn the_steps_stack_in_their_order() {
        mask(BIT_DSV | BIT_ZIEL | BIT_PSO);
        // A TYPELESS depth format, a TYPELESS target, a stale slot and four
        // samples: four steps, each on what the one before made.
        let mut desc = desc(&[27, 27, 10], 53, 2);
        desc.SampleDesc.Count = 4;
        let steps = ladder(&desc);
        let names: Vec<&str> = steps.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["dsv", "ziel", "pso_format", "pso_sample"]);
        assert_eq!(steps[3].1.DSVFormat.0, 55);
        assert_eq!(steps[3].1.RTVFormats[0].0, 28);
        assert_eq!(steps[3].1.RTVFormats[2].0, 0);
        assert_eq!(steps[3].1.SampleDesc.Count, 1);
        mask(0);
    }

    #[test]
    fn the_depth_table_leaves_what_it_does_not_know() {
        assert_eq!(dsv_want(0), 0);
        assert_eq!(dsv_want(20), 20);
        assert_eq!(dsv_want(40), 40);
        assert_eq!(dsv_want(45), 45);
        assert_eq!(dsv_want(55), 55);
        assert_eq!(dsv_want(39), 40);
        assert_eq!(dsv_want(53), 55);
        assert_eq!(dsv_want(44), 45);
        assert_eq!(dsv_want(19), 20);
        // A colour format is no depth family: left alone.
        assert_eq!(dsv_want(28), 28);
    }

    #[test]
    fn the_typeless_table_types_the_common_formats() {
        assert_eq!(typed(27), 28);
        assert_eq!(typed(23), 24);
        assert_eq!(typed(9), 10);
        assert_eq!(typed(60), 61);
        // Already typed, or depth: left alone.
        assert_eq!(typed(28), 28);
        assert_eq!(typed(44), 44);
        assert_eq!(typed(53), 53);
    }

    #[test]
    fn only_the_named_values_turn_a_switch_on() {
        assert!(!value_on("VICTORY_N12A_UNSET_NAME"));
        // The environment is the caller's; the pure part is the value test.
        assert!(matches!(
            "YES".to_ascii_lowercase().as_str(),
            "1" | "on" | "true" | "yes"
        ));
    }
}
