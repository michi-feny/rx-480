//! The `VICTORY_*` on/off switches (`VICTORY_D3D12_DEBUG=1` and its siblings)
//! and live `@<name>=0|1` overrides parsed from `VICTORY_SKIP_FILE` (`skip.txt`).

use std::ffi::OsStr;
#[cfg(windows)]
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering::Relaxed};

/// Whether a switch's value turns it on: it is set, and is not `0`.
///
/// A switch used to be on whenever its variable existed, so `VICTORY_D3D12_WARP=0` (typed to switch it off, or left
/// over from comparing two runs) still selected the software adapter. Any other value keeps the old meaning.
fn value_is_on(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| v != "0")
}

/// Whether the environment variable `name` switches something on.
pub(crate) fn on(name: &str) -> bool {
    value_is_on(std::env::var_os(name).as_deref())
}

/// Tri-state environment variable override: `None` if unset, `Some(false)` if
/// `"0"`, `Some(true)` for any other value.
#[cfg(windows)]
pub(crate) fn env_override(name: &str) -> Option<bool> {
    std::env::var_os(name).map(|v| v != "0")
}

/// Live-togglable boolean switches readable at runtime from `@<key>=0|1` lines
/// in `%LOCALAPPDATA%\victory-rx580\skip.txt` (`VICTORY_SKIP_FILE`), falling
/// back to their `VICTORY_<ENV>` environment variable and then the v0.2.8
/// fps-wave defaults pack (guarded by `VICTORY_FPS_WAVE=0` / `@fps_wave=0`).
///
/// Encoding in `LIVE_FLAGS`: `0` = unset in skip.txt, `1` = forced OFF
/// (`@key=0`), `2` = forced ON (`@key=1`).
#[cfg(windows)]
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub(crate) enum LiveFlag {
    PageMapAside = 0,
    TakeUnlocked = 1,
    PortGuard = 2,
    WideWake = 3,
    PlaceApart = 4,
    PlaceLane = 5,
    IndirectBatch8 = 6,
    MeshPacked = 7,
    PreciseBarriers = 8,
    PlacedMirror = 9,
    PlacedTitle = 10,
    RefreshBatch = 11,
    WatchWords = 12,
    HelperPriority = 13,
    ClampPool = 14,
    PoolTight = 15,
    // Task 11 follow-up + Task 14 switches:
    PreludeOfflineBatch = 16,
    StateCache = 17,
    PortAllHeaps = 18,
    SimdCopyBack = 19,
    SubmitCoalesce = 20,
    PortJournal = 21,
    AskNoReset = 22,
    AskSpread = 23,
    // Task 15 (Project-Echidna / Kachow) switches:
    GuardBatch = 24,
    HeapPassLite = 25,
    LazyLists = 26,
    // Task 14 Round 2 switches:
    KeepDedup = 27,
    ShadowMru = 28,
    EmuArena = 29,
    DescCopyBatch = 30,
    ParallelGather = 31,
    // Task 14 Round 3 switches (recording CPU crusher):
    ResetReuse = 32,
    TargetsFast = 33,
    ThinLockBatch = 34,
    TableFastHash = 35,
    // Task 17 (newest forks mine: ReVIctory, Hydra, Dark-Victory, Neo):
    LockfreePools = 36,
    ShadowFastLocks = 37,
    ViewsFastKey = 38,
    PsoFastWait = 39,
    DropNoopRefresh = 40,
    DepthTwinUav = 41,
    // Task 18 (structural recording wins):
    CbvDedup = 42,
    MeshMultiEi = 43,
    // Task 19 (State::tables structural wins):
    FrameViewCache = 44,
    TableContentDedup = 45,
    // Task 22 (Wyrchik tips — exact fence/value waits):
    ExactFenceWait = 46,
    // Darner port (12-04): needless UAV barriers left out.
    UavFold = 47,
    // 12-04: the same render targets again keep emulated mesh batches.
    EmuKeepBatch = 48,
    // Diagnostics builds only (timing experiments, a picture may break).
    BarrierTestGroups = 49,
    BarrierTestIndirect = 50,
    // 12-04: a list's close does not wait for the heap pass begun beside it;
    // its submission does (`crate::host::HostList::take_coming`).
    ComingAtSubmit = 51,
    // 12-04 hitches: our streaming (DirectStorage) workers run below normal,
    // level with the title's job threads (`crate::cores::stream_priority`).
    StreamLow = 52,
    // 12-07: a texture made or released makes only its own cached views stale
    // (`crate::descriptor::host::bump_resource_views`), not every thread's
    // whole per-frame view cache.
    ViewCacheFine = 53,
    // 12-07: a guarded texture is hashed on its turn once a frame, not at
    // every refresh of that frame (`crate::texture`, `VICTORY_TEX_HASH_ONCE`).
    TexHashOnce = 54,
    // 12-07 GPU6: Wave64 [numthreads(8,8,1)] + groupshared LDS tiled gather
    // and targeted UAV barriers in `ambient.rs` (`VICTORY_AMBIENT_FAST`).
    AmbientFast = 55,
    // 12-07 GPU6: replace global UAV_BARRIER(NULL) in `indirect::open_batch`
    // and `record_clamp_emu` with targeted per-source/budget UAV barriers
    // (`VICTORY_INDCLAMP_TARGETED`).
    IndclampTargeted = 56,
    // 12-07 GPU6: targeted per-buffer UAV barriers + read-only skips for
    // enhanced buffer barrier groups (`VICTORY_BUF_BARRIER_TARGETED`).
    BufBarrierTargeted = 57,
    // 12-07 GPU7: exact-size GPU bump-packing for indexed + compacted indirect
    // emulated mesh draws with one bank-wide index buffer per flush and
    // `@mesh_multi_ei` coalescing (`VICTORY_MESH_PACKED_IDX`, 0 DXIL rebuilds).
    MeshPackedIdx = 58,
    // 12-07 GPU8: CPU `State::tables()` fast path — cross-frame fine-invalidated
    // `ListViews`, per-list `direct_ready` cache, single-lookup `make_listed_fast`,
    // direct CBV short-circuit, single-lane fast `RecordHash`, and per-draw
    // `DescCopyBatch` flush (`VICTORY_TABLES_FAST`, default ON since 12-07,
    // see `descriptor::host::tables_fast_on`).
    TablesFast = 59,
    // 12-07 GPU8 Part B: set x86_64 FTZ|DAZ (`MXCSR |= 0x8040`) on title threads,
    // matching Xbox Series console denormal handling (`VICTORY_DENORMALS`, default OFF).
    Denormals = 60,
    // 12-07 GPU8 Part B: ignore attempts by the title to disable Windows wake-up
    // priority boost (`VICTORY_PRIORITY_BOOST`, default OFF).
    PriorityBoost = 61,
    // 12-07 GPU9: runtime hand-written HLSL shader replacement (`shader-replace/`
    // folder, `VICTORY_SHADER_REPLACE`, default ON since 12-07, `VICTORY_AB`-compatible).
    ShaderReplace = 62,
    // 12-08: direct placed-buffer fast path under `@tables_fast=1` — thread-local
    // append-only shape cache, 2-hit promotion filter so transient ring-buffer
    // placed views write directly without polluting `made_persistent`, and
    // single-lookup shadow refresh (`VICTORY_PLACED_BUF_FAST`, default ON).
    PlacedBufFast = 63,
    // 12-08: mix full 64 KiB page index when picking a guarded texture's
    // 1-in-8 hash turn so 512 KiB+ aligned textures do not all collide on
    // `frame % 8 == 0` (`VICTORY_TEX_TURN_SPREAD`, default ON).
    TexTurnSpread = 64,
    // 12-08: pace steady-state bindless texture uploads after initial world
    // load settles (disables in-world 3x catchup and caps per-frame upload
    // bytes/ms; `VICTORY_TEX_PACE`, default OFF).
    TexPace = 65,
    // 12-08: 4 GB VRAM safety guard (adaptive target reserve, over-budget fast
    // dedicated eviction, transient-OOM texture retry, and small face/head
    // texture admission reserve; `VICTORY_VRAM_4GB_GUARD`, auto-ON <= 4.5 GiB).
    Vram4gbGuard = 66,
    // FORKS-SWEEP (ReVIctory 843b15e): preserve `let_go_idle` sweep cursor on early exit.
    SweepCursorFix = 67,
    // FORKS-SWEEP (larp-amd PR #323 / 40a2ad9): semaphore cap on concurrent archive file reads.
    DstorageFileReads = 68,
    // FORKS-SWEEP (DanShag/deVIant 52d90c3): upgrade 0x14 point-mip bilinear static samplers to 0x15.
    LutSamplerFix = 69,
    // FORKS-SWEEP (ReVIctory PR #227 / d0c1851): skip the 9 strand-hair shaders on NVIDIA hosts.
    SkipStrandHair = 70,
    // FORKS-SWEEP (Darner bc1fc80 / larpcity 81f6c0e): whole-group-fits indirect clamp fast path.
    ClampFits = 71,
    // FORKS-SWEEP (larp-gtx-edition e97fe39): update square depth-only shadow maps every other frame.
    HalfShadow = 72,
    // FORKS-SWEEP (Nextena 4ad8d05): Tier-1 hardware VRS (2x1/2x2) on 3D color+depth passes.
    VrsTier1 = 73,
    // FORKS-SWEEP (Darner 1712fee / larpcity 6308c71): tiered WDDM SetResidencyPriority.
    ResidencyPriority = 74,
    // FORKS-SWEEP (Nextena b0c73bd): back off futile 1 s pressure trims for 10 s.
    TrimBackoff = 75,
    // 12-08: fix shiny/wet indoor floors and glowing blue-white eyes under no-RT:
    // fix Resolve depth slot (0,464 stencil -> 0,688 depth), cache per-pixel
    // stencil bit-3 interior mask, clamp rough-specular GI (1,160/168) and
    // smooth reflections (CS_TemporalResolve*_Opaque via execute_indirect) on
    // interior pixels (`VICTORY_FLOOR_GLOSS_FIX`, default ON).
    FloorGlossFix = 76,
    // 12-08: prevent black/brown screen collapse when looking down / away from sun:
    // upward-only jump in `mean()`, default floor 0.04 when `VICTORY_AMBIENT_FLOOR`
    // is unset, NaN/Inf sanitization, and floor-guarded `top` clamp in `raise()`
    // (`VICTORY_AMBIENT_SAFE`, default ON).
    AmbientSafe = 77,
    // 12-08: prevent grey screen / missing pause menu when two-plane UI composer
    // rejects a plane or fails to build/record: warn loudly and fall back to
    // drawing the UI overlay directly onto the scene (`VICTORY_UI_PLANE_FALLBACK`,
    // default ON).
    UiPlaneFallback = 78,
    // 12-09: unaligned raw twins kept on the 16 bytes below with their shift
    // in the table (`descriptor::host`, `victory_shader::emit::VIEW_SHIFTS`);
    // `@twin_shift=0` nulls them again as before, live (the translation still
    // adds the table's shift, which is then 0 for them).
    TwinShift = 79,
    // 12-09 (PR #96 by Nogsx, from Larp-Fall v2.1/v2.2): ambient sky-weight cap,
    // indoor air clamp, AO silhouette depth-jump filter (`VICTORY_AMBIENT_LARPFALL`,
    // default OFF).
    AmbientLarpFall = 80,
    // 12-09 (PR #68 by Nogsx): descriptor slots made null only after the GPU
    // work that may read them is done, as a null of the slot's own kind
    // (`VICTORY_DEFERRED_NULLS`, default OFF).
    DeferredNulls = 81,
    // N25: an unordered view of a texture the title placed, which the host does
    // not mirror, gets a copy of its own and what is written through it is
    // copied back into the host copy the shader views read
    // (`VICTORY_NULL_COPY`, default OFF, `crates/victory-gpu/src/n25_null.rs`).
    NullCopy = 82,
    // N18: den Ersatzpuffer vor seiner Wiederverwendung leeren (Vorgabe AUS,
    // `VICTORY_MESH_CLEAR`, `crate::n18_meshclear`).
    MeshClear = 83,
}

