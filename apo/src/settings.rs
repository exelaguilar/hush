//! Live settings shared between the Hush app and the APO.
//!
//! The app writes `%ProgramData%\Hush\mic.conf` (simple `key = value`
//! lines). Inside the audio engine a background thread polls the file and
//! publishes the values through atomics, which the real-time thread reads
//! without locking.

use crate::dsp::MicSettings;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        OnceLock,
    },
    time::{Duration, Instant, SystemTime},
};

pub const FILE_NAME: &str = "mic.conf";
const MAX_CONFIG_BYTES: u64 = 64 * 1024;

pub fn read_config(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected a regular configuration file",
        ));
    }
    file.take(MAX_CONFIG_BYTES + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_CONFIG_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "configuration is too large",
        ));
    }
    Ok(text)
}

pub fn write_atomic(path: &Path, contents: &str) -> io::Result<()> {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let (temp, mut file) = loop {
        let n = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let temp = path.with_extension(format!("{}.{}.tmp", std::process::id(), n));
        match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(file) => break (temp, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = file.write_all(contents.as_bytes());
    drop(file);
    let result = result.and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

const COMPARE_TTL: Duration = Duration::from_secs(3);

/// Takes `file`'s exclusive lock, waiting up to `wait` for another process
/// (the agent, the window, or a watcher probing the compare lease) to let go.
/// App processes only: never called inside the audio engine.
pub fn lock_within(file: &File, wait: Duration) -> io::Result<()> {
    let deadline = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(()),
            Err(fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

fn compare_path() -> PathBuf {
    settings_dir().join("compare.lock")
}

/// The window owns this lock only while comparison is held.
pub struct CompareLease(File);

impl CompareLease {
    pub fn begin() -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(compare_path())?;
        // `comparing()` probes this lock briefly from other processes.
        lock_within(&file, Duration::from_millis(250))?;
        let lease = Self(file);
        lease.renew()?;
        Ok(lease)
    }

    pub fn renew(&self) -> io::Result<()> {
        self.0.set_modified(SystemTime::now())
    }
}

pub fn comparing() -> bool {
    let Ok(file) = File::open(compare_path()) else {
        return false;
    };
    let fresh = file
        .metadata()
        .and_then(|meta| meta.modified())
        .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age < COMPARE_TTL));
    fresh && matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
}

pub fn settings_dir() -> PathBuf {
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
        .join("Hush")
}

pub fn runtime_dir() -> PathBuf {
    settings_dir().with_file_name("HushRuntime")
}

pub fn settings_path() -> PathBuf {
    settings_dir().join(FILE_NAME)
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    }
}

fn parse_db(value: &str, limit: f32) -> Option<f32> {
    value
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(-limit, limit))
}

/// Unknown keys and malformed values are ignored (the default is kept), so a
/// half-written or newer file never disables the microphone.
pub fn parse(text: &str) -> MicSettings {
    let mut s = MicSettings::default();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "enabled" => s.enabled = parse_bool(value).unwrap_or(s.enabled),
            "noise_suppression" => {
                s.noise_suppression = parse_bool(value).unwrap_or(s.noise_suppression)
            }
            "suppression" => {
                if let Some(v) = parse_db(value, 1000.0) {
                    s.suppression = (v / 100.0).clamp(0.0, 1.0);
                }
            }
            "high_pass" => s.high_pass = parse_bool(value).unwrap_or(s.high_pass),
            "leveler" => s.leveler = parse_bool(value).unwrap_or(s.leveler),
            "gain_db" => s.gain_db = parse_db(value, 24.0).unwrap_or(s.gain_db),
            "bass_db" => s.bass_db = parse_db(value, 12.0).unwrap_or(s.bass_db),
            "clarity_db" => s.clarity_db = parse_db(value, 12.0).unwrap_or(s.clarity_db),
            "air_db" => s.air_db = parse_db(value, 12.0).unwrap_or(s.air_db),
            "gate" => s.gate = parse_bool(value).unwrap_or(s.gate),
            "deesser" => s.deesser = parse_bool(value).unwrap_or(s.deesser),
            "desk_mic" => s.desk_mic = parse_bool(value).unwrap_or(s.desk_mic),
            "warmth" => {
                if let Some(v) = parse_db(value, 1000.0) {
                    s.warmth = (v / 100.0).clamp(0.0, 1.0);
                }
            }
            "click_suppression" => {
                s.click_suppression = parse_bool(value).unwrap_or(s.click_suppression)
            }
            "gate_sensitivity" => {
                if let Some(v) = parse_db(value, 1000.0) {
                    s.gate_sensitivity = (v / 100.0).clamp(0.0, 1.0);
                }
            }
            "preset" => s.preset = Preset::parse(value).unwrap_or(s.preset),
            _ => {}
        }
    }
    s
}

