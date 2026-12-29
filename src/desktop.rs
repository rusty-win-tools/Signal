use anyhow::{Context, Result, ensure};
use image::RgbImage;
use std::{
    io,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT, SYSTEMTIME},
    Graphics::Gdi::*,
    System::{
        Diagnostics::Debug::MessageBeep, LibraryLoader::GetModuleHandleW,
        SystemInformation::GetLocalTime,
    },
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Bounds {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Bounds {
    fn between(a: POINT, b: POINT) -> Self {
        Self {
            left: a.x.min(b.x),
            top: a.y.min(b.y),
            right: a.x.max(b.x),
            bottom: a.y.max(b.y),
        }
    }

    fn relative_to(self, x: i32, y: i32) -> RECT {
        RECT {
            left: self.left - x,
            top: self.top - y,
            right: self.right - x,
            bottom: self.bottom - y,
        }
    }

    fn intersects(&self, r: &RECT) -> bool {
        self.right > r.left && self.left < r.right && self.bottom > r.top && self.top < r.bottom
    }

    fn on_one_display(self) -> Result<Self> {
        unsafe {
            let monitor = MonitorFromRect(&self.relative_to(0, 0), MONITOR_DEFAULTTONULL);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            ensure!(
                !monitor.is_null() && GetMonitorInfoW(monitor, &mut info) != 0,
                "Display no longer available. Pick a new region."
            );
            let r = info.rcMonitor;
            ensure!(
                self.left >= r.left
                    && self.right <= r.right
                    && self.top >= r.top
                    && self.bottom <= r.bottom,
                "Keep the entire selection on one display."
            );
            Ok(Self {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            })
        }
    }
}

#[derive(Clone, Copy)]
pub struct Region {
    area: Bounds,
    display: Bounds,
}

impl Region {
    fn selected(area: Bounds) -> Result<Self> {
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        ensure!(
            width >= 4 && height >= 4,
            "Drag a rectangle at least 4 × 4 pixels."
        );
        ensure!(
            i64::from(width) * i64::from(height) <= 16_000_000,
            "Pick a smaller area (up to 16 megapixels)."
        );
        Ok(Self {
            area,
            display: area.on_one_display()?,
        })
    }

    pub fn label(self) -> String {
        let r = self.area;
        format!(
            "{} × {} px   at  {}, {}",
            r.right - r.left,
            r.bottom - r.top,
            r.left,
            r.top
        )
    }

    pub fn covered(self, hwnd: isize) -> bool {
        let hwnd = hwnd as HWND;
        unsafe {
            let mut rect = RECT::default();
            IsWindowVisible(hwnd) != 0
                && IsIconic(hwnd) == 0
                && GetWindowRect(hwnd, &mut rect) != 0
                && self.area.intersects(&rect)
        }
    }

    pub fn capture(self) -> Result<RgbImage> {
        ensure!(
            self.area.on_one_display()? == self.display,
            "Display layout changed. Pick a new region."
        );
        let capture = Capture {
            screen: unsafe { GetDC(null_mut()) },
            ..Default::default()
        };
        ensure!(
            !capture.screen.is_null(),
            "Windows denied access to this desktop"
        );
        let source = capture.screen;
        capture.read(source, self.area)
    }
}

impl Capture {
    fn read(mut self, source: HDC, r: Bounds) -> Result<RgbImage> {
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        };
        unsafe {
            self.memory = CreateCompatibleDC(source);
            ensure!(!self.memory.is_null(), "Cannot create the capture surface");
            let mut bits = null_mut();
            let info = BITMAPINFO {
                bmiHeader: header,
                ..Default::default()
            };
            self.bitmap = CreateDIBSection(source, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            ensure!(
                !self.bitmap.is_null() && !bits.is_null(),
                "Cannot allocate selected region"
            );
            self.original = SelectObject(self.memory, self.bitmap);
            ensure!(!self.original.is_null(), "Cannot select capture surface");
            // The source coordinates and the destination bitmap both cover only the approved rectangle.
            if BitBlt(
                self.memory,
                0,
                0,
                width,
                height,
                source,
                r.left,
                r.top,
                SRCCOPY | CAPTUREBLT,
            ) == 0
            {
                return Err(io::Error::last_os_error())
                    .context("Cannot read this region. Unlock the desktop or pick another area");
            }
            ensure!(GdiFlush() != 0, "Windows could not complete this capture");
            let data =
                std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), (width * height) as usize);
            let mut image = RgbImage::new(width as u32, height as u32);
            for (pixel, bgra) in image.as_mut().as_chunks_mut::<3>().0.iter_mut().zip(data) {
                *pixel = [bgra[2], bgra[1], bgra[0]];
            }
            Ok(image)
        }
    }
}