#[cfg(windows)]
const LIVE_COUNT: usize = 84;

#[cfg(windows)]
const LIVE_KEYS: [(&str, LiveFlag); LIVE_COUNT] = [
    ("page_map_aside", LiveFlag::PageMapAside),
    ("take_unlocked", LiveFlag::TakeUnlocked),
    ("port_guard", LiveFlag::PortGuard),
    ("wide_wake", LiveFlag::WideWake),
    ("place_apart", LiveFlag::PlaceApart),
    ("place_lane", LiveFlag::PlaceLane),
    ("indirect_batch8", LiveFlag::IndirectBatch8),
    ("mesh_packed", LiveFlag::MeshPacked),
    ("precise_barriers", LiveFlag::PreciseBarriers),
    ("placed_mirror", LiveFlag::PlacedMirror),
    ("placed_title", LiveFlag::PlacedTitle),
    ("refresh_batch", LiveFlag::RefreshBatch),
    ("watch_words", LiveFlag::WatchWords),
    ("helper_priority", LiveFlag::HelperPriority),
    ("clamp_pool", LiveFlag::ClampPool),
    ("pool_tight", LiveFlag::PoolTight),
    ("prelude_offline_batch", LiveFlag::PreludeOfflineBatch),
    ("state_cache", LiveFlag::StateCache),
    ("port_all_heaps", LiveFlag::PortAllHeaps),
    ("simd_copy_back", LiveFlag::SimdCopyBack),
    ("submit_coalesce", LiveFlag::SubmitCoalesce),
    ("port_journal", LiveFlag::PortJournal),
    ("ask_noreset", LiveFlag::AskNoReset),
    ("ask_spread", LiveFlag::AskSpread),
    ("guard_batch", LiveFlag::GuardBatch),
    ("heap_pass_lite", LiveFlag::HeapPassLite),
    ("lazy_lists", LiveFlag::LazyLists),
    ("keep_dedup", LiveFlag::KeepDedup),
    ("shadow_mru", LiveFlag::ShadowMru),
    ("emu_arena", LiveFlag::EmuArena),
    ("desc_copy_batch", LiveFlag::DescCopyBatch),
    ("parallel_gather", LiveFlag::ParallelGather),
    ("reset_reuse", LiveFlag::ResetReuse),
    ("targets_fast", LiveFlag::TargetsFast),
    ("thin_lock_batch", LiveFlag::ThinLockBatch),
    ("table_fast_hash", LiveFlag::TableFastHash),
    ("lockfree_pools", LiveFlag::LockfreePools),
    ("shadow_fast_locks", LiveFlag::ShadowFastLocks),
    ("views_fast_key", LiveFlag::ViewsFastKey),
    ("pso_fast_wait", LiveFlag::PsoFastWait),
    ("drop_noop_refresh", LiveFlag::DropNoopRefresh),
    ("depth_twin_uav", LiveFlag::DepthTwinUav),
    ("cbv_dedup", LiveFlag::CbvDedup),
    ("mesh_multi_ei", LiveFlag::MeshMultiEi),
    ("frame_view_cache", LiveFlag::FrameViewCache),
    ("table_content_dedup", LiveFlag::TableContentDedup),
    ("exact_fence_wait", LiveFlag::ExactFenceWait),
    ("uav_fold", LiveFlag::UavFold),
    ("emu_keep_batch", LiveFlag::EmuKeepBatch),
    ("barrier_test_groups", LiveFlag::BarrierTestGroups),
    ("barrier_test_indirect", LiveFlag::BarrierTestIndirect),
    ("coming_at_submit", LiveFlag::ComingAtSubmit),
    ("stream_low", LiveFlag::StreamLow),
    ("view_cache_fine", LiveFlag::ViewCacheFine),
    ("tex_hash_once", LiveFlag::TexHashOnce),
    ("ambient_fast", LiveFlag::AmbientFast),
    ("indclamp_targeted", LiveFlag::IndclampTargeted),
    ("buf_barrier_targeted", LiveFlag::BufBarrierTargeted),
    ("mesh_packed_idx", LiveFlag::MeshPackedIdx),
    ("tables_fast", LiveFlag::TablesFast),
    ("denormals", LiveFlag::Denormals),
    ("priority_boost", LiveFlag::PriorityBoost),
    ("shader_replace", LiveFlag::ShaderReplace),
    ("placed_buf_fast", LiveFlag::PlacedBufFast),
    ("tex_turn_spread", LiveFlag::TexTurnSpread),
    ("tex_pace", LiveFlag::TexPace),
    ("vram_4gb_guard", LiveFlag::Vram4gbGuard),
    ("sweep_cursor_fix", LiveFlag::SweepCursorFix),
    ("dstorage_file_reads", LiveFlag::DstorageFileReads),
    ("lut_sampler_fix", LiveFlag::LutSamplerFix),
    ("skip_strand_hair", LiveFlag::SkipStrandHair),
    ("clamp_fits", LiveFlag::ClampFits),
    ("half_shadow", LiveFlag::HalfShadow),
    ("vrs_tier1", LiveFlag::VrsTier1),
    ("residency_priority", LiveFlag::ResidencyPriority),
    ("trim_backoff", LiveFlag::TrimBackoff),
    ("floor_gloss_fix", LiveFlag::FloorGlossFix),
    ("ambient_safe", LiveFlag::AmbientSafe),
    ("ui_plane_fallback", LiveFlag::UiPlaneFallback),
    ("twin_shift", LiveFlag::TwinShift),
    ("ambient_larpfall", LiveFlag::AmbientLarpFall),
    ("deferred_nulls", LiveFlag::DeferredNulls),
    // N25
    ("null_copy", LiveFlag::NullCopy),
    ("mesh_clear", LiveFlag::MeshClear), // N18
];