pub fn format(s: &MicSettings) -> String {
    let flag = |b: bool| if b { "on" } else { "off" };
    format!(
        "# Hush clean-mic settings. Changes apply live.\n\
         enabled = {}\n\
         noise_suppression = {}\n\
         # 0-100: noise removal strength\n\
         suppression = {}\n\
         high_pass = {}\n\
         leveler = {}\n\
         gain_db = {:.1}\n\
         # voice EQ in dB (-12..12); preset is natural, warm, broadcast or custom\n\
         preset = {}\n\
         bass_db = {:.1}\n\
         clarity_db = {:.1}\n\
         air_db = {:.1}\n\
         # voice gate: silence between words; sensitivity 0-100 (higher opens on quieter speech)\n\
         gate = {}\n\
         gate_sensitivity = {}\n\
         deesser = {}\n\
         click_suppression = {}\n\
         # 0-100: tape-style warmth\n\
         warmth = {}\n\
         # mic position: on = on the desk (more auto boost, gate holds through soft word endings)\n\
         desk_mic = {}\n",
        flag(s.enabled),
        flag(s.noise_suppression),
        (s.suppression * 100.0).round(),
        flag(s.high_pass),
        flag(s.leveler),
        s.gain_db,
        s.preset.name(),
        s.bass_db,
        s.clarity_db,
        s.air_db,
        flag(s.gate),
        (s.gate_sensitivity * 100.0).round(),
        flag(s.deesser),
        flag(s.click_suppression),
        (s.warmth * 100.0).round(),
        flag(s.desk_mic),
    )
}

fn fields(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|line| {
        let (key, value) = line.split('#').next()?.split_once('=')?;
        Some((key.trim(), value.trim()))
    })
}

/// Applies the changed keys in a snapshot to the latest settings on disk.
pub fn update(
    edit: impl FnOnce(MicSettings) -> (MicSettings, MicSettings),
) -> io::Result<MicSettings> {
    update_at(&settings_path(), edit)
}

fn update_at(
    path: &Path,
    edit: impl FnOnce(MicSettings) -> (MicSettings, MicSettings),
) -> io::Result<MicSettings> {
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    // The agent (tray, hotkey) and the window both edit settings.
    lock_within(&lock, Duration::from_secs(2))?;
    let mut text = match read_config(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => format(&MicSettings::default()),
        Err(error) => return Err(error),
    };
    let (before, after) = edit(parse(&text));
    let before = format(&before);
    let after = format(&after);
    let changes: Vec<_> = fields(&after)
        .filter(|(key, value)| {
            !fields(&before).any(|(old_key, old_value)| old_key == *key && old_value == *value)
        })
        .collect();
    if !changes.is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text = text
            .lines()
            .filter(|line| {
                !fields(line).any(|(key, _)| changes.iter().any(|(changed, _)| key == *changed))
            })
            .map(|line| format!("{line}\n"))
            .collect();
        for (key, value) in changes {
            use std::fmt::Write as _;
            let _ = writeln!(text, "{key} = {value}");
        }
        write_atomic(path, &text)?;
    }
    Ok(parse(&text))
}

pub fn try_load() -> io::Result<MicSettings> {
    match read_config(&settings_path()) {
        Ok(text) => Ok(parse(&text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(MicSettings::default()),
        Err(error) => Err(error),
    }
}

pub fn load() -> MicSettings {
    try_load().unwrap_or_default()
}

/// Voice tone presets (what Sonar calls "presets"): values for the three EQ
/// controls. `Custom` means the user moved a slider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Preset {
    Natural,
    #[default]
    Warm,
    Broadcast,
    Custom,
}

impl Preset {
    pub const ALL: [Preset; 4] = [
        Preset::Natural,
        Preset::Warm,
        Preset::Broadcast,
        Preset::Custom,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Preset::Natural => "natural",
            Preset::Warm => "warm",
            Preset::Broadcast => "broadcast",
            Preset::Custom => "custom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Preset::Natural => "Natural",
            Preset::Warm => "Warm",
            Preset::Broadcast => "Broadcast (crisp)",
            Preset::Custom => "Custom",
        }
    }

    pub fn parse(text: &str) -> Option<Preset> {
        Preset::ALL
            .into_iter()
            .find(|p| p.name().eq_ignore_ascii_case(text.trim()))
    }

    /// (bass, clarity, air) in dB; `None` for Custom.
    pub fn eq(self) -> Option<(f32, f32, f32)> {
        match self {
            Preset::Natural => Some((1.0, 0.5, 0.0)),
            Preset::Warm => Some((3.5, 2.0, 1.0)),
            Preset::Broadcast => Some((3.0, 3.0, 1.0)),
            Preset::Custom => None,
        }
    }

    pub fn apply(self, settings: &mut MicSettings) {
        settings.preset = self;
        if let Some((bass, clarity, air)) = self.eq() {
            settings.bass_db = bass;
            settings.clarity_db = clarity;
            settings.air_db = air;
        }
    }
}

// Lock-free snapshot storage for the real-time thread: one atomic per value.
const F_ENABLED: usize = 0;
const F_NS: usize = 1;
const F_SUPPRESSION: usize = 2;
const F_HIGH_PASS: usize = 3;
const F_LEVELER: usize = 4;
const F_GAIN: usize = 5;
const F_BASS: usize = 6;
const F_CLARITY: usize = 7;
const F_AIR: usize = 8;
const F_GATE: usize = 9;
const F_GATE_SENSITIVITY: usize = 10;
const F_DEESSER: usize = 11;
const F_CLICK: usize = 12;
const F_WARMTH: usize = 13;
const F_DESK: usize = 14;
const FIELDS: usize = 15;

static SHARED: [AtomicU32; FIELDS] = [const { AtomicU32::new(0) }; FIELDS];
static SETTINGS_VERSION: AtomicU32 = AtomicU32::new(0);

