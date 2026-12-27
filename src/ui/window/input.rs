use super::{Window, CHARACTER, REFLOW};
use crate::ui::{Event, Key, KeyEvent, KeyEventKind, KeyModifiers};
use anyhow::Result;
use std::{io, mem::zeroed};
use windows_sys::Win32::{
    Foundation::HWND,
    System::{DataExchange::*, Memory::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

fn paste(hwnd: HWND) -> Option<Event> {
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return None;
        }
        let handle = GetClipboardData(13);
        let text = if handle.is_null() {
            None
        } else {
            let data = GlobalLock(handle) as *const u16;
            if data.is_null() {
                None
            } else {
                let units = std::slice::from_raw_parts(data, GlobalSize(handle) / 2);
                let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
                let value = String::from_utf16_lossy(&units[..end]);
                GlobalUnlock(handle);
                Some(Event::Paste(value))
            }
        };
        CloseClipboard();
        text
    }
}

fn key(code: Key, modifiers: KeyModifiers, repeated: bool) -> Event {
    let mut event = KeyEvent::new(code, modifiers);
    if repeated {
        event.kind = KeyEventKind::Repeat;
    }
    Event::Key(event)
}

fn shortcut(vk: u16, shift: bool) -> Option<char> {
    match vk {
        VK_A..=VK_Z => {
            let letter = vk as u8 as char;
            Some(if shift && matches!(letter, 'I' | 'O') {
                letter
            } else {
                letter.to_ascii_lowercase()
            })
        }
        VK_0..=VK_9 if !shift => Some(vk as u8 as char),
        VK_NUMPAD0..=VK_NUMPAD9 => Some((b'0' + (vk - VK_NUMPAD0) as u8) as char),
        VK_OEM_2 => Some(if shift { '?' } else { '/' }),
        VK_DIVIDE => Some('/'),
        VK_OEM_PERIOD if !shift => Some('.'),
        VK_SPACE => Some(' '),
        VK_OEM_4 if !shift => Some('['),
        VK_OEM_6 if !shift => Some(']'),
        _ => None,
    }
}

impl Window {
    fn character(&mut self, unit: u16) -> Option<char> {
        if (0xd800..=0xdbff).contains(&unit) {
            self.high = Some(unit);
            return None;
        }
        let hi = self.high.take();
        let n = if (0xdc00..=0xdfff).contains(&unit) {
            0x10000 + (u32::from(hi? - 0xd800) << 10) + u32::from(unit - 0xdc00)
        } else {
            u32::from(unit)
        };
        char::from_u32(n).filter(|c| !c.is_control())
    }

