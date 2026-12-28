use super::{devices, Sampler};
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, Receiver},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Metrics {
    pub cores: Vec<Option<f64>>,
    pub mhz: Option<f64>,
    pub degrees: Option<f64>,
    pub swap: Option<f64>,
    pub vram: Option<f64>,
    pub rates: [Option<f64>; 4],
}

#[derive(Default)]
pub struct Snapshot {
    pub sample: Value,
    pub devices: Value,
    pub metrics: Metrics,
}

#[derive(Default)]
pub struct Pulse {
    pub latest: Snapshot,
    pub graph: VecDeque<[Option<f64>; 3]>,
    rx: Option<Receiver<Snapshot>>,
    thread: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
}

impl Pulse {
    pub fn start(demo: bool) -> Self {
        let mut state = Self::default();
        if demo {
            state.latest.sample = Sampler::default().sample(true).unwrap_or_default();
            state.latest.devices = devices(true).unwrap_or_default();
            return state;
        }
        let (tx, rx) = sync_channel(2);
        let (stop, paused) = (state.stop.clone(), state.paused.clone());
        state.rx = Some(rx);
        state.thread = thread::Builder::new()
            .name("olympus-resources".into())
            .spawn(move || {
                let mut sampler = Sampler::default();
                let mut counters = native::Counters::default();
                let mut last = Instant::now();
                let mut hardware = Value::Null;
                while !stop.load(Ordering::Relaxed) {
                    if !paused.load(Ordering::Relaxed) {
                        let start = Instant::now();
                        if hardware.is_null() || last.elapsed().as_secs() >= 30 {
                            hardware = devices(false).unwrap_or_default();
                            last = start;
                        }
                        let snapshot = Snapshot {
                            sample: sampler.sample(false).unwrap_or_default(),
                            devices: hardware.clone(),
                            metrics: counters.sample(),
                        };
                        let _ = tx.try_send(snapshot);
                        thread::park_timeout(
                            Duration::from_secs(2).saturating_sub(start.elapsed()),
                        );
                    } else {
                        thread::park_timeout(Duration::from_secs(5));
                    }
                }
            })
            .ok();
        state
    }
    pub fn poll(&mut self, visible: bool) -> bool {
        if self.paused.swap(!visible, Ordering::Relaxed) && visible {
            self.graph.clear();
            if let Some(t) = &self.thread {
                t.thread().unpark();
            }
        }
        let mut changed = false;
        if let Some(rx) = &self.rx {
            for item in rx.try_iter() {
                if self.graph.len() >= 30 {
                    self.graph.pop_front();
                }
                self.graph.push_back([
                    item.sample["cpu_percent"].as_f64(),
                    item.metrics.rates[0],
                    item.metrics.rates[1],
                ]);
                self.latest = item;
                changed = true;
            }
        }
        changed && visible
    }
}

impl Drop for Pulse {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
        }
    }
}

#[cfg(target_os = "linux")]
mod native {
    use super::{Instant, Metrics};
    use crate::monitor::{percent, Cpu};
    use std::{fs, path::Path};

    #[derive(Default)]
    pub struct Counters {
        cores: Vec<Cpu>,
        last: Option<(Instant, [Option<u64>; 4])>,
    }