fn pack(settings: &MicSettings) -> [u32; FIELDS] {
    let b = |v: bool| v as u32;
    [
        b(settings.enabled),
        b(settings.noise_suppression),
        settings.suppression.to_bits(),
        b(settings.high_pass),
        b(settings.leveler),
        settings.gain_db.to_bits(),
        settings.bass_db.to_bits(),
        settings.clarity_db.to_bits(),
        settings.air_db.to_bits(),
        b(settings.gate),
        settings.gate_sensitivity.to_bits(),
        b(settings.deesser),
        b(settings.click_suppression),
        settings.warmth.to_bits(),
        b(settings.desk_mic),
    ]
}

fn publish(settings: &MicSettings) {
    SETTINGS_VERSION.fetch_add(1, Ordering::SeqCst);
    for (slot, value) in SHARED.iter().zip(pack(settings)) {
        slot.store(value, Ordering::SeqCst);
    }
    SETTINGS_VERSION.fetch_add(1, Ordering::SeqCst);
}

/// Take one bounded attempt so a preempted writer cannot stall audio.
pub fn current() -> Option<MicSettings> {
    let version = SETTINGS_VERSION.load(Ordering::SeqCst);
    if version == 0 || !version.is_multiple_of(2) {
        return None;
    }
    let v: [u32; FIELDS] = std::array::from_fn(|i| SHARED[i].load(Ordering::SeqCst));
    if SETTINGS_VERSION.load(Ordering::SeqCst) != version {
        return None;
    }
    Some(MicSettings {
        enabled: v[F_ENABLED] != 0,
        noise_suppression: v[F_NS] != 0,
        suppression: f32::from_bits(v[F_SUPPRESSION]),
        high_pass: v[F_HIGH_PASS] != 0,
        leveler: v[F_LEVELER] != 0,
        gain_db: f32::from_bits(v[F_GAIN]),
        bass_db: f32::from_bits(v[F_BASS]),
        clarity_db: f32::from_bits(v[F_CLARITY]),
        air_db: f32::from_bits(v[F_AIR]),
        gate: v[F_GATE] != 0,
        gate_sensitivity: f32::from_bits(v[F_GATE_SENSITIVITY]),
        deesser: v[F_DEESSER] != 0,
        click_suppression: v[F_CLICK] != 0,
        warmth: f32::from_bits(v[F_WARMTH]),
        desk_mic: v[F_DESK] != 0,
        preset: Preset::Custom,
    })
}

pub const TRACE_FILE_NAME: &str = "apo-trace.log";

pub fn trace_path() -> PathBuf {
    runtime_dir().join(TRACE_FILE_NAME)
}

/// Writes to the Windows Application event log under the source
/// "Hush" (event id 1). Works from inside the audio service, whose
/// write-restricted token may block file writes. Read it with:
/// `Get-WinEvent -FilterHashtable @{LogName='Application'; ProviderName='Hush'}`
#[cfg(windows)]
fn event_log(message: &str) {
    use windows::Win32::System::EventLog::{
        DeregisterEventSource, RegisterEventSourceW, ReportEventW, EVENTLOG_INFORMATION_TYPE,
    };
    use windows_core::{w, HSTRING, PCWSTR};
    let text = HSTRING::from(message);
    unsafe {
        if let Ok(handle) = RegisterEventSourceW(PCWSTR::null(), w!("Hush")) {
            let strings = [PCWSTR(text.as_ptr())];
            let _ = ReportEventW(
                handle,
                EVENTLOG_INFORMATION_TYPE,
                0,
                1,
                None,
                0,
                Some(&strings),
                None,
            );
            let _ = DeregisterEventSource(handle);
        }
    }
}

/// Diagnostic tracing is off unless `%ProgramData%\Hush\debug.flag`
/// exists (checked once per process), so normal use writes nothing.
fn debug_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| settings_dir().join("debug.flag").exists())
}

/// Always recorded: something the user may need to know went wrong.
pub fn trace_error(message: &str) {
    record(message, true);
}

/// Records a diagnostic milestone, only when debugging is enabled or
/// `HUSH_NATIVE_DIAG` is set; normal use writes nothing. The native-UI
/// acceptance probe sets that variable before launch. It adds a user-writable
/// diagnostics log, for where the event-log source is unregistered or
/// `%ProgramData%` is not writable.
pub fn trace_event(message: &str) {
    record(message, false);
}

fn record(message: &str, always: bool) {
    let debug = debug_enabled();
    let probe = std::env::var_os("HUSH_NATIVE_DIAG").is_some();
    #[cfg(windows)]
    if always || debug || probe {
        event_log(message);
    }
    #[cfg(not(windows))]
    let _ = always;
    if debug {
        trace_file(message);
    }
    if probe {
        trace_diag_file(message);
    }
}

/// Appends one timestamped, PID-tagged line to `%APPDATA%\Hush\diagnostics.log`.
/// User-writable and collected by the probe before the guest rolls back; the
/// reliable channel for native-run evidence when the event log / `%ProgramData%`
/// trace file are unavailable.
fn trace_diag_file(message: &str) {
    use std::io::Write;
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return;
    };
    let path = PathBuf::from(appdata).join("Hush").join("diagnostics.log");
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let _ = writeln!(file, "[{millis}] pid={} {message}", std::process::id());
    }
}