#[derive(Default)]
struct Capture {
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    original: HGDIOBJ,
}

impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            if !self.original.is_null() {
                SelectObject(self.memory, self.original);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
            if !self.memory.is_null() {
                DeleteDC(self.memory);
            }
            if !self.screen.is_null() {
                ReleaseDC(null_mut(), self.screen);
            }
        }
    }
}

pub fn use_physical_pixels() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn minimize(hwnd: isize) {
    unsafe {
        ShowWindowAsync(hwnd as HWND, SW_MINIMIZE);
    }
}

pub fn pick(hwnd: isize) -> Result<Option<Region>> {
    use_physical_pixels();
    minimize(hwnd);
    std::thread::sleep(Duration::from_millis(230));
    unsafe {
        let instance = GetModuleHandleW(null());
        let class_name = windows_sys::core::w!("RustySignalRegion");
        let class = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_CROSS),
            lpszClassName: class_name,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(io::Error::last_os_error()).context("Cannot register region picker");
        }
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let window = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class_name,
            windows_sys::core::w!("Drag a region • Esc to cancel"),
            WS_POPUP,
            x,
            y,
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        let result = if window.is_null() {
            Err(io::Error::last_os_error()).context("Cannot open the region picker")
        } else {
            let result = drag(window, x, y);
            ReleaseCapture();
            KillTimer(window, 1);
            DestroyWindow(window);
            result
        };
        UnregisterClassW(class_name, instance);
        result
    }
}

// The layered picker only draws a tint and a transparent hole. No screen pixels are
// read here; choosing coordinates is separate from consent to capture them.
fn drag(window: HWND, x: i32, y: i32) -> Result<Option<Region>> {
    let start_time = Instant::now();
    let mut origin = None;
    let mut mouse = POINT::default();
    unsafe {
        ensure!(
            SetLayeredWindowAttributes(window, 0x00ff00ff, 112, LWA_ALPHA | LWA_COLORKEY) != 0,
            "The desktop does not support a transparent region picker"
        );
        ensure!(
            SetTimer(window, 1, 250, None) != 0,
            "Cannot start picker timeout"
        );
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
        InvalidateRect(window, null(), 0);
        let mut msg = MSG::default();
        while IsWindow(window) != 0 {
            match GetMessageW(&mut msg, null_mut(), 0, 0) {
                -1 => return Err(io::Error::last_os_error()).context("Region picker failed"),
                0 => break,
                _ => {}
            }
            match msg.message {
                WM_RBUTTONDOWN | WM_CLOSE | WM_DISPLAYCHANGE => break,
                WM_KEYDOWN if msg.wParam == VK_ESCAPE as usize => break,
                WM_TIMER
                    if start_time.elapsed() >= Duration::from_secs(90)
                        || GetForegroundWindow() != window =>
                {
                    break;
                }
                WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP => {
                    mouse = msg.pt;
                    if msg.message == WM_LBUTTONDOWN {
                        SetCapture(window);
                        origin = Some(mouse);
                    }
                    if let Some(start) = origin {
                        if msg.message == WM_LBUTTONUP {
                            return Region::selected(Bounds::between(start, mouse)).map(Some);
                        }
                        InvalidateRect(window, null(), 0);
                    }
                }
                WM_PAINT => {
                    let mut paint = PAINTSTRUCT::default();
                    let dc = BeginPaint(window, &mut paint);
                    FillRect(dc, &paint.rcPaint, GetStockObject(BLACK_BRUSH));
                    if let Some(start) = origin {
                        let rect = Bounds::between(start, mouse).relative_to(x, y);
                        SetDCBrushColor(dc, 0x00ff00ff);
                        FillRect(dc, &rect, GetStockObject(DC_BRUSH));
                        FrameRect(dc, &rect, GetStockObject(WHITE_BRUSH));
                    } else {
                        let text: Vec<_> = "Rusty Signal    •    Drag to select a region    •    Esc or right-click to cancel".encode_utf16().collect();
                        SetBkMode(dc, TRANSPARENT as i32);
                        SetTextColor(dc, 0x00ffffff);
                        TextOutW(dc, 32 - x, 32 - y, text.as_ptr(), text.len() as i32);
                    }
                    EndPaint(window, &paint);
                }
                _ => {
                    DispatchMessageW(&msg);
                }
            }
        }
    }
    Ok(None)
}

