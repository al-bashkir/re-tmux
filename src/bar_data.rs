//! The data segments of the own status bar (no C file): `battery`, `cpu-usage`, `ram-usage` and
//! `time`, with the texts of the Dracula theme. The server reads /proc and /sys (or the system
//! calls of macOS) itself and starts no process. The parsers and the formatters are pure (bytes in,
//! values or text out). A source is read at most once in `FRESH`, whatever the number of clients, so
//! the bar refreshes at `status-interval` (a second at best).
//!
//! `RETMUX_TEST_SYSROOT` is a prefix for the /proc and /sys paths, so a regress script can give
//! fixed values. It is not for anything else.
use crate::agent_sidebar::client_options;
use crate::options_::options_get_user;
use crate::*;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// How old a sample can be before it is read again. It is a little less than the second of
/// `status-interval 1`, so a timer that fires a little early still gets a new sample.
const FRESH: Duration = Duration::from_millis(900);

/// The name of a data word in the options (`@bar-<name>-style`).
pub fn data_name(word: BarWord) -> &'static str {
    match word {
        BarWord::Battery => "battery",
        BarWord::CpuUsage => "cpu-usage",
        BarWord::RamUsage => "ram-usage",
        BarWord::Time => "time",
        _ => "",
    }
}

/// The style of a data word when `@bar-<name>-style` is not set: the colours of Dracula.
pub fn default_style(word: BarWord) -> &'static str {
    match word {
        BarWord::Battery => "bg=#ff79c6,fg=#282a36",
        BarWord::CpuUsage => "bg=#ffb86c,fg=#282a36",
        BarWord::RamUsage => "bg=#8be9fd,fg=#282a36",
        BarWord::Time => "bg=#6272a4,fg=#f8f8f2",
        _ => "",
    }
}

// ---- The cache ----

/// The last value of a source and when it was read.
#[derive(Default)]
struct Cached<T> {
    at: Option<Instant>,
    value: T,
}

impl<T> Cached<T> {
    /// The value; `read` makes a new one (from the old one) when there is none or when it is
    /// `max_age` old, as seen at `now`.
    fn get(&mut self, now: Instant, max_age: Duration, read: impl FnOnce(&T) -> T) -> &T {
        let stale = self
            .at
            .is_none_or(|at| now.saturating_duration_since(at) >= max_age);
        if stale {
            self.value = read(&self.value);
            self.at = Some(now);
        }
        &self.value
    }
}

/// The counters of the last read of the CPU, and the percent since the read before.
#[derive(Clone, Copy)]
struct CpuSample {
    times: CpuTimes,
    percent: f64,
}

#[derive(Default)]
struct Caches {
    batteries: Cached<Vec<Battery>>,
    cpu: Cached<Option<CpuSample>>,
    load: Cached<Option<[f64; 3]>>,
    /// `MemTotal` and `MemAvailable`, in kB.
    memory: Cached<Option<(u64, u64)>>,
}

thread_local! {
    static CACHES: RefCell<Caches> = RefCell::new(Caches::default());
}

// ---- Pure parts ----

/// A battery: its charge and the icon of its status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u32,
    pub icon: char,
}

/// The options of the text of `battery`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatteryOptions {
    /// Before each percent (empty for none).
    pub label: Vec<u8>,
    /// The text when there is no battery.
    pub no_battery_label: Vec<u8>,
    /// Put the icon of the status between the label and the percent.
    pub show_status: bool,
    /// Between the texts of two batteries.
    pub separator: Vec<u8>,
}

/// The counters of the CPU: all the ticks and the idle ones (idle and waiting for input/output).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuTimes {
    pub total: u64,
    pub idle: u64,
}

/// The options of the text of `time`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeOptions {
    /// A format of the user: used as it is.
    pub format: Vec<u8>,
    pub military: bool,
    pub day_month: bool,
    pub show_timezone: bool,
    /// The text of the zone, in place of the name of the zone of the system.
    pub set_timezone: Vec<u8>,
}