/// Which v0.2.8 fps-wave default group a live flag belongs to.
#[cfg(windows)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DefaultGroup {
    None,
    Cpu,
    Gpu,
}

#[cfg(windows)]
impl LiveFlag {
    /// Which v0.2.8 fps-wave default group this flag belongs to (`Cpu` = 28
    /// live CPU switches, `Gpu` = 5 live GPU switches, `None` = stays OFF by
    /// default).
    #[inline(always)]
    pub(crate) const fn default_group(self) -> DefaultGroup {
        match self {
            // Live CPU group (28 switches):
            Self::PageMapAside
            | Self::TakeUnlocked
            | Self::PortGuard
            | Self::WideWake
            | Self::PlaceApart
            | Self::PlaceLane
            | Self::RefreshBatch
            | Self::WatchWords
            | Self::GuardBatch
            | Self::HeapPassLite
            | Self::LazyLists
            | Self::PreludeOfflineBatch
            | Self::SimdCopyBack
            | Self::StateCache
            | Self::SubmitCoalesce
            | Self::ResetReuse
            | Self::KeepDedup
            | Self::ShadowMru
            | Self::EmuArena
            | Self::DescCopyBatch
            | Self::ParallelGather
            | Self::LockfreePools
            | Self::ShadowFastLocks
            | Self::ViewsFastKey
            | Self::PsoFastWait
            | Self::DropNoopRefresh
            | Self::DepthTwinUav
            | Self::CbvDedup => DefaultGroup::Cpu,
            // Live GPU group (5 switches):
            Self::PreciseBarriers
            | Self::IndirectBatch8
            | Self::PlacedMirror
            | Self::PoolTight
            | Self::PlacedTitle => DefaultGroup::Gpu,
            _ => DefaultGroup::None,
        }
    }

    /// Whether this flag is part of the v0.2.8 fps-wave default-ON pack.
    #[allow(dead_code)]
    #[inline(always)]
    pub(crate) const fn default_on(self) -> bool {
        !matches!(self.default_group(), DefaultGroup::None)
    }

