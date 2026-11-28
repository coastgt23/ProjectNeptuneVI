//! The "Preparing shaders" window shown before the title starts while the
//! pipelines earlier runs drew with are made ahead (`victory warm --used`, run
//! by the app at start): a bar, the count and the time left; Esc skips the rest.

use std::time::Instant;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const VK_ESCAPE: usize = 0x1B;
const TIMER: usize = 1;
const W: i32 = 560;
const H: i32 = 170;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// What the window shows, refreshed by the timer.
struct Shown {
    progress: Box<dyn Fn() -> (usize, usize)>,
    finished: Box<dyn Fn() -> bool>,
    began: Instant,
    skipped: bool,
}

static mut SHOWN: Option<Shown> = None;

/// Time left from what was made so far, as "about N min" (or "a moment").
pub fn time_left(done: usize, all: usize, seconds: f64) -> String {
    if done == 0 || all <= done {
        return "estimating".into();
    }
    let left = seconds / done as f64 * (all - done) as f64;
    if left < 60.0 { "under a minute".into() } else { format!("about {:.0} min", (left / 60.0).ceil()) }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the window's thread alone touches SHOWN while it is shown.
    let shown = unsafe { (*std::ptr::addr_of_mut!(SHOWN)).as_mut() };
    match (msg, shown) {
        (WM_TIMER, Some(s)) => {
            if (s.finished)() {
                // SAFETY: our own window.
                unsafe { DestroyWindow(hwnd) };
            } else {
                // SAFETY: our own window.
                unsafe { InvalidateRect(hwnd, std::ptr::null(), 1) };
            }
            0
        }
        (WM_KEYDOWN, Some(s)) if wparam == VK_ESCAPE => {
            s.skipped = true;
            // SAFETY: our own window.
            unsafe { DestroyWindow(hwnd) };
            0
        }
        (WM_PAINT, Some(s)) => {
            let (done, all) = (s.progress)();
            // SAFETY: plain GDI drawing on our own window's paint DC.
            unsafe {
                let mut ps = std::mem::zeroed::<PAINTSTRUCT>();
                let dc = BeginPaint(hwnd, &mut ps);
                let bg = CreateSolidBrush(0x00_1a_14_12);
                let mut all_r = RECT { left: 0, top: 0, right: W, bottom: H };
                FillRect(dc, &all_r, bg);
                DeleteObject(bg);
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, 0x00_ff_ff_ff);
                let mut line = |text: &str, top: i32| {
                    let mut r = RECT { left: 24, top, right: W - 24, bottom: top + 24 };
                    let t: Vec<u16> = text.encode_utf16().collect();
                    DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut r, DT_LEFT | DT_SINGLELINE);
                };
                line("Neptune 1.0  \u{b7}  Preparing shaders", 20);
                line(
                    &format!(
                        "{done} / {all}  \u{b7}  {}",
                        time_left(done, all, s.began.elapsed().as_secs_f64())
                    ),
                    52,
                );
                let frame = CreateSolidBrush(0x00_40_38_34);
                let bar = RECT { left: 24, top: 90, right: W - 24, bottom: 106 };
                FillRect(dc, &bar, frame);
                DeleteObject(frame);
                let fill_w = if all == 0 { 0 } else { ((W - 48) as usize * done / all) as i32 };
                let fill = CreateSolidBrush(0x00_f0_a0_30);
                let filled = RECT { left: 24, top: 90, right: 24 + fill_w, bottom: 106 };
                FillRect(dc, &filled, fill);
                DeleteObject(fill);
                SetTextColor(dc, 0x00_a0_a0_a0);
                line("Built once per build; the game starts by itself.  Esc: skip", 122);
                all_r.top = 0;
                EndPaint(hwnd, &ps);
            }
            0
        }
        (WM_DESTROY, _) => {
            // SAFETY: a plain call on this thread.
            unsafe { PostQuitMessage(0) };
            0
        }
        // SAFETY: the default handling.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Shows the window until `finished` says so or Esc is pressed; true if skipped.
pub fn show(progress: impl Fn() -> (usize, usize) + 'static, finished: impl Fn() -> bool + 'static) -> bool {
    // SAFETY: set before the window exists and read by its procedure on this thread.
    unsafe {
        *std::ptr::addr_of_mut!(SHOWN) =
            Some(Shown { progress: Box::new(progress), finished: Box::new(finished), began: Instant::now(), skipped: false });
    }
    let class = wide("NeptunePreparing");
    let title = wide("Neptune 1.0 - Preparing shaders");
    // SAFETY: plain window creation and a message loop on this thread.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_VISIBLE | WS_BORDER,
            (sw - W) / 2,
            (sh - H) / 2,
            W,
            H,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return false;
        }
        SetForegroundWindow(hwnd);
        SetTimer(hwnd, TIMER, 250, None);
        let mut msg = std::mem::zeroed::<MSG>();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let skipped = (*std::ptr::addr_of!(SHOWN)).as_ref().is_some_and(|s| s.skipped);
        *std::ptr::addr_of_mut!(SHOWN) = None;
        skipped
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn time_left_reads_as_minutes() {
        assert_eq!(super::time_left(0, 100, 10.0), "estimating");
        assert_eq!(super::time_left(1000, 3475, 212.0), "about 9 min");
        assert_eq!(super::time_left(99, 100, 10.0), "under a minute");
    }
}