/// The icons of Dracula, by tens of percent (0 to 100).
const ICONS_DISCHARGING: [char; 11] = [
    '\u{f008e}',
    '\u{f007a}',
    '\u{f007b}',
    '\u{f007c}',
    '\u{f007d}',
    '\u{f007e}',
    '\u{f007f}',
    '\u{f0080}',
    '\u{f0081}',
    '\u{f0082}',
    '\u{f0079}',
];
const ICONS_CHARGING: [char; 11] = [
    '\u{f089f}',
    '\u{f089c}',
    '\u{f0086}',
    '\u{f0087}',
    '\u{f0088}',
    '\u{f089d}',
    '\u{f0089}',
    '\u{f089e}',
    '\u{f008a}',
    '\u{f008b}',
    '\u{f0085}',
];

/// The icon of a status text of sysfs (`Discharging`, `Not charging`, ...).
fn battery_icon(percent: u32, status: &[u8]) -> char {
    let tens = (percent / 10).min(10) as usize;
    let status: Vec<u8> = status
        .iter()
        .filter(|b| !b.is_ascii_whitespace())
        .map(u8::to_ascii_lowercase)
        .collect();
    match status.as_slice() {
        b"discharging" => ICONS_DISCHARGING[tens],
        b"charging" => ICONS_CHARGING[tens],
        b"high" | b"charged" | b"full" => '\u{f0079}',
        b"acattached" | b"notcharging" => '\u{e00a}',
        b"finishingcharge" => '\u{f0085}',
        _ => '\u{f31a}',
    }
}

/// A battery from the `capacity` and `status` files of sysfs; None if the capacity is not a number.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn parse_battery(capacity: &[u8], status: &[u8]) -> Option<Battery> {
    let percent: u32 = std::str::from_utf8(capacity.trim_ascii())
        .ok()?
        .parse()
        .ok()?;
    Some(Battery {
        percent,
        icon: battery_icon(percent, status),
    })
}

/// The text of `battery`: `<label><pct>%` for each battery (`<label><icon> <pct>%` with the status),
/// joined by the separator; the no-battery label when there is none.
pub fn battery_text(list: &[Battery], o: &BatteryOptions) -> Vec<u8> {
    if list.is_empty() {
        return o.no_battery_label.clone();
    }
    let mut out = Vec::new();
    for (i, battery) in list.iter().enumerate() {
        if i > 0 {
            out.extend_from_slice(&o.separator);
        }
        out.extend_from_slice(&o.label);
        if o.show_status {
            let mut icon = [0; 4];
            out.extend_from_slice(battery.icon.encode_utf8(&mut icon).as_bytes());
            out.push(b' ');
        }
        out.extend_from_slice(format!("{}%", battery.percent).as_bytes());
    }
    out
}

/// The counters of the line `cpu` (the first of /proc/stat): user, nice, system, idle, iowait, irq,
/// softirq and steal make the total (the guest ticks are in the user ticks already). None if the
/// line is not there or has less than 4 numbers.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn parse_cpu_times(stat: &[u8]) -> Option<CpuTimes> {
    let line = stat.split(|&b| b == b'\n').next()?;
    let rest = line.strip_prefix(b"cpu")?;
    if !rest.first()?.is_ascii_whitespace() {
        return None;
    }
    let numbers: Vec<u64> = rest
        .split(u8::is_ascii_whitespace)
        .filter(|f| !f.is_empty())
        .take(8)
        .map(|f| std::str::from_utf8(f).ok()?.parse().ok())
        .collect::<Option<_>>()?;
    if numbers.len() < 4 {
        return None;
    }
    let idle = numbers[3].saturating_add(numbers.get(4).copied().unwrap_or(0));
    Some(CpuTimes {
        total: numbers
            .iter()
            .fold(0, |sum, &n| u64::saturating_add(sum, n)),
        idle,
    })
}

/// The percent of the time that the CPU was busy between two reads. A counter that went back (a
/// reset) or no time between the reads gives 0.
pub fn cpu_percent(prev: CpuTimes, now: CpuTimes) -> f64 {
    let (Some(total), Some(idle)) = (
        now.total.checked_sub(prev.total),
        now.idle.checked_sub(prev.idle),
    ) else {
        return 0.0;
    };
    if total == 0 {
        return 0.0;
    }
    total.saturating_sub(idle) as f64 * 100.0 / total as f64
}

