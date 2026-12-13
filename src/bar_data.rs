//! The data segments of the own status bar (no C file): `battery`, `cpu-usage`, `ram-usage`, `time`,
//! `uptime`, `cpu-arch`, `tmux-ram-usage`, `sys-temp`, `network-bandwidth`, `network-vpn` and the
//! words of the client. The server reads /proc and /sys (or the system
//! calls of macOS) itself and starts no process. The parsers and the formatters are pure (bytes in,
//! values or text out). A source is read at most once in `FRESH`, whatever the number of clients, so
//! the bar refreshes at `status-interval` (a second at best).
//!
//! `cwd`, `attached-clients`, `synchronize-panes`, `ssh-session` and `continuum` belong to one
//! client: they are worked out when its bar is built, from its session, its window and the active
//! pane, and are not cached.
//!
//! `RETMUX_TEST_SYSROOT` is a prefix for the /proc and /sys paths, so a regress script can give
//! fixed values. It is not for the values of one client, nor for the memory of tmux.
use crate::agent_sidebar::ClientOptions;
use crate::bar_plugin::tool_result;
#[cfg(target_os = "macos")]
use crate::bar_tools::{PMSET_COMMAND, pmset_batteries};
use crate::bar_tools::{TAILSCALE_COMMAND, tailscale_text};
use crate::options_::options_get_user;
use crate::*;
use std::cell::RefCell;
#[cfg(not(target_os = "macos"))]
use std::collections::HashSet;
use std::ffi::OsStr;
use std::net::Ipv4Addr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// How old a sample can be before it is read again. It is a little less than the second of
/// `status-interval 1`, so a timer that fires a little early still gets a new sample.
const FRESH: Duration = Duration::from_millis(900);
/// The memory of tmux is read from many files, so its sample is kept longer.
const TMUX_RAM_FRESH: Duration = Duration::from_secs(5);
/// The most processes that the memory of tmux counts (a fork bomb must not stall the server).
#[cfg_attr(target_os = "macos", expect(dead_code))]
const MAX_PROCESSES: usize = 4096;

/// The name of a data word in the options (`@bar-<name>-style`).
pub fn data_name(word: BarWord) -> &'static str {
    match word {
        BarWord::Battery => "battery",
        BarWord::CpuUsage => "cpu-usage",
        BarWord::RamUsage => "ram-usage",
        BarWord::Time => "time",
        BarWord::Uptime => "uptime",
        BarWord::CpuArch => "cpu-arch",
        BarWord::TmuxRamUsage => "tmux-ram-usage",
        BarWord::SysTemp => "sys-temp",
        BarWord::NetworkBandwidth => "network-bandwidth",
        BarWord::NetworkVpn => "network-vpn",
        BarWord::Cwd => "cwd",
        BarWord::AttachedClients => "attached-clients",
        BarWord::SynchronizePanes => "synchronize-panes",
        BarWord::SshSession => "ssh-session",
        BarWord::Continuum => "continuum",
        BarWord::Git => "git",
        BarWord::Hg => "hg",
        BarWord::Fossil => "fossil",
        BarWord::Terraform => "terraform",
        BarWord::KubernetesContext => "kubernetes-context",
        BarWord::Krbtgt => "krbtgt",
        BarWord::Network => "network",
        BarWord::NetworkPing => "network-ping",
        BarWord::NetworkPublicIp => "network-public-ip",
        BarWord::Weather => "weather",
        BarWord::GpuUsage => "gpu-usage",
        BarWord::GpuRamUsage => "gpu-ram-usage",
        BarWord::GpuPowerDraw => "gpu-power-draw",
        BarWord::Mpc => "mpc",
        BarWord::Playerctl => "playerctl",
        BarWord::SpotifyTui => "spotify-tui",
        BarWord::Spr => "spr",
        BarWord::MacPlayer => "mac-player",
        _ => "",
    }
}