    fn read(path: &str) -> Option<String> {
        fs::read_to_string(path).ok()
    }
    fn number(path: &Path) -> Option<f64> {
        fs::read_to_string(path).ok()?.trim().parse().ok()
    }
    fn bytes() -> [Option<u64>; 4] {
        let mut result = [None; 4];
        if let Some(net) = read("/proc/net/dev") {
            let mut rx = 0;
            let mut tx = 0;
            let mut found = false;
            for line in net.lines().skip(2) {
                let Some((interface, fields)) = line.split_once(':') else {
                    continue;
                };
                if interface.trim() == "lo" {
                    continue;
                }
                let mut fields = fields.split_whitespace();
                if let (Some(a), Some(b)) = (
                    fields.next().and_then(|s| s.parse::<u64>().ok()),
                    fields.nth(7).and_then(|s| s.parse::<u64>().ok()),
                ) {
                    rx += a;
                    tx += b;
                    found = true;
                }
            }
            if found {
                result[0] = Some(rx);
                result[1] = Some(tx);
            }
        }
        if let Some(disks) = read("/proc/diskstats") {
            let mut rd = 0;
            let mut wr = 0;
            let mut found = false;
            for line in disks.lines() {
                let v = line.split_whitespace().collect::<Vec<_>>();
                if v.len() < 10
                    || ["loop", "ram", "dm-", "md", "zram"]
                        .iter()
                        .any(|prefix| v[2].starts_with(prefix))
                {
                    continue;
                }
                let p = Path::new("/sys/block").join(v[2]);
                if !p.join("device").exists() {
                    continue;
                }
                if let (Ok(a), Ok(b)) = (v[5].parse::<u64>(), v[9].parse::<u64>()) {
                    rd += a;
                    wr += b;
                    found = true;
                }
            }
            if found {
                result[2] = Some(rd * 512);
                result[3] = Some(wr * 512);
            }
        }
        result
    }

    pub(super) fn rate(now: u64, previous: u64, seconds: f64) -> Option<f64> {
        if seconds <= 0. {
            return None;
        }
        Some(now.checked_sub(previous)? as f64 / seconds)
    }
    impl Counters {
        pub fn sample(&mut self) -> Metrics {
            let mut result = Metrics::default();
            if let Some(text) = read("/proc/stat") {
                let cpus = text
                    .lines()
                    .skip(1)
                    .take_while(|s| s.starts_with("cpu"))
                    .filter_map(|line| {
                        let (_, values) = line.split_once(' ')?;
                        super::super::linux::cpu(&format!("cpu {values}")).ok()
                    })
                    .collect::<Vec<_>>();
                for (index, cpu) in cpus.iter().enumerate() {
                    result.cores.push(self.cores.get(index).and_then(|old| {
                        percent(
                            cpu.busy.checked_sub(old.busy)?,
                            cpu.total.checked_sub(old.total)?,
                        )
                    }));
                }
                self.cores = cpus;
            }
            if let Some(text) = read("/proc/meminfo") {
                let val = |s: &str| {
                    text.lines()
                        .find_map(|l| l.strip_prefix(s))?
                        .split_whitespace()
                        .next()?
                        .parse::<u64>()
                        .ok()
                };
                if let (Some(total), Some(free)) = (val("SwapTotal:"), val("SwapFree:")) {
                    result.swap = percent(total.saturating_sub(free), total);
                }
            }
            result.mhz = read("/proc/cpuinfo").and_then(|t| {
                t.lines()
                    .find_map(|l| l.strip_prefix("cpu MHz"))?
                    .split_once(':')?
                    .1
                    .trim()
                    .parse()
                    .ok()
            });
            for n in 0..12 {
                let base = format!("/sys/class/thermal/thermal_zone{n}");
                if read(&format!("{base}/type"))
                    .is_some_and(|s| s.contains("x86_pkg_temp") || s.contains("cpu-thermal"))
                {
                    result.degrees = number(&Path::new(&base).join("temp")).map(|v| v / 1000.);
                    break;
                }
            }
            for n in 0..4 {
                let base = format!("/sys/class/drm/card{n}/device");
                if let (Some(used), Some(total)) = (
                    number(&Path::new(&base).join("mem_info_vram_used")),
                    number(&Path::new(&base).join("mem_info_vram_total")),
                ) {
                    result.vram = percent(used as u64, total as u64);
                    break;
                }
            }
            let now = Instant::now();
            let data = bytes();
            if let Some((time, last)) = self.last.replace((now, data)) {
                let secs = (now - time).as_secs_f64();
                for n in 0..4 {
                    if let (Some(a), Some(b)) = (data[n], last[n]) {
                        result.rates[n] = rate(a, b, secs)
                    }
                }
            }
            result
        }
    }
}