/// A percent as text: one decimal with a `.0` dropped, then `%` (`12.5%`, `12%`, `0%`).
pub fn percent_text(p: f64) -> Vec<u8> {
    let p = if p.is_finite() {
        p.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let text = format!("{p:.1}");
    format!("{}%", text.strip_suffix(".0").unwrap_or(&text)).into_bytes()
}

/// The text centred in 5 columns, as the script of Dracula does: the pad on the left is the
/// larger one. A longer text stays as it is.
pub fn normalize_percent_len(t: &[u8]) -> Vec<u8> {
    let pad = 5usize.saturating_sub(t.len());
    let mut out = vec![b' '; pad.div_ceil(2)];
    out.extend_from_slice(t);
    out.resize(out.len() + pad / 2, b' ');
    out
}

/// The three load averages from the text of /proc/loadavg.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn parse_loadavg(text: &[u8]) -> Option<[f64; 3]> {
    let mut fields = text
        .split(u8::is_ascii_whitespace)
        .filter(|f| !f.is_empty());
    let mut load = [0.0; 3];
    for value in &mut load {
        *value = std::str::from_utf8(fields.next()?).ok()?.parse().ok()?;
    }
    load.iter().all(|v: &f64| v.is_finite()).then_some(load)
}

/// The load averages with two decimals, separated by spaces.
pub fn load_text(load: [f64; 3]) -> Vec<u8> {
    format!("{:.2} {:.2} {:.2}", load[0], load[1], load[2]).into_bytes()
}

/// `<label> <text>`
pub fn labelled(label: &[u8], text: &[u8]) -> Vec<u8> {
    [label, b" ", text].concat()
}

/// `MemTotal` and `MemAvailable` (in kB) from the text of /proc/meminfo.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn parse_meminfo(text: &[u8]) -> Option<(u64, u64)> {
    let field = |name: &[u8]| -> Option<u64> {
        let line = text.split(|&b| b == b'\n').find(|l| l.starts_with(name))?;
        let value = line[name.len()..].trim_ascii_start();
        let digits = value.iter().take_while(|b| b.is_ascii_digit()).count();
        std::str::from_utf8(&value[..digits]).ok()?.parse().ok()
    };
    Some((field(b"MemTotal:")?, field(b"MemAvailable:")?))
}

/// A size in kB in the form of `free -h` (procps `scale_size`), with its `i` turned to `B` as
/// Dracula does: the bytes if they fit in 4 characters; else, unit by unit (K, M, G, T, P of
/// 1024), the value with one decimal if it fits in 5 characters, else its whole part if that fits
/// (`30GB`, `1.9GB`, `512MB`, `9GB` for 9.96 GiB).
pub fn human_size(kb: u64) -> Vec<u8> {
    let bytes = kb.saturating_mul(1024);
    let mut out = format!("{bytes}B");
    if out.len() <= 4 {
        return out.into_bytes();
    }
    for (power, unit) in (1..).zip(["K", "M", "G", "T", "P"]) {
        let value = bytes as f64 / 1024f64.powi(power);
        // procps rounds a float here and cuts a double below.
        out = format!("{:.1}{unit}B", value as f32);
        if out.len() <= 5 {
            break;
        }
        out = format!("{}{unit}B", value as u64);
        if out.len() <= 5 {
            break;
        }
    }
    out.into_bytes()
}

/// The text of `ram-usage`: `<label> <used>/<total>` from `MemTotal` and `MemAvailable` in kB; empty
/// when there is no value.
pub fn ram_text(label: &[u8], memory: Option<(u64, u64)>) -> Vec<u8> {
    let Some((total, available)) = memory else {
        return Vec::new();
    };
    let used = total.saturating_sub(available);
    let sizes = [human_size(used), b"/".to_vec(), human_size(total)].concat();
    labelled(label, &sizes)
}

/// The strftime format of `time`, as Dracula builds it: its own format if set, else the format of
/// the options, a space, the zone, a space. The zone is the text that is set, or `%Z` (the zone of
/// the system, which the line gets from strftime), or nothing.
pub fn time_format(o: &TimeOptions) -> Vec<u8> {
    if !o.format.is_empty() {
        return o.format.clone();
    }
    let mut out: Vec<u8> = match (o.day_month, o.military) {
        (true, true) => &b"%a %d/%m %R"[..],
        (false, true) => b"%R",
        (true, false) => b"%a %d/%m %I:%M %p",
        (false, false) => b"%a %m/%d %I:%M %p",
    }
    .to_vec();
    out.push(b' ');
    if !o.set_timezone.is_empty() {
        out.extend_from_slice(&escape_text(&o.set_timezone));
    } else if o.show_timezone {
        out.extend_from_slice(b"%Z");
    }
    out.push(b' ');
    out
}