/// The style of a data word when `@bar-<name>-style` is not set (`uptime` and `cpu-arch` have
/// none: they keep the colours of the bar).
pub fn default_style(word: BarWord) -> &'static str {
    match word {
        BarWord::Battery => "bg=#ff79c6,fg=#282a36",
        BarWord::CpuUsage => "bg=#ffb86c,fg=#282a36",
        BarWord::RamUsage
        | BarWord::TmuxRamUsage
        | BarWord::NetworkBandwidth
        | BarWord::NetworkVpn
        | BarWord::AttachedClients
        | BarWord::SynchronizePanes
        | BarWord::Continuum
        | BarWord::KubernetesContext
        | BarWord::Krbtgt
        | BarWord::Network
        | BarWord::NetworkPing
        | BarWord::NetworkPublicIp => "bg=#8be9fd,fg=#282a36",
        BarWord::Weather => "bg=#ffb86c,fg=#282a36",
        BarWord::GpuUsage => "bg=#ff79c6,fg=#282a36",
        BarWord::GpuRamUsage => "bg=#8be9fd,fg=#282a36",
        BarWord::GpuPowerDraw
        | BarWord::Mpc
        | BarWord::Playerctl
        | BarWord::SpotifyTui
        | BarWord::Spr => "bg=#50fa7b,fg=#282a36",
        BarWord::MacPlayer => "bg=#b166cc,fg=#282a36",
        BarWord::Time => "bg=#6272a4,fg=#f8f8f2",
        BarWord::SysTemp | BarWord::SshSession | BarWord::Git | BarWord::Hg | BarWord::Fossil => {
            "bg=#50fa7b,fg=#282a36"
        }
        BarWord::Terraform => "bg=#bd93f9,fg=#282a36",
        BarWord::Cwd => "bg=#282a36,fg=#f8f8f2",
        BarWord::Uptime | BarWord::CpuArch => "default",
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

/// The byte counters of an interface at the last read, and the speed since the read before.
#[derive(Clone)]
#[cfg_attr(target_os = "macos", expect(dead_code))]
struct BandwidthSample {
    iface: Vec<u8>,
    rx: u64,
    tx: u64,
    at: Instant,
    /// Bytes per second.
    down: f64,
    up: f64,
}

#[derive(Default)]
struct Caches {
    #[cfg(not(target_os = "macos"))]
    batteries: Cached<Vec<Battery>>,
    cpu: Cached<Option<CpuSample>>,
    load: Cached<Option<[f64; 3]>>,
    /// `MemTotal` and `MemAvailable`, in kB.
    memory: Cached<Option<(u64, u64)>>,
    /// Seconds since boot.
    uptime: Cached<Option<u64>>,
    /// The temperature in thousandths of a degree, and whether it is a Raspberry Pi.
    temp: Cached<Option<(i64, bool)>>,
    /// The memory of the server and its children, in kB.
    tmux_ram: Cached<Option<u64>>,
    /// The interface of the default route.
    route: Cached<Option<Vec<u8>>>,
    /// One interface at a time: another interface starts again.
    // shortcut: sessions that set different interfaces reset each other to 0.00; key the samples
    // by interface if someone needs that.
    bandwidth: Cached<Option<BandwidthSample>>,
    addresses: Cached<Vec<(Vec<u8>, Ipv4Addr)>>,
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

/// The Nerd Font battery icons, by tens of percent (0 to 100).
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
#[cfg_attr(all(target_os = "macos", not(test)), expect(dead_code))]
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

/// The text centred in 5 columns: the pad on the left is the
/// larger one. A longer text stays as it is.
pub fn normalize_percent_len(t: &[u8]) -> Vec<u8> {
    let pad = 5usize.saturating_sub(t.len());
    let mut out = vec![b' '; pad.div_ceil(2)];
    out.extend_from_slice(t);
    out.resize(out.len() + pad / 2, b' ');
    out
}

/// The three load averages from the text of /proc/loadavg.
#[cfg_attr(all(target_os = "macos", not(test)), expect(dead_code))]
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
#[cfg_attr(all(target_os = "macos", not(test)), expect(dead_code))]
pub fn parse_meminfo(text: &[u8]) -> Option<(u64, u64)> {
    let field = |name: &[u8]| -> Option<u64> {
        let line = text.split(|&b| b == b'\n').find(|l| l.starts_with(name))?;
        let value = line[name.len()..].trim_ascii_start();
        let digits = value.iter().take_while(|b| b.is_ascii_digit()).count();
        std::str::from_utf8(&value[..digits]).ok()?.parse().ok()
    };
    Some((field(b"MemTotal:")?, field(b"MemAvailable:")?))
}

/// A size in kB in the form of `free -h` (procps `scale_size`), with its `i` turned to `B`: the
/// bytes if they fit in 4 characters; else, unit by unit (K, M, G, T, P of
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

/// The strftime format of `time`: its own format if set, else the format of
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

/// A number from the text of a file of /proc or /sys (spaces and the line end around it are fine).
pub fn parse_number<T: FromStr>(text: &[u8]) -> Option<T> {
    std::str::from_utf8(text.trim_ascii()).ok()?.parse().ok()
}

/// The whole seconds of the first number of /proc/uptime.
#[cfg_attr(all(target_os = "macos", not(test)), expect(dead_code))]
pub fn parse_uptime(text: &[u8]) -> Option<u64> {
    let field = text
        .split(u8::is_ascii_whitespace)
        .find(|f| !f.is_empty())?;
    parse_number(field.split(|&b| b == b'.').next()?)
}

/// The first item of the uptime of procps: `N days`, `1 day`, `H:MM` or `M min`.
pub fn uptime_text(secs: u64) -> Vec<u8> {
    let (days, hours, minutes) = (secs / 86400, secs / 3600 % 24, secs / 60 % 60);
    match (days, hours) {
        (0, 0) => format!("{minutes} min"),
        (0, _) => format!("{hours}:{minutes:02}"),
        (1, _) => "1 day".to_string(),
        _ => format!("{days} days"),
    }
    .into_bytes()
}

/// The memory of tmux in kB: the whole GB if they are not 0 once rounded, else
/// the whole MB if so, else the kB. The rounding is that of `printf "%.0f"`: half to even.
pub fn ram_round_text(kb: u64) -> Vec<u8> {
    let gb = (kb as f64 / 1048576.0).round_ties_even() as u64;
    let mb = (kb as f64 / 1024.0).round_ties_even() as u64;
    match (gb, mb) {
        (0, 0) => format!("{kb}kB"),
        (0, _) => format!("{mb}MB"),
        _ => format!("{gb}GB"),
    }
    .into_bytes()
}

/// The numbers of a list of process ids (the file `children` of a task); other words are skipped.
#[cfg_attr(all(target_os = "macos", not(test)), expect(dead_code))]
pub fn parse_pids(text: &[u8]) -> Vec<u32> {
    text.split(u8::is_ascii_whitespace)
        .filter_map(parse_number)
        .collect()
}

/// The resident pages (the second number) of /proc/<pid>/statm.
#[cfg_attr(all(target_os = "macos", not(test)), expect(dead_code))]
pub fn parse_statm_rss_pages(text: &[u8]) -> Option<u64> {
    parse_number(text.split(u8::is_ascii_whitespace).nth(1)?)
}

/// A temperature: one decimal, `°C`, or `'C` on a Raspberry Pi.
pub fn temp_text(milli: i64, raspberry: bool) -> Vec<u8> {
    let unit = if raspberry { "'C" } else { "\u{b0}C" };
    format!("{:.1}{unit}", milli as f64 / 1000.0).into_bytes()
}

/// Bytes per second since the last read; a counter that went back, or no time, is 0.
#[cfg_attr(all(target_os = "macos", not(test)), expect(dead_code))]
pub fn byte_rate(prev: u64, now: u64, secs: f64) -> f64 {
    if secs > 0.0 {
        now.saturating_sub(prev) as f64 / secs
    } else {
        0.0
    }
}

/// A speed as `%6s %-4s` of `%.2f` and the largest unit that is not above it.
pub fn rate_text(bytes_per_s: f64) -> Vec<u8> {
    let rate = if bytes_per_s.is_finite() && bytes_per_s > 0.0 {
        bytes_per_s
    } else {
        0.0
    };
    let (divisor, unit) = [
        (1073741824.0, "GB/s"),
        (1048576.0, "MB/s"),
        (1024.0, "kB/s"),
    ]
    .into_iter()
    .find(|&(divisor, _)| rate >= divisor)
    .unwrap_or((1.0, "B/s"));
    format!("{:>6.2} {unit:<4}", rate / divisor).into_bytes()
}

/// `[<interface>] ` if given, then the speed of the download and of the upload.
pub fn bandwidth_text(down: f64, up: f64, iface: Option<&[u8]>) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some(iface) = iface {
        out.extend_from_slice(&[b"[", iface, b"] "].concat());
    }
    out.extend_from_slice("\u{2193} ".as_bytes());
    out.extend_from_slice(&rate_text(down));
    out.extend_from_slice(" \u{2022} \u{2191} ".as_bytes());
    out.extend_from_slice(&rate_text(up));
    out
}

/// The interface of the default route (the lowest metric) from the text of /proc/net/route.
#[cfg_attr(all(target_os = "macos", not(test)), expect(dead_code))]
pub fn default_route_iface(route: &[u8]) -> Option<Vec<u8>> {
    route
        .split(|&b| b == b'\n')
        .skip(1)
        .filter_map(|line| {
            let mut fields = line
                .split(u8::is_ascii_whitespace)
                .filter(|f| !f.is_empty());
            let (iface, destination) = (fields.next()?, fields.next()?);
            let metric = parse_number::<u64>(fields.nth(4)?)?;
            (destination == b"00000000").then_some((metric, iface))
        })
        .min_by_key(|&(metric, _)| metric)
        .map(|(_, iface)| iface.to_vec())
}

/// Can the name be a directory in /sys/class/net? (It is a name, not a path.)
pub fn valid_iface(name: &[u8]) -> bool {
    !matches!(name, b"" | b"." | b"..") && !name.iter().any(|&b| b == b'/' || b == 0)
}

/// The text of `network-vpn`: the label, with the address after it when verbose; nothing when the
/// interface has no address.
pub fn vpn_text(address: Option<Ipv4Addr>, label: &[u8], verbose: bool) -> Vec<u8> {
    let Some(address) = address else {
        return Vec::new();
    };
    if verbose {
        [label, address.to_string().as_bytes()].concat()
    } else {
        label.to_vec()
    }
}

// ---- Pure parts of the words of one client ----

/// The options of the text of `attached-clients`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientsOptions {
    /// Fewer clients than this: no text.
    pub minimum: usize,
    pub singular: Vec<u8>,
    pub plural: Vec<u8>,
}

/// The text of `attached-clients`: `<n> <singular>`, or `<n> <plural>` for more than one client;
/// empty under the minimum.
pub fn clients_text(n: usize, o: &ClientsOptions) -> Vec<u8> {
    if n < o.minimum {
        return Vec::new();
    }
    let word = if n > 1 { &o.plural } else { &o.singular };
    labelled(n.to_string().as_bytes(), word)
}

/// The path of the pane as `cwd` shows it: `~` for `home`, `~/...` under it, the plain
/// path elsewhere. `max_dirs` (not 0) keeps the last directories after `…/`, if some are left out;
/// then `max_chars` (not 0) keeps the last characters after `…/…`, if the text is longer.
pub fn cwd_text(path: &[u8], home: &[u8], max_dirs: usize, max_chars: usize) -> Vec<u8> {
    let end = home.iter().rposition(|&b| b != b'/').map_or(0, |i| i + 1);
    let home = &home[..end];
    let mut cwd = match path.strip_prefix(home) {
        Some([]) if !home.is_empty() => return b"~".to_vec(),
        Some(rest) if !home.is_empty() && rest.first() == Some(&b'/') => [b"~", rest].concat(),
        _ => path.to_vec(),
    };
    if max_dirs > 0 {
        // The text without its last directories, as `${cwd%/*}` does in the script.
        let mut base = &cwd[..];
        for _ in 0..max_dirs {
            if let Some(i) = base.iter().rposition(|&b| b == b'/') {
                base = &base[..i];
            }
        }
        // Nothing left (or only `~` or `/`) is not cut: `…/` would show no more than the path.
        if base.len() > 1 && base.len() < cwd.len() {
            cwd = ["\u{2026}/".as_bytes(), &cwd[base.len() + 1..]].concat();
        }
    }
    if max_chars > 0 {
        // A character starts at each byte that is not a UTF-8 continuation byte.
        let starts = |b: &u8| b & 0xC0 != 0x80;
        if cwd.iter().filter(|b| starts(b)).count() > max_chars {
            let start = cwd
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, b)| starts(b))
                .nth(max_chars - 1)
                .map_or(0, |(i, _)| i);
            cwd = ["\u{2026}/\u{2026}".as_bytes(), &cwd[start..]].concat();
        }
    }
    cwd
}