/// Configuration-time diagnostics (never call from the real-time thread).
/// Only recorded when debugging is enabled (see [`debug_enabled`]).
pub fn trace(message: &str) {
    if !debug_enabled() {
        return;
    }
    #[cfg(windows)]
    event_log(message);
    trace_file(message);
}

/// Appends to `apo-trace.log` when writable (capped at 512 KB).
fn trace_file(message: &str) {
    use std::io::Write;
    let path = trace_path();
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 512 * 1024) {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(
            file,
            "{} pid {} {}",
            unix_seconds(),
            std::process::id(),
            message
        );
    }
}

pub const STATUS_FILE_NAME: &str = "status.txt";

pub fn status_path() -> PathBuf {
    runtime_dir().join(STATUS_FILE_NAME)
}

/// Counters updated by the real-time thread (atomics only) and written to
/// `status.txt` by the watcher thread, so the app and installer can confirm
/// the APO is really running inside the audio engine.
static PROCESSED_FRAMES: AtomicU64 = AtomicU64::new(0);
static STREAM_RATE: AtomicU32 = AtomicU32::new(0);
static STREAM_CHANNELS: AtomicU32 = AtomicU32::new(0);

static FAULTED: AtomicBool = AtomicBool::new(false);
static WORKER_FALLBACK: AtomicBool = AtomicBool::new(false);
static STREAM_DEGRADED: AtomicBool = AtomicBool::new(false);

/// Called from the real-time thread when processing panicked: the watcher
/// thread logs it (no I/O on the real-time thread).
pub fn report_fault() {
    FAULTED.store(true, Ordering::Relaxed);
    STREAM_DEGRADED.store(true, Ordering::Relaxed);
}

/// Called from the real-time thread when denoising permanently falls back.
/// The settings watcher records the event outside the callback.
pub fn report_worker_fallback() {
    WORKER_FALLBACK.store(true, Ordering::Relaxed);
    STREAM_DEGRADED.store(true, Ordering::Relaxed);
}

/// Called from the real-time thread.
pub fn record_processed(frames: u32, rate: u32, channels: u32) {
    PROCESSED_FRAMES.fetch_add(frames as u64, Ordering::Relaxed);
    STREAM_RATE.store(rate, Ordering::Relaxed);
    STREAM_CHANNELS.store(channels, Ordering::Relaxed);
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Parsed `status.txt`.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineStatus {
    pub flowing: Option<bool>,
    pub degraded: bool,
    pub process_id: u32,
    pub processed_frames: u64,
    pub rate: u32,
    pub channels: u32,
    pub updated_unix: u64,
    /// Times the denoiser worker was late (a short gap was played).
    pub underruns: u64,
    /// Samples skipped to keep latency bounded.
    pub skipped: u64,
    /// Clean Mic's own CPU use over the last 10 seconds, in tenths of a percent
    /// of one core (denoiser thread plus audio callback).
    pub cpu_permille: Option<u32>,
}

pub fn parse_status(text: &str) -> Option<EngineStatus> {
    let mut status = EngineStatus {
        flowing: None,
        degraded: false,
        process_id: 0,
        processed_frames: 0,
        rate: 0,
        channels: 0,
        updated_unix: 0,
        underruns: 0,
        skipped: 0,
        cpu_permille: None,
    };
    let mut seen = false;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "flowing" => status.flowing = parse_bool(value),
            "degraded" => status.degraded = parse_bool(value).unwrap_or(false),
            "process_id" => status.process_id = value.parse().ok()?,
            "processed_frames" => status.processed_frames = value.parse().ok()?,
            "rate" => status.rate = value.parse().ok()?,
            "channels" => status.channels = value.parse().ok()?,
            "underruns" => status.underruns = value.parse().ok()?,
            "skipped" => status.skipped = value.parse().ok()?,
            // Optional and newer: a bad value is ignored, not fatal.
            "cpu_permille" => status.cpu_permille = value.parse().ok(),
            "updated_unix" => {
                status.updated_unix = value.parse().ok()?;
                seen = true;
            }
            _ => {}
        }
    }
    seen.then_some(status)
}

/// CPU time used by Clean Mic, for the status file: the denoiser worker
/// thread (updated by the worker) and the audio callback (timed per buffer).
pub static WORKER_CPU_NS: AtomicU64 = AtomicU64::new(0);
pub static CALLBACK_NS: AtomicU64 = AtomicU64::new(0);

/// Called from the real-time thread with the time one buffer took.
pub fn record_callback_time(elapsed: Duration) {
    CALLBACK_NS.fetch_add(elapsed.as_nanos() as u64, Ordering::Relaxed);
}

/// Seconds of readings the reported load is averaged over. Windows counts
/// thread time in ~15.6 ms steps, so a one-second figure jumps around.
const CPU_WINDOW: usize = 10;

/// Turns readings of the CPU counters into a load figure averaged over the
/// last `CPU_WINDOW` readings. A fixed ring: no allocation.
struct CpuMeter {
    readings: [(Instant, u64); CPU_WINDOW + 1],
    len: usize,
    next: usize,
}

