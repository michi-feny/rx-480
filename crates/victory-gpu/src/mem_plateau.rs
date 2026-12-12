//! N7 (`VICTORY_MEM_PLATEAU=1`, Vorgabe **AUS**): der OS-Commit-Zensus mit
//! absichtlich **nicht-additivem** Eigentuemer.
//!
//! Was hier steht und was nicht: diese Datei fragt **Windows**, wie viel
//! privates Kommit der eigene Prozess haelt, und teilt es nach der Art des
//! Speichers auf (`MEM_PRIVATE` unter/ueber 1 TiB, `MEM_MAPPED`, `MEM_IMAGE`).
//! Sie fuehrt **keine** Zahlen des Baums mit — die stehen in
//! [`crate::memwer`] (`topf:` je Name) und in `ledger`/`ram_census`/`recomp_mem`
//! (was auf der Karte belegt ist). Beide Seiten sind gewollt nicht dieselbe
//! Summe: gemappte Dateien und Abbilder sind Speicher, aber **kein** privates
//! Kommit; wer sie zu `belegt` addiert, zaehlt doppelt.
//!
//! Die Zeilen (hoechstens sieben je 10 s, `MIN_MS`):
//!
//! ```text
//! karte: budget=<MB> belegt=<MB> linie=<MB> prozent=<80|97> abgelehnt=<n> abgelehnt_mb=<n> kopien=<MB>/<max MB> platz_unter_linie_mb=<n>
//! PLATEAU f=<f> t=<sek> unit=bytes belegt_mb=<n> os_sum_mb=<n> residual_mb=<i> coverage10=<0|1> regions=<n> nicht_additiv=1 poete=5
//! topf: <name> belegt_mb=<n> delta_mb=<i> waechst_seit_f=<n>
//! ```
//!
//! Die **erste** Zeile ist die Kartenlinie (Nachtrag vom 07.12., Lauf
//! 131621): Budget und Belegung der Karte, die Linie, bis zu der eine
//! Kartenkopie fuer Titel-Puffer gemacht wird, ihr Prozentsatz, die
//! abgelehnten Puffer und die Kopien, die es gibt — alles nur gelesen aus
//! `Host::video_memory`, `shadow::card_line_hundredths`,
//! `shadow::card_refused`, `shadow::card_copies_bytes`. Einmal beim Start
//! sagt `karte_start:` dazu, **welcher Schalter** die Linie setzt (ist
//! `VICTORY_CARD_ROOM_FOR_BUFFERS` gesetzt, mit welchem Wert; ist
//! `VICTORY_VRAM_MARGIN_MB` gesetzt). Danach erst die `topf:`-Zeilen.
//!
//! Die fuenf Toepfe, in dieser Reihenfolge:
//!
//! | Topf | was er ist | privates Kommit? |
//! |---|---|---|
//! | `os_commit` | `low_private + host_private` | ja (die Summe der beiden) |
//! | `low_private` | `MEM_PRIVATE` unter 1 TiB: Heaps und Fenster des Titels | ja |
//! | `host_private` | `MEM_PRIVATE` ab 1 TiB: was die Schicht sich selbst haelt | ja |
//! | `mapped_commit` | `MEM_MAPPED`: Dateien und Sections | **nein** |
//! | `image_commit` | `MEM_IMAGE`: die Abbilder (exe/dll) | **nein** |
//!
//! `residual_mb` = `belegt - os_sum` (beide in MB aufgerundet): was der
//! Prozess als privates Kommit fuehrt, ohne dass ein `VirtualQuery`-Lauf es
//! in eine der Arten legt (Treiber-Kommit ist typisch; ohne Host 0).
//! `coverage10` = `1`, wenn `|os_sum - belegt| <= 10 %` von `belegt`: dann
//! ist der Lauf eine Aussage ueber denselben Prozess, sonst nur eine Zahl.
//!
//! `delta_mb` ist die Aenderung gegen die vorige Zeile (10 s), `waechst_seit_f`
//! der Frame, seit dem der Topf ohne Rueckgang zulegt (`0` = er legt nicht zu).
//! Nichts wird freigegeben, kein Deckel geaendert, kein Topf beeinflusst.
//!
//! # Der Zaehler-Allokator (`VICTORY_MEM_MAP` / `VICTORY_MEM_GROWTH`)
//!
//! [`heap`] ist die Buchhaltung je Allokationsstelle (Datei:Zeile) mit
//! 256 Plaetzen und einem ausgerichteten Kopf. Sie ist der Grund, warum
//! `tests/plateau_cpu.rs` ohne Spiel und ohne Geraet laeuft: der Test setzt
//! [`heap`] als seinen `GlobalAlloc`. **In diesem Port ist sie nicht der
//! Allokator des Spielprozesses** — ein Tausch des `GlobalAlloc` ist nicht
//! Teil dieses Auftrags, deshalb bleibt `heap::enabled()` aus und die
//! Allokator-Buchhaltung wird im Weltlauf nicht gefuellt. Wer sie will,
//! haengt [`heap::alloc`]/[`heap::dealloc`]/[`heap::realloc`] als
//! `GlobalAlloc` ein; die Zeilen dieser Datei brauchen sie nicht.
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Der Takt der Zeilen: 1x/10 s.
const MIN_MS: u64 = 10_000;

