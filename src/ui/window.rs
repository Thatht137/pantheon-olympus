mod draw;
mod input;

use anyhow::{ensure, Result};
use draw::{Canvas, Layout, PrivateFont};
use ratatui::{
    backend::{Backend, WindowSize},
    buffer::Cell,
    layout::{Position, Size},
};
use std::{
    io,
    mem::zeroed,
    ptr::{null, null_mut},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::{DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR},
            Gdi::*,
        },
        System::{
            Console::{FreeConsole, GetConsoleProcessList},
            LibraryLoader::GetModuleHandleW,
        },
        UI::{HiDpi::*, Input::Ime::*, WindowsAndMessaging::*},
    },
};

const REFLOW: u32 = WM_APP + 1;
const CHARACTER: u32 = WM_APP + 2;

pub(crate) fn alert(message: &str) {
    let text: Vec<_> = message.encode_utf16().chain([0]).collect();
    unsafe {
        MessageBoxW(null_mut(), text.as_ptr(), w!("Olympus"), MB_ICONERROR);
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => PostQuitMessage(0),
        WM_ERASEBKGND => return 1,
        WM_SIZE => {
            PostMessageW(hwnd, REFLOW, 0, 0);
        }
        WM_CHAR => {
            PostMessageW(hwnd, CHARACTER, wp, lp);
        }
        WM_DPICHANGED => {
            let r = &*(lp as *const RECT);
            SetWindowPos(
                hwnd,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        WM_PAINT | WM_PRINT | WM_PRINTCLIENT => {
            let mut ps = zeroed();
            let dest = if msg == WM_PAINT {
                BeginPaint(hwnd, &mut ps)
            } else {
                wp as HDC
            };
            let src = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HDC;
            if !src.is_null() && !dest.is_null() {
                let mut r = zeroed();
                GetClientRect(hwnd, &mut r);
                BitBlt(dest, 0, 0, r.right, r.bottom, src, 0, 0, SRCCOPY);
            }
            if msg == WM_PAINT {
                EndPaint(hwnd, &ps);
            }
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

fn workspace() -> RECT {
    unsafe {
        let mut r: RECT = zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut r as *mut RECT).cast(), 0);
        r
    }
}

fn cell_width(dpi: u32) -> i32 {
    let r = workspace();
    ((dpi as i32 * 11 + 48) / 96)
        .min((r.right - r.left - 56) / 128)
        .min((r.bottom - r.top - 90) * 11 / (25 * 26))
        .max(8)
}

fn layout(hwnd: HWND, zoom: i32) -> Layout {
    unsafe {
        let mut r = zeroed();
        GetClientRect(hwnd, &mut r);
        let cw = (cell_width(GetDpiForWindow(hwnd)) + zoom).clamp(6, 40);
        Layout::new(r.right.max(1), r.bottom.max(1), cw)
    }
}

struct Handle(HWND);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.0, GWLP_USERDATA, 0);
            DestroyWindow(self.0);
        }
    }
}

pub(super) struct Window {
    handle: Handle,
    canvas: Canvas,
    _font: PrivateFont,
    zoom: i32,
    cursor: Position,
    caret: bool,
    editing: bool,
    high: Option<u16>,
    polling: bool,
    caption: Option<u32>,
}