    /// The `VICTORY_*` environment variable controlling this flag (used for
    /// startup resolved-state reporting).
    pub(crate) const fn env_name(self) -> Option<&'static str> {
        Some(match self {
            Self::PageMapAside => "VICTORY_PAGE_MAP_ASIDE",
            Self::TakeUnlocked => "VICTORY_TAKE_UNLOCKED",
            Self::PortGuard => "VICTORY_PORT_GUARD",
            Self::WideWake => "VICTORY_WIDE_WAKE",
            Self::PlaceApart => "VICTORY_PLACE_APART",
            Self::PlaceLane => "VICTORY_PLACE_LANE",
            Self::RefreshBatch => "VICTORY_REFRESH_BATCH",
            Self::WatchWords => "VICTORY_WATCH_WORDS",
            Self::GuardBatch => "VICTORY_GUARD_BATCH",
            Self::HeapPassLite => "VICTORY_HEAP_PASS_LITE",
            Self::LazyLists => "VICTORY_LAZY_LISTS",
            Self::PreludeOfflineBatch => "VICTORY_PRELUDE_OFFLINE_BATCH",
            Self::SimdCopyBack => "VICTORY_SIMD_COPYBACK",
            Self::StateCache => "VICTORY_STATE_CACHE",
            Self::SubmitCoalesce => "VICTORY_SUBMIT_COALESCE",
            Self::ResetReuse => "VICTORY_RESET_REUSE",
            Self::KeepDedup => "VICTORY_KEEP_DEDUP",
            Self::ShadowMru => "VICTORY_SHADOW_MRU",
            Self::EmuArena => "VICTORY_EMU_ARENA",
            Self::DescCopyBatch => "VICTORY_DESC_COPY_BATCH",
            Self::ParallelGather => "VICTORY_PARALLEL_GATHER",
            Self::LockfreePools => "VICTORY_LOCKFREE_POOLS",
            Self::ShadowFastLocks => "VICTORY_SHADOW_FAST_LOCKS",
            Self::ViewsFastKey => "VICTORY_VIEWS_FAST_KEY",
            Self::PsoFastWait => "VICTORY_PSO_FAST_WAIT",
            Self::DropNoopRefresh => "VICTORY_DROP_NOOP_REFRESH",
            Self::DepthTwinUav => "VICTORY_DEPTH_TWIN_UAV",
            Self::CbvDedup => "VICTORY_CBV_DEDUP",
            Self::PreciseBarriers => "VICTORY_PRECISE_BARRIERS",
            Self::IndirectBatch8 => "VICTORY_INDIRECT_BATCH8",
            Self::PlacedMirror => "VICTORY_PLACED_MIRROR",
            Self::PoolTight => "VICTORY_POOL_TIGHT",
            Self::PlacedTitle => "VICTORY_PLACED_TITLE",
            Self::AmbientFast => "VICTORY_AMBIENT_FAST",
            Self::IndclampTargeted => "VICTORY_INDCLAMP_TARGETED",
            Self::BufBarrierTargeted => "VICTORY_BUF_BARRIER_TARGETED",
            Self::TablesFast => "VICTORY_TABLES_FAST",
            Self::Denormals => "VICTORY_DENORMALS",
            Self::PriorityBoost => "VICTORY_PRIORITY_BOOST",
            Self::ShaderReplace => "VICTORY_SHADER_REPLACE",
            Self::PlacedBufFast => "VICTORY_PLACED_BUF_FAST",
            Self::TexTurnSpread => "VICTORY_TEX_TURN_SPREAD",
            Self::TexPace => "VICTORY_TEX_PACE",
            Self::Vram4gbGuard => "VICTORY_VRAM_4GB_GUARD",
            Self::MeshClear => "VICTORY_MESH_CLEAR", // N18
            _ => return None,
        })
    }
}

#[cfg(windows)]
static LIVE_FLAGS: [AtomicU8; LIVE_COUNT] = [const { AtomicU8::new(0) }; LIVE_COUNT];

/// Master & group live overrides in `skip.txt`:
/// `0` = unset (fall through to env), `1` = forced OFF (`=0`), `2` = forced ON (`=1`).
#[cfg(windows)]
static LIVE_FPS_WAVE: AtomicU8 = AtomicU8::new(0);
#[cfg(windows)]
static LIVE_FPS_WAVE_CPU: AtomicU8 = AtomicU8::new(0);
#[cfg(windows)]
static LIVE_FPS_WAVE_GPU: AtomicU8 = AtomicU8::new(0);
#[cfg(windows)]
static LIVE_FPS_WAVE_HOST: AtomicU8 = AtomicU8::new(0);

/// Live integer override for `VICTORY_LATE_WAIT_LISTS` (`@late_wait_lists=<N>`
/// in `skip.txt`; `0` = unset, fall back to env/default 256).
#[cfg(windows)]
static LIVE_LATE_WAIT_LISTS: AtomicUsize = AtomicUsize::new(0);

/// Live integer override for how many threads (this one counted) make the
/// views picked by index (`@view_threads=<N>`, 1..=6; `0` = unset, the
/// `VICTORY_VIEW_THREADS` / CPU profile count). See `crate::land::each_view`.
#[cfg(windows)]
static LIVE_VIEW_THREADS: AtomicUsize = AtomicUsize::new(0);

/// Live priority for the title's threads that ask for "highest"
/// (`@title_highest=<-2..1>`, as `VICTORY_TITLE_HIGHEST`), stored plus 10;
/// `0` = unset (each keeps the priority it was given at start).
#[cfg(windows)]
static LIVE_TITLE_HIGHEST: AtomicUsize = AtomicUsize::new(0);

/// Live priority for the title's threads that ask for "idle" or "lowest"
/// (`@title_low=<-2..2>`), stored plus 10; `0` = unset.
#[cfg(windows)]
static LIVE_TITLE_LOW: AtomicUsize = AtomicUsize::new(0);

/// Cached `VICTORY_FPS_WAVE` master env check (default ON unless `"0"`).
#[cfg(windows)]
#[inline(always)]
fn fps_wave_env_on() -> bool {
    static ENV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENV.get_or_init(|| std::env::var_os("VICTORY_FPS_WAVE").is_none_or(|v| v != "0"))
}

/// Cached `VICTORY_FPS_WAVE_CPU` group env override (`None` = inherit master).
#[cfg(windows)]
#[inline(always)]
fn fps_wave_cpu_env() -> Option<bool> {
    static ENV: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    *ENV.get_or_init(|| env_override("VICTORY_FPS_WAVE_CPU"))
}

/// Cached `VICTORY_FPS_WAVE_GPU` group env override (`None` = inherit master).
#[cfg(windows)]
#[inline(always)]
fn fps_wave_gpu_env() -> Option<bool> {
    static ENV: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    *ENV.get_or_init(|| env_override("VICTORY_FPS_WAVE_GPU"))
}

/// Cached `VICTORY_FPS_WAVE_HOST` group env override (`None` = inherit master).
#[cfg(windows)]
#[inline(always)]
fn fps_wave_host_env() -> Option<bool> {
    static ENV: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    *ENV.get_or_init(|| env_override("VICTORY_FPS_WAVE_HOST"))
}

/// Whether the master fps-wave switch is currently ON (`@fps_wave` > `VICTORY_FPS_WAVE` > ON).
#[cfg(windows)]
#[inline(always)]
pub(crate) fn fps_wave_on() -> bool {
    match LIVE_FPS_WAVE.load(Relaxed) {
        2 => true,
        1 => false,
        _ => fps_wave_env_on(),
    }
}

