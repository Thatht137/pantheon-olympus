use super::{Cpu, Disk, Frame, Hardware, Memory, Process, Times};
use anyhow::{ensure, Context, Result};
use std::fs;
use std::io::{BufRead, BufReader};

pub(super) const PROCESS_SOURCE: &str = "Linux /proc/stat /proc/meminfo /proc/PID/stat";
pub(super) const DEVICE_SOURCE: &str = "Linux /proc/cpuinfo /proc/meminfo statvfs";

pub(super) fn cpu(text: &str) -> Result<Cpu> {
    let first = text.lines().next().context("缺少 CPU 数据")?;
    let mut values = first.split_ascii_whitespace();
    ensure!(values.next() == Some("cpu"), "CPU 数据格式异常");
    // guest 计数已并入 user 和 nice。
    let ticks = values
        .take(8)
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()?;
    ensure!(ticks.len() >= 4, "缺少 CPU 时间");
    let total: u64 = ticks.iter().sum();
    let idle = ticks[3] + ticks.get(4).copied().unwrap_or(0);
    Ok(Cpu {
        total,
        busy: total - idle,
    })
}

fn memory(text: &str) -> Result<Memory> {
    let read = |field: &str| -> Result<u64> {
        let n: u64 = text
            .lines()
            .find_map(|line| line.strip_prefix(field))
            .and_then(|line| line.split_ascii_whitespace().next())
            .context("缺少内存数据")?
            .parse()?;
        Ok(n * 1024)
    };
    Ok(Memory {
        total: read("MemTotal:")?,
        available: read("MemAvailable:")?,
    })
}

fn process(text: &str, page_size: u64) -> Option<Process> {
    let (pid, rest) = text.split_once('(')?;
    let (name, fields) = rest.rsplit_once(')')?;
    let mut fields = fields.split_ascii_whitespace();
    // 第 3 项起，读取 utime、stime、启动时刻和驻留页数。
    let user: u64 = fields.nth(11)?.parse().ok()?;
    let kernel: u64 = fields.next()?.parse().ok()?;
    let start = fields.nth(6)?.parse().ok()?;
    let rss = fields
        .nth(1)?
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(page_size));
    Some(Process {
        pid: pid.trim().parse().ok()?,
        name: name.to_string(),
        times: Some(Times {
            start,
            ticks: user + kernel,
        }),
        memory: rss,
    })
}

pub(super) fn frame() -> Result<Frame> {
    let cpu = cpu(&fs::read_to_string("/proc/stat")?)?;
    let memory = memory(&fs::read_to_string("/proc/meminfo")?)?;
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    ensure!(page_size > 0, "无法读取内存页大小");
    let mut processes = Vec::new();
    for entry in fs::read_dir("/proc")?.flatten() {
        if !entry
            .file_name()
            .as_encoded_bytes()
            .iter()
            .all(u8::is_ascii_digit)
        {
            continue;
        }
        let Ok(bytes) = fs::read(entry.path().join("stat")) else {
            continue;
        };
        if let Some(p) = process(&String::from_utf8_lossy(&bytes), page_size as u64) {
            processes.push(p);
        }
    }
    Ok(Frame {
        cpu,
        memory,
        processes,
    })
}

fn local_disk() -> Option<Disk> {
    let mountinfo = fs::read_to_string("/proc/self/mountinfo").ok()?;
    let fs_type = mountinfo
        .lines()
        .find(|line| line.split_ascii_whitespace().nth(4) == Some("/"))?
        .split_once(" - ")?
        .1
        .split_ascii_whitespace()
        .next()?;
    if !matches!(
        fs_type,
        "ext2"
            | "ext3"
            | "ext4"
            | "btrfs"
            | "xfs"
            | "f2fs"
            | "bcachefs"
            | "zfs"
            | "overlay"
            | "tmpfs"
            | "erofs"
            | "jfs"
            | "squashfs"
    ) {
        return None;
    }
    let mut stat = std::mem::MaybeUninit::uninit();
    // 只取本地根卷容量，不枚举挂载目录中的文件。
    if unsafe { libc::statvfs(c"/".as_ptr(), stat.as_mut_ptr()) } != 0 {
        return None;
    }
    let stat = unsafe { stat.assume_init() };
    Some(Disk {
        mount: "/".to_string(),
        total_bytes: stat.f_blocks.saturating_mul(stat.f_frsize),
        available_bytes: stat.f_bavail.saturating_mul(stat.f_frsize),
    })
}

pub(super) fn hardware() -> Result<Hardware> {
    let memory = memory(&fs::read_to_string("/proc/meminfo")?)?;
    let cores = fs::read_to_string("/proc/stat")?
        .lines()
        .filter(|line| {
            line.strip_prefix("cpu")
                .and_then(|tail| tail.as_bytes().first())
                .is_some_and(u8::is_ascii_digit)
        })
        .count();
    let model = fs::File::open("/proc/cpuinfo")
        .ok()
        .and_then(|file| {
            BufReader::new(file)
                .lines()
                .map_while(Result::ok)
                .find_map(|line| {
                    let (key, value) = line.split_once(':')?;
                    matches!(key.trim(), "model name" | "Hardware")
                        .then(|| value.trim().to_string())
                })
        })
        .unwrap_or_else(|| std::env::consts::ARCH.to_string());
    Ok(Hardware {
        model,
        cores,
        memory,
        disks: local_disk().into_iter().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_fields_are_aligned() -> Result<()> {
        let c = cpu("cpu 80 10 40 50 5 7 6 2 40 4\ncpu0 1 2 3 4")?;
        assert_eq!((c.total, c.busy), (200, 145));
        let mem = memory("MemTotal: 4096 kB\nMemAvailable: 256 kB\n")?;
        assert_eq!(mem.used(), 3840 * 1024);
        let stat =
            "42 (test (core) worker) S 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24";
        let p = process(stat, 4096).unwrap();
        assert_eq!(p.name, "test (core) worker");
        assert_eq!(p.memory, Some(24 * 4096));
        assert_eq!(p.times.unwrap().start, 22);
        assert_eq!(p.times.unwrap().ticks, 29);
        assert!(process("bad", 4096).is_none());
        Ok(())
    }
}
