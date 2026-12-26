use super::super::icons;
use anyhow::{ensure, Result};
use ratatui::{
    buffer::Cell,
    layout::Size,
    style::{Color, Modifier},
};
use std::{
    mem::zeroed,
    ptr::{null, null_mut},
};
use unicode_width::UnicodeWidthStr;
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{HANDLE, HWND, RECT},
        Graphics::Gdi::*,
    },
};

const TYPEWRITER: &[u8] = include_bytes!("../../../assets/TT2020StyleE-Regular.ttf");
const TILE: usize = 64;
const SCALE: i32 = 4;
const ICONS: &[u8; 54 + TILE * TILE * 4 * icons::ALL.len()] =
    include_bytes!("../../../assets/fluent.bmp");

pub(super) struct PrivateFont(HANDLE);

impl PrivateFont {
    pub fn load() -> Result<Self> {
        let mut count = 0;
        let resource = unsafe {
            AddFontMemResourceEx(
                TYPEWRITER.as_ptr().cast(),
                TYPEWRITER.len() as u32,
                null(),
                &raw mut count,
            )
        };
        ensure!(!resource.is_null() && count > 0, "无法载入 TT2020 Style E");
        Ok(Self(resource))
    }
}

impl Drop for PrivateFont {
    fn drop(&mut self) {
        unsafe {
            RemoveFontMemResourceEx(self.0);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Layout {
    pub width: i32,
    pub height: i32,
    pub cw: i32,
    pub ch: i32,
    pub cols: u16,
    pub rows: u16,
    x: i32,
    y: i32,
}

impl Layout {
    pub fn new(width: i32, height: i32, cw: i32) -> Self {
        let ch = (cw * 25 + 5) / 11;
        let cols = ((width - 2 * cw) / cw).max(1);
        let rows = ((height - cw) / ch).max(1);
        Self {
            width,
            height,
            cw,
            ch,
            cols: cols as u16,
            rows: rows as u16,
            x: (width - cols * cw) / 2,
            y: (height - rows * ch) / 2,
        }
    }

    pub fn size(self) -> Size {
        Size::new(self.cols, self.rows)
    }

    pub fn origin(self, col: u16, row: u16) -> (i32, i32) {
        (
            self.x + i32::from(col) * self.cw,
            self.y + i32::from(row) * self.ch,
        )
    }
}

pub(super) struct Canvas {
    pub dc: HDC,
    pub layout: Layout,
    bitmap: HBITMAP,
    glyph: HDC,
    tile: HBITMAP,
    fonts: [HFONT; 4],
}

pub(super) fn rgb(c: Color, default: u32) -> u32 {
    match c {
        Color::Rgb(r, g, b) => u32::from_le_bytes([r, g, b, 0]),
        _ => default,
    }
}

fn face(dc: HDC) -> String {
    let mut name = [0; 64];
    unsafe {
        GetTextFaceW(dc, name.len() as i32, name.as_mut_ptr());
    }
    String::from_utf16_lossy(&name[..name.iter().position(|x| *x == 0).unwrap_or(name.len())])
}

impl Canvas {
    pub fn new(hwnd: HWND, layout: Layout) -> Result<Self> {
        let px = (layout.cw * 20 * SCALE + 5) / 11;
        let han = (layout.cw * 196 * SCALE + 55) / 110;
        unsafe {
            let screen = GetDC(hwnd);
            ensure!(!screen.is_null(), "无法取得窗口绘图设备");
            let dc = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, layout.width, layout.height);
            let glyph = CreateCompatibleDC(screen);
            let tile = CreateCompatibleBitmap(screen, layout.cw * 2 * SCALE, layout.ch * SCALE);
            ReleaseDC(hwnd, screen);
            let mut canvas = Self {
                dc,
                bitmap,
                glyph,
                tile,
                layout,
                fonts: [null_mut(); 4],
            };
            ensure!(
                !dc.is_null() && !bitmap.is_null() && !glyph.is_null() && !tile.is_null(),
                "无法创建工作台画布"
            );
            SelectObject(dc, bitmap);
            SelectObject(glyph, tile);
            SetTextAlign(glyph, TA_CENTER | TA_BASELINE);
            SetBkMode(glyph, TRANSPARENT as i32);
            SetStretchBltMode(dc, HALFTONE);
            SetBrushOrgEx(dc, 0, 0, null_mut());
            let font = |name, size: i32, weight| {
                CreateFontW(
                    -size,
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET.into(),
                    OUT_TT_PRECIS.into(),
                    0,
                    ANTIALIASED_QUALITY.into(),
                    0,
                    name,
                )
            };
            canvas.fonts = [
                font(w!("TT2020 Style E"), px, 400),
                font(w!("FangSong"), han, 400),
                font(w!("FangSong"), han, 700),
                font(w!("Segoe UI Symbol"), px * 9 / 10, 400),
            ];
            ensure!(
                canvas.fonts.iter().all(|h| !h.is_null()),
                "无法创建工作台字体"
            );
            SelectObject(glyph, canvas.fonts[0]);
            ensure!(face(glyph) == "TT2020 Style E", "打字机字体未载入");
            SelectObject(glyph, canvas.fonts[1]);
            if !matches!(face(glyph).as_str(), "FangSong" | "仿宋") {
                SelectObject(glyph, canvas.fonts[0]);
                for (i, weight) in [(1, 400), (2, 700)] {
                    DeleteObject(canvas.fonts[i]);
                    canvas.fonts[i] = font(w!("SimSun"), px, weight);
                }
            }
            canvas.clear();
            Ok(canvas)
        }
    }

    fn rect(&self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let rc = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        unsafe {
            SetDCBrushColor(self.dc, color);
            FillRect(self.dc, &rc, GetStockObject(DC_BRUSH));
        }
    }

    pub fn clear(&self) {
        self.rect(0, 0, self.layout.width, self.layout.height, 0x140f0b);
    }

    fn edges(&self, bg: u32) {
        let l = self.layout;
        let (x, y) = l.origin(l.cols, l.rows);
        self.rect(0, 0, l.width, l.y, bg);
        self.rect(0, l.y, l.x, y - l.y, bg);
        self.rect(x, l.y, l.width - x, y - l.y, bg);
        self.rect(0, y, l.width, l.height - y, bg);
    }

    fn lines(&self, s: &str, x: i32, y: i32, c: u32) -> bool {
        let (w, h) = (self.layout.cw, self.layout.ch);
        let (u, v) = (x + w / 2, y + h / 2);
        let thick = (w + 5) / 11;
        let t = thick.max(1);
        match s {
            "─" => self.rect(x, v, w, t, c),
            "━" => self.rect(x, v - t, w, t * 3, c),
            "│" => self.rect(u, y, t, h, c),
            "▌" => self.rect(x, y, w / 2, h, c),
            "├" | "└" => {
                self.rect(u, y, t, if s == "├" { h } else { h / 2 + t }, c);
                self.rect(u, v, w - w / 2, t, c);
            }
            "╭" | "╮" | "╰" | "╯" => {
                let down = matches!(s, "╭" | "╮");
                let right = matches!(s, "╭" | "╰");
                let r = (w / 3).max(1);
                let a = if right { u + r } else { u - r };
                let b = if down { v + r } else { v - r };
                self.rect(
                    if right { a } else { x },
                    v,
                    if right { x + w - a } else { a - x + 1 },
                    t,
                    c,
                );
                self.rect(
                    u,
                    if down { b } else { y },
                    t,
                    if down { y + h - b } else { b - y + 1 },
                    c,
                );
                for i in 0..=r {
                    let j = ((r * r - i * i) as f32).sqrt().round() as i32;
                    for (dx, dy) in [(i, j), (j, i)] {
                        self.rect(
                            a + if right { -dx } else { dx },
                            b + if down { -dy } else { dy },
                            t,
                            t,
                            c,
                        );
                    }
                }
            }
            _ => return false,
        }
        true
    }

    // 图集为预乘透明度的 BGRA，先合成背景再缩放。
    fn icon(&self, index: usize, x: i32, y: i32, bg: u32, monochrome: bool) {
        let bytes = TILE * TILE * 4;
        let start = 54 + index * bytes;
        let mut pixels = [0u8; TILE * TILE * 4];
        let [r, g, b, _] = bg.to_le_bytes();
        for (src, dst) in ICONS[start..start + bytes]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(pixels.as_chunks_mut::<4>().0)
        {
            let a = 255 - u16::from(src[3]);
            let grey = (u16::from(src[0]) + u16::from(src[1]) * 2 + u16::from(src[2])) / 4;
            for (k, ch) in [b, g, r].iter().enumerate() {
                let ink = if monochrome { grey } else { u16::from(src[k]) };
                dst[k] = (ink + (u16::from(*ch) * a + 127) / 255).min(255) as u8;
            }
        }
        let l = self.layout;
        let side = l.cw * 2;
        unsafe {
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = TILE as i32;
            info.bmiHeader.biHeight = -(TILE as i32);
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            StretchDIBits(
                self.dc,
                x,
                y + (l.ch - side) / 2,
                side,
                side,
                0,
                0,
                TILE as i32,
                TILE as i32,
                pixels.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    }

    pub fn cell(&self, col: u16, row: u16, cell: &Cell) {
        let s = cell.symbol();
        let l = self.layout;
        let (x, y) = l.origin(col, row);
        let w = l.cw * s.width().max(1) as i32;
        let mut fg = rgb(cell.fg, 0xefe5dc);
        let mut bg = rgb(cell.bg, 0x140f0b);
        if cell.modifier.contains(Modifier::REVERSED) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if col == 0 && row == 1 {
            self.edges(bg);
        }
        self.rect(x, y, w, l.ch, bg);
        if s == " " || self.lines(s, x, y, fg) {
            return;
        }
        if !s.is_ascii() {
            if let Some(i) = icons::ALL.iter().position(|icon| *icon == s) {
                self.icon(i, x, y, bg, cell.fg == Color::Reset);
                return;
            }
        }
        let (id, offset) = if s.is_ascii() {
            (0, 58)
        } else if w > l.cw {
            (
                if cell.modifier.contains(Modifier::BOLD) {
                    2
                } else {
                    1
                },
                65,
            )
        } else {
            (3, 56)
        };
        let mut text = [0u16; 32];
        let mut len = 0;
        for (n, unit) in s.encode_utf16().take(text.len()).enumerate() {
            text[n] = unit;
            len += 1;
        }
        unsafe {
            // 高分辨率单格绘制，防止笔画溢出后残留。
            let width = w * SCALE;
            let height = l.ch * SCALE;
            let baseline = height / 2 + (offset * l.cw * SCALE + 55) / 110;
            let clip = RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            };
            SelectObject(self.glyph, self.fonts[id]);
            SetTextColor(self.glyph, fg);
            SetBkColor(self.glyph, bg);
            ExtTextOutW(
                self.glyph,
                width / 2,
                baseline,
                ETO_OPAQUE | ETO_CLIPPED,
                &clip,
                text.as_ptr(),
                len,
                null(),
            );
            let offsets: &[(i32, i32)] = match id {
                0 => &[(1, 0), (0, 1)],
                1 => &[(-1, 0), (1, 0), (0, -1), (0, 1)],
                2 => &[(0, -1), (0, 1)],
                _ => &[],
            };
            for &(dx, dy) in offsets {
                ExtTextOutW(
                    self.glyph,
                    width / 2 + dx,
                    baseline + dy,
                    ETO_CLIPPED,
                    &clip,
                    text.as_ptr(),
                    len,
                    null(),
                );
            }
            StretchBlt(
                self.dc, x, y, w, l.ch, self.glyph, 0, 0, width, height, SRCCOPY,
            );
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.glyph);
            DeleteObject(self.tile);
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
            for font in self.fonts {
                DeleteObject(font);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_keeps_double_width_icons_in_bounds() {
        for cw in [6, 9, 11, 14, 22, 40] {
            let grid = Layout::new(1366, 720, cw);
            assert!(grid.ch >= 2 * cw);
            let (x, y) = grid.origin(grid.cols, grid.rows);
            assert!(x <= grid.width && y <= grid.height);
            assert_eq!(grid.origin(2, 1).0 - grid.origin(0, 1).0, 2 * cw);
        }
    }

    #[test]
    fn private_font_and_icons_paint_only_their_own_cells() -> Result<()> {
        let _font = PrivateFont::load()?;
        let grid = Layout::new(660, 300, 11);
        let canvas = Canvas::new(null_mut(), grid)?;
        unsafe {
            SelectObject(canvas.glyph, canvas.fonts[0]);
        }
        assert_eq!(face(canvas.glyph), "TT2020 Style E");
        let (x, y) = grid.origin(3, 2);
        let pixels = || {
            (y..y + grid.ch)
                .flat_map(|v| (x - 1..=x + 2 * grid.cw).map(move |u| (u, v)))
                .map(|(u, v)| unsafe { GetPixel(canvas.dc, u, v) })
                .collect::<Vec<_>>()
        };
        let empty = pixels();
        for symbol in ["C", "9", "档", icons::FLASK, icons::GEAR] {
            let mut cell = Cell::default();
            cell.set_symbol(symbol).set_fg(Color::Rgb(220, 229, 239));
            canvas.cell(3, 2, &cell);
            assert_ne!(pixels(), empty);
            canvas.cell(3, 2, &Cell::default());
            canvas.cell(4, 2, &Cell::default());
            assert_eq!(pixels(), empty, "{symbol}");
        }
        Ok(())
    }
}