/// Resolved CPU group state (`@fps_wave_cpu` > `VICTORY_FPS_WAVE_CPU` > master).
#[cfg(windows)]
#[inline(always)]
pub(crate) fn fps_wave_cpu_on() -> bool {
    match LIVE_FPS_WAVE_CPU.load(Relaxed) {
        2 => true,
        1 => false,
        _ => fps_wave_cpu_env().unwrap_or_else(fps_wave_on),
    }
}

/// Resolved GPU group state (`@fps_wave_gpu` > `VICTORY_FPS_WAVE_GPU` > master).
#[cfg(windows)]
#[inline(always)]
pub(crate) fn fps_wave_gpu_on() -> bool {
    match LIVE_FPS_WAVE_GPU.load(Relaxed) {
        2 => true,
        1 => false,
        _ => fps_wave_gpu_env().unwrap_or_else(fps_wave_on),
    }
}

/// Resolved HOST group state (`@fps_wave_host` > `VICTORY_FPS_WAVE_HOST` > master).
#[cfg(windows)]
#[inline(always)]
pub(crate) fn fps_wave_host_on() -> bool {
    match LIVE_FPS_WAVE_HOST.load(Relaxed) {
        2 => true,
        1 => false,
        _ => fps_wave_host_env().unwrap_or_else(fps_wave_on),
    }
}

/// Parses `@<key>=0|1`, `@fps_wave=0|1`, `@fps_wave_cpu=0|1`,
/// `@fps_wave_gpu=0|1`, `@fps_wave_host=0|1`, and `@late_wait_lists=<N>` lines
/// from `VICTORY_SKIP_FILE` (`skip.txt`).
#[cfg(windows)]
pub(crate) fn read_live(text: &str) {
    let mut vals = [0u8; LIVE_COUNT];
    let mut fps_wave = 0u8;
    let mut fps_wave_cpu = 0u8;
    let mut fps_wave_gpu = 0u8;
    let mut fps_wave_host = 0u8;
    let mut late_lists = 0usize;
    let mut view_threads = 0usize;
    let mut title_highest = 0usize;
    let mut title_low = 0usize;
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix('@') else { continue };
        let Some((k, v)) = rest.split_once('=') else { continue };
        let k = k.trim();
        let v = v.trim();
        if k.eq_ignore_ascii_case("title_low") {
            if let Ok(n) = v.parse::<i32>()
                && (-2..=2).contains(&n)
            {
                title_low = (n + 10) as usize;
            }
            continue;
        }
        if k.eq_ignore_ascii_case("title_highest") {
            if let Ok(n) = v.parse::<i32>()
                && (-2..=1).contains(&n)
            {
                title_highest = (n + 10) as usize;
            }
            continue;
        }
        if k.eq_ignore_ascii_case("view_threads") {
            if let Ok(n) = v.parse::<usize>()
                && n > 0
            {
                view_threads = n.clamp(1, 6);
            }
            continue;
        }
        if k.eq_ignore_ascii_case("late_wait_lists") {
            if let Ok(n) = v.parse::<usize>()
                && n > 0
            {
                late_lists = n.clamp(1, 4096);
            }
            continue;
        }
        let parsed = match v {
            "1" | "on" | "true" => 2u8,
            "0" | "off" | "false" => 1u8,
            _ => continue,
        };
        if k.eq_ignore_ascii_case("fps_wave") {
            fps_wave = parsed;
            continue;
        }
        if k.eq_ignore_ascii_case("fps_wave_cpu") {
            fps_wave_cpu = parsed;
            continue;
        }
        if k.eq_ignore_ascii_case("fps_wave_gpu") {
            fps_wave_gpu = parsed;
            continue;
        }
        if k.eq_ignore_ascii_case("fps_wave_host") {
            fps_wave_host = parsed;
            continue;
        }
        for &(key, flag) in &LIVE_KEYS {
            if k.eq_ignore_ascii_case(key) {
                vals[flag as usize] = parsed;
                break;
            }
        }
    }
    for (slot, val) in LIVE_FLAGS.iter().zip(vals) {
        slot.store(val, Relaxed);
    }
    let c_master = LIVE_FPS_WAVE.swap(fps_wave, Relaxed) != fps_wave;
    let c_cpu = LIVE_FPS_WAVE_CPU.swap(fps_wave_cpu, Relaxed) != fps_wave_cpu;
    let c_gpu = LIVE_FPS_WAVE_GPU.swap(fps_wave_gpu, Relaxed) != fps_wave_gpu;
    let c_host = LIVE_FPS_WAVE_HOST.swap(fps_wave_host, Relaxed) != fps_wave_host;
    if c_master || c_cpu || c_gpu || c_host {
        let yn = |b: bool| if b { "ON" } else { "OFF" };
        tracing::info!(
            "fps-wave live switches updated (skip.txt): master={} cpu={} gpu={} host={}",
            yn(fps_wave_on()),
            yn(fps_wave_cpu_on()),
            yn(fps_wave_gpu_on()),
            yn(fps_wave_host_on()),
        );
    }
    LIVE_LATE_WAIT_LISTS.store(late_lists, Relaxed);
    if LIVE_VIEW_THREADS.swap(view_threads, Relaxed) != view_threads {
        tracing::info!(view_threads, "live @view_threads changed (0 = the started count)");
    }
    LIVE_TITLE_HIGHEST.store(title_highest, Relaxed);
    LIVE_TITLE_LOW.store(title_low, Relaxed);
}

/// Live `@title_low=<-2..2>` if set, else `None`.
#[cfg(windows)]
pub(crate) fn live_title_low() -> Option<i32> {
    let n = LIVE_TITLE_LOW.load(Relaxed);
    (n > 0).then(|| n as i32 - 10)
}

/// Live `@title_highest=<-2..1>` if set, else `None`.
#[cfg(windows)]
pub(crate) fn live_title_highest() -> Option<i32> {
    let n = LIVE_TITLE_HIGHEST.load(Relaxed);
    (n > 0).then(|| n as i32 - 10)
}

/// Live `@view_threads=<N>` override if set (> 0), else `None`.
#[cfg(windows)]
#[inline(always)]
pub(crate) fn live_view_threads() -> Option<usize> {
    let n = LIVE_VIEW_THREADS.load(Relaxed);
    (n > 0).then_some(n)
}