/// What `ssh_target` finds in an ssh command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshTarget {
    /// From `user@host` or `-l`; none if the command line has no user.
    pub user: Option<Vec<u8>>,
    pub host: Vec<u8>,
    /// From `-p`; 22 if there is none (or it is not a port).
    pub port: u16,
}

/// The ssh options that take a value (in the same word or in the next one).
const SSH_VALUE_OPTIONS: &[u8] = b"bcDEeFIiJLlmOopQRSWw";

/// The part of a path after its last `/`.
fn base_name(path: &[u8]) -> &[u8] {
    path.rsplit(|&b| b == b'/').next().unwrap_or(path)
}

/// The words of the options and the destination of an ssh command line (without the program).
// shortcut: the `ssh://user@host:port` form of the destination is not read, and a destination in
// brackets (IPv6) is taken as it is; add them if someone needs them.
fn ssh_arguments(args: &[&[u8]]) -> Option<SshTarget> {
    let (mut user, mut port) = (None, 22);
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        if arg.len() < 2 || arg[0] != b'-' {
            // The first word that is not an option is the destination.
            let (name, host) = match arg.iter().rposition(|&b| b == b'@') {
                Some(at) => (Some(&arg[..at]), &arg[at + 1..]),
                None => (None, arg),
            };
            return (!host.is_empty()).then(|| SshTarget {
                user: name.filter(|n| !n.is_empty()).map(<[u8]>::to_vec).or(user),
                host: host.to_vec(),
                port,
            });
        }
        // A cluster of flags (`-4vC`) up to one that takes a value.
        let Some(at) = arg[1..].iter().position(|b| SSH_VALUE_OPTIONS.contains(b)) else {
            continue;
        };
        let value = match &arg[at + 2..] {
            [] => args.next().copied().unwrap_or_default(),
            rest => rest,
        };
        match arg[at + 1] {
            b'p' => port = parse_number(value).unwrap_or(port),
            b'l' => user = Some(value.to_vec()).filter(|u| !u.is_empty()),
            _ => {}
        }
    }
    None
}

/// The target of a command line (NUL-separated words) that runs `ssh`, or `sshpass` with an ssh
/// command: user, host and port. None for another program, or when there is no destination.
pub fn ssh_target(cmdline: &[u8]) -> Option<SshTarget> {
    let mut words: Vec<&[u8]> = cmdline.split(|&b| b == 0).collect();
    // The text ends with a NUL, which leaves an empty word.
    if words.last().is_some_and(|w| w.is_empty()) {
        words.pop();
    }
    let (program, rest) = words.split_first()?;
    match base_name(program) {
        b"ssh" => ssh_arguments(rest),
        b"sshpass" => {
            // The options of sshpass (-p is its password, not a port), then the ssh command.
            let mut rest = rest.iter();
            let command = loop {
                let &word = rest.next()?;
                if word.len() < 2 || word[0] != b'-' {
                    break word;
                }
                if matches!(word, b"-f" | b"-d" | b"-p" | b"-P") {
                    rest.next();
                }
            };
            if base_name(command) == b"ssh" {
                ssh_arguments(rest.as_slice())
            } else {
                None
            }
        }
        _ => None,
    }
}

/// The `User` of the config of ssh for `host`: from the first block `Host` whose patterns have the
/// name as it is (the patterns with `*` or `?` are skipped) that has one. A `Match` block, a
/// `User` before the first `Host`, `Include` and the other keywords are not used.
pub fn ssh_config_user(config: &[u8], host: &[u8]) -> Option<Vec<u8>> {
    if host.is_empty() {
        return None;
    }
    let mut in_block = false;
    for line in config.split(|&b| b == b'\n') {
        let line = line.trim_ascii();
        if line.is_empty() || line[0] == b'#' {
            continue;
        }
        // `Keyword value` or `Keyword=value`
        let end = line
            .iter()
            .position(|&b| b.is_ascii_whitespace() || b == b'=')
            .unwrap_or(line.len());
        let (keyword, rest) = line.split_at(end);
        let rest = rest.trim_ascii_start();
        let rest = rest.strip_prefix(b"=").unwrap_or(rest).trim_ascii_start();
        if keyword.eq_ignore_ascii_case(b"host") {
            let (mut hit, mut denied) = (false, false);
            for pattern in rest.split(u8::is_ascii_whitespace) {
                if pattern.iter().any(|b| matches!(b, b'*' | b'?')) {
                    continue;
                }
                match pattern.strip_prefix(b"!") {
                    Some(name) => denied |= name == host,
                    None => hit |= pattern == host,
                }
            }
            in_block = hit && !denied;
        } else if keyword.eq_ignore_ascii_case(b"match") {
            in_block = false;
        } else if in_block && keyword.eq_ignore_ascii_case(b"user") {
            let user = rest.trim_ascii();
            let user = user
                .strip_prefix(b"\"")
                .and_then(|u| u.strip_suffix(b"\""))
                .unwrap_or(user);
            if !user.is_empty() {
                return Some(user.to_vec());
            }
        }
    }
    None
}

/// What `continuum` shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContinuumMode {
    /// The minutes to the next save, `T-13min` (a sign always).
    Countdown,
    /// The minutes since the last save.
    Time,
    /// Nothing (a text only when a save is overdue).
    Alert,
    /// The interval of the saves in minutes.
    Interval,
}

impl ContinuumMode {
    /// The mode from the option; a name that is not one is as `alert`, which shows nothing.
    pub fn parse(text: &[u8]) -> Self {
        match text {
            b"countdown" => Self::Countdown,
            b"time" => Self::Time,
            b"interval" => Self::Interval,
            _ => Self::Alert,
        }
    }
}

/// The options of the text of `continuum`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContinuumOptions {
    pub mode: ContinuumMode,
    /// A save this many seconds ago or less is `saved`.
    pub threshold: i64,
}

/// A time as `%F %T` in the local time zone (the form of `date '+%F %T'`).
pub fn local_time_text(secs: i64) -> Vec<u8> {
    // shortcut: a 32-bit time_t wraps the dates after 2038; use a wider type if one is needed.
    let secs = secs as libc::time_t;
    // SAFETY: tm holds integers (and a pointer to a name that all zero bytes leave null), so all
    // zero bytes are a valid value.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are valid for the call, which writes only to `tm`.
    if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
        return Vec::new();
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        i64::from(tm.tm_year) + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
    .into_bytes()
}

/// The text of `continuum` at `now` (seconds) for a last save
/// at `last` (none: no save) and a save every `interval_min` minutes (0 or less: off). Overdue (more
/// than the interval and 6 minutes): `last save: <date>`, and `; T<n>min` in the countdown mode. The
/// countdown has no number without a last save.
pub fn continuum_text(
    now: i64,
    last: Option<i64>,
    interval_min: i64,
    o: &ContinuumOptions,
) -> Vec<u8> {
    if interval_min <= 0 {
        return b"off".to_vec();
    }
    let Some(last) = last else {
        return b"no save".to_vec();
    };
    let delta = now.saturating_sub(last);
    let minutes = delta / 60;
    let countdown = format!("T{:+}min", minutes.saturating_sub(interval_min));
    if delta > interval_min.saturating_mul(60).saturating_add(360) {
        let mut out = [b"last save: ", local_time_text(last).as_slice()].concat();
        if o.mode == ContinuumMode::Countdown {
            out.extend_from_slice(format!("; {countdown}").as_bytes());
        }
        return out;
    }
    if delta <= o.threshold {
        return b"saved".to_vec();
    }
    match o.mode {
        ContinuumMode::Countdown => countdown.into_bytes(),
        ContinuumMode::Time => minutes.to_string().into_bytes(),
        ContinuumMode::Alert => Vec::new(),
        ContinuumMode::Interval => interval_min.to_string().into_bytes(),
    }
}