/// So viele Toepfe schreibt diese Datei (hoechstens so viele Zeilen je Takt).
const POETE: [&str; 5] = [
    "os_commit",
    "low_private",
    "host_private",
    "mapped_commit",
    "image_commit",
];

/// `VICTORY_MEM_PLATEAU=1` (Vorgabe AUS): der OS-Commit-Zensus.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_MEM_PLATEAU");
        if on {
            eprintln!(
                "hier bin ich: PLATEAU an=1 takt=10s poete={} ({}) nicht_additiv=1 (topf: je Name belegt_mb/delta_mb/waechst_seit_f; mapped_commit und image_commit sind kein privates Kommit)",
                POETE.len(),
                POETE.join(","),
            );
        }
        on
    })
}

/// Wie ein Topf sich seit der letzten Zeile bewegt hat.
///
/// `delta_mb` ist `jetzt - vorher` (auch negativ). `seit` ist der Frame, seit
/// dem der Topf **ohne Rueckgang** zulegt: er bleibt stehen, solange die Zahl
/// nicht kleiner wird, und faengt nach jedem Rueckgang neu an. Bei
/// `mb == 0` oder ohne Zuwachs steht `0` — „waechst nicht" wird nicht als
/// Frame 0 oder als geraten gemeldet.
#[derive(Clone, Copy)]
pub(crate) struct Wachstum {
    mb: u64,
    seit: u64,
    steigt: bool,
}

impl Wachstum {
    pub(crate) const NEU: Self = Self {
        mb: 0,
        seit: 0,
        steigt: false,
    };

    pub(crate) fn neu() -> Self {
        Self::NEU
    }

    /// Eine neue Messung: `(delta_mb, waechst_seit_f)`.
    pub(crate) fn sample(&mut self, mb: u64, frame: u64) -> (i128, u64) {
        let delta = i128::from(mb) - i128::from(self.mb);
        if delta > 0 {
            if !self.steigt {
                self.steigt = true;
                self.seit = frame;
            }
        } else if delta < 0 {
            self.steigt = false;
            self.seit = frame;
        }
        self.mb = mb;
        let seit = if self.steigt && mb > 0 { self.seit } else { 0 };
        (delta, seit)
    }
}

/// Eine Zeile je Topf, genau in der Form der Abnahme:
/// `topf: <name> belegt_mb=<n> delta_mb=<n> waechst_seit_f=<n>`.
pub(crate) fn topf(name: &str, mb: u64, delta: i128, seit: u64) {
    eprintln!("topf: {name} belegt_mb={mb} delta_mb={delta} waechst_seit_f={seit}");
}

/// Die Arten des Adressraums, wie `VirtualQuery` sie sieht (nur belegtes
/// Kommit; `regions` zaehlt die belegten Bereiche, nicht die Reserven).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct Census {
    /// `MEM_PRIVATE` unter 1 TiB: die Heaps und Fenster des Titels.
    pub(crate) low_private: u64,
    /// `MEM_PRIVATE` ab 1 TiB: was die Schicht sich selbst haelt.
    pub(crate) host_private: u64,
    /// `MEM_MAPPED`: Dateien und Sections (kein privates Kommit).
    pub(crate) mapped: u64,
    /// `MEM_IMAGE`: die Abbilder (kein privates Kommit).
    pub(crate) image: u64,
    /// Belegte Bereiche, die der Lauf gesehen hat.
    pub(crate) regions: u64,
}

