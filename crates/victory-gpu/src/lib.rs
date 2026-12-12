//! D3D12.X on host D3D12.
//!
//! D3D12.X records commands from code inlined into the title, which writes
//! packets into the command list while its put pointer is below a limit and
//! calls the list's method otherwise. Our lists keep the limits at zero, so
//! every command arrives here as a call, to be run on host D3D12. The
//! title's GPU addresses are CPU addresses (console memory is unified).
//!
//! [`device`] is the device object titles create, [`dxgi`] its adapter side,
//! [`resource`] heaps and resources, [`fence`] fences, [`queue`] command
//! queues, [`list`] command allocators and lists, [`descriptor`]
//! descriptor heaps, [`root`] root signatures, [`query`] query heaps,
//! [`signature`] command signatures, [`pipeline`] pipeline states,
//! [`frame`] frame pacing, [`object`] what all console graphics objects
//! share, [`console`] which console model the title sees. Planned:
//! `present` (swap chain).

#[cfg(windows)]
mod allocwatch;
#[cfg(windows)]
mod ambient;
// N4 (Laufretter): each of these parts has its own `VICTORY_*` switch and is
// off by default; `abgabelisten` is the only one with a call site in the
// draw path (`host.rs`, the five `ExecuteCommandLists` places).
mod abgabelisten;
mod hang_watch;
mod live;
mod load_guard;
mod skip_notarget;
#[cfg(windows)]
mod verlust;
mod warmup;
mod work_clamp;
mod wucht;
mod zaun;
#[cfg(windows)]
mod lightprobe;
#[cfg(windows)]
mod texlate;
#[cfg(windows)]
mod texstore;
#[cfg(windows)]
mod image_census;
#[cfg(windows)]
mod image_stats;
#[cfg(windows)]
mod size_log;
#[cfg(all(windows, feature = "diagnostics"))]
mod capture;
#[cfg(windows)]
mod compose;
pub mod console;
#[cfg(windows)]
mod copy_census;
pub mod ram_census;
#[cfg(all(windows, feature = "diagnostics"))]
mod copystat;
#[cfg(windows)]
mod dest_fix;
#[cfg(windows)]
mod kopie_grund;
#[cfg(windows)]
mod kopiepruefung;
#[cfg(all(windows, feature = "diagnostics"))]
mod faultbook;
#[cfg(windows)]
mod cores;
pub mod descriptor;
#[cfg(windows)]
mod n25_null;
#[cfg(windows)]
mod null_slot; // probe VICTORY_NULL_SLOT_LOG: why a view the host cannot make ends null
pub mod device;
mod n21_strom; // N21: the console's 0x1c8 / 0x218 pipeline descriptions
#[cfg(windows)]
mod draw;
#[cfg(windows)]
mod n18_meshclear;
#[cfg(windows)]
mod mesh_bind;
#[cfg(windows)]
mod draw_map;
// N9 probes (each switchable, default off; depth is a guard, not a probe).
mod depth;
mod last_ops;
mod list_probe;
mod removal_speak;
pub mod dxgi;
#[cfg(windows)]
mod ebenen;
#[cfg(windows)]
pub mod external;
pub mod fence;
pub mod frame;
#[cfg(all(windows, feature = "diagnostics"))]
mod book;
#[cfg(windows)]
mod ledger;
#[cfg(windows)]
mod host;
#[cfg(windows)]
mod igpu_fg;
#[cfg(windows)]
mod indirect;
#[cfg(windows)]
mod indirect_drops;
#[cfg(windows)]
mod masked;
#[cfg(windows)]
mod inplace;
#[cfg(windows)]
mod port;
#[cfg(windows)]
mod port_cbv;
#[cfg(windows)]
pub mod port_descriptors;
#[cfg(windows)]
mod port_journal;
#[cfg(windows)]
mod land;
// Ordered fallbacks for emulated mesh pipelines and the probes that bisect
// them (ported from the `cool_fox` tree; every switch off unless set).
#[cfg(windows)]
mod mesh_fallback;
pub mod list;
pub mod object;
pub mod pipeline;
#[cfg(windows)]
mod n12a_fix;
#[cfg(windows)]
mod picked;
#[cfg(windows)]
mod pool;
mod build_budget;
#[cfg(windows)]
mod prep_parts;
mod meas;
mod n15_pipebau;
#[cfg(windows)]
mod thread_cpu;
#[cfg(all(windows, feature = "diagnostics"))]
mod popwatch;
#[cfg(windows)]
mod primitive;
pub mod query;
pub mod queue;
mod n16_abgabe;
#[cfg(all(windows, feature = "diagnostics"))]
pub mod replay;
#[cfg(windows)]
mod residency;
mod fetchmem;
pub mod resource;
#[cfg(windows)]
mod n22_grenzen;
pub mod root;
#[cfg(windows)]
mod safecopy;
// SAMMEL (N19): Barycentrics-Bedarf zaehlen.
#[cfg(windows)]
mod n19_bary;
// SAMMEL (N20): die gesetzten VICTORY_*-Schalter melden.
#[cfg(windows)]
mod n20_schalter;
#[cfg(windows)]
mod sampler;
#[cfg(windows)]
mod nopipe;
#[cfg(windows)]
mod psodeser;
#[cfg(windows)]
mod shader_ablage;
#[cfg(windows)]
mod shaderzeit;
#[cfg(windows)]
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
mod trace_programs;
#[cfg(windows)]
mod draww_eg;
#[cfg(windows)]
mod ei_max;
#[cfg(windows)]
mod ei_merge;
#[cfg(windows)]
mod wi;
#[cfg(windows)]
pub mod shader_cache;
#[cfg(windows)]
mod shader_replace;
#[cfg(windows)]
mod memory;
/// N7 (`VICTORY_MEM_PLATEAU=1`, Vorgabe AUS): der OS-Commit-Zensus des eigenen
/// Prozesses mit absichtlich nicht-additivem Eigentuemer (`topf:` je Art des
/// Adressraums); daneben die Buchhaltung je Allokationsstelle, die der
/// CPU-Test `tests/plateau_cpu.rs` als `GlobalAlloc` setzt.
#[cfg(windows)]
mod mem_plateau;
/// N7 (`VICTORY_MEMWER=1` / `VICTORY_MEMWACHS=1`, beide Vorgabe AUS): welcher
/// benannte Topf im Weltlauf zulegt und seit welchem Frame — je Topf eine
/// `topf:`-Zeile aus Zahlen, die der Baum schon fuehrt.
#[cfg(all(windows, feature = "diagnostics"))]
mod memwer;
#[cfg(windows)]
mod shadow;
#[cfg(windows)]
mod n12b_deckung;
#[cfg(windows)]
mod skip_clear;
#[cfg(windows)]
mod tiles;
pub mod signature;
mod switch;
mod alias_paare;
#[cfg(windows)]
mod ab;
#[cfg(windows)]
mod tdr;
#[cfg(windows)]
mod texnach;
#[cfg(windows)]
mod hang_guard;
#[cfg(windows)]
pub mod title_tune;
#[cfg(windows)]
mod texture;
mod texorder;
/// `VICTORY_TEX_NEUTRAL_BIND=1` (off by default): a texture that was never
/// written gets a defined view instead of whatever the driver left in the
/// card's memory.
#[cfg(windows)]
mod tex_neutral;
pub mod timeline;
#[cfg(windows)]
pub mod titlewrite;
#[cfg(windows)]
mod upload;
#[cfg(windows)]
mod watch;
#[cfg(windows)]
pub mod recomp_mem;
#[cfg(windows)]
mod texback;
#[cfg(windows)]
mod wc;
/// `VICTORY_SKIP_DATEI=<path>`, default OFF: group IDs from a file whose draws
/// and dispatches are not recorded at all ([`skip_file`]).
#[cfg(windows)]
mod skip_file;
/// V3 (`VICTORY_MESH_POOL=1`, `VICTORY_DISPATCH_CHECK=1`, both default **off**):
/// the boundary checks of an indirect mesh dispatch against its buffer (report
/// only) and a scratch pool of chunks **per list** for the emulated-mesh output.
#[cfg(windows)]
mod mesh_pool;
#[cfg(windows)]
pub use wc::title_memory_protection;