    pub fn read(&mut self, busy: bool, editing: bool) -> Result<Option<Event>> {
        self.set_editing(editing);
        let hwnd = self.handle.0;
        if busy != self.polling {
            unsafe {
                if busy {
                    SetTimer(hwnd, 1, 140, None);
                } else {
                    KillTimer(hwnd, 1);
                }
            }
            self.polling = busy;
        }
        loop {
            let mut m: MSG = unsafe { zeroed() };
            let status = unsafe { GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) };
            if status < 0 {
                return Err(io::Error::last_os_error().into());
            }
            if status == 0 {
                return Ok(Some(key(Key::Char('c'), KeyModifiers::CONTROL, false)));
            }
            if m.hwnd != hwnd {
                unsafe {
                    TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                continue;
            }
            let repeated = m.lParam & (1 << 30) != 0;
            let plain = KeyModifiers::NONE;
            match m.message {
                WM_TIMER => return Ok(None),
                REFLOW => return Ok(Some(Event::Resize(0, 0))),
                WM_MOUSEWHEEL | WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind as Kind};
                    use windows_sys::Win32::{Foundation::POINT, Graphics::Gdi::ScreenToClient};
                    let mut p = POINT {
                        x: m.lParam as i16 as i32,
                        y: (m.lParam >> 16) as i16 as i32,
                    };
                    let kind = match m.message {
                        WM_MOUSEWHEEL => {
                            if unsafe { ScreenToClient(hwnd, &mut p) } == 0 {
                                continue;
                            }
                            if (m.wParam >> 16) as i16 > 0 {
                                Kind::ScrollUp
                            } else {
                                Kind::ScrollDown
                            }
                        }
                        WM_LBUTTONDOWN => Kind::Down(MouseButton::Left),
                        _ => Kind::Down(MouseButton::Right),
                    };
                    let grid = self.canvas.layout;
                    let (x, y) = grid.origin(0, 0);
                    let col = (p.x - x).div_euclid(grid.cw);
                    let row = (p.y - y).div_euclid(grid.ch);
                    if (0..i32::from(grid.cols)).contains(&col)
                        && (0..i32::from(grid.rows)).contains(&row)
                    {
                        return Ok(Some(Event::Mouse(MouseEvent {
                            kind,
                            column: col as u16,
                            row: row as u16,
                            modifiers: plain,
                        })));
                    }
                    continue;
                }
                WM_KEYDOWN => {
                    let mut vk = m.wParam as u16;
                    if !editing && vk == VK_PROCESSKEY {
                        // 切换输入法时，队列里可能还留有被接管的键。
                        let scan = ((m.lParam >> 16) & 0xff) as u32;
                        vk = unsafe { MapVirtualKeyW(scan, MAPVK_VSC_TO_VK_EX) } as u16;
                    }
                    let down = |v: u16| unsafe { GetKeyState(v as i32) < 0 };
                    if down(VK_CONTROL) && !down(VK_MENU) {
                        match vk {
                            VK_V if editing => return Ok(paste(hwnd)),
                            VK_OEM_PLUS | VK_ADD | VK_OEM_MINUS | VK_SUBTRACT | VK_0 => {
                                self.zoom = match vk {
                                    VK_0 => 0,
                                    VK_ADD | VK_OEM_PLUS => (self.zoom + 1).min(20),
                                    _ => (self.zoom - 1).max(-8),
                                };
                                return Ok(Some(Event::Resize(0, 0)));
                            }
                            VK_A..=VK_Z => {
                                let c = (vk as u8 as char).to_ascii_lowercase();
                                return Ok(Some(key(
                                    Key::Char(c),
                                    KeyModifiers::CONTROL,
                                    repeated,
                                )));
                            }
                            _ => {}
                        }
                    }
                    if !editing && !down(VK_CONTROL) && !down(VK_MENU) {
                        if let Some(c) = shortcut(vk, down(VK_SHIFT)) {
                            return Ok(Some(key(Key::Char(c), plain, repeated)));
                        }
                    }
                    let code = match vk {
                        VK_RETURN => Some(Key::Enter),
                        VK_ESCAPE => Some(Key::Esc),
                        VK_TAB if down(VK_SHIFT) => Some(Key::BackTab),
                        VK_TAB => Some(Key::Tab),
                        VK_BACK => Some(Key::Backspace),
                        VK_DELETE => Some(Key::Delete),
                        VK_HOME => Some(Key::Home),
                        VK_END => Some(Key::End),
                        VK_PRIOR => Some(Key::PageUp),
                        VK_NEXT => Some(Key::PageDown),
                        VK_UP => Some(Key::Up),
                        VK_DOWN => Some(Key::Down),
                        VK_LEFT => Some(Key::Left),
                        VK_RIGHT => Some(Key::Right),
                        VK_F1..=VK_F12 => Some(Key::F((vk - VK_F1 + 1) as u8)),
                        _ => None,
                    };
                    if let Some(k) = code {
                        return Ok(Some(key(k, plain, repeated)));
                    }
                }
                CHARACTER if !editing => continue,
                WM_CHAR | CHARACTER => {
                    if let Some(c) = self.character(m.wParam as u16) {
                        return Ok(Some(key(Key::Char(c), plain, repeated)));
                    }
                    continue;
                }
                _ => {}
            }
            unsafe {
                TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_keep_explicit_shift_actions() {
        assert_eq!(shortcut(VK_Q, false), Some('q'));
        assert_eq!(shortcut(VK_Q, true), Some('q'));
        assert_eq!(shortcut(VK_I, false), Some('i'));
        assert_eq!(shortcut(VK_I, true), Some('I'));
        assert_eq!(shortcut(VK_O, true), Some('O'));
        assert_eq!(shortcut(VK_OEM_2, false), Some('/'));
        assert_eq!(shortcut(VK_OEM_2, true), Some('?'));
        assert_eq!(shortcut(VK_NUMPAD3, false), Some('3'));
    }
}