/// Logs one startup line announcing the resolved v0.2.8 fps-wave master,
/// group (`VICTORY_FPS_WAVE_CPU`, `VICTORY_FPS_WAVE_GPU`,
/// `VICTORY_FPS_WAVE_HOST`), and per-switch state.
#[cfg(windows)]
pub(crate) fn log_startup_defaults() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // Peek at `VICTORY_SKIP_FILE` once so startup logging reflects any
        // initial `@fps_wave*` / `@<name>` overrides before `skips_read()` runs.
        if let Some(path) = std::env::var_os("VICTORY_SKIP_FILE").filter(|v| !v.is_empty())
            && let Ok(text) = std::fs::read_to_string(path)
        {
            read_live(&text);
        }
        let yn = |b: bool| if b { "ON" } else { "OFF" };
        let master = fps_wave_on();
        let cpu_g = fps_wave_cpu_on();
        let gpu_g = fps_wave_gpu_on();
        let host_g = fps_wave_host_on();

        let mut cpu_on = Vec::new();
        let mut cpu_off = Vec::new();
        let mut gpu_on = Vec::new();
        let mut gpu_off = Vec::new();
        for &(key, flag) in &LIVE_KEYS {
            let group = flag.default_group();
            if group == DefaultGroup::None {
                continue;
            }
            let env_ov = flag.env_name().and_then(|env| {
                if flag == LiveFlag::PortGuard {
                    std::env::var(env).ok().map(|v| v.trim() == "1")
                } else {
                    env_override(env)
                }
            });
            let active = resolve_live(flag, env_ov);
            match (group, active) {
                (DefaultGroup::Cpu, true) => cpu_on.push(key),
                (DefaultGroup::Cpu, false) => cpu_off.push(key),
                (DefaultGroup::Gpu, true) => gpu_on.push(key),
                (DefaultGroup::Gpu, false) => gpu_off.push(key),
                _ => {}
            }
        }
        let host_vars = ["VICTORY_PATCH_SSE4A", "VICTORY_UNWATCHED_CPU", "VICTORY_FLIGHT_DEDUP"];
        let mut host_on = Vec::new();
        let mut host_off = Vec::new();
        for &env in &host_vars {
            let active = match env_override(env) {
                Some(on) => on,
                None => host_g,
            };
            if active {
                host_on.push(env);
            } else {
                host_off.push(env);
            }
        }
        let total_on = cpu_on.len() + gpu_on.len() + host_on.len();
        let cpu_tot = cpu_on.len() + cpu_off.len();
        let gpu_tot = gpu_on.len() + gpu_off.len();
        let host_tot = host_on.len() + host_off.len();
        if total_on > 0 {
            let mut off_note = String::new();
            if !cpu_off.is_empty() && cpu_g {
                off_note.push_str(&format!(", cpu_off=[{}]", cpu_off.join(", ")));
            }
            if !gpu_off.is_empty() && gpu_g {
                off_note.push_str(&format!(", gpu_off=[{}]", gpu_off.join(", ")));
            }
            if !host_off.is_empty() && host_g {
                off_note.push_str(&format!(", host_off=[{}]", host_off.join(", ")));
            }
            tracing::info!(
                "fps-wave defaults ON (VICTORY_FPS_WAVE=0 to turn off): master={} cpu={} ({}/{}) gpu={} ({}/{}) host={} ({}/{}){} | cpu=[{}], gpu=[{}], host=[{}]",
                yn(master),
                yn(cpu_g),
                cpu_on.len(),
                cpu_tot,
                yn(gpu_g),
                gpu_on.len(),
                gpu_tot,
                yn(host_g),
                host_on.len(),
                host_tot,
                off_note,
                cpu_on.join(", "),
                gpu_on.join(", "),
                host_on.join(", "),
            );
        } else {
            tracing::info!(
                "fps-wave defaults OFF (VICTORY_FPS_WAVE=0 / @fps_wave=0): master={} cpu={} (0/{}) gpu={} (0/{}) host={} (0/{}) — v0.2.7 defaults active",
                yn(master),
                yn(cpu_g),
                cpu_tot,
                yn(gpu_g),
                gpu_tot,
                yn(host_g),
                host_tot,
            );
        }
    });
}

/// Live `@late_wait_lists=<N>` override if set (> 0), else `None`.
#[cfg(windows)]
#[allow(dead_code)]
#[inline(always)]
pub(crate) fn live_late_wait_lists() -> Option<usize> {
    let n = LIVE_LATE_WAIT_LISTS.load(Relaxed);
    (n > 0).then_some(n)
}

/// Fast-path live switch check. If `@<key>` is set in `skip.txt`, that value
/// wins immediately; otherwise returns `env_default`.
#[cfg(windows)]
#[allow(dead_code)]
#[inline(always)]
pub(crate) fn live_or(flag: LiveFlag, env_default: bool) -> bool {
    match LIVE_FLAGS[flag as usize].load(Relaxed) {
        2 => true,
        1 => false,
        _ => env_default,
    }
}

/// Explicit `@<key>=0|1` override if set in `skip.txt`, else `None`.
#[cfg(windows)]
#[allow(dead_code)]
#[inline(always)]
pub(crate) fn live_override(flag: LiveFlag) -> Option<bool> {
    match LIVE_FLAGS[flag as usize].load(Relaxed) {
        2 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

/// Full live switch resolution with precedence:
/// 1. Explicit per-flag `@<key>=0|1` in `skip.txt`
/// 2. Explicit per-flag `VICTORY_<ENV>=0|1` env var (`Some(bool)`)
/// 3. Group switch (`@fps_wave_cpu|gpu` > `VICTORY_FPS_WAVE_CPU|GPU`)
/// 4. Master switch (`@fps_wave` > `VICTORY_FPS_WAVE`)
/// 5. Built-in default (`true` for v0.2.8 pack flags, `false` for all others).
#[cfg(windows)]
#[allow(dead_code)]
#[inline(always)]
pub(crate) fn resolve_live(flag: LiveFlag, env_ov: Option<bool>) -> bool {
    match LIVE_FLAGS[flag as usize].load(Relaxed) {
        2 => true,
        1 => false,
        _ => match env_ov {
            Some(on) => on,
            None => match flag.default_group() {
                DefaultGroup::Cpu => fps_wave_cpu_on(),
                DefaultGroup::Gpu => fps_wave_gpu_on(),
                DefaultGroup::None => false,
            },
        },
    }
}

/// Live-overridable switch: checks `@<key>` in `skip.txt`, then cached
/// `VICTORY_<ENV>` env var, then group switch (`VICTORY_FPS_WAVE_CPU|GPU`),
/// then master switch (`VICTORY_FPS_WAVE`), then built-in default.
#[cfg(windows)]
#[macro_export]
#[doc(hidden)]
macro_rules! live_off {
    ($flag:expr, $env:literal) => {{
        static ENV: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
        let env_ov = *ENV.get_or_init(|| $crate::switch::env_override($env));
        $crate::switch::resolve_live($flag, env_ov)
    }};
}

/// Live-overridable default-ON switch: checks `@<key>` in `skip.txt`, then
/// cached `VICTORY_<ENV>` env var (ON unless `"0"`), else `true`.
#[cfg(windows)]
#[macro_export]
#[doc(hidden)]
macro_rules! live_on {
    ($flag:expr, $env:literal) => {{
        static ENV_DEFAULT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let default = *ENV_DEFAULT.get_or_init(|| std::env::var_os($env).is_none_or(|v| v != "0"));
        $crate::switch::live_or($flag, default)
    }};
}

/// A switch that is on unless its variable is `0`, read once; with
/// `VICTORY_AB` naming it (diagnostics builds, `crate::ab`), on and off while
/// the title runs.
#[cfg(windows)]
#[macro_export]
#[doc(hidden)]
macro_rules! toggled {
    ($name:literal) => {{
        #[cfg(feature = "diagnostics")]
        {
            static BIT: std::sync::OnceLock<Result<bool, u32>> = std::sync::OnceLock::new();
            match BIT.get_or_init(|| match $crate::ab::bit($name) {
                Some(bit) => Err(bit),
                None => Ok(std::env::var_os($name).is_none_or(|v| v != "0")),
            }) {
                Ok(on) => *on,
                Err(bit) => $crate::ab::on(*bit),
            }
        }
        #[cfg(not(feature = "diagnostics"))]
        {
            static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ON.get_or_init(|| std::env::var_os($name).is_none_or(|v| v != "0"))
        }
    }};
}


/// N19/N20: whether `value` is one of the four words that switch one on
/// (`1`, `on`, `true`, `yes`). Spaces and quotes around it are ignored: the
/// launcher's ExtraEnv field is free text, and `VICTORY_X="1"` must not be a
/// silent "off" (Lauf 133628/150327, Nachtrag N20).
fn value_words_on(value: &OsStr) -> bool {
    let text = value.to_string_lossy();
    let text = text.trim().trim_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace());
    ["1", "on", "true", "yes"]
        .iter()
        .any(|on| text.eq_ignore_ascii_case(on))
}

/// N19/N20: a switch that is on only for `1`, `on`, `true` or `yes`; every
/// other value leaves it off (v0.3.3's [`on`] is on for any value but `0`,
/// which is too much for a counter that has to stay out of the way).
#[allow(dead_code)]
pub(crate) fn flag_on(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| value_words_on(&value))
}