impl Window {
    pub fn open() -> Result<Self> {
        unsafe {
            // 仅从独占的临时控制台脱离。
            let mut ids = [0; 2];
            if GetConsoleProcessList(ids.as_mut_ptr(), 2) == 1 {
                FreeConsole();
            }
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let font = PrivateFont::load()?;
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hIcon: LoadIconW(instance, std::ptr::without_provenance(1)),
                lpszClassName: w!("Pantheon.Olympus"),
                lpfnWndProc: Some(procedure),
                ..zeroed()
            };
            ensure!(RegisterClassW(&class) != 0, "无法注册 Olympus 窗口");
            let r = workspace();
            let dpi = GetDpiForSystem();
            let cw = cell_width(dpi);
            let ch = (cw * 25 + 5) / 11;
            let cols = ((r.right - r.left - 52) / cw - 2).clamp(50, 136);
            let rows = ((r.bottom - r.top - 86 - cw) / ch).clamp(12, 31);
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: (cols + 2) * cw,
                bottom: rows * ch + cw,
            };
            AdjustWindowRectExForDpi(&mut rect, WS_OVERLAPPEDWINDOW, 0, 0, dpi);
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            let hwnd = CreateWindowExW(
                0,
                class.lpszClassName,
                w!("Olympus"),
                WS_OVERLAPPEDWINDOW,
                (r.left + r.right - w) / 2,
                (r.top + r.bottom - h) / 2,
                w,
                h,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            ensure!(!hwnd.is_null(), "无法打开 Olympus 窗口");
            let handle = Handle(hwnd);
            let canvas = Canvas::new(hwnd, layout(hwnd, 0))?;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, canvas.dc as isize);
            // 命令区直接收按键，输入框才关联本窗口的输入法。
            ImmAssociateContext(hwnd, null_mut());
            ShowWindow(hwnd, SW_SHOWNORMAL);
            Ok(Self {
                handle,
                canvas,
                _font: font,
                zoom: 0,
                cursor: Position::default(),
                caret: false,
                editing: false,
                high: None,
                polling: false,
                caption: None,
            })
        }
    }

    fn set_editing(&mut self, editing: bool) {
        if self.editing == editing {
            return;
        }
        self.editing = editing;
        self.high = None;
        unsafe {
            if editing {
                ImmAssociateContextEx(self.handle.0, null_mut(), IACE_DEFAULT);
                self.move_caret();
            } else {
                ImmAssociateContext(self.handle.0, null_mut());
            }
        }
    }

    pub fn resize(&mut self) -> Result<bool> {
        let hwnd = self.handle.0;
        let l = layout(hwnd, self.zoom);
        if l == self.canvas.layout || unsafe { IsIconic(hwnd) != 0 } {
            return Ok(false);
        }
        self.hide_cursor()?;
        let canvas = Canvas::new(hwnd, l)?;
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, canvas.dc as isize);
        }
        self.canvas = canvas;
        Ok(true)
    }

    fn move_caret(&self) {
        let hwnd = self.handle.0;
        let (x, y) = self.canvas.layout.origin(self.cursor.x, self.cursor.y);
        unsafe {
            SetCaretPos(x, y + 1);
            let ime = ImmGetContext(hwnd);
            if !ime.is_null() {
                let mut form: COMPOSITIONFORM = zeroed();
                form.dwStyle = CFS_POINT;
                form.ptCurrentPos.x = x;
                form.ptCurrentPos.y = y;
                ImmSetCompositionWindow(ime, &form);
                ImmReleaseContext(hwnd, ime);
            }
        }
    }
}

impl Backend for Window {
    fn draw<'a, I>(&mut self, cells: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        for (x, y, cell) in cells {
            let color = draw::rgb(cell.bg, 0x140f0b);
            if (x, y) == (0, 1) && self.caption != Some(color) {
                self.caption = Some(color);
                let text = if color.to_le_bytes()[1] < 128 {
                    0xefe5dcu32
                } else {
                    0x262e34u32
                };
                for (attribute, value) in [(DWMWA_CAPTION_COLOR, color), (DWMWA_TEXT_COLOR, text)] {
                    unsafe {
                        DwmSetWindowAttribute(
                            self.handle.0,
                            attribute as u32,
                            (&value as *const u32).cast(),
                            size_of::<u32>() as u32,
                        );
                    }
                }
            }
            self.canvas.cell(x, y, cell);
        }
        Ok(())
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        if self.caret {
            unsafe {
                DestroyCaret();
            }
            self.caret = false;
        }
        Ok(())
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        if !self.caret {
            unsafe {
                CreateCaret(self.handle.0, null_mut(), 2, self.canvas.layout.ch - 2);
                self.move_caret();
                ShowCaret(self.handle.0);
            }
            self.caret = true;
        }
        Ok(())
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        Ok(self.cursor)
    }
    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        let pos = position.into();
        if self.cursor != pos {
            self.cursor = pos;
            if self.caret {
                self.move_caret();
            }
        }
        Ok(())
    }
    fn clear(&mut self) -> io::Result<()> {
        self.canvas.clear();
        Ok(())
    }
    fn size(&self) -> io::Result<Size> {
        Ok(self.canvas.layout.size())
    }
    fn window_size(&mut self) -> io::Result<WindowSize> {
        let l = self.canvas.layout;
        Ok(WindowSize {
            columns_rows: l.size(),
            pixels: Size::new(l.width as u16, l.height as u16),
        })
    }
    fn flush(&mut self) -> io::Result<()> {
        unsafe {
            InvalidateRect(self.handle.0, null(), 0);
            UpdateWindow(self.handle.0);
        }
        Ok(())
    }
}