// ---- The readers ----

/// The prefix of the /proc and /sys paths: `RETMUX_TEST_SYSROOT`, or none.
fn sys_path(path: &str) -> PathBuf {
    static ROOT: OnceLock<std::ffi::OsString> = OnceLock::new();
    let mut full = ROOT
        .get_or_init(|| std::env::var_os("RETMUX_TEST_SYSROOT").unwrap_or_default())
        .clone();
    full.push(path);
    PathBuf::from(full)
}

#[cfg(not(target_os = "macos"))]
fn read_batteries() -> Vec<Battery> {
    let Ok(entries) = std::fs::read_dir(sys_path("/sys/class/power_supply")) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();
    dirs.iter()
        .filter_map(|dir| {
            let capacity = read_start(&dir.join("capacity"))?;
            parse_battery(
                &capacity,
                &read_start(&dir.join("status")).unwrap_or_default(),
            )
        })
        .collect()
}

/// The battery of a Mac comes later (it needs `pmset`).
#[cfg(target_os = "macos")]
fn read_batteries() -> Vec<Battery> {
    Vec::new()
}

#[cfg(not(target_os = "macos"))]
fn read_cpu_times() -> Option<CpuTimes> {
    parse_cpu_times(&read_start(&sys_path("/proc/stat"))?)
}

#[cfg(target_os = "macos")]
fn read_cpu_times() -> Option<CpuTimes> {
    let mut info = libc::host_cpu_load_info {
        cpu_ticks: [0; libc::CPU_STATE_MAX as usize],
    };
    let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
    // SAFETY: `info` is a host_cpu_load_info and `count` is its size in integers, as the call needs;
    // the call writes at most `count` integers into it.
    #[allow(deprecated)]
    let rc = unsafe {
        libc::host_statistics(
            libc::mach_host_self(),
            libc::HOST_CPU_LOAD_INFO,
            (&raw mut info).cast(),
            &mut count,
        )
    };
    if rc != 0 {
        return None;
    }
    let ticks = info.cpu_ticks.map(u64::from);
    Some(CpuTimes {
        total: ticks.iter().sum(),
        idle: ticks[libc::CPU_STATE_IDLE as usize],
    })
}

fn read_cpu(prev: &Option<CpuSample>) -> Option<CpuSample> {
    let times = read_cpu_times()?;
    // The first read has no earlier counters: it shows the use since boot, not a false 0%.
    let percent = cpu_percent(prev.map_or_else(CpuTimes::default, |p| p.times), times);
    Some(CpuSample { times, percent })
}

#[cfg(not(target_os = "macos"))]
fn read_load() -> Option<[f64; 3]> {
    parse_loadavg(&read_start(&sys_path("/proc/loadavg"))?)
}

#[cfg(target_os = "macos")]
fn read_load() -> Option<[f64; 3]> {
    let mut load = [0.0; 3];
    // SAFETY: `load` has the 3 doubles that the call may write.
    let n = unsafe { libc::getloadavg(load.as_mut_ptr(), 3) };
    (n == 3).then_some(load)
}

#[cfg(not(target_os = "macos"))]
fn read_memory() -> Option<(u64, u64)> {
    parse_meminfo(&read_start(&sys_path("/proc/meminfo"))?)
}

/// The same pair as /proc/meminfo gives, in kB: the memory of the system, and what is not used
/// (the active, wired, compressed and speculative pages are used).
#[cfg(target_os = "macos")]
fn read_memory() -> Option<(u64, u64)> {
    let mut total: u64 = 0;
    let mut len = size_of::<u64>();
    // SAFETY: `total` has the `len` bytes that the call may write; the name is a C string.
    let rc = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut total).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    // SAFETY: vm_statistics64 holds integers only, so all zero bytes are a valid value.
    let mut info: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: `info` is a vm_statistics64 and `count` is its size in integers, as the call needs;
    // the call writes at most `count` integers into it.
    #[allow(deprecated)]
    let rc = unsafe {
        libc::host_statistics64(
            libc::mach_host_self(),
            libc::HOST_VM_INFO64,
            (&raw mut info).cast(),
            &mut count,
        )
    };
    // SAFETY: sysconf has no pointer argument.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if rc != 0 || page <= 0 {
        return None;
    }
    let pages = u64::from(info.active_count)
        + u64::from(info.wire_count)
        + u64::from(info.compressor_page_count)
        + u64::from(info.speculative_count);
    let used = pages.saturating_mul(page as u64);
    Some((total / 1024, total.saturating_sub(used) / 1024))
}