impl CpuMeter {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            readings: [(now, 0); CPU_WINDOW + 1],
            len: 0,
            next: 0,
        }
    }

    /// Tenths of a percent of one core, averaged over the recent readings.
    fn sample(&mut self, now: Instant) -> Option<u32> {
        let total = WORKER_CPU_NS.load(Ordering::Relaxed) + CALLBACK_NS.load(Ordering::Relaxed);
        self.sample_total(now, total)
    }

    fn sample_total(&mut self, now: Instant, total: u64) -> Option<u32> {
        self.readings[self.next] = (now, total);
        self.next = (self.next + 1) % self.readings.len();
        self.len = (self.len + 1).min(self.readings.len());
        if self.len < 2 {
            return None;
        }
        let oldest = (self.next + self.readings.len() - self.len) % self.readings.len();
        let (at, before) = self.readings[oldest];
        let wall = now.duration_since(at).as_nanos() as u64;
        (wall > 0).then(|| (total.saturating_sub(before) * 1000 / wall) as u32)
    }

    /// Forgets old readings, so a pause does not dilute the next figure.
    fn restart(&mut self) {
        self.len = 0;
    }
}

pub fn reset_stream_fault() {
    STREAM_DEGRADED.store(false, Ordering::Relaxed);
}

fn write_status(cpu_permille: Option<u32>, flowing: bool) {
    let cpu_line = cpu_permille
        .map(|value| format!("cpu_permille = {value}\n"))
        .unwrap_or_default();
    let degraded = STREAM_DEGRADED.load(Ordering::Relaxed);
    let text = format!(
        "# Written by the Hush APO inside audiodg.exe\n\
         process_id = {}\n\
         processed_frames = {}\n\
         rate = {}\n\
         channels = {}\n\
         updated_unix = {}\n\
         underruns = {}\n\
         skipped = {}\n\
         flowing = {flowing}\n\
         degraded = {degraded}\n\
         {}",
        std::process::id(),
        PROCESSED_FRAMES.load(Ordering::Relaxed),
        STREAM_RATE.load(Ordering::Relaxed),
        STREAM_CHANNELS.load(Ordering::Relaxed),
        unix_seconds(),
        crate::denoise::UNDERRUNS.load(Ordering::Relaxed),
        crate::denoise::SKIPPED.load(Ordering::Relaxed),
        cpu_line
    );
    // Best effort: write to a temp file and rename so readers never see a
    // half-written file.
    let path = status_path();
    let result = write_atomic(&path, &text);
    if let Err(error) = result {
        static REPORTED: AtomicBool = AtomicBool::new(false);
        if !REPORTED.swap(true, Ordering::Relaxed) {
            trace(&format!("cannot write {}: {error}", path.display()));
        }
    }
}

const LIVE_TICK: Duration = Duration::from_millis(50);
const IDLE_TICK: Duration = Duration::from_millis(250);
/// No audio for this long counts as idle.
const IDLE_AFTER: Duration = Duration::from_secs(2);
const SETTINGS_TICK: Duration = Duration::from_millis(250);
const STATUS_TICK: Duration = Duration::from_secs(1);
const HEARTBEAT: Duration = Duration::from_secs(30);

/// Starts (once per process) the thread that keeps [`current`] in sync with
/// the settings file and publishes `status.txt`. If the settings file is
/// missing, defaults apply.
pub fn start_watcher() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let path = settings_path();
        let mut last: Option<SystemTime> = None;
        let mut last_frames = 0;
        let mut saved = MicSettings::default();
        let mut last_compare = false;
        let mut load = move || {
            let changed = load_if_changed(&path, &mut last, read_config);
            if let Some(settings) = changed {
                saved = settings;
            }
            let compare = comparing();
            if changed.is_some() || compare != last_compare {
                last_compare = compare;
                let mut effective = saved;
                effective.enabled &= !compare;
                publish(&effective);
            }
        };
        load();
        let _ = std::thread::Builder::new()
            .name("hush-settings".into())
            .spawn(move || {
                let mut live = LiveWriter::open();
                let mut live_frames = 0;
                let now = Instant::now();
                let (mut next_settings, mut next_status) = (now, now);
                let mut next_heartbeat = now + HEARTBEAT;
                let mut idle_since: Option<Instant> = None;
                let mut cpu = CpuMeter::new();
                let mut was_flowing = false;
                loop {
                    // While audio flows: live meter at 20 Hz. With no audio
                    // for a while the thread wakes only 4 times a second.
                    // Settings: 4 Hz. Status file: 1 Hz while audio flows,
                    // plus a heartbeat every 30 s.
                    let idle = idle_since.is_some_and(|since| since.elapsed() >= IDLE_AFTER);
                    std::thread::sleep(if idle { IDLE_TICK } else { LIVE_TICK });
                    let now = Instant::now();
                    let frames = PROCESSED_FRAMES.load(Ordering::Relaxed);
                    if frames != live_frames {
                        live_frames = frames;
                        idle_since = None;
                        if let Some(live) = live.as_mut() {
                            live.write(&LiveLevels {
                                input: f32::from_bits(IN_PEAK.swap(0, Ordering::Relaxed)),
                                output: f32::from_bits(OUT_PEAK.swap(0, Ordering::Relaxed)),
                                voice: crate::denoise::GATE_OPEN.load(Ordering::Relaxed),
                                updated_ms: unix_millis(),
                            });
                        }
                    } else {
                        idle_since.get_or_insert(now);
                    }
                    if now >= next_settings {
                        next_settings = now + SETTINGS_TICK;
                        load();
                    }
                    if FAULTED.swap(false, Ordering::Relaxed) {
                        trace_error(
                            "Clean Mic processing failed; this stream now passes the microphone through unprocessed",
                        );
                    }
                    if WORKER_FALLBACK.swap(false, Ordering::Relaxed) {
                        trace_error(
                            "Denoiser worker stalled or failed; this stream now passes microphone input through",
                        );
                    }
                    if now >= next_status {
                        next_status = now + STATUS_TICK;
                        let flowing = frames != last_frames;
                        // Averaged over the last 10 s while audio flows.
                        if !flowing {
                            cpu.restart();
                        }
                        let load = cpu.sample(now).filter(|_| flowing);
                        if flowing || was_flowing != flowing || now >= next_heartbeat {
                            last_frames = frames;
                            next_heartbeat = now + HEARTBEAT;
                            write_status(load, flowing);
                            was_flowing = flowing;
                        }
                    }
                }
            });
    });
}

