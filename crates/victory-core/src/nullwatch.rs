//! Q4: the last twenty instrumented graphics calls and address returns.
//! No guest memory is read. The exception handler never waits for the ring.
//!
//! N9: on by default for this fork (the order asked for it to run in every
//! session); `VICTORY_NULLWATCH=0` turns the recording off again.
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
#[derive(Clone, Copy)]
struct Call { n: u64, name: &'static str, thread: Option<std::thread::ThreadId>, values: [u64; 4] }
const EMPTY: Call = Call { n: 0, name: "-", thread: None, values: [0; 4] };
struct Ring { calls: [Call; 20], next: usize, total: u64 }
static RING: Mutex<Ring> = Mutex::new(Ring { calls: [EMPTY; 20], next: 0, total: 0 });
static FAULTS: AtomicU64 = AtomicU64::new(0);
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        // Default on; only an explicit `VICTORY_NULLWATCH=0` disables it.
        let on = std::env::var("VICTORY_NULLWATCH").map_or(true, |s| s != "0");
        if on { eprintln!("hier bin ich: NULLWATCH an=1 n=0 tiefe=20 umfang=instrumentierte-grafik-aufrufe"); }
        on
    })
}
/// Four named-site-specific raw values (object, output, address, result).
pub fn record(name: &'static str, values: [u64; 4]) {
    if !on() { return; }
    let mut ring = RING.lock().unwrap_or_else(|e| e.into_inner());
    ring.total = ring.total.saturating_add(1);
    let at = ring.next;
    ring.calls[at] = Call { n: ring.total, name, thread: Some(std::thread::current().id()), values };
    ring.next = (at + 1) % 20;
}
/// Exact filter: access violation, write (not read/execute), address zero.
pub fn is_null_write(code: u32, parameters: u32, access: usize, address: usize) -> bool {
    code == 0xc0000005 && parameters >= 2 && access == 1 && address == 0
}
pub fn fault(code: u32, parameters: u32, access: usize, address: usize, ip: u64) {
    if !on() || !is_null_write(code, parameters, access, address) { return; }
    let n = FAULTS.fetch_add(1, Relaxed) + 1;
    // Copy and release before any printing; fault during record cannot deadlock.
    let snapshot = match RING.try_lock() {
        Ok(r) => Some((r.calls, r.next, r.total)),
        Err(_) => None,
    };
    eprintln!("hier bin ich: NULLWATCH n={n} schreiben=0 ip={ip:#x} thread={:?}", std::thread::current().id());
    if let Some((calls, next, total)) = snapshot {
        eprintln!("hier bin ich: NULLWATCH aufrufe={total} letzte={} reihenfolge=global", total.min(20));
        for i in 0..20 {
            let c = calls[(next + i) % 20];
            if c.n != 0 {
                eprintln!("hier bin ich: NULLWATCH aufruf={} ort={} thread={:?} werte={:x?}", c.n, c.name, c.thread, c.values);
            }
        }
    } else {
        eprintln!("hier bin ich: NULLWATCH ring=belegt keine-sperre-im-exception-handler");
    }
}
pub fn summary() {
    if on() { eprintln!("hier bin ich: NULLWATCH nullschreibfehler={} n={}", FAULTS.load(Relaxed), FAULTS.load(Relaxed)); }
}