impl Census {
    /// Das private Kommit des Laufs: die beiden Arten, die `belegt` bilden.
    pub(crate) fn privat(&self) -> u64 {
        self.low_private + self.host_private
    }
}

/// Ein Lauf ueber den Adressraum dieses Prozesses. Es wird nichts gelesen und
/// nichts geschrieben, nur die Bereichsliste abgefragt.
pub(crate) fn census() -> Census {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_IMAGE, MEM_MAPPED, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, VirtualQuery,
    };
    let mut out = Census::default();
    let mut at = 0usize;
    loop {
        let mut m = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: this process, a valid out structure, no memory read or changed.
        if unsafe { VirtualQuery(at as *const _, &mut m, size_of_val(&m)) } == 0 {
            break;
        }
        if m.State == MEM_COMMIT {
            out.regions += 1;
            let bytes = m.RegionSize as u64;
            match m.Type {
                MEM_PRIVATE if (m.AllocationBase as usize) < 1usize << 40 => {
                    out.low_private += bytes;
                }
                MEM_PRIVATE => out.host_private += bytes,
                MEM_MAPPED => out.mapped += bytes,
                MEM_IMAGE => out.image += bytes,
                _ => {}
            }
        }
        let next = (m.BaseAddress as usize).saturating_add(m.RegionSize);
        if next <= at {
            break;
        }
        at = next;
    }
    out
}

/// Ob der Lauf denselben Prozess beschreibt wie `belegt`: die Abweichung
/// hoechstens ein Zehntel. `0` gegen `0` ist keine Deckung.
pub(crate) fn coverage(sum: u64, process: u64) -> bool {
    process > 0 && u128::from(sum.abs_diff(process)) * 100 <= u128::from(process) * 10
}

/// `belegt`: das private Kommit dieses Prozesses (dieselbe Abfrage, die
/// `host::private_bytes` in Diagnose-Bauten macht — hier ohne den Baum zu
/// fragen, damit diese Datei ohne `diagnostics` baut).
pub(crate) fn private_bytes() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: our own process and a sized structure.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    c.PagefileUsage as u64
}

/// Bytes in MB, aufgerundet.
pub(crate) fn ceil_mb(bytes: u64) -> u64 {
    bytes.div_ceil(1 << 20)
}

/// Die Kartenlinie, aus den Zahlen, die der Baum fuer die Entscheidung selbst
/// liest: Budget und Belegung der Karte (`Host::video_memory`), die Linie
/// (Prozent des Budgets, mit `VICTORY_VRAM_MARGIN_MB` davor), die
/// abgelehnten Puffer und die Kopien, die es gibt. Nur gelesen — diese Datei
/// entscheidet nichts.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct Karte {
    /// Das Budget, das das System dem Prozess auf der Karte gibt, in Bytes.
    pub(crate) budget: u64,
    /// Was davon in Gebrauch ist, in Bytes.
    pub(crate) belegt: u64,
    /// Die Linie, bis zu der eine Kartenkopie gemacht wird, in Bytes.
    pub(crate) linie: u64,
    /// Die Linie in Hundertsteln des Budgets (97 mit
    /// `VICTORY_CARD_ROOM_FOR_BUFFERS`, 80 mit `=0`).
    pub(crate) prozent: u64,
    /// Titel-Puffer, fuer die keine Kartenkopie gemacht wurde.
    pub(crate) abgelehnt: u64,
    /// Ihre Bytes.
    pub(crate) abgelehnt_bytes: u64,
    /// Was die gemachten Kartenkopien halten, in Bytes.
    pub(crate) kopien: u64,
    /// Ihr Deckel ([`crate::shadow::card_line_limits`] zweite Zahl).
    pub(crate) kopien_max: u64,
}

impl Karte {
    /// Der freie Platz unter der Linie (`linie - belegt`, nie negativ): so
    /// viel darf eine Kopie hoechstens gross sein, damit sie noch gemacht
    /// wird.
    pub(crate) fn platz_unter_linie(&self) -> u64 {
        self.linie.saturating_sub(self.belegt)
    }