fn load_if_changed(
    path: &std::path::Path,
    last: &mut Option<SystemTime>,
    mut read: impl FnMut(&std::path::Path) -> std::io::Result<String>,
) -> Option<MicSettings> {
    let modified = match std::fs::metadata(path) {
        Ok(metadata) => match metadata.modified() {
            Ok(modified) => Some(modified),
            Err(_) => return None,
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return None,
    };
    if modified == *last && last.is_some() {
        return None;
    }
    match modified {
        Some(modified) => match read(path) {
            Ok(text) => {
                *last = Some(modified);
                Some(parse(&text))
            }
            // Keep the last good snapshot and retry on the next poll.
            Err(_) => None,
        },
        None => {
            *last = None;
            Some(MicSettings::default())
        }
    }
}

// ---------------------------------------------------------------------------
// Live levels: a tiny memory-mapped file the app reads ~30x a second for its
// meters and voice light, without opening the microphone itself.
// ---------------------------------------------------------------------------

pub const LIVE_FILE_NAME: &str = "live.bin";
const LIVE_MAGIC: u32 = 0x5653_4D4C; // "LMSV"
const LIVE_SIZE: u64 = 32;

pub fn live_path() -> PathBuf {
    runtime_dir().join(LIVE_FILE_NAME)
}

static IN_PEAK: AtomicU32 = AtomicU32::new(0);
static OUT_PEAK: AtomicU32 = AtomicU32::new(0);

/// Called from the real-time thread with this buffer's peaks. Non-negative
/// f32 bit patterns order like the values, so `fetch_max` keeps the loudest.
pub fn record_levels(input_peak: f32, output_peak: f32) {
    IN_PEAK.fetch_max(input_peak.max(0.0).to_bits(), Ordering::Relaxed);
    OUT_PEAK.fetch_max(output_peak.max(0.0).to_bits(), Ordering::Relaxed);
}

fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LiveLevels {
    /// Microphone peak before processing (0..1).
    pub input: f32,
    /// Peak of what apps receive (0..1).
    pub output: f32,
    /// Voice gate open (you are talking).
    pub voice: bool,
    pub updated_ms: u64,
}

impl LiveLevels {
    /// Milliseconds since the plugin last processed audio.
    pub fn age_ms(&self) -> u64 {
        unix_millis().saturating_sub(self.updated_ms)
    }
}

// Layout (little endian): magic u32 | seq u32 (odd while writing) |
// input f32 | output f32 | voice u32 | pad u32 | updated_ms u64
struct LiveWriter {
    map: memmap2::MmapMut,
    seq: u32,
}

impl LiveWriter {
    fn open() -> Option<Self> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(live_path())
            .ok()?;
        file.set_len(LIVE_SIZE).ok()?;
        let map = unsafe { memmap2::MmapMut::map_mut(&file) }.ok()?;
        Some(Self { map, seq: 0 })
    }

    fn put_u32(&mut self, offset: usize, value: u32) {
        let pointer = self.map[offset..offset + 4].as_mut_ptr() as *mut u32;
        unsafe { std::ptr::write_volatile(pointer, value.to_le()) };
    }

    fn write(&mut self, levels: &LiveLevels) {
        use std::sync::atomic::{fence, Ordering};
        self.seq = self.seq.wrapping_add(1) | 1;
        self.put_u32(4, self.seq);
        fence(Ordering::Release);
        self.put_u32(0, LIVE_MAGIC);
        self.put_u32(8, levels.input.to_bits());
        self.put_u32(12, levels.output.to_bits());
        self.put_u32(16, levels.voice as u32);
        self.put_u32(24, levels.updated_ms as u32);
        self.put_u32(28, (levels.updated_ms >> 32) as u32);
        fence(Ordering::Release);
        self.seq = self.seq.wrapping_add(1);
        self.put_u32(4, self.seq);
    }
}

/// While the plugin runs, `updated_ms` changes many times per second. If it
/// stays the same this long, the mapping may belong to a file that has since
/// been replaced (uninstall and reinstall while the app runs), so it is
/// opened again.
const LIVE_REMAP_AFTER: Duration = Duration::from_secs(5);