#[cfg(windows)]
pub use host::on_failure;

/// Whether `switch` is on now, if it is one of those `VICTORY_AB` turns on and
/// off while the title runs (`ab`).
#[cfg(all(windows, feature = "diagnostics"))]
pub fn switched(switch: &str) -> Option<bool> {
    ab::pick(switch)
}

/// What the frame is at (`copystat::phase`), for the sampling profiler.
#[cfg(all(windows, feature = "diagnostics"))]
pub fn frame_phase() -> u32 {
    copystat::phase()
}

/// Frames the title has begun (its frame waits that ended), for logs.
pub fn frames_begun() -> u64 {
    frame::current()
}

/// Active simulation frame-dt clamp in milliseconds (`@max_frame_dt` /
/// `VICTORY_MAX_FRAME_DT_MS`; `0.0` = disabled, default OFF).
pub fn max_frame_dt_ms() -> f32 {
    frame::dt_clamp::max_ms()
}

/// The title crashed (unhandled): if it was its watchdog after a hung card,
/// the hang guard names what the card stopped in before the process ends.
#[cfg(windows)]
pub fn title_crashed() {
    if let Some(host) = host::made_host() {
        hang_guard::device_removed(&host.device);
    }
}
#[cfg(windows)]
pub use cores::title_affinity;
#[cfg(windows)]
pub use cores::{stream_priority, title_highest_now, title_highest_thread, title_low_now, title_low_thread};
#[cfg(windows)]
pub use inplace::{title_memory_freeing, title_memory_section, title_memory_section_gone, title_memory_view};
#[cfg(windows)]
pub use watch::{
    kernel_writing, title_memory_allocated, title_memory_freed, title_memory_reading, title_memory_remapped,
    title_memory_remapping, title_memory_splitting, title_memory_unmapping, title_memory_written,
    writing as kernel_will_write,
};