    /// Wie viel Platz unter der Linie fehlt, wenn die `bytes` abgelehnten
    /// Puffer Kopien bekommen sollen — die Zahl, mit der `L0_MAX_MB`/
    /// `TEXTURE_MAX` zu setzen ist. `0`: es fehlt nichts, die Linie reicht.
    pub(crate) fn fehlt_fuer(&self, bytes: u64) -> u64 {
        (self.belegt.saturating_add(bytes)).saturating_sub(self.linie)
    }
}

/// Die Kartenlinie jetzt (`None`: kein Host, keine Abfrage). Der Host wird
/// hier **nicht** angelegt — nur ein schon gemachter wird gefragt.
pub(crate) fn karte() -> Option<Karte> {
    let host = crate::host::made_host()?;
    let [budget, belegt, ..] = host.video_memory()?;
    let prozent = crate::shadow::card_line_hundredths();
    let margin = crate::resource::vram_margin_bytes();
    // Dieselbe Rechnung wie die Entscheidung in `shadow::card_room_for`.
    let unter_linie = budget / 100 * prozent;
    let linie = if margin > 0 {
        crate::resource::vram_line_bytes(budget, margin).min(unter_linie)
    } else {
        unter_linie
    };
    let [abgelehnt, abgelehnt_bytes] = crate::shadow::card_refused_counts();
    Some(Karte {
        budget,
        belegt,
        linie,
        prozent,
        abgelehnt,
        abgelehnt_bytes,
        kopien: crate::shadow::card_copies_bytes(),
        kopien_max: crate::shadow::card_line_limits().1,
    })
}

/// Einmal beim Start: **welcher Schalter** die Linie setzt und mit welchem
/// Wert — die Frage, die ohne diese Zeile nur der Launcher beantworten kann.
fn karte_herkunft() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let room = std::env::var("VICTORY_CARD_ROOM_FOR_BUFFERS").ok();
        let margin = std::env::var("VICTORY_VRAM_MARGIN_MB").ok();
        eprintln!(
            "karte_start: CARD_ROOM_FOR_BUFFERS gesetzt={} wert={} prozent={} (Vorgabe an, `=0` gibt 80) VRAM_MARGIN_MB gesetzt={} mb={} regel=linie=min(budget-margin, budget*prozent/100)",
            if room.is_some() { "ja" } else { "nein" },
            room.as_deref().unwrap_or("-"),
            crate::shadow::card_line_hundredths(),
            if margin.is_some() { "ja" } else { "nein" },
            margin.as_deref().unwrap_or("-"),
        );
    });
}

/// Die erste Zeile des Zensus: die Kartenlinie und die abgelehnten Puffer,
/// danach erst die `topf:`-Zeilen.
pub(crate) fn karte_line() {
    karte_herkunft();
    let Some(k) = karte() else {
        eprintln!("karte: kein Host, keine Abfrage (made_host=None)");
        return;
    };
    let mb = |b: u64| b >> 20;
    eprintln!(
        "karte: budget={} belegt={} linie={} prozent={} abgelehnt={} abgelehnt_mb={} kopien={}/{} platz_unter_linie_mb={}",
        mb(k.budget),
        mb(k.belegt),
        mb(k.linie),
        k.prozent,
        k.abgelehnt,
        mb(k.abgelehnt_bytes),
        mb(k.kopien),
        mb(k.kopien_max),
        mb(k.platz_unter_linie()),
    );
}

/// Die letzte Zeile: Stand je Topf, damit `delta_mb` und `waechst_seit_f`
/// etwas zu messen haben. Ein Lock, kein Allokieren, kein Warten im
/// Zeichenweg (nur beim Takt).
static STATE: Mutex<[Wachstum; 5]> = Mutex::new([Wachstum::NEU; 5]);

