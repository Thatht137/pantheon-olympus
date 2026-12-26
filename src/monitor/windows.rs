use super::{Cpu, Disk, Frame, Hardware, Memory, Process, Times};
use anyhow::Result;
use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::{
    Foundation::{FILETIME, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        SystemInformation::{
            GetNativeSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
        },
        Threading::{
            GetActiveProcessorCount, GetProcessTimes, GetSystemTimes, OpenProcess,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
};

pub(super) const PROCESS_SOURCE: &str = "Windows GetSystemTimes / Toolhelp / K32";
pub(super) const DEVICE_SOURCE: &str =
    "Windows GetNativeSystemInfo / GlobalMemoryStatusEx / GetDiskFreeSpaceExW";

fn ticks(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

fn cpu() -> Result<Cpu> {
    unsafe {
        let (mut idle, mut kernel, mut user) = zeroed::<(FILETIME, FILETIME, FILETIME)>();
        if GetSystemTimes(&mut idle, &mut kernel, &mut user) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        // 内核累计时间包含空闲时间。
        let total = ticks(kernel) + ticks(user);
        Ok(Cpu {
            total,
            busy: total.saturating_sub(ticks(idle)),
        })
    }
}

fn memory() -> Result<Memory> {
    unsafe {
        let mut info: MEMORYSTATUSEX = zeroed();
        info.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut info) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        Ok(Memory {
            total: info.ullTotalPhys,
            available: info.ullAvailPhys,
        })
    }
}

fn counters(pid: u32) -> (Option<Times>, Option<u64>) {
    unsafe {
        let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if raw.is_null() {
            return (None, None);
        }
        let handle = OwnedHandle::from_raw_handle(raw);
        let (mut start, mut end, mut kernel, mut user) =
            zeroed::<(FILETIME, FILETIME, FILETIME, FILETIME)>();
        let times = (GetProcessTimes(
            handle.as_raw_handle(),
            &mut start,
            &mut end,
            &mut kernel,
            &mut user,
        ) != 0)
            .then(|| Times {
                start: ticks(start),
                ticks: ticks(kernel) + ticks(user),
            });
        let mut mem: PROCESS_MEMORY_COUNTERS = zeroed();
        let length = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        mem.cb = length;
        let bytes = (K32GetProcessMemoryInfo(handle.as_raw_handle(), &mut mem, length) != 0)
            .then_some(mem.WorkingSetSize as u64);
        (times, bytes)
    }
}

pub(super) fn frame() -> Result<Frame> {
    let cpu = cpu()?;
    let memory = memory()?;
    let mut processes = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error().into());
        }
        let list = OwnedHandle::from_raw_handle(snapshot);
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(list.as_raw_handle(), &mut entry) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        loop {
            let pid = entry.th32ProcessID;
            if pid != 0 {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                let (times, memory) = counters(pid);
                processes.push(Process {
                    pid,
                    name,
                    times,
                    memory,
                });
            }
            if Process32NextW(list.as_raw_handle(), &mut entry) == 0 {
                break;
            }
        }
    }
    Ok(Frame {
        cpu,
        memory,
        processes,
    })
}

fn fixed_disks() -> Vec<Disk> {
    const DRIVE_FIXED: u32 = 3;
    let drives = unsafe { GetLogicalDrives() };
    let mut disks = Vec::new();
    for (bit, letter) in ('A'..='Z').enumerate() {
        if drives & (1u32 << bit) == 0 {
            continue;
        }
        let mount = format!("{letter}:\\");
        let path: Vec<_> = mount.encode_utf16().chain([0]).collect();
        if unsafe { GetDriveTypeW(path.as_ptr()) } != DRIVE_FIXED {
            continue;
        }
        let (mut available, mut total) = (0, 0);
        if unsafe {
            GetDiskFreeSpaceExW(
                path.as_ptr(),
                &mut available,
                &mut total,
                std::ptr::null_mut(),
            )
        } != 0
        {
            disks.push(Disk {
                mount,
                total_bytes: total,
                available_bytes: available,
            });
        }
    }
    disks
}

pub(super) fn hardware() -> Result<Hardware> {
    let mut info: SYSTEM_INFO = unsafe { zeroed() };
    unsafe { GetNativeSystemInfo(&mut info) };
    let model = format!(
        "{}  Family {}  Model {}  Stepping {}",
        std::env::consts::ARCH,
        info.wProcessorLevel,
        info.wProcessorRevision >> 8,
        info.wProcessorRevision & 0xff
    );
    let cores = unsafe { GetActiveProcessorCount(u16::MAX) } as usize;
    Ok(Hardware {
        model,
        cores,
        memory: memory()?,
        disks: fixed_disks(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_process_has_counters() {
        let (times, memory) = counters(std::process::id());
        assert!(times.is_some_and(|sample| sample.start > 0));
        assert!(memory.is_some_and(|bytes| bytes > 0));
    }

    #[test]
    fn joins_both_halves() {
        assert_eq!(
            ticks(FILETIME {
                dwHighDateTime: 2,
                dwLowDateTime: 17
            }),
            (2u64 << 32) + 17
        );
    }
}