/// As [`flag_on`], but a name typed with a stray space or quote still counts
/// (`" VICTORY_SWITCH_REPORT "`, `"VICTORY_SWITCH_REPORT"`). The ExtraEnv field
/// is free text; a slip there used to switch a counter off without a word.
#[allow(dead_code)]
pub(crate) fn flag_on_loose(name: &str) -> bool {
    if flag_on(name) {
        return true;
    }
    std::env::vars_os().any(|(key, value)| {
        let key = key.to_string_lossy();
        let key = key.trim().trim_matches(|c: char| c == '"' || c == '\'' || c.is_whitespace());
        key.eq_ignore_ascii_case(name) && value_words_on(&value)
    })
}

/// N20: every switch this process carries as `NAME=value@origin`, and how many
/// there are. `LIVE_KEYS` is read here, not copied: for an `@<key>=0|1` line
/// of `skip.txt` the value `resolve_live` uses is reported, not the one the
/// environment holds (`@skip`), because that is the one in force.
#[allow(dead_code)]
pub(crate) fn set_switch_report() -> (usize, String) {
    #[cfg(windows)]
    let live: Vec<(String, String)> = {
        let mut live: Vec<(String, String)> = LIVE_KEYS
            .iter()
            .filter_map(|&(key, flag)| {
                let on = live_override(flag)?;
                let name = flag.env_name().map_or_else(|| format!("@{key}"), str::to_owned);
                Some((name, format!("{}@skip", u8::from(on))))
            })
            .collect();
        for (key, at) in [
            ("fps_wave", LIVE_FPS_WAVE.load(Relaxed)),
            ("fps_wave_cpu", LIVE_FPS_WAVE_CPU.load(Relaxed)),
            ("fps_wave_gpu", LIVE_FPS_WAVE_GPU.load(Relaxed)),
            ("fps_wave_host", LIVE_FPS_WAVE_HOST.load(Relaxed)),
        ] {
            if at != 0 {
                live.push((format!("@{key}"), format!("{}@skip", u8::from(at == 2))));
            }
        }
        live
    };
    #[cfg(not(windows))]
    let live: Vec<(String, String)> = Vec::new();
    let mut entries: Vec<(String, String)> = Vec::new();
    for (name, value) in std::env::vars_os() {
        let name = name.to_string_lossy().into_owned();
        // A live `skip.txt` value wins over the environment, so the variable
        // is named once, with the value that counts.
        if !name.starts_with("VICTORY_") || live.iter().any(|(live, _)| live == &name) {
            continue;
        }
        let value = value.to_string_lossy().replace(' ', "_");
        entries.push((name, format!("{value}@env")));
    }
    entries.extend(live);
    entries.sort();
    let list = entries
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join(" ");
    (entries.len(), list)
}

/// N22: whether a switch is set to one of the four words that turn it on (`1`,
/// `on`, `true`, `yes`, any case). Everything else, `0` included, leaves it off.
fn n22_says_on(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| {
        let v = v.to_string_lossy();
        matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
    })
}

/// `VICTORY_N22_GRENZEN=1`: the three descriptor warnings of the baseline
/// (`buffer view not on an element`, `unordered buffer view …`, `constant
/// buffer not 256-byte aligned`) get a second line with their reason, and once
/// every 10 s their sum (`crate::n22_grenzen`). Default OFF. // N22
pub(crate) fn n22_grenzen() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| n22_says_on("VICTORY_N22_GRENZEN"))
}

/// `VICTORY_N22_CBV=1`: what a title slot's constant buffer would need to be
/// read as raw bytes instead of a constant buffer view — on 16 bytes, and on
/// 256 for the host's own view — counted, one line every 10 s. Default OFF
/// (`bound.rs`/`cbv_raw.rs` of the lab, report only). // N22
pub(crate) fn n22_cbv() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| n22_says_on("VICTORY_N22_CBV"))
}

/// `VICTORY_N22_BOUND=1`: the GPU base of the view heap a list had set and the
/// first forty `OMSetRenderTargets` bindings (`crate::n22_grenzen`, after
/// `bound.rs` of the lab). Default OFF, report only. // N22
pub(crate) fn n22_bound() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| n22_says_on("VICTORY_N22_BOUND"))
}

#[cfg(test)]
mod tests {
    use super::value_is_on;
    use std::ffi::OsStr;

    #[test]
    fn unset_is_off() {
        assert!(!value_is_on(None));
    }

    #[test]
    fn zero_is_off() {
        assert!(!value_is_on(Some(OsStr::new("0"))));
    }

    #[test]
    fn one_is_on() {
        assert!(value_is_on(Some(OsStr::new("1"))));
    }

