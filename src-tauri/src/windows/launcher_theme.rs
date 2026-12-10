//! Native startup styling, independent of CEF and account data.
use crate::windows::security::wide;
use anyhow::{ensure, Result};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
pub const BACKGROUND: u32 = 0x00161414;
pub const CARD: u32 = 0x00231e1e;
pub const TEXT: u32 = 0x00f5eff1;
pub const MUTED: u32 = 0x00b4a6aa;
pub const ACCENT: u32 = 0x00f5b3c2;
#[derive(Clone, Copy)]
pub enum Font {
    Body,
    Heading,
    Brand,
    Small,
}
#[derive(Clone, Copy)]
pub struct Widget {
    pub handle: HWND,
    pub bounds: [i32; 4],
    pub font: Font,
}
pub struct Theme {
    pub background: HBRUSH,
    pub card: HBRUSH,
    pub accent: HBRUSH,
    pub body: HFONT,
    pub heading: HFONT,
    pub brand: HFONT,
    pub small: HFONT,
    pub dpi: u32,
}
impl Theme {
    pub fn new(dpi: u32) -> Result<Self> {
        let font = |size: i32, weight: i32| unsafe {
            CreateFontW(
                -(size * dpi as i32 / 96),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                wide("Segoe UI").as_ptr(),
            )
        };
        let theme = unsafe {
            Self {
                background: CreateSolidBrush(BACKGROUND),
                card: CreateSolidBrush(CARD),
                accent: CreateSolidBrush(ACCENT),
                body: font(14, 400),
                heading: font(25, 600),
                brand: font(21, 600),
                small: font(12, 400),
                dpi,
            }
        };
        ensure!(
            [
                theme.background,
                theme.card,
                theme.accent,
                theme.body,
                theme.heading,
                theme.brand,
                theme.small
            ]
            .iter()
            .all(|handle| !handle.is_null()),
            "Startup window styling unavailable"
        );
        Ok(theme)
    }
    pub fn font(&self, font: Font) -> HFONT {
        match font {
            Font::Body => self.body,
            Font::Heading => self.heading,
            Font::Brand => self.brand,
            Font::Small => self.small,
        }
    }
    pub fn scale(&self, value: i32) -> i32 {
        value * self.dpi as i32 / 96
    }
    pub fn rect(&self, bounds: [i32; 4]) -> RECT {
        let [left, top, right, bottom] = bounds.map(|value| self.scale(value));
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }
    pub fn paint(&self, window: HWND) {
        unsafe {
            let mut paint: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(window, &mut paint);
            let mut client = RECT::default();
            GetClientRect(window, &mut client);
            FillRect(dc, &client, self.background);
            FillRect(dc, &self.rect([28, 110, 572, 320]), self.card);
            DrawIconEx(
                dc,
                self.scale(32),
                self.scale(30),
                LoadImageW(
                    GetWindowLongPtrW(window, GWLP_HINSTANCE) as _,
                    IDI_APPLICATION,
                    IMAGE_ICON,
                    self.scale(48),
                    self.scale(48),
                    LR_SHARED,
                ) as _,
                self.scale(48),
                self.scale(48),
                0,
                std::ptr::null_mut(),
                DI_NORMAL,
            );
            EndPaint(window, &paint);
        }
    }
    pub fn button(&self, item: &windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT) {
        unsafe {
            use windows_sys::Win32::UI::Controls::*;
            let disabled = item.itemState & ODS_DISABLED != 0;
            let primary = item.CtlID == 1 || item.CtlID == 2;
            FillRect(
                item.hDC,
                &item.rcItem,
                if primary && !disabled {
                    self.accent
                } else {
                    self.card
                },
            );
            SetBkMode(item.hDC, TRANSPARENT as i32);
            SetTextColor(
                item.hDC,
                if disabled {
                    MUTED
                } else if primary {
                    BACKGROUND
                } else {
                    TEXT
                },
            );
            let previous = SelectObject(item.hDC, self.body);
            let mut text = [0u16; 128];
            let length = GetWindowTextW(item.hwndItem, text.as_mut_ptr(), text.len() as i32);
            let mut bounds = item.rcItem;
            if item.itemState & ODS_SELECTED != 0 {
                OffsetRect(&mut bounds, 1, 1);
            }
            DrawTextW(
                item.hDC,
                text.as_ptr(),
                length,
                &mut bounds,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            if item.itemState & ODS_FOCUS != 0 {
                InflateRect(&mut bounds, -4, -4);
                DrawFocusRect(item.hDC, &bounds);
            }
            SelectObject(item.hDC, previous);
        }
    }
}
impl Drop for Theme {
    fn drop(&mut self) {
        for object in [
            self.background,
            self.card,
            self.accent,
            self.body,
            self.heading,
            self.brand,
            self.small,
        ] {
            unsafe {
                DeleteObject(object);
            }
        }
    }
}