/// Reader used by the app: maps `live.bin` and reads it on demand. Remaps the
/// file when it has stopped changing, at most once per `LIVE_REMAP_AFTER`.
pub struct LiveReader {
    path: PathBuf,
    map: Option<memmap2::Mmap>,
    remap_after: Duration,
    /// `updated_ms` of the last successful read and since when it is unchanged.
    last_updated: Option<(u64, Instant)>,
    last_remap: Instant,
    invalid_since: Option<Instant>,
}

impl LiveReader {
    pub fn new() -> Self {
        Self::with_path(live_path(), LIVE_REMAP_AFTER)
    }

    fn with_path(path: PathBuf, remap_after: Duration) -> Self {
        Self {
            path,
            map: None,
            remap_after,
            last_updated: None,
            last_remap: Instant::now(),
            invalid_since: None,
        }
    }

    fn get_u32(map: &memmap2::Mmap, offset: usize) -> u32 {
        let pointer = map[offset..offset + 4].as_ptr() as *const u32;
        u32::from_le(unsafe { std::ptr::read_volatile(pointer) })
    }

    /// Latest levels, or `None` if the plugin has never run.
    pub fn read(&mut self) -> Option<LiveLevels> {
        if self.map.is_none() {
            let file = std::fs::File::open(&self.path).ok()?;
            if file.metadata().ok()?.len() < LIVE_SIZE {
                return None;
            }
            self.map = unsafe {
                memmap2::MmapOptions::new()
                    .len(LIVE_SIZE as usize)
                    .map(&file)
            }
            .ok();
            self.last_remap = Instant::now();
        }
        let levels = Self::snapshot(self.map.as_ref()?);
        let now = Instant::now();
        if let Some(levels) = levels {
            self.invalid_since = None;
            match &mut self.last_updated {
                Some((ms, since)) if *ms == levels.updated_ms => {
                    if now.saturating_duration_since(*since) >= self.remap_after
                        && now.saturating_duration_since(self.last_remap) >= self.remap_after
                    {
                        // Reopen on the next read.
                        self.map = None;
                    }
                }
                other => *other = Some((levels.updated_ms, now)),
            }
        } else if now.saturating_duration_since(*self.invalid_since.get_or_insert(now))
            >= self.remap_after
            && now.saturating_duration_since(self.last_remap) >= self.remap_after
        {
            self.map = None;
        }
        levels
    }

    fn snapshot(map: &memmap2::Mmap) -> Option<LiveLevels> {
        for _ in 0..4 {
            let before = Self::get_u32(map, 4);
            if before & 1 == 1 {
                continue;
            }
            std::sync::atomic::fence(Ordering::Acquire);
            if Self::get_u32(map, 0) != LIVE_MAGIC {
                return None;
            }
            let levels = LiveLevels {
                input: f32::from_bits(Self::get_u32(map, 8)),
                output: f32::from_bits(Self::get_u32(map, 12)),
                voice: Self::get_u32(map, 16) != 0,
                updated_ms: Self::get_u32(map, 24) as u64 | ((Self::get_u32(map, 28) as u64) << 32),
            };
            std::sync::atomic::fence(Ordering::Acquire);
            if Self::get_u32(map, 4) == before {
                return Some(levels);
            }
        }
        None
    }
}