/// Sound given while the title runs (0: as `VICTORY_AUDIO` says, 1: off, 2:
/// on), by the line `@audio=<0|1>` of the file `VICTORY_SKIP_FILE` names.
static LIVE_AUDIO: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The line `@audio=<0|1>` of `text`.
pub(crate) fn read_live_audio(text: &str) {
    let given = text.lines().find_map(|l| l.trim().strip_prefix("@audio=")?.trim().parse::<u8>().ok());
    let v = match given {
        Some(0) => 1,
        Some(1) => 2,
        _ => 0,
    };
    LIVE_AUDIO.store(v, std::sync::atomic::Ordering::Relaxed);
}

/// Whether `VICTORY_DENORMALS=1` / `@denormals=1` (or its `VICTORY_AB` phase)
/// is active: sets FTZ|DAZ (`MXCSR |= 0x8040`) on title threads. Default ON
/// since 12-07 (RX 580 1080p city, same spot and draws: 7.47 -> 8.22 fps, no
/// visual or physics change seen); `VICTORY_DENORMALS=0` turns it off.
#[cfg(windows)]
pub fn denormals_on() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = ab::pick("VICTORY_DENORMALS") {
        return on;
    }
    static ENV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let env_on = *ENV.get_or_init(|| std::env::var("VICTORY_DENORMALS").map_or(true, |v| v.trim() != "0"));
    switch::live_or(switch::LiveFlag::Denormals, env_on)
}

/// Whether `VICTORY_PRIORITY_BOOST=1` / `@priority_boost=1` (or its `VICTORY_AB`
/// phase) is active: keeps Windows wake-up priority boost enabled when the title
/// tries to disable it, default OFF.
#[cfg(windows)]
pub fn priority_boost_on() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = ab::pick("VICTORY_PRIORITY_BOOST") {
        return on;
    }
    crate::live_off!(switch::LiveFlag::PriorityBoost, "VICTORY_PRIORITY_BOOST")
}

/// Whether audio decoding (XMA + Opus APU) is enabled (`VICTORY_AUDIO=off|0`
/// disables decoding and outputs silence without stalling the title).
pub fn audio_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    match LIVE_AUDIO.load(std::sync::atomic::Ordering::Relaxed) {
        1 => return false,
        2 => return true,
        _ => {}
    }
    *ON.get_or_init(|| {
        let on = std::env::var("VICTORY_AUDIO").map_or(true, |v| {
            !matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "0" | "false" | "off" | "no"
            )
        });
        if !on {
            tracing::info!("VICTORY_AUDIO=off: XMA + Opus decoding skipped (silence fast path)");
        }
        on
    })
}

/// Live toggle for concurrent DirectStorage archive read capping
/// (`@dstorage_file_reads=0|1`, startup default ON if `VICTORY_DSTORAGE_FILE_READS`
/// is `1..=64`, else OFF).
#[cfg(windows)]
pub fn dstorage_file_reads_on() -> bool {
    static ENV_DEFAULT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let default = *ENV_DEFAULT.get_or_init(|| {
        std::env::var("VICTORY_DSTORAGE_FILE_READS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .is_some_and(|n| (1..=64).contains(&n))
    });
    switch::live_or(switch::LiveFlag::DstorageFileReads, default)
}

/// CPU-count-derived worker thread profile (`VICTORY_CPU_PROFILE=1`; default OFF).
#[cfg(windows)]
pub use cores::{CpuProfile, cpu_profile};