/// The directory of tmux-resurrect from `@resurrect-dir`: `$HOME`, `$HOSTNAME` and `~` are
/// replaced, as tmux-resurrect does.
pub fn expand_resurrect_dir(dir: &[u8], home: &[u8], hostname: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(dir.len());
    let mut rest = dir;
    while let Some((&byte, tail)) = rest.split_first() {
        let (text, tail) = match (byte, rest) {
            (b'~', _) => (home, tail),
            (_, r) if r.starts_with(b"$HOME") => (home, &r[5..]),
            (_, r) if r.starts_with(b"$HOSTNAME") => (hostname, &r[9..]),
            _ => (&rest[..1], tail),
        };
        out.extend_from_slice(text);
        rest = tail;
    }
    out
}

// ---- The readers ----

/// The prefix of the /proc and /sys paths: `RETMUX_TEST_SYSROOT`, or none.
pub(crate) fn sys_path(path: &str) -> PathBuf {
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

/// The batteries of a Mac: `pmset` runs as a job (see `bar_tools.rs`); no result yet is no battery.
#[cfg(target_os = "macos")]
unsafe fn read_batteries(c: *mut client) -> Vec<Battery> {
    // SAFETY: the caller gives a valid client.
    match tool_result(b"battery", PMSET_COMMAND, 5, unsafe { client_id_of(c) }) {
        Some(r) if r.exit == Some(0) => pmset_batteries(&r.output),
        _ => Vec::new(),
    }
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
    #[expect(deprecated)]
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
    #[expect(deprecated)]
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

#[cfg(not(target_os = "macos"))]
fn read_uptime() -> Option<u64> {
    parse_uptime(&read_start(&sys_path("/proc/uptime"))?)
}

/// The seconds since the boot time of the system.
#[cfg(target_os = "macos")]
fn read_uptime() -> Option<u64> {
    let mut boot = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut len = size_of::<libc::timeval>();
    // SAFETY: `boot` has the `len` bytes that the call may write; the name is a C string.
    let rc = unsafe {
        libc::sysctlbyname(
            c"kern.boottime".as_ptr(),
            (&raw mut boot).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    now.checked_sub(u64::try_from(boot.tv_sec).ok()?)
}

/// The machine of `uname` (it does not change while the server runs).
fn machine() -> &'static [u8] {
    static MACHINE: OnceLock<Vec<u8>> = OnceLock::new();
    MACHINE.get_or_init(|| {
        // SAFETY: utsname holds arrays of characters only, so all zero bytes are a valid value.
        let mut name: libc::utsname = unsafe { std::mem::zeroed() };
        // SAFETY: `name` is a utsname, which the call fills.
        if unsafe { libc::uname(&mut name) } != 0 {
            return Vec::new();
        }
        // SAFETY: after a good call `machine` is a C string inside the array.
        unsafe { CStr::from_ptr(name.machine.as_ptr()) }
            .to_bytes()
            .to_vec()
    })
}

#[cfg(not(target_os = "macos"))]
fn read_temp() -> Option<(i64, bool)> {
    let read = |path: &Path| parse_number::<i64>(&read_start(path)?);
    let zone = sys_path("/sys/class/thermal/thermal_zone0/temp");
    let model = read_start(&sys_path("/proc/device-tree/model")).unwrap_or_default();
    if model.windows(9).any(|w| w == b"Raspberry") {
        return Some((read(&zone)?, true));
    }
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(sys_path("/sys/class/hwmon"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    dirs.sort();
    let (mut k10temp, mut coretemp) = (None, None);
    for dir in dirs {
        let name = read_start(&dir.join("name")).unwrap_or_default();
        match name.trim_ascii() {
            b"k10temp" => k10temp.get_or_insert(dir),
            b"coretemp" => coretemp.get_or_insert(dir),
            _ => continue,
        };
    }
    [k10temp, coretemp]
        .into_iter()
        .flatten()
        .map(|dir| dir.join("temp1_input"))
        .chain([zone])
        .find_map(|path| read(&path))
        .map(|milli| (milli, false))
}

/// The temperature comes later on a Mac.
#[cfg(target_os = "macos")]
fn read_temp() -> Option<(i64, bool)> {
    None
}

/// The resident memory in kB of the server and of all its descendants. They are found through
/// `/proc/<pid>/task/<tid>/children`, not by a scan of /proc, and /proc is the real one.
#[cfg(not(target_os = "macos"))]
fn read_tmux_ram() -> Option<u64> {
    // SAFETY: sysconf has no pointer argument.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    let page_kb = u64::try_from(page).ok()? / 1024;
    let mut seen = HashSet::new();
    let mut todo = vec![std::process::id()];
    let mut total = 0u64;
    while let Some(pid) = todo.pop() {
        if seen.len() >= MAX_PROCESSES || !seen.insert(pid) {
            continue;
        }
        let statm = read_start(Path::new(&format!("/proc/{pid}/statm")));
        if let Some(pages) = statm.and_then(|text| parse_statm_rss_pages(&text)) {
            total = total.saturating_add(pages.saturating_mul(page_kb));
        }
        let tasks = std::fs::read_dir(format!("/proc/{pid}/task"));
        for task in tasks.into_iter().flatten().flatten() {
            let Some(text) = read_start(&task.path().join("children")) else {
                continue;
            };
            // A text that fills the read cap can end inside a number: keep whole numbers only.
            let whole = if text.len() >= 4096 {
                &text[..text.iter().rposition(u8::is_ascii_whitespace).unwrap_or(0)]
            } else {
                &text[..]
            };
            todo.extend(parse_pids(whole));
        }
    }
    (total > 0).then_some(total)
}

/// The memory of tmux comes later on a Mac.
#[cfg(target_os = "macos")]
fn read_tmux_ram() -> Option<u64> {
    None
}

#[cfg(not(target_os = "macos"))]
fn read_route() -> Option<Vec<u8>> {
    default_route_iface(&read_start(&sys_path("/proc/net/route"))?)
}

/// The route comes later on a Mac.
#[cfg(target_os = "macos")]
fn read_route() -> Option<Vec<u8>> {
    None
}

/// The counters of `iface` now, and the speed since `prev` if that was the same interface.
#[cfg(not(target_os = "macos"))]
fn read_bandwidth(
    prev: &Option<BandwidthSample>,
    iface: &[u8],
    now: Instant,
) -> Option<BandwidthSample> {
    let dir = sys_path("/sys/class/net")
        .join(OsStr::from_bytes(iface))
        .join("statistics");
    let counter = |name: &str| parse_number::<u64>(&read_start(&dir.join(name))?);
    let (rx, tx) = (counter("rx_bytes")?, counter("tx_bytes")?);
    let (down, up) = match prev.as_ref().filter(|p| p.iface == iface) {
        Some(p) => {
            let secs = now.saturating_duration_since(p.at).as_secs_f64();
            (byte_rate(p.rx, rx, secs), byte_rate(p.tx, tx, secs))
        }
        // The first read has no earlier counters.
        None => (0.0, 0.0),
    };
    Some(BandwidthSample {
        iface: iface.to_vec(),
        rx,
        tx,
        at: now,
        down,
        up,
    })
}

/// The speed comes later on a Mac.
#[cfg(target_os = "macos")]
fn read_bandwidth(
    _prev: &Option<BandwidthSample>,
    _iface: &[u8],
    _now: Instant,
) -> Option<BandwidthSample> {
    None
}

/// The IPv4 address of each interface that has one.
fn read_addresses() -> Vec<(Vec<u8>, Ipv4Addr)> {
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `list` is the place where the call puts the head of its list; it is freed below.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut node = list;
    while !node.is_null() {
        // SAFETY: `node` is an entry of the list of getifaddrs, which lives until freeifaddrs.
        let entry = unsafe { &*node };
        node = entry.ifa_next;
        if entry.ifa_addr.is_null() || entry.ifa_name.is_null() {
            continue;
        }
        // SAFETY: `ifa_addr` is not null, so it points to a sockaddr.
        if i32::from(unsafe { (*entry.ifa_addr).sa_family }) != libc::AF_INET {
            continue;
        }
        // SAFETY: the family is AF_INET, so the address is a sockaddr_in; the name is a C string.
        let (sin, name) = unsafe {
            (
                &*entry.ifa_addr.cast::<libc::sockaddr_in>(),
                CStr::from_ptr(entry.ifa_name),
            )
        };
        let address = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
        out.push((name.to_bytes().to_vec(), address));
    }
    // SAFETY: `list` came from a good getifaddrs and nothing points into it any more.
    unsafe { libc::freeifaddrs(list) };
    out
}

// ---- Values of one client ----

/// The window that the client shows, or None for a client with no session.
///
/// # Safety
/// `c` is a valid client.
unsafe fn client_window(c: *mut client) -> Option<*mut window> {
    // SAFETY: the caller gives a valid client; its session, the current link of that and the window
    // of the link are valid when they are not null.
    unsafe {
        let s = (*c).session_ptr();
        if s.is_null() {
            return None;
        }
        let wl = (*s).curw_ptr();
        if wl.is_null() {
            return None;
        }
        Some((*wl).window_ptr()).filter(|w| !w.is_null())
    }
}

/// The terminal of the active pane of the window, or None if it has no pane.
///
/// # Safety
/// `w` is a valid window.
unsafe fn active_fd(w: *mut window) -> Option<i32> {
    // SAFETY: the caller gives a valid window; its active pane is valid when it is not null.
    unsafe {
        Some((*w).active_ptr())
            .filter(|wp| !wp.is_null())
            .map(|wp| (*wp).fd)
    }
}

/// The home of the server (the one that tmux uses for `~`), empty if it has none.
fn home() -> &'static [u8] {
    find_home().map_or(&[], CStr::to_bytes)
}

/// The seconds since 1970.
fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// The name of the user of the server (it does not change while the server runs).
fn local_user() -> &'static [u8] {
    static USER: OnceLock<Vec<u8>> = OnceLock::new();
    USER.get_or_init(|| {
        // SAFETY: getuid has no arguments; getpwuid gives NULL or a valid entry.
        let entry = unsafe { libc::getpwuid(libc::getuid()) };
        if entry.is_null() {
            return Vec::new();
        }
        // SAFETY: the entry is valid, so its name is a C string.
        unsafe { CStr::from_ptr((*entry).pw_name) }
            .to_bytes()
            .to_vec()
    })
}

/// The name of this machine, as the command `hostname` shows it.
fn hostname() -> Vec<u8> {
    let mut name = [0u8; 256];
    // SAFETY: `name` has the number of bytes that is given; the call writes at most that many.
    if unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) } != 0 {
        return Vec::new();
    }
    // A name that was cut has no NUL at the end.
    let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    name[..end].to_vec()
}

/// The `User` for `host` in `~/.ssh/config`, else in `/etc/ssh/ssh_config`.
fn ssh_user_from_config(host: &[u8]) -> Option<Vec<u8>> {
    let user_config =
        (!home().is_empty()).then(|| Path::new(OsStr::from_bytes(home())).join(".ssh/config"));
    user_config
        .into_iter()
        .chain([PathBuf::from("/etc/ssh/ssh_config")])
        .find_map(|path| {
            let mut text = read_start(&path)?;
            // A text that fills the read cap can end inside a line, and a cut `Host` line would
            // name another host: keep whole lines only.
            if text.len() >= 4096 {
                text.truncate(text.iter().rposition(|&b| b == b'\n').unwrap_or(0));
            }
            ssh_config_user(&text, host)
        })
}

/// The text of `ssh-session` for the pane on terminal `fd`: `user@host` (with `:port`) when its
/// foreground program is ssh, else `user@hostname` of this machine (empty if `only_when_connected`).
fn ssh_session_text(fd: i32, show_port: bool, only_when_connected: bool) -> Vec<u8> {
    match foreground_cmdline(fd).and_then(|line| ssh_target(&line)) {
        Some(target) => {
            let user = target
                .user
                .or_else(|| ssh_user_from_config(&target.host))
                .unwrap_or_else(|| local_user().to_vec());
            let mut text = [user.as_slice(), b"@", &target.host].concat();
            if show_port {
                text.extend_from_slice(format!(":{}", target.port).as_bytes());
            }
            text
        }
        None if only_when_connected => Vec::new(),
        None => [local_user(), b"@", &hostname()].concat(),
    }
}

/// The time of the last save of tmux-resurrect: the date of its file `last`, in the directory
/// `@resurrect-dir`, else `~/.tmux/resurrect` if that exists, else under `$XDG_DATA_HOME`.
fn resurrect_last_save(oo: ClientOptions) -> Option<i64> {
    if home().is_empty() {
        return None;
    }
    let home_dir = Path::new(OsStr::from_bytes(home()));
    let dir = match oo.user("@resurrect-dir").filter(|dir| !dir.is_empty()) {
        Some(dir) => {
            let dir = expand_resurrect_dir(&dir, home(), &hostname());
            PathBuf::from(OsStr::from_bytes(&dir))
        }
        None if home_dir.join(".tmux/resurrect").is_dir() => home_dir.join(".tmux/resurrect"),
        None => std::env::var_os("XDG_DATA_HOME")
            .filter(|dir| !dir.is_empty())
            .map_or_else(|| home_dir.join(".local/share"), PathBuf::from)
            .join("tmux/resurrect"),
    };
    let meta = std::fs::metadata(dir.join("last")).ok()?;
    meta.is_file().then(|| meta.mtime())
}

// ---- The words ----

/// `true` and its friends. An option that is not one of them is false.
fn is_true(value: &[u8]) -> bool {
    matches!(value, b"true" | b"on" | b"yes" | b"1")
}

/// The options that the option readers below read: the options of a client, or a set that the
/// caller holds (the persist code reads the global session options as a reference).
pub(crate) trait UserOptions: Copy {
    /// The value of the user option `name` (it starts with @), or none if it is not set.
    fn user_value(self, name: &str) -> Option<Vec<u8>>;
}

impl UserOptions for ClientOptions {
    fn user_value(self, name: &str) -> Option<Vec<u8>> {
        self.user(name)
    }
}

impl UserOptions for &options {
    fn user_value(self, name: &str) -> Option<Vec<u8>> {
        options_get_user(self, name)
    }
}

pub(crate) fn text_option(oo: impl UserOptions, name: &str, default: &str) -> Vec<u8> {
    oo.user_value(name)
        .unwrap_or_else(|| default.as_bytes().to_vec())
}

pub(crate) fn flag_option(oo: impl UserOptions, name: &str, default: bool) -> bool {
    oo.user_value(name).map_or(default, |value| is_true(&value))
}

/// A number option; a value that is not a number (or is below 0) is 0, and no value is `default`.
pub(crate) fn number_option<T: FromStr + Default>(
    oo: impl UserOptions,
    name: &str,
    default: T,
) -> T {
    oo.user_value(name)
        .map_or(default, |value| parse_number(&value).unwrap_or_default())
}

/// A label that is the word `false` is no label.
fn label_option(oo: ClientOptions, name: &str, default: &str) -> Vec<u8> {
    let label = text_option(oo, name, default);
    if label == b"false" { Vec::new() } else { label }
}

/// A block text: a space, the text and a space, or nothing for no text.
pub(crate) fn padded(text: &[u8]) -> Vec<u8> {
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
    let oo = unsafe { ClientOptions::of(&*c) };
    let now = Instant::now();
    let opt = |name: &str| format!("@bar-{}-{name}", data_name(word));
    let text = match word {
        BarWord::Battery => {
            #[cfg(not(target_os = "macos"))]
            let list = CACHES
                .with_borrow_mut(|c| c.batteries.get(now, FRESH, |_| read_batteries()).clone());
            #[cfg(target_os = "macos")]
            // SAFETY: the caller gives a valid client.
            let list = unsafe { read_batteries(c) };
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
        BarWord::Uptime => {
            let up = CACHES.with_borrow_mut(|c| *c.uptime.get(now, FRESH, |_| read_uptime()));
            up.map_or_default(|secs| {
                labelled(&text_option(oo, &opt("label"), "UP"), &uptime_text(secs))
            })
        }
        BarWord::CpuArch => match machine() {
            [] => Vec::new(),
            machine => labelled(&text_option(oo, &opt("label"), "ARCH"), machine),
        },
        BarWord::TmuxRamUsage => {
            let kb = CACHES
                .with_borrow_mut(|c| *c.tmux_ram.get(now, TMUX_RAM_FRESH, |_| read_tmux_ram()));
            kb.map_or_default(|kb| {
                labelled(&text_option(oo, &opt("label"), "MEM"), &ram_round_text(kb))
            })
        }
        BarWord::SysTemp => {
            let temp = CACHES.with_borrow_mut(|c| *c.temp.get(now, FRESH, |_| read_temp()));
            temp.map_or_default(|(milli, raspberry)| temp_text(milli, raspberry))
        }
        BarWord::NetworkBandwidth => {
            let named = text_option(oo, &opt("interface"), "");
            let iface = if named.is_empty() {
                CACHES.with_borrow_mut(|c| c.route.get(now, FRESH, |_| read_route()).clone())
            } else {
                Some(named)
            };
            let sample = iface.filter(|i| valid_iface(i)).and_then(|iface| {
                CACHES.with_borrow_mut(|c| {
                    // Another interface than the one of the sample starts again at once.
                    let same = c.bandwidth.value.as_ref().is_some_and(|s| s.iface == iface);
                    let age = if same { FRESH } else { Duration::ZERO };
                    c.bandwidth
                        .get(now, age, |prev| read_bandwidth(prev, &iface, now))
                        .clone()
                })
            });
            let show = flag_option(oo, &opt("show-interface"), false);
            sample.map_or_default(|s| {
                bandwidth_text(s.down, s.up, show.then_some(s.iface.as_slice()))
            })
        }
        BarWord::NetworkVpn => {
            let iface = text_option(oo, &opt("interface"), "tun0");
            let verbose = flag_option(oo, &opt("verbose"), false);
            let label = text_option(
                oo,
                &opt("label"),
                if verbose { "\u{f0318} " } else { "VPN-ON" },
            );
            let address = CACHES.with_borrow_mut(|c| {
                let list = c.addresses.get(now, FRESH, |_| read_addresses());
                list.iter()
                    .find(|(name, _)| *name == iface)
                    .map(|&(_, a)| a)
            });
            let text = vpn_text(address, &label, verbose);
            if text.is_empty() {
                // No VPN interface: Tailscale with an exit node counts as a VPN.
                let interval = number_option(oo, &opt("interval"), 5);
                // SAFETY: the caller gives a valid client.
                let id = unsafe { client_id_of(c) };
                tool_result(b"network-vpn", TAILSCALE_COMMAND, interval, id)
                    .map_or_else(Vec::new, |r| {
                        tailscale_text(&r, oo.user(&opt("label")).as_deref(), verbose)
                    })
            } else {
                text
            }
        }
        BarWord::Cwd => {
            // SAFETY: the client is valid; so is the active pane of its window. The path is
            // that of `pane_current_path` and is copied at once (the call gives a buffer).
            let path = unsafe {
                client_window(c).and_then(|w| active_fd(w)).and_then(|fd| {
                    let cwd = osdep_get_cwd(fd);
                    (!cwd.is_null()).then(|| CStr::from_ptr(cwd.cast()).to_bytes().to_vec())
                })
            };
            cwd_text(
                &path.unwrap_or_default(),
                home(),
                number_option(oo, &opt("max-dirs"), 0),
                number_option(oo, &opt("max-chars"), 0),
            )
        }
        BarWord::AttachedClients => {
            // SAFETY: the client is valid, and so is its session when it is not null.
            let attached = unsafe {
                let s = (*c).session_ptr();
                (!s.is_null()).then(|| (*s).attached as usize)
            };
            attached.map_or_default(|n| {
                clients_text(
                    n,
                    &ClientsOptions {
                        minimum: number_option(oo, &opt("minimum"), 1),
                        singular: text_option(oo, &opt("singular"), "client"),
                        plural: text_option(oo, &opt("plural"), "clients"),
                    },
                )
            })
        }
        BarWord::SynchronizePanes => {
            // SAFETY: the client is valid; so is its window, with its options.
            let on = unsafe {
                client_window(c).map(|w| (*w).options_ref().number("synchronize-panes") != 0)
            };
            let label = text_option(oo, &opt("label"), "Sync");
            match on {
                None => Vec::new(),
                Some(on) if flag_option(oo, &opt("auto-hide"), false) => {
                    if on {
                        label
                    } else {
                        Vec::new()
                    }
                }
                Some(on) => labelled(&label, if on { b"on" } else { b"off" }),
            }
        }
        BarWord::SshSession => {
            // SAFETY: the client is valid; so is its window.
            let fd = unsafe { client_window(c).and_then(|w| active_fd(w)) };
            fd.map_or_default(|fd| {
                ssh_session_text(
                    fd,
                    flag_option(oo, &opt("show-port"), false),
                    flag_option(oo, &opt("only-when-connected"), false),
                )
            })
        }
        BarWord::Continuum => {
            // The numbers are those of tmux-continuum; a value that is not a number is 0 (off).
            let interval: i64 = number_option(oo, "@continuum-save-interval", 15);
            let last: Option<i64> = if interval > 0 {
                oo.user("@continuum-save-last-timestamp")
                    .and_then(|text| parse_number(&text))
                    .or_else(|| resurrect_last_save(oo))
            } else {
                None
            };
            let mode = text_option(oo, &opt("mode"), "countdown");
            let options = ContinuumOptions {
                mode: ContinuumMode::parse(&mode),
                threshold: number_option(oo, &opt("time-threshold"), 15),
            };
            continuum_text(now_secs(), last, interval, &options)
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
    fn uptime_texts() {
        assert_eq!(parse_uptime(b"12345.67 54321.00\n"), Some(12345));
        assert_eq!(parse_uptime(b"0.00 0.00\n"), Some(0));
        assert_eq!(parse_uptime(b""), None);
        assert_eq!(parse_uptime(b"x 1\n"), None);
        assert_eq!(parse_uptime(b"-5.0 1\n"), None);
        assert_eq!(uptime_text(5 * 86400 + 20 * 3600), b"5 days");
        assert_eq!(uptime_text(86400), b"1 day");
        assert_eq!(uptime_text(2 * 3600 + 15 * 60), b"2:15");
        assert_eq!(uptime_text(3600 + 5 * 60), b"1:05");
        assert_eq!(uptime_text(45 * 60), b"45 min");
        assert_eq!(uptime_text(59), b"0 min");
        assert_eq!(uptime_text(30), b"0 min");
        assert_eq!(uptime_text(u64::MAX), b"213503982334601 days");
    }

    #[test]
    fn tmux_memory_rounds_gb_first() {
        assert_eq!(ram_round_text(1_200_000), b"1GB");
        // 0.57 GB is 1 GB: the GB are rounded first.
        assert_eq!(ram_round_text(600_000), b"1GB");
        assert_eq!(ram_round_text(400_000), b"391MB");
        assert_eq!(ram_round_text(400), b"400kB");
        // printf "%.0f" rounds half to even: 0.5 GB is 0, 1.5 GB is 2, 2.5 GB is 2.
        assert_eq!(ram_round_text(524_288), b"512MB");
        assert_eq!(ram_round_text(3 * 524_288), b"2GB");
        assert_eq!(ram_round_text(5 * 524_288), b"2GB");
        // The same for the MB: 0.5 MB is 0, so the kB are shown.
        assert_eq!(ram_round_text(512), b"512kB");
        assert_eq!(ram_round_text(1536), b"2MB");
        assert_eq!(ram_round_text(0), b"0kB");
    }

    #[test]
    fn pids_and_pages() {
        assert_eq!(parse_pids(b"12 345  6\n"), [12, 345, 6]);
        assert_eq!(parse_pids(b"\n"), Vec::<u32>::new());
        assert_eq!(parse_pids(b"1 x 3"), [1, 3]);
        assert_eq!(parse_statm_rss_pages(b"100 25 10 1 0 5 0\n"), Some(25));
        assert_eq!(parse_statm_rss_pages(b"100\n"), None);
        assert_eq!(parse_statm_rss_pages(b"100 x\n"), None);
    }

    #[test]
    fn temperatures() {
        assert_eq!(temp_text(45000, false), "45.0\u{b0}C".as_bytes());
        assert_eq!(temp_text(45000, true), b"45.0'C");
        assert_eq!(temp_text(61300, false), "61.3\u{b0}C".as_bytes());
        assert_eq!(temp_text(-5000, false), "-5.0\u{b0}C".as_bytes());
        assert_eq!(parse_number::<i64>(b"45000\n"), Some(45000));
        assert_eq!(parse_number::<i64>(b"x"), None);
        assert_eq!(parse_number::<u64>(b""), None);
        assert_eq!(parse_number::<u64>(b"-1"), None);
    }

    #[test]
    fn rates() {
        assert_eq!(rate_text(0.0), b"  0.00 B/s ");
        assert_eq!(rate_text(1263.0), b"  1.23 kB/s");
        assert_eq!(rate_text(1023.0), b"1023.00 B/s ");
        assert_eq!(rate_text(1024.0), b"  1.00 kB/s");
        assert_eq!(rate_text(5.0 * 1048576.0), b"  5.00 MB/s");
        assert_eq!(rate_text(3.0 * 1073741824.0), b"  3.00 GB/s");
        assert_eq!(rate_text(f64::NAN), b"  0.00 B/s ");
        assert_eq!(rate_text(-4.0), b"  0.00 B/s ");
        assert_eq!(
            bandwidth_text(1263.0, 0.0, None),
            "\u{2193}   1.23 kB/s \u{2022} \u{2191}   0.00 B/s ".as_bytes()
        );
        assert_eq!(
            bandwidth_text(0.0, 0.0, Some(b"wlan0")),
            "[wlan0] \u{2193}   0.00 B/s  \u{2022} \u{2191}   0.00 B/s ".as_bytes()
        );
        // The counters: bytes since the last read over the real seconds; a counter that went
        // back, or no time between the reads, is 0.
        assert_eq!(byte_rate(1000, 3000, 2.0), 1000.0);
        assert_eq!(byte_rate(3000, 1000, 2.0), 0.0);
        assert_eq!(byte_rate(1000, 3000, 0.0), 0.0);
        assert_eq!(byte_rate(0, u64::MAX, 1.0), u64::MAX as f64);
    }

    #[test]
    fn default_route() {
        let route = b"Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
            wlp0s20f3\t00000000\t0100A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
            wlp0s20f3\t0000A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n";
        assert_eq!(default_route_iface(route), Some(b"wlp0s20f3".to_vec()));
        // The lowest metric wins.
        let two = [
            &route[..],
            b"tun0\t00000000\t0100A8C0\t0003\t0\t0\t50\t00000000\t0\t0\t0\n",
        ]
        .concat();
        assert_eq!(default_route_iface(&two), Some(b"tun0".to_vec()));
        assert_eq!(default_route_iface(&route[..route.len() / 3]), None);
        assert_eq!(default_route_iface(b""), None);
        assert_eq!(default_route_iface(b"Iface\tDestination\n"), None);
    }

    #[test]
    fn interface_names() {
        assert!(valid_iface(b"wlp0s20f3"));
        assert!(valid_iface(b"eth0.100"));
        assert!(!valid_iface(b""));
        assert!(!valid_iface(b"."));
        assert!(!valid_iface(b".."));
        assert!(!valid_iface(b"../../etc"));
        assert!(!valid_iface(b"a/b"));
    }

    #[test]
    fn vpn_texts() {
        let ip = Some(Ipv4Addr::new(127, 0, 0, 1));
        assert_eq!(vpn_text(ip, b"VPN-ON", false), b"VPN-ON");
        assert_eq!(
            vpn_text(ip, "\u{f0318} ".as_bytes(), true),
            "\u{f0318} 127.0.0.1".as_bytes()
        );
        assert_eq!(vpn_text(None, b"VPN-ON", false), b"");
        assert_eq!(vpn_text(None, b"VPN-ON", true), b"");
    }

    #[test]
    fn cwd_texts() {
        let home = b"/home/u";
        assert_eq!(cwd_text(b"/home/u", home, 0, 0), b"~");
        assert_eq!(cwd_text(b"/home/u/a/b", home, 0, 0), b"~/a/b");
        assert_eq!(cwd_text(b"/var/log", home, 0, 0), b"/var/log");
        // The name of the home must end at a directory: /home/us is not under /home/u.
        assert_eq!(cwd_text(b"/home/us/a", home, 0, 0), b"/home/us/a");
        assert_eq!(cwd_text(b"/home/u/", home, 0, 0), b"~/");
        // A home with a slash at the end, or no home at all.
        assert_eq!(cwd_text(b"/home/u/a", b"/home/u/", 0, 0), b"~/a");
        assert_eq!(cwd_text(b"/home/u/a", b"", 0, 0), b"/home/u/a");
        assert_eq!(cwd_text(b"/a", b"/", 0, 0), b"/a");
        // max-dirs: the last N directories after `\u{2026}/`, only when some are left out.
        assert_eq!(
            cwd_text(b"/home/u/a/b/c/d", home, 2, 0),
            "\u{2026}/c/d".as_bytes()
        );
        assert_eq!(cwd_text(b"/home/u/a/b", home, 2, 0), b"~/a/b");
        assert_eq!(cwd_text(b"/home/u/a", home, 2, 0), b"~/a");
        assert_eq!(cwd_text(b"/a/b/c", home, 2, 0), "\u{2026}/b/c".as_bytes());
        assert_eq!(cwd_text(b"/a/b", home, 2, 0), b"/a/b");
        assert_eq!(cwd_text(b"/a/b", home, 5, 0), b"/a/b");
        // max-chars: the last N characters (not bytes) after `\u{2026}/\u{2026}`, only when longer.
        assert_eq!(
            cwd_text(b"/home/u/abcdef", home, 0, 3),
            "\u{2026}/\u{2026}def".as_bytes()
        );
        assert_eq!(cwd_text(b"/home/u/ab", home, 0, 4), b"~/ab");
        assert_eq!(
            cwd_text(b"/home/u/ab", home, 0, 3),
            "\u{2026}/\u{2026}/ab".as_bytes()
        );
        assert_eq!(
            cwd_text("/tmp/\u{e9}\u{e9}\u{e9}".as_bytes(), home, 0, 2),
            "\u{2026}/\u{2026}\u{e9}\u{e9}".as_bytes()
        );
        // Bytes that are not UTF-8 stay as they are.
        assert_eq!(cwd_text(b"/tmp/\xff\xfe", home, 0, 0), b"/tmp/\xff\xfe");
        // Both limits: the directories first, then the characters.
        assert_eq!(
            cwd_text(b"/home/u/a/b/cdef", home, 2, 3),
            "\u{2026}/\u{2026}def".as_bytes()
        );
        assert_eq!(cwd_text(b"", home, 2, 3), b"");
    }

    #[test]
    fn clients_texts() {
        let o = ClientsOptions {
            minimum: 1,
            singular: b"client".to_vec(),
            plural: b"clients".to_vec(),
        };
        assert_eq!(clients_text(2, &o), b"2 clients");
        assert_eq!(clients_text(1, &o), b"1 client");
        assert_eq!(clients_text(0, &o), b"");
        let none = ClientsOptions { minimum: 0, ..o };
        assert_eq!(clients_text(0, &none), b"0 client");
    }

    fn target(user: Option<&str>, host: &str, port: u16) -> Option<SshTarget> {
        Some(SshTarget {
            user: user.map(|u| u.as_bytes().to_vec()),
            host: host.as_bytes().to_vec(),
            port,
        })
    }

    #[test]
    fn ssh_command_lines() {
        assert_eq!(
            ssh_target(b"ssh\0-p\x002222\0me@box\0"),
            target(Some("me"), "box", 2222)
        );
        assert_eq!(ssh_target(b"ssh\0box\0"), target(None, "box", 22));
        assert_eq!(
            ssh_target(b"/usr/bin/ssh\0-p2200\0me@box\0"),
            target(Some("me"), "box", 2200)
        );
        // The values of the options that take one are not the host.
        assert_eq!(
            ssh_target(b"ssh\0-i\0key\0-o\0A=b\0-L\08080:x:80\0-J\0jump\0box\0ls\0"),
            target(None, "box", 22)
        );
        assert_eq!(
            ssh_target(b"ssh\0-4vC\0-F\0cfg\0box\0"),
            target(None, "box", 22)
        );
        // A value in the same word, and a flag that ends a cluster with a value.
        assert_eq!(ssh_target(b"ssh\0-ikey\0box\0"), target(None, "box", 22));
        assert_eq!(
            ssh_target(b"ssh\0-vp\x00222\0box\0"),
            target(None, "box", 222)
        );
        // -l gives the user; user@host wins.
        assert_eq!(
            ssh_target(b"ssh\0-l\0bob\0box\0"),
            target(Some("bob"), "box", 22)
        );
        assert_eq!(
            ssh_target(b"ssh\0-lbob\0me@box\0"),
            target(Some("me"), "box", 22)
        );
        // The first word that is not an option is the host; what follows is the remote command.
        assert_eq!(ssh_target(b"ssh\0box\0-p\x001\0"), target(None, "box", 22));
        assert_eq!(ssh_target(b"ssh\0--\0box\0"), target(None, "box", 22));
        // A port that is not a number is not used.
        assert_eq!(ssh_target(b"ssh\0-p\0x\0box\0"), target(None, "box", 22));
        assert_eq!(
            ssh_target(b"ssh\0-p\099999\0box\0"),
            target(None, "box", 22)
        );
        // sshpass has options of its own (-p is its password): the ssh command is after them.
        assert_eq!(
            ssh_target(b"sshpass\0-p\0secret\0ssh\0-p\x002222\0me@box\0"),
            target(Some("me"), "box", 2222)
        );
        assert_eq!(
            ssh_target(b"sshpass\0-e\0-ffile\0ssh\0box\0"),
            target(None, "box", 22)
        );
        // Not ssh, no host, nothing.
        assert_eq!(ssh_target(b"sshd\0box\0"), None);
        assert_eq!(ssh_target(b"vim\0ssh\0"), None);
        assert_eq!(ssh_target(b"ssh\0"), None);
        assert_eq!(ssh_target(b"ssh\0-V\0"), None);
        assert_eq!(ssh_target(b"ssh\0-p\0"), None);
        assert_eq!(ssh_target(b"ssh\0@\0"), None);
        assert_eq!(ssh_target(b"sshpass\0-p\0pw\0"), None);
        assert_eq!(ssh_target(b"sshpass\0ssh\0"), None);
        assert_eq!(ssh_target(b"sshpass\0sshpass\0ssh\0box\0"), None);
        assert_eq!(ssh_target(b""), None);
    }

    #[test]
    fn ssh_config_users() {
        let config = b"# a comment\nHost other\n  User nobody\n\n\
                       HOST box other2\n  user=bob\n  Port 22\n\
                       Host *\n  User star\n\
                       Host later\n  User late\n";
        let user = |host: &[u8]| ssh_config_user(config, host);
        assert_eq!(user(b"box"), Some(b"bob".to_vec()));
        assert_eq!(user(b"other2"), Some(b"bob".to_vec()));
        assert_eq!(user(b"other"), Some(b"nobody".to_vec()));
        assert_eq!(user(b"later"), Some(b"late".to_vec()));
        // A pattern with a wildcard is skipped, so `Host *` gives nothing.
        assert_eq!(user(b"unknown"), None);
        assert_eq!(user(b"*"), None);
        // The first match with a User wins, as in ssh; a block without one is passed over.
        let two = b"Host box\n  Port 1\nHost box\n  User second\nHost box\n  User third\n";
        assert_eq!(ssh_config_user(two, b"box"), Some(b"second".to_vec()));
        // A User before the first Host belongs to every host in ssh: not used here.
        assert_eq!(ssh_config_user(b"User top\nHost a\n  User x\n", b"b"), None);
        // A negated pattern of the host excludes the block; a Match block ends the Host block.
        assert_eq!(ssh_config_user(b"Host box !box\n  User x\n", b"box"), None);
        assert_eq!(
            ssh_config_user(b"Host box\n  Match all\n  User x\n", b"box"),
            None
        );
        // CRLF, tabs, a quoted value, no value.
        assert_eq!(
            ssh_config_user(b"Host\tbox\r\n\tUser\t\"bob\"\r\n", b"box"),
            Some(b"bob".to_vec())
        );
        assert_eq!(ssh_config_user(b"Host box\n User\n", b"box"), None);
        assert_eq!(ssh_config_user(b"", b"box"), None);
        assert_eq!(ssh_config_user(b"Host box\nUser x\n", b""), None);
    }

    fn continuum(mode: ContinuumMode) -> ContinuumOptions {
        ContinuumOptions {
            mode,
            threshold: 15,
        }
    }

    #[test]
    fn continuum_texts() {
        let text =
            |now, last, interval, mode| continuum_text(now, last, interval, &continuum(mode));
        let count = ContinuumMode::Countdown;
        assert_eq!(text(1000, Some(1000 - 120), 15, count), b"T-13min");
        assert_eq!(text(1000, Some(1000 - 10), 15, count), b"saved");
        assert_eq!(text(1000, Some(1000 - 15), 15, count), b"saved");
        assert_eq!(text(1000, Some(1000 - 16), 15, count), b"T-15min");
        assert_eq!(text(1000, Some(1000), 0, count), b"off");
        assert_eq!(text(1000, Some(1000), -3, count), b"off");
        assert_eq!(text(1000, None, 0, count), b"off");
        // A sign always: T+0min at the interval.
        assert_eq!(text(10_000, Some(10_000 - 900), 15, count), b"T+0min");
        assert_eq!(text(10_000, Some(10_000 - 960), 15, count), b"T+1min");
        // No last save: no countdown.
        assert_eq!(text(1000, None, 15, count), b"no save");
        assert_eq!(text(1000, None, 15, ContinuumMode::Time), b"no save");
        // Overdue (more than the interval and 6 minutes): the date, and the countdown.
        let date = String::from_utf8(local_time_text(1000 - 2000)).unwrap();
        assert_eq!(date.len(), 19);
        assert_eq!(
            text(1000, Some(1000 - 2000), 15, count),
            format!("last save: {date}; T+18min").into_bytes()
        );
        assert_eq!(
            text(1000, Some(1000 - 2000), 15, ContinuumMode::Time),
            format!("last save: {date}").into_bytes()
        );
        // The border: 15 minutes and 360 seconds is not overdue yet.
        assert_eq!(text(10_000, Some(10_000 - 1260), 15, count), b"T+6min");
        assert!(text(10_000, Some(10_000 - 1261), 15, count).starts_with(b"last save: "));
        // The other modes.
        assert_eq!(text(1000, Some(1000 - 120), 15, ContinuumMode::Time), b"2");
        assert_eq!(
            text(1000, Some(1000 - 120), 15, ContinuumMode::Interval),
            b"15"
        );
        assert_eq!(text(1000, Some(1000 - 120), 15, ContinuumMode::Alert), b"");
        // A last save in the future is a save that just happened. Huge numbers do not overflow.
        assert_eq!(text(1000, Some(5000), 15, count), b"saved");
        assert!(text(i64::MAX, Some(i64::MIN), i64::MAX, count).starts_with(b"T-"));
        assert_eq!(text(i64::MIN, Some(i64::MAX), 15, count), b"saved");
        assert_eq!(ContinuumMode::parse(b"countdown"), ContinuumMode::Countdown);
        assert_eq!(ContinuumMode::parse(b"time"), ContinuumMode::Time);
        assert_eq!(ContinuumMode::parse(b"interval"), ContinuumMode::Interval);
        assert_eq!(ContinuumMode::parse(b"alert"), ContinuumMode::Alert);
        assert_eq!(ContinuumMode::parse(b"x"), ContinuumMode::Alert);
    }

    #[test]
    fn local_time_has_the_form_of_date() {
        let text = local_time_text(86400 * 365);
        let ok = text.iter().enumerate().all(|(i, &b)| match i {
            4 | 7 => b == b'-',
            10 => b == b' ',
            13 | 16 => b == b':',
            _ => b.is_ascii_digit(),
        });
        assert!(ok && text.len() == 19, "{}", String::from_utf8_lossy(&text));
    }

    #[test]
    fn resurrect_dirs() {
        let expand = |dir: &[u8]| expand_resurrect_dir(dir, b"/home/u", b"box");
        assert_eq!(expand(b"~/.resurrect"), b"/home/u/.resurrect");
        assert_eq!(expand(b"$HOME/r/$HOSTNAME"), b"/home/u/r/box");
        assert_eq!(expand(b"/var/r"), b"/var/r");
        assert_eq!(expand(b"$HOMEx"), b"/home/ux");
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