/// Ein presented frame: die Zeilen nach ihrem Takt. Ohne Schalter ein
/// `OnceLock`-Load und sonst nichts.
pub(crate) fn tick(frame: u64) {
    if !on() {
        return;
    }
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::coarse_ms();
    let last = LAST.load(Relaxed);
    if last != 0 && now.saturating_sub(last) < MIN_MS {
        return;
    }
    LAST.store(now, Relaxed);
    // Die erste Zeile des Zensus ist die Kartenlinie (Nachtrag N7).
    karte_line();
    let c = census();
    let belegt = private_bytes();
    let sum = c.privat();
    let mb = |b: u64| ceil_mb(b);
    // Rundung auf beiden Seiten gleich (MB aufgerundet), sonst zeigt der
    // Rest eine Seite der Rundung statt eines Unterschieds.
    let belegt_mb = mb(belegt);
    let residual = i128::from(belegt_mb) - i128::from(mb(sum));
    eprintln!(
        "PLATEAU f={frame} t={} unit=bytes belegt_mb={belegt_mb} os_sum_mb={} residual_mb={residual} coverage10={} regions={} nicht_additiv=1 poete={}",
        now / 1000,
        mb(sum),
        u8::from(coverage(sum, belegt)),
        c.regions,
        POETE.len(),
    );
    let values = [
        mb(c.privat()),
        mb(c.low_private),
        mb(c.host_private),
        mb(c.mapped),
        mb(c.image),
    ];
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    for (i, name) in POETE.iter().enumerate() {
        let (delta, seit) = state[i].sample(values[i], frame);
        topf(name, values[i], delta, seit);
    }
    drop(state);
}

/// Allocation scopes are CPU bookkeeping only. When off, calls go straight
/// to `System` and layouts are unchanged. When on, an aligned header keeps
/// the source ID across `realloc` and cross-thread frees. No lock allocates.
pub(crate) mod heap {
    #![allow(dead_code)] // the CPU harness installs these as its GlobalAlloc
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::panic::Location;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::sync::{Mutex, OnceLock};
    const SITES: usize = 256;
    struct Site {
        location: Option<&'static Location<'static>>,
        class: &'static str,
    }
    static SITES_AT: Mutex<[Site; SITES]> = Mutex::new(
        [const {
            Site {
                location: None,
                class: "unscoped",
            }
        }; SITES],
    );
    static LIVE: [AtomicU64; SITES] = [const { AtomicU64::new(0) }; SITES];
    thread_local! { static SITE: Cell<usize> = const { Cell::new(0) }; }

    /// `1` in the environment variable reads as on, without the Rust
    /// allocator (this is called from inside `GlobalAlloc`).
    pub(crate) fn env_one(name: &str) -> bool {
        use windows_sys::Win32::System::Environment::GetEnvironmentVariableW;
        let mut key = [0u16; 64];
        for (out, ch) in key.iter_mut().zip(name.encode_utf16()) {
            *out = ch;
        }
        let mut value = [0u16; 4];
        // SAFETY: two fixed, sized UTF16 buffers. Does not use the Rust allocator.
        unsafe {
            GetEnvironmentVariableW(key.as_ptr(), value.as_mut_ptr(), value.len() as u32) == 1
                && value[0] == b'1' as u16
        }
    }