// ---- The words ----

/// `true` and its friends. An option that is not one of them is false.
fn is_true(value: &[u8]) -> bool {
    matches!(value, b"true" | b"on" | b"yes" | b"1")
}

fn text_option(oo: &options, name: &str, default: &str) -> Vec<u8> {
    options_get_user(oo, name).map_or_else(|| default.as_bytes().to_vec(), <[u8]>::to_vec)
}

fn flag_option(oo: &options, name: &str, default: bool) -> bool {
    options_get_user(oo, name).map_or(default, is_true)
}

/// A label that is the word `false` is no label.
fn label_option(oo: &options, name: &str, default: &str) -> Vec<u8> {
    let label = text_option(oo, name, default);
    if label == b"false" { Vec::new() } else { label }
}

/// A block text: a space, the text and a space, or nothing for no text.
fn padded(text: &[u8]) -> Vec<u8> {
    if text.is_empty() {
        Vec::new()
    } else {
        [b" ", text, b" "].concat()
    }
}

/// The markup of one data word for the client: its text with the padding spaces, escaped as a text
/// of the line (the time is a strftime format on purpose); empty when there is nothing to show.
///
/// # Safety
/// `c` is a valid client.
pub unsafe fn data_markup(word: BarWord, c: *mut client) -> Vec<u8> {
    // SAFETY: the caller gives a valid client.
    let oo = unsafe { client_options(&*c) };
    let now = Instant::now();
    let opt = |name: &str| format!("@bar-{}-{name}", data_name(word));
    let text = match word {
        BarWord::Battery => {
            let list = CACHES
                .with_borrow_mut(|c| c.batteries.get(now, FRESH, |_| read_batteries()).clone());
            battery_text(
                &list,
                &BatteryOptions {
                    label: label_option(oo, &opt("label"), "\u{2665}"),
                    no_battery_label: text_option(oo, &opt("no-battery-label"), "AC"),
                    show_status: flag_option(oo, &opt("show-status"), false),
                    separator: text_option(oo, &opt("separator"), "; "),
                },
            )
        }
        BarWord::CpuUsage => {
            let label = text_option(oo, &opt("label"), "CPU");
            if flag_option(oo, &opt("display-load"), false) {
                let load = CACHES.with_borrow_mut(|c| *c.load.get(now, FRESH, |_| read_load()));
                load.map(|load| labelled(&label, &load_text(load)))
            } else {
                let cpu = CACHES.with_borrow_mut(|c| *c.cpu.get(now, FRESH, read_cpu));
                cpu.map(|cpu| labelled(&label, &normalize_percent_len(&percent_text(cpu.percent))))
            }
            .unwrap_or_default()
        }
        BarWord::RamUsage => {
            let memory = CACHES.with_borrow_mut(|c| *c.memory.get(now, FRESH, |_| read_memory()));
            ram_text(&text_option(oo, &opt("label"), "RAM"), memory)
        }
        BarWord::Time => {
            return padded(&time_format(&TimeOptions {
                format: text_option(oo, &opt("format"), ""),
                military: flag_option(oo, &opt("military"), false),
                day_month: flag_option(oo, &opt("day-month"), false),
                show_timezone: flag_option(oo, &opt("show-timezone"), true),
                set_timezone: text_option(oo, &opt("set-timezone"), ""),
            }));
        }
        _ => return Vec::new(),
    };
    padded(&escape_text(&text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn percent_text_rules() {
        assert_eq!(percent_text(12.5), b"12.5%");
        assert_eq!(percent_text(12.0), b"12%");
        assert_eq!(percent_text(0.004), b"0%");
        assert_eq!(percent_text(100.0), b"100%");
        assert_eq!(percent_text(f64::NAN), b"0%");
        assert_eq!(percent_text(-3.0), b"0%");
    }

    #[test]
    fn percent_is_centred_in_five_columns() {
        assert_eq!(normalize_percent_len(b"5%"), b"  5% ");
        assert_eq!(normalize_percent_len(b"42%"), b" 42% ");
        assert_eq!(normalize_percent_len(b"5.5%"), b" 5.5%");
        assert_eq!(normalize_percent_len(b"12.3%"), b"12.3%");
        assert_eq!(normalize_percent_len(b"100%"), b" 100%");
    }

    #[test]
    fn human_sizes_are_free_h_with_b() {
        // The input is kB, as /proc/meminfo and procps give it.
        assert_eq!(human_size(32353276), b"30GB");
        assert_eq!(human_size(16607400), b"15GB");
        assert_eq!(human_size(1995804), b"1.9GB");
        assert_eq!(human_size(512 << 10), b"512MB");
        assert_eq!(human_size(999), b"999KB");
        assert_eq!(human_size(0), b"0B");
        assert_eq!(human_size(1), b"1.0KB");
        assert_eq!(human_size(10 << 20), b"10GB");
        assert_eq!(human_size(5 << 20), b"5.0GB");
        assert_eq!(human_size(3 << 30), b"3.0TB");
        // `10.0Gi` does not fit in 5 characters, so procps shows the whole part.
        assert_eq!(human_size(10443816), b"9GB");
        // `1000Mi` does not fit, so procps goes to the next unit.
        assert_eq!(human_size(1000 << 10), b"1.0GB");
        assert_eq!(human_size(u64::MAX), b"16384PB");
    }

    #[test]
    fn meminfo_is_total_and_available() {
        let text = b"MemTotal:       16252928 kB\nMemFree:         1000 kB\n\
                     MemAvailable:    9856000 kB\nBuffers: 1 kB\n";
        assert_eq!(parse_meminfo(text), Some((16252928, 9856000)));
        assert_eq!(parse_meminfo(b"MemTotal: 5 kB\n"), None);
        assert_eq!(parse_meminfo(b""), None);
        assert_eq!(parse_meminfo(b"MemTotal: x kB\nMemAvailable: 1 kB\n"), None);
        let used = ram_text(b"RAM", Some((16252928, 9856000)));
        assert_eq!(used, b"RAM 6.1GB/15GB");
        assert_eq!(ram_text(b"RAM", None), b"");
    }

    #[test]
    fn loadavg_has_three_numbers() {
        let load = parse_loadavg(b"0.52 0.58 0.59 1/100 1\n").unwrap();
        assert_eq!(load, [0.52, 0.58, 0.59]);
        assert_eq!(load_text(load), b"0.52 0.58 0.59");
        assert_eq!(labelled(b"CPU", &load_text(load)), b"CPU 0.52 0.58 0.59");
        assert_eq!(parse_loadavg(b"0.52 0.58\n"), None);
        assert_eq!(parse_loadavg(b"a b c\n"), None);
        assert_eq!(parse_loadavg(b""), None);
    }

    #[test]
    fn cpu_times_and_percent() {
        let stat = b"cpu  100 0 0 75 0 0 0 0 0 0\ncpu0 50 0 0 40 0 0 0 0 0 0\n";
        let times = parse_cpu_times(stat).unwrap();
        assert_eq!(
            times,
            CpuTimes {
                total: 175,
                idle: 75
            }
        );
        let before = parse_cpu_times(b"cpu  0 0 0 0 0 0 0 0\n").unwrap();
        let now = parse_cpu_times(b"cpu  25 0 0 75 0 0 0 0 0 0\n").unwrap();
        assert_eq!(cpu_percent(before, now), 25.0);
        // The wait for input and output is idle time too.
        let now = parse_cpu_times(b"cpu  10 0 0 50 40 0 0 0\n").unwrap();
        assert_eq!(cpu_percent(before, now), 10.0);
        // Nothing passed: 0, and a counter that went back: 0, not a huge number.
        assert_eq!(cpu_percent(now, now), 0.0);
        let small = parse_cpu_times(b"cpu  1 0 0 1 0 0 0 0\n").unwrap();
        assert_eq!(cpu_percent(now, small), 0.0);
        let busy = CpuTimes {
            total: 100,
            idle: 200,
        };
        assert_eq!(cpu_percent(before, busy), 0.0);
        assert_eq!(parse_cpu_times(b"cpu0 1 2 3 4\n"), None);
        assert_eq!(parse_cpu_times(b"cpu  1 2\n"), None);
        assert_eq!(parse_cpu_times(b""), None);
    }

    fn battery_options(show_status: bool) -> BatteryOptions {
        BatteryOptions {
            label: "\u{2665}".as_bytes().to_vec(),
            no_battery_label: b"AC".to_vec(),
            show_status,
            separator: b"; ".to_vec(),
        }
    }

    #[test]
    fn battery_texts() {
        let one = parse_battery(b"87\n", b"Discharging\n").unwrap();
        assert_eq!(
            battery_text(&[one], &battery_options(false)),
            "\u{2665}87%".as_bytes()
        );
        assert_eq!(
            battery_text(&[one], &battery_options(true)),
            "\u{2665}\u{f0081} 87%".as_bytes()
        );
        let two = parse_battery(b"40\n", b"Charging\n").unwrap();
        assert_eq!(
            battery_text(&[one, two], &battery_options(false)),
            "\u{2665}87%; \u{2665}40%".as_bytes()
        );
        assert_eq!(battery_text(&[], &battery_options(false)), b"AC");
        let mut no_label = battery_options(false);
        no_label.label.clear();
        assert_eq!(battery_text(&[one], &no_label), b"87%");
    }

    #[test]
    fn battery_status_icons() {
        let icon = |capacity: &[u8], status: &[u8]| parse_battery(capacity, status).unwrap();
        let not_charging = icon(b"99\n", b"Not charging\n");
        assert_eq!((not_charging.percent, not_charging.icon), (99, '\u{e00a}'));
        assert_eq!(icon(b"100", b"Full").icon, '\u{f0079}');
        assert_eq!(icon(b"0", b"Discharging").icon, '\u{f008e}');
        assert_eq!(icon(b"100", b"Discharging").icon, '\u{f0079}');
        assert_eq!(icon(b"55", b"Charging").icon, '\u{f089d}');
        assert_eq!(icon(b"100", b"Charging").icon, '\u{f0085}');
        assert_eq!(icon(b"50", b"Unknown").icon, '\u{f31a}');
        assert_eq!(icon(b"50", b"").icon, '\u{f31a}');
        // A capacity above 100 does not leave the table.
        assert_eq!(icon(b"250", b"Discharging").percent, 250);
        assert_eq!(icon(b"250", b"Discharging").icon, '\u{f0079}');
        assert_eq!(parse_battery(b"", b"Full"), None);
        assert_eq!(parse_battery(b"x", b"Full"), None);
        assert_eq!(parse_battery(b"-1", b"Full"), None);
    }

    fn time_options() -> TimeOptions {
        TimeOptions {
            format: Vec::new(),
            military: false,
            day_month: false,
            show_timezone: false,
            set_timezone: Vec::new(),
        }
    }

    #[test]
    fn time_formats() {
        let mut o = time_options();
        assert_eq!(time_format(&o), b"%a %m/%d %I:%M %p  ");
        o.military = true;
        assert_eq!(time_format(&o), b"%R  ");
        o.day_month = true;
        assert_eq!(time_format(&o), b"%a %d/%m %R  ");
        o.military = false;
        assert_eq!(time_format(&o), b"%a %d/%m %I:%M %p  ");
        o.day_month = false;
        o.military = true;
        o.show_timezone = true;
        assert_eq!(time_format(&o), b"%R %Z ");
        o.set_timezone = b"MSK".to_vec();
        assert_eq!(time_format(&o), b"%R MSK ");
        o.set_timezone = b"a%#,".to_vec();
        assert_eq!(time_format(&o), b"%R a%%#####, ");
        o.format = b"%H".to_vec();
        assert_eq!(time_format(&o), b"%H");
    }

    #[test]
    fn a_source_is_read_once_in_its_age() {
        let start = Instant::now();
        let mut cache: Cached<u32> = Cached::default();
        let mut reads = 0;
        let mut read = |old: &u32, value: u32| {
            reads += 1;
            assert!(*old < value);
            value
        };
        // The first call reads; a second call (another client) in the age reads nothing and
        // gives the same value.
        assert_eq!(*cache.get(start, FRESH, |old| read(old, 1)), 1);
        let later = start + FRESH / 2;
        assert_eq!(*cache.get(later, FRESH, |old| read(old, 2)), 1);
        assert_eq!(*cache.get(start, FRESH, |old| read(old, 2)), 1);
        // Older than the age: read again, and the reader sees the old value.
        assert_eq!(
            *cache.get(start + FRESH + Duration::from_millis(1), FRESH, |old| read(
                old, 3
            )),
            3
        );
        assert_eq!(reads, 2);
    }
}