pub fn clock() -> String {
    let mut time = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut time) };
    format!("{:02}:{:02}:{:02}", time.wHour, time.wMinute, time.wSecond)
}

fn copy_wide(field: &mut [u16], text: &str) {
    field.fill(0);
    let limit = field.len() - 1;
    for (dst, src) in field[..limit].iter_mut().zip(text.encode_utf16()) {
        *dst = src;
    }
}

pub struct Alerts {
    data: NOTIFYICONDATAW,
    added: bool,
}

impl Alerts {
    pub fn new(hwnd: isize) -> Self {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd as HWND,
            uID: 1,
            uFlags: NIF_ICON | NIF_TIP,
            hIcon: unsafe { LoadIconW(null_mut(), IDI_INFORMATION) },
            ..Default::default()
        };
        copy_wide(&mut data.szTip, "Rusty Signal • Watching a screen region");
        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &data) != 0 };
        Self { data, added }
    }

    pub fn fire(&mut self, summary: &str, sound: bool) -> bool {
        self.data.uFlags = NIF_INFO;
        self.data.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND;
        copy_wide(&mut self.data.szInfoTitle, "Rusty Signal");
        copy_wide(&mut self.data.szInfo, summary);
        unsafe {
            let shown = self.added && Shell_NotifyIconW(NIM_MODIFY, &self.data) != 0;
            if sound {
                MessageBeep(MB_OK);
            }
            FlashWindowEx(&FLASHWINFO {
                cbSize: size_of::<FLASHWINFO>() as u32,
                hwnd: self.data.hWnd,
                dwFlags: FLASHW_TRAY,
                uCount: 5,
                dwTimeout: 0,
            });
            shown
        }
    }
}

impl Drop for Alerts {
    fn drop(&mut self) {
        if self.added {
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &self.data);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crops_only_the_requested_pixels_from_a_synthetic_memory_dc() -> Result<()> {
        unsafe {
            let mut source = Capture {
                memory: CreateCompatibleDC(null_mut()),
                ..Default::default()
            };
            let mut bits = null_mut();
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: 12,
                    biHeight: -8,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            source.bitmap = CreateDIBSection(
                source.memory,
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                null_mut(),
                0,
            );
            assert!(!source.bitmap.is_null() && !bits.is_null());
            let pixels = std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), 12 * 8);
            for (i, pixel) in pixels.iter_mut().enumerate() {
                *pixel = [200, (i / 12) as u8, (i % 12) as u8, 255];
            }
            source.original = SelectObject(source.memory, source.bitmap);
            let crop = Capture::default().read(
                source.memory,
                Bounds {
                    left: 5,
                    top: 2,
                    right: 9,
                    bottom: 7,
                },
            )?;
            assert_eq!(crop.dimensions(), (4, 5));
            assert_eq!(crop[(0, 0)].0, [5, 2, 200]);
            assert_eq!(crop[(3, 4)].0, [8, 6, 200]);
        }
        Ok(())
    }

    #[test]
    fn reverse_drag_on_left_monitor_normalizes_physical_coordinates() {
        let rect = Bounds::between(POINT { x: -10, y: 230 }, POINT { x: -140, y: 50 });
        assert_eq!(
            rect,
            Bounds {
                left: -140,
                top: 50,
                right: -10,
                bottom: 230
            }
        );
        let relative = rect.relative_to(-1920, -100);
        assert_eq!((relative.left, relative.top), (1780, 150));
        assert!(!rect.intersects(&RECT {
            left: -10,
            top: 80,
            right: 25,
            bottom: 400
        }));
    }
}