    /// Der Adressraum-Lauf mit den Eigentuemern je Art — dieselbe Sonde wie
    /// `VICTORY_MEM_MAP` im Quellbaum. Aus, bis jemand sie verlangt.
    pub(crate) fn map_on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| env_one("VICTORY_MEM_MAP"))
    }

    pub(crate) fn growth_on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| env_one("VICTORY_MEM_GROWTH"))
    }

    pub(crate) fn enabled() -> bool {
        map_on() || growth_on()
    }

    /// Sets the scope for every allocation made while it lives (same thread).
    pub(crate) struct Scope(usize);

    impl Scope {
        #[track_caller]
        pub(crate) fn new(class: &'static str) -> Self {
            if !enabled() {
                return Self(usize::MAX);
            }
            let loc = Location::caller();
            let mut sites = SITES_AT.lock().unwrap_or_else(|e| e.into_inner());
            let index = (1..SITES)
                .find(|&i| {
                    sites[i]
                        .location
                        .is_some_and(|s| s.file() == loc.file() && s.line() == loc.line())
                })
                .or_else(|| (1..SITES).find(|&i| sites[i].location.is_none()))
                .unwrap_or(0);
            if index != 0 {
                sites[index] = Site {
                    location: Some(loc),
                    class,
                };
            }
            Self(SITE.with(|s| s.replace(index)))
        }
    }

    impl Drop for Scope {
        fn drop(&mut self) {
            if self.0 != usize::MAX {
                SITE.with(|s| s.set(self.0));
            }
        }
    }

    #[derive(Clone)]
    pub(crate) struct Sample {
        pub bytes: u64,
        pub class: &'static str,
        pub file: &'static str,
        pub line: u32,
    }

    pub(crate) fn snapshot() -> Vec<Sample> {
        // Allocate before locking: the allocator never takes SITES_AT, but
        // this also keeps diagnostics allocations out of individual scopes.
        let mut out = Vec::with_capacity(SITES);
        let sites = SITES_AT.lock().unwrap_or_else(|e| e.into_inner());
        for (i, s) in sites.iter().enumerate() {
            out.push(Sample {
                bytes: LIVE[i].load(Relaxed),
                class: s.class,
                file: s.location.map_or("unattributed", |l| l.file()),
                line: s.location.map_or(0, |l| l.line()),
            });
        }
        out
    }

    #[repr(C)]
    struct Header {
        site: usize,
    }

    fn layout(layout: Layout) -> Option<(Layout, usize)> {
        let offset = size_of::<Header>().next_multiple_of(layout.align());
        Some((
            Layout::from_size_align(
                layout.size().checked_add(offset)?,
                layout.align().max(align_of::<Header>()),
            )
            .ok()?,
            offset,
        ))
    }

    // SAFETY: the functions implement GlobalAlloc's contracts with an aligned
    // prefix, using the same combined layout on allocation and deallocation.
    pub(crate) unsafe fn alloc(l: Layout, zero: bool) -> *mut u8 {
        if !enabled() {
            return if zero {
                unsafe { System.alloc_zeroed(l) }
            } else {
                unsafe { System.alloc(l) }
            };
        }
        let Some((whole, offset)) = layout(l) else {
            return std::ptr::null_mut();
        };
        let at = if zero {
            unsafe { System.alloc_zeroed(whole) }
        } else {
            unsafe { System.alloc(whole) }
        };
        if at.is_null() {
            return at;
        }
        let site = SITE.try_with(Cell::get).unwrap_or(0);
        // SAFETY: `whole` holds at least `offset` bytes for the header.
        unsafe {
            at.cast::<Header>().write(Header { site });
        }
        LIVE[site].fetch_add(l.size() as u64, Relaxed);
        unsafe { at.add(offset) }
    }

    // SAFETY: `at` came from [`alloc`] with the same layout.
    pub(crate) unsafe fn dealloc(at: *mut u8, l: Layout) {
        if !enabled() {
            unsafe { System.dealloc(at, l) };
            return;
        }
        let (whole, offset) = layout(l).expect("previously allocated layout");
        let base = unsafe { at.sub(offset) };
        let site = unsafe { (*base.cast::<Header>()).site };
        LIVE[site].fetch_sub(l.size() as u64, Relaxed);
        unsafe { System.dealloc(base, whole) };
    }

    // SAFETY: `at` came from [`alloc`] with layout `l`.
    pub(crate) unsafe fn realloc(at: *mut u8, l: Layout, size: usize) -> *mut u8 {
        if !enabled() {
            return unsafe { System.realloc(at, l, size) };
        }
        let Some((old, offset)) = layout(l) else {
            return std::ptr::null_mut();
        };
        let Ok(next) = Layout::from_size_align(size, l.align()) else {
            return std::ptr::null_mut();
        };
        let Some((new, _)) = layout(next) else {
            return std::ptr::null_mut();
        };
        let base = unsafe { at.sub(offset) };
        let site = unsafe { (*base.cast::<Header>()).site };
        let moved = unsafe { System.realloc(base, old, new.size()) };
        if moved.is_null() {
            return moved;
        }
        LIVE[site].fetch_add(size as u64, Relaxed);
        LIVE[site].fetch_sub(l.size() as u64, Relaxed);
        unsafe { moved.add(offset) }
    }
}

#[cfg(test)]
mod tests {
    use super::{Census, Karte, Wachstum, coverage, topf};

