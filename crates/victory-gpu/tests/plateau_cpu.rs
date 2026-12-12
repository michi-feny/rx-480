//! N7: CPU-only harness for the real `mem_plateau` module — no device, no
//! queue, no title data, no game entry point.
//!
//! The facades below stand in for the crate (`host`, `shadow`, `resource`,
//! `switch`); the module under test is the **real** file, included by path,
//! and it is installed as this binary's `GlobalAlloc`, so its per-site
//! bookkeeping is exercised without a GPU. Run it with `VICTORY_MEM_GROWTH=1`
//! to put the allocator through its header path.
#![cfg(all(windows, feature = "diagnostics"))]
#![allow(dead_code)]

#[path = "../src/mem_plateau.rs"]
mod mem_plateau;

mod switch {
    /// The crate's rule, so that the harness can be asked for the lines too:
    /// `VICTORY_MEM_PLATEAU=1 cargo test --test plateau_cpu -- --nocapture`.
    pub(crate) fn on(name: &str) -> bool {
        std::env::var_os(name).is_some_and(|v| v != "0")
    }
}

mod host {
    pub(crate) struct Host;
    impl Host {
        pub(crate) fn video_memory(&self) -> Option<[u64; 4]> {
            None
        }
    }
    /// No device in this harness: the census must not make one.
    pub(crate) fn made_host() -> Option<&'static Host> {
        None
    }
    pub(crate) fn coarse_ms() -> u64 {
        0
    }
}

mod shadow {
    pub(crate) fn card_line_hundredths() -> u64 {
        97
    }
    pub(crate) fn card_refused_counts() -> [u64; 2] {
        [0; 2]
    }
    pub(crate) fn card_copies_bytes() -> u64 {
        0
    }
    pub(crate) fn card_line_limits() -> (u64, u64) {
        (16 << 20, 1024 << 20)
    }
}

mod resource {
    pub(crate) fn vram_margin_bytes() -> u64 {
        0
    }
    pub(crate) fn vram_line_bytes(budget: u64, margin: u64) -> u64 {
        budget.saturating_sub(margin.min(budget / 2))
    }
}

struct Counting;

// SAFETY: every function forwards to `mem_plateau::heap`, which implements
// the `GlobalAlloc` contracts; the same layout is used to free.
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        unsafe { mem_plateau::heap::alloc(l, false) }
    }
    unsafe fn alloc_zeroed(&self, l: std::alloc::Layout) -> *mut u8 {
        unsafe { mem_plateau::heap::alloc(l, true) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        unsafe { mem_plateau::heap::dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: std::alloc::Layout, s: usize) -> *mut u8 {
        unsafe { mem_plateau::heap::realloc(p, l, s) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn plateau_cpu_census_and_source_growth_preserve_bytes() {
    use std::alloc::Layout;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
    };
    let before = mem_plateau::census();
    // 64 MiB so that the step is far above what the other tests of this
    // binary commit and free beside it (they stay in the hundreds of KiB);
    // a slack of 8 MiB keeps the check a statement about the census, not
    // about who else allocated last. The source's own note says the same
    // (an 8 MiB step was red in 2 of 5 full runs there).
    const BYTES: usize = 64 << 20;
    const SLACK: u64 = 8 << 20;
    // SAFETY: synthetic anonymous CPU pages, no file and no D3D12 device.
    unsafe {
        let at = VirtualAlloc(
            std::ptr::null(),
            BYTES,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );
        assert!(!at.is_null());
        at.cast::<u8>().write_bytes(0x5a, BYTES);
        // `census()` walks the **process'** private pages, and other tests in
        // this binary allocate and free beside this one: read again until the
        // step is visible (the pages stay committed, so the step must come).
        let want = (before.low_private + before.host_private + BYTES as u64).saturating_sub(SLACK);
        let began = std::time::Instant::now();
        loop {
            let now = mem_plateau::census();
            if now.low_private + now.host_private >= want {
                break;
            }
            assert!(
                began.elapsed() < std::time::Duration::from_secs(10),
                "the census never showed the {BYTES} bytes of this test: before={:?} now={:?} want={want}",
                before,
                now
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        mem_plateau::tick(1);
        let scope = mem_plateau::heap::Scope::new("synthetic-cpu-proof");
        let layout = Layout::from_size_align(2 << 20, 64).unwrap();
        let block = mem_plateau::heap::alloc(layout, true);
        assert!(!block.is_null());
        let sample = mem_plateau::heap::snapshot();
        if mem_plateau::heap::enabled() {
            assert!(sample.iter().any(|s| s.class == "synthetic-cpu-proof"
                && s.bytes >= 2 << 20
                && s.line > 0));
        }
        drop(scope);
        mem_plateau::tick(2);
        assert_eq!(at.cast::<u8>().read(), 0x5a);
        assert_eq!(at.cast::<u8>().add(BYTES - 1).read(), 0x5a);
        mem_plateau::heap::dealloc(block, layout);
        assert_ne!(VirtualFree(at, 0, MEM_RELEASE), 0);
        mem_plateau::tick(3);
    }
}

#[test]
fn plateau_cpu_has_no_card_without_a_host() {
    // The harness has no device; the card line must say so instead of
    // making one.
    assert!(mem_plateau::karte().is_none());
    mem_plateau::karte_line();
}

#[test]
fn plateau_cpu_card_line_arithmetic_matches_the_decision() {
    let k = mem_plateau::Karte {
        budget: 7103 << 20,
        belegt: 6224 << 20,
        linie: 5682 << 20,
        prozent: 80,
        abgelehnt: 50,
        abgelehnt_bytes: 153 << 20,
        kopien: 479 << 20,
        kopien_max: 1024 << 20,
    };
    assert_eq!(k.platz_unter_linie(), 0);
    assert_eq!(k.fehlt_fuer(153 << 20), 695 << 20);
}