impl Default for LiveReader {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_edit_waits_for_the_other_writer() {
        let path =
            std::env::temp_dir().join(format!("hush-config-wait-{}.conf", std::process::id()));
        let lock_path = path.with_extension("lock");
        let holder = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .unwrap();
        holder.try_lock().unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(holder);
        });
        let saved = update_at(&path, |before| {
            (
                before,
                MicSettings {
                    enabled: !before.enabled,
                    ..before
                },
            )
        })
        .unwrap();
        release.join().unwrap();
        assert_eq!(saved.enabled, !MicSettings::default().enabled);
        let _ = fs::remove_file(lock_path);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn merges_disjoint_edits_and_keeps_unknown_keys() {
        let path = std::env::temp_dir().join(format!("hush-config-{}.conf", std::process::id()));
        let baseline = MicSettings::default();
        let mut window = baseline;
        window.gain_db = 4.0;
        write_atomic(&path, "enabled = on\nfuture_key = keep\n").unwrap();
        update_at(&path, |before| {
            (
                before,
                MicSettings {
                    enabled: false,
                    ..before
                },
            )
        })
        .unwrap();
        let saved = update_at(&path, |_| (baseline, window)).unwrap();
        assert!(!saved.enabled);
        assert_eq!(saved.gain_db, 4.0);
        assert!(read_config(&path).unwrap().contains("future_key = keep"));
        let _ = fs::remove_file(path.with_extension("lock"));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn round_trips_and_ignores_garbage() {
        let settings = MicSettings {
            enabled: true,
            noise_suppression: false,
            suppression: 0.5,
            high_pass: false,
            leveler: true,
            gain_db: -3.0,
            bass_db: 2.5,
            clarity_db: -1.0,
            air_db: 6.0,
            gate: false,
            gate_sensitivity: 0.25,
            deesser: false,
            click_suppression: true,
            warmth: 0.4,
            desk_mic: false,
            preset: Preset::Custom,
        };
        assert_eq!(parse(&format(&settings)), settings);
        let mut warm = MicSettings::default();
        Preset::Broadcast.apply(&mut warm);
        assert_eq!(parse(&format(&warm)).preset, Preset::Broadcast);
        let parsed = parse("enabled = maybe\nsuppression = abc\ngain_db = 999\nnew_key = 1\n");
        assert!(parsed.enabled);
        assert_eq!(parsed.suppression, MicSettings::default().suppression);
        assert_eq!(parsed.gain_db, 24.0);
    }

    #[test]
    fn status_round_trips() {
        let text = "process_id = 42\nprocessed_frames = 480000\nrate = 48000\nchannels = 2\nupdated_unix = 1794000000\n";
        let status = parse_status(text).unwrap();
        assert_eq!(status.process_id, 42);
        assert_eq!(status.processed_frames, 480_000);
        assert_eq!(status.rate, 48_000);
        assert_eq!(status.channels, 2);
        assert_eq!(status.cpu_permille, None);
        assert!(parse_status("garbage").is_none());
    }

    #[test]
    fn status_cpu_is_optional_and_lenient() {
        let base = "process_id = 1\nupdated_unix = 5\n";
        let with_cpu = parse_status(&format!("{base}cpu_permille = 23\n")).unwrap();
        assert_eq!(with_cpu.cpu_permille, Some(23));
        // A broken value is dropped, the rest of the status still counts.
        let broken = parse_status(&format!("{base}cpu_permille = lots\n")).unwrap();
        assert_eq!(broken.cpu_permille, None);
        assert_eq!(broken.process_id, 1);
    }

    #[test]
    fn cpu_meter_reports_tenths_of_a_percent() {
        let mut meter = CpuMeter::new();
        let start = Instant::now();
        assert_eq!(meter.sample_total(start, 1_000), None);
        // 25 ms of CPU over one second is 2.5% of a core.
        let load = meter.sample_total(start + Duration::from_secs(1), 1_000 + 25_000_000);
        assert_eq!(load, Some(25));
    }

    #[test]
    fn cpu_meter_averages_over_ten_seconds() {
        let mut meter = CpuMeter::new();
        let start = Instant::now();
        let mut total = 0;
        meter.sample_total(start, total);
        // Nine quiet seconds at 1.5%, then one 15.6 ms-step spike to 12.5%.
        for second in 1..=9 {
            total += 15_000_000;
            meter.sample_total(start + Duration::from_secs(second), total);
        }
        total += 125_000_000;
        let load = meter.sample_total(start + Duration::from_secs(10), total);
        assert_eq!(load, Some(26));
        // Older readings drop out: ten more seconds at 1.5% read 1.5%.
        for second in 11..=20 {
            total += 15_000_000;
            meter.sample_total(start + Duration::from_secs(second), total);
        }
        assert_eq!(
            meter.sample_total(start + Duration::from_secs(21), total + 15_000_000),
            Some(15)
        );
    }

    #[test]
    fn cpu_meter_restart_forgets_the_pause() {
        let mut meter = CpuMeter::new();
        let start = Instant::now();
        meter.sample_total(start, 0);
        meter.sample_total(start + Duration::from_secs(1), 30_000_000);
        meter.restart();
        // A long pause with no CPU, then one second at 3%.
        assert_eq!(
            meter.sample_total(start + Duration::from_secs(60), 30_000_000),
            None
        );
        let load = meter.sample_total(start + Duration::from_secs(61), 60_000_000);
        assert_eq!(load, Some(30));
    }

    #[test]
    fn live_reader_remaps_a_file_that_stopped_changing() {
        let path = std::env::temp_dir().join(format!("hush-live-test-{}.bin", std::process::id()));
        let mut bytes = [0_u8; LIVE_SIZE as usize];
        bytes[0..4].copy_from_slice(&LIVE_MAGIC.to_le_bytes());
        bytes[24..32].copy_from_slice(&1234_u64.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();

        // Zero wait: any unchanged read drops the mapping.
        let mut reader = LiveReader::with_path(path.clone(), Duration::ZERO);
        assert_eq!(reader.read().unwrap().updated_ms, 1234);
        assert!(reader.map.is_some());
        // Same timestamp again: the mapping is dropped...
        assert_eq!(reader.read().unwrap().updated_ms, 1234);
        assert!(reader.map.is_none());
        // ...and the file is opened again on the next read (with a zero wait
        // it is dropped again right after).
        assert_eq!(reader.read().unwrap().updated_ms, 1234);

        // With the normal wait a fresh mapping is kept.
        let mut reader = LiveReader::with_path(path.clone(), LIVE_REMAP_AFTER);
        reader.read().unwrap();
        reader.read().unwrap();
        assert!(reader.map.is_some());
        drop(reader);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn read_failure_keeps_last_snapshot_and_retries() {
        let path = std::env::current_exe().unwrap();
        let actual_modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        let previous_modified = actual_modified - Duration::from_secs(1);
        let mut last = Some(previous_modified);
        let failed = load_if_changed(&path, &mut last, |_| {
            Err(std::io::ErrorKind::PermissionDenied.into())
        });
        assert_eq!(failed, None);
        assert_eq!(last, Some(previous_modified));
        let loaded = load_if_changed(&path, &mut last, |_| Ok("gain_db = 3".to_string()));
        assert_eq!(loaded.unwrap().gain_db, 3.0);
        assert_eq!(last, Some(actual_modified));
    }
}