#[cfg(windows)]
mod native {
    use super::Metrics;
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::System::Performance::*;
    pub struct Counters {
        query: isize,
        cores: Vec<isize>,
        extra: [isize; 6],
    }

    fn read(counter: isize) -> Option<f64> {
        if counter == 0 {
            return None;
        }
        unsafe {
            let mut v = zeroed::<PDH_FMT_COUNTERVALUE>();
            if PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, std::ptr::null_mut(), &mut v)
                == 0
                && v.CStatus <= 1
            {
                let n = v.Anonymous.doubleValue;
                return (n.is_finite() && n >= 0.).then_some(n);
            }
        }
        None
    }

    fn interfaces(counter: isize) -> Option<f64> {
        if counter == 0 {
            return None;
        }
        unsafe {
            let (mut len, mut count) = (0, 0);
            if PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE,
                &mut len,
                &mut count,
                std::ptr::null_mut(),
            ) != PDH_MORE_DATA
                || len > 1_048_576
            {
                return None;
            }
            let mut buf = vec![0u64; (len as usize).div_ceil(size_of::<u64>())];
            let ptr = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut len, &mut count, ptr) != 0
                || count as usize > buf.len() * 8 / size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()
            {
                return None;
            }
            std::slice::from_raw_parts(ptr, count as usize)
                .iter()
                .filter(|c| c.FmtValue.CStatus <= 1)
                .map(|c| c.FmtValue.Anonymous.doubleValue)
                .filter(|n| n.is_finite() && *n >= 0.)
                .reduce(|a, b| a + b)
        }
    }
    impl Default for Counters {
        fn default() -> Self {
            let mut query = 0;
            let ok = unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) } == 0;
            let add = |name: &str| {
                let path = name.encode_utf16().chain([0]).collect::<Vec<_>>();
                let mut handle = 0;
                if ok && unsafe { PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut handle) } == 0
                {
                    handle
                } else {
                    0
                }
            };
            let n = std::thread::available_parallelism().map_or(1, usize::from);
            let cores = (0..n)
                .map(|i| add(&format!(r"\Processor({i})\% Processor Time")))
                .collect();
            let extra = [
                r"\Network Interface(*)\Bytes Received/sec",
                r"\Network Interface(*)\Bytes Sent/sec",
                r"\PhysicalDisk(_Total)\Disk Read Bytes/sec",
                r"\PhysicalDisk(_Total)\Disk Write Bytes/sec",
                r"\Paging File(_Total)\% Usage",
                r"\Processor Information(_Total)\Processor Frequency",
            ]
            .map(add);
            Self {
                query,
                cores,
                extra,
            }
        }
    }

    impl Counters {
        pub fn sample(&mut self) -> Metrics {
            if self.query == 0 || unsafe { PdhCollectQueryData(self.query) } != 0 {
                return Metrics::default();
            }
            let [rx, tx, rd, wr, swap, mhz] = self.extra;
            Metrics {
                rates: [interfaces(rx), interfaces(tx), read(rd), read(wr)],
                cores: self.cores.iter().map(|h| read(*h)).collect(),
                swap: read(swap),
                mhz: read(mhz),
                ..Default::default()
            }
        }
    }
    impl Drop for Counters {
        fn drop(&mut self) {
            if self.query != 0 {
                unsafe {
                    PdhCloseQuery(self.query);
                }
            }
        }
    }
}

#[cfg(all(target_os = "linux", test))]
#[test]
fn counters_skip_reset_and_use_real_intervals() {
    assert_eq!(native::rate(3, 12, 0.1), None);
    assert_eq!(native::rate(80, 20, 2.5), Some(24.0));
}