    #[test]
    fn other_values_keep_their_old_meaning() {
        // Documented as `=1`; anything else that was on before stays on: only `0` is new.
        for value in ["", "true", "yes", "2", "00", " 0", "0 "] {
            assert!(value_is_on(Some(OsStr::new(value))), "{value:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn live_flags_parse_and_override() {
        use super::{DefaultGroup, LIVE_KEYS, LiveFlag, fps_wave_host_on, live_or, read_live, resolve_live};

        // Verify exact v0.2.8 defaults pack membership (28 CPU + 5 GPU = 33).
        let cpu_count = LIVE_KEYS
            .iter()
            .filter(|&&(_, f)| f.default_group() == DefaultGroup::Cpu)
            .count();
        let gpu_count = LIVE_KEYS
            .iter()
            .filter(|&&(_, f)| f.default_group() == DefaultGroup::Gpu)
            .count();
        assert_eq!(cpu_count, 28);
        assert_eq!(gpu_count, 5);
        for &(_, flag) in &LIVE_KEYS {
            if flag.default_on() {
                assert!(flag.env_name().is_some(), "{flag:?} missing env_name()");
            }
        }
        for stay_off in [
            LiveFlag::MeshPacked,
            LiveFlag::MeshMultiEi,
            LiveFlag::HelperPriority,
            LiveFlag::PortAllHeaps,
            LiveFlag::FrameViewCache,
            LiveFlag::TableContentDedup,
            LiveFlag::ExactFenceWait,
        ] {
            assert!(!stay_off.default_on(), "{stay_off:?} must stay default OFF");
        }

        // Legacy live_or behavior + per-flag overrides.
        read_live(
            "@watch_words=1\n@placed_mirror=0\n@lockfree_pools=1\n@shadow_fast_locks=1\n@views_fast_key=1\n@pso_fast_wait=1\n@drop_noop_refresh=1\n@depth_twin_uav=1\n",
        );
        assert!(live_or(LiveFlag::WatchWords, false));
        assert!(!live_or(LiveFlag::PlacedMirror, true));
        assert!(!live_or(LiveFlag::TakeUnlocked, false));
        assert!(live_or(LiveFlag::LockfreePools, false));
        assert!(live_or(LiveFlag::ShadowFastLocks, false));
        assert!(live_or(LiveFlag::ViewsFastKey, false));
        assert!(live_or(LiveFlag::PsoFastWait, false));
        assert!(live_or(LiveFlag::DropNoopRefresh, false));
        assert!(live_or(LiveFlag::DepthTwinUav, false));

        // Master OFF + CPU group ON + per-flag override on GPU & CPU:
        // Precedence: single > group > master > built-in default.
        read_live("@fps_wave=0\n@fps_wave_cpu=1\n@cbv_dedup=0\n@precise_barriers=1\n");
        assert!(resolve_live(LiveFlag::WatchWords, None)); // CPU group ON beats master OFF
        assert!(!resolve_live(LiveFlag::CbvDedup, None)); // single @cbv_dedup=0 beats CPU group ON
        assert!(!resolve_live(LiveFlag::TakeUnlocked, Some(false))); // single env=0 beats CPU group ON
        assert!(!resolve_live(LiveFlag::PoolTight, None)); // GPU inherits master OFF
        assert!(resolve_live(LiveFlag::PreciseBarriers, None)); // single @precise_barriers=1 beats GPU/master OFF
        assert!(resolve_live(LiveFlag::PlacedMirror, Some(true))); // single env=1 beats GPU/master OFF
        assert!(!fps_wave_host_on()); // HOST inherits master OFF
        assert!(!resolve_live(LiveFlag::MeshPacked, None)); // non-default stays OFF

        // Master ON + GPU group OFF + HOST group OFF:
        read_live("@fps_wave=1\n@fps_wave_gpu=0\n@fps_wave_host=0\n");
        assert!(resolve_live(LiveFlag::WatchWords, None));
        assert!(resolve_live(LiveFlag::CbvDedup, None));
        assert!(!resolve_live(LiveFlag::PreciseBarriers, None));
        assert!(!resolve_live(LiveFlag::PoolTight, None));
        assert!(!fps_wave_host_on());
        assert!(!resolve_live(LiveFlag::FrameViewCache, None));
        assert!(!resolve_live(LiveFlag::TableContentDedup, None));

        // Master OFF + HOST group ON:
        read_live("@fps_wave=0\n@fps_wave_host=1\n");
        assert!(fps_wave_host_on());
        assert!(!resolve_live(LiveFlag::WatchWords, None));
        assert!(!resolve_live(LiveFlag::PreciseBarriers, None));

        // Reset clean state.
        read_live("");
        assert!(!live_or(LiveFlag::WatchWords, false));
        assert!(!live_or(LiveFlag::LockfreePools, false));
        assert!(!live_or(LiveFlag::PsoFastWait, false));
    }
}

/// Tests of the three N-switches of this file: `flag_on` and the report
/// (`n19_bary`, `n20_schalter`).
#[cfg(test)]
mod sammel_tests {
    use super::{flag_on, set_switch_report};

    /// N19/N20: only `1`, `on`, `true` and `yes` switch one on.
    #[test]
    fn a_switch_takes_four_words() {
        for value in ["1", "on", "TRUE", " yes ", "\"1\"", " 'on' "] {
            // SAFETY: a name no other test reads.
            unsafe { std::env::set_var("VICTORY_N20_WORD_TEST", value) };
            assert!(flag_on("VICTORY_N20_WORD_TEST"), "{value}");
        }
        for value in ["0", "off", "nein", "", "2"] {
            // SAFETY: a name no other test reads.
            unsafe { std::env::set_var("VICTORY_N20_WORD_TEST", value) };
            assert!(!flag_on("VICTORY_N20_WORD_TEST"), "{value}");
        }
        // SAFETY: as above, and the name is gone again.
        unsafe { std::env::remove_var("VICTORY_N20_WORD_TEST") };
        assert!(!flag_on("VICTORY_N20_WORD_TEST"));
    }

    /// N20: a name typed with a stray space still switches the counter on
    /// (the reason the SCHALTER line was missing in Laeufen 133628/150327).
    #[test]
    fn a_name_with_a_stray_space_still_counts() {
        use super::{flag_on, flag_on_loose};
        // SAFETY: a name no other test reads.
        unsafe { std::env::set_var("VICTORY_N20_LOOSE_TEST ", "1") };
        assert!(!flag_on("VICTORY_N20_LOOSE_TEST"));
        assert!(flag_on_loose("VICTORY_N20_LOOSE_TEST"));
        // SAFETY: as above, and the name is gone again.
        unsafe { std::env::remove_var("VICTORY_N20_LOOSE_TEST ") };
        assert!(!flag_on_loose("VICTORY_N20_LOOSE_TEST"));
    }

    /// N20: a switch the process carries is reported with value and origin.
    #[test]
    fn the_switch_report_names_what_is_set() {
        // SAFETY: a name no other test reads.
        unsafe { std::env::set_var("VICTORY_N20_REPORT_TEST", "1") };
        let (count, list) = set_switch_report();
        assert!(count > 0);
        assert!(list.contains("VICTORY_N20_REPORT_TEST=1@env"), "{list}");
        // SAFETY: as above, and the name is gone again.
        unsafe { std::env::remove_var("VICTORY_N20_REPORT_TEST") };
        assert!(!set_switch_report().1.contains("VICTORY_N20_REPORT_TEST"));
    }
}
