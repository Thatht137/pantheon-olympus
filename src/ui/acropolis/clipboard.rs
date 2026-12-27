use anyhow::{ensure, Result};

#[cfg(windows)]
pub(super) fn copy(s: &str) -> Result<()> {
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        System::{DataExchange::*, Memory::*},
    };
    let data = s.encode_utf16().chain([0]).collect::<Vec<_>>();
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2);
        ensure!(!h.is_null(), "无法分配剪贴板内存");
        let p = GlobalLock(h);
        if p.is_null() {
            GlobalFree(h);
            anyhow::bail!("剪贴板内存不可用")
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p.cast(), data.len());
        GlobalUnlock(h);
        let owner = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow();
        if OpenClipboard(owner) == 0 {
            GlobalFree(h);
            anyhow::bail!("剪贴板正忙")
        }
        let ok = EmptyClipboard() != 0 && !SetClipboardData(13, h).is_null();
        CloseClipboard();
        if !ok {
            GlobalFree(h);
        }
        ensure!(ok, "复制失败");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn copy(s: &str) -> Result<()> {
    use anyhow::Context;
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let mut proc = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        Command::new("/usr/bin/wl-copy")
    } else {
        ensure!(
            std::env::var_os("DISPLAY").is_some(),
            "当前终端没有图形剪贴板"
        );
        let mut cmd = Command::new("/usr/bin/xclip");
        cmd.args(["-selection", "clipboard"]);
        cmd
    };
    let mut child = proc
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .context("未找到 wl-copy 或 xclip")?;
    child
        .stdin
        .take()
        .context("剪贴板不可写")?
        .write_all(s.as_bytes())?;
    ensure!(child.wait()?.success(), "复制失败");
    Ok(())
}