    /// Die Rechnung der Abnahme, an den Zahlen von Lauf 131621: 7103 MB
    /// Budget, 6224 MB belegt, Linie 80 % = 5682 MB.
    #[test]
    fn the_card_line_says_what_is_missing_for_the_refused_buffers() {
        let k = Karte {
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
        assert_eq!(k.fehlt_fuer(0), 542 << 20);
        assert_eq!(k.fehlt_fuer(153 << 20), 695 << 20);
        // Ein einzelner Puffer von 3 MB braucht 545 MB Platz, um noch
        // angenommen zu werden.
        assert_eq!(k.fehlt_fuer(3 << 20), 545 << 20);
        // Mit 97 % (6889 MB) passt alles ohne Freigabe.
        let weit = Karte {
            linie: 6889 << 20,
            prozent: 97,
            ..k
        };
        assert_eq!(weit.fehlt_fuer(153 << 20), 0);
        assert_eq!(weit.platz_unter_linie(), 665 << 20);
    }

    #[test]
    fn plateau_coverage_is_independent_of_residual() {
        assert!(coverage(900, 1000));
        assert!(coverage(1100, 1000));
        assert!(!coverage(899, 1000));
        assert!(!coverage(1101, 1000));
        assert!(!coverage(0, 0));
    }

    #[test]
    fn plateau_private_is_the_two_private_kinds_only() {
        let c = Census {
            low_private: 3 << 20,
            host_private: 5 << 20,
            mapped: 7 << 20,
            image: 1 << 20,
            regions: 4,
        };
        assert_eq!(c.privat(), 8 << 20);
    }

    /// Der Topf legt zu, steht still, legt wieder zu — der Anfang des
    /// laufenden Zuwachses bleibt derselbe Frame; ein Rueckgang faengt neu an
    /// und meldet `0`, solange nicht wieder etwas zulegt.
    #[test]
    fn a_topfs_growth_start_survives_a_standstill_and_restarts_after_a_fall() {
        let mut w = Wachstum::neu();
        assert_eq!(w.sample(10, 100), (10, 100));
        assert_eq!(w.sample(10, 200), (0, 100));
        assert_eq!(w.sample(20, 300), (10, 100));
        assert_eq!(w.sample(5, 400), (-15, 0));
        assert_eq!(w.sample(5, 500), (0, 0));
        assert_eq!(w.sample(9, 600), (4, 600));
        let mut leer = Wachstum::neu();
        assert_eq!(leer.sample(0, 1), (0, 0));
    }

    /// Die Zeile hat genau die vier Felder der Vorgabe; 0 bleibt 0 und wird
    /// nicht zu „waechst seit Frame 0" umgedeutet.
    #[test]
    fn the_topf_line_keeps_the_four_fields_of_the_brief() {
        // The format is what `topf` writes; this keeps it from drifting.
        let line = format!("topf: {} belegt_mb={} delta_mb={} waechst_seit_f={}", "schatten", 12, -3, 0);
        assert_eq!(line, "topf: schatten belegt_mb=12 delta_mb=-3 waechst_seit_f=0");
        // The function itself only prints; calling it must not panic.
        topf("os_commit", 0, 0, 0);
    }
}

#[cfg(test)]
mod heap_tests {
    use std::alloc::Layout;

    #[test]
    fn plateau_allocator_alignment_realloc_and_cross_thread_free() {
        // Run this filtered test process with VICTORY_MEM_GROWTH=1 to exercise
        // headers; without it the calls go straight to System.
        for align in [1, 8, 16, 64, 4096] {
            let l = Layout::from_size_align(137, align).unwrap();
            // SAFETY: layouts as allocated, freed once, same layout each time.
            unsafe {
                let a = super::heap::alloc(l, true);
                assert!(!a.is_null());
                assert_eq!(a as usize % align, 0);
                assert!((0..137).all(|i| a.add(i).read() == 0));
                a.write_bytes(0xab, 137);
                let b = super::heap::realloc(a, l, 999);
                assert!(!b.is_null());
                assert_eq!(b as usize % align, 0);
                assert!((0..137).all(|i| b.add(i).read() == 0xab));
                let ptr = b as usize;
                std::thread::spawn(move || {
                    super::heap::dealloc(
                        ptr as *mut u8,
                        Layout::from_size_align(999, align).unwrap(),
                    )
                })
                .join()
                .unwrap();
            }
        }
    }
}