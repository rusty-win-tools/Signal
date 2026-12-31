use crate::monitor::Watch;
use std::{
    io,
    ptr::null_mut,
    sync::{Mutex, Weak, mpsc},
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::HWND,
    System::Threading::GetCurrentThreadId,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub fn valid_window(hwnd: isize, host: u32) -> bool {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd as HWND, &mut pid) != 0 && host != 0 && pid == host }
}

pub fn activate(hwnd: isize) {
    unsafe {
        if IsIconic(hwnd as HWND) != 0 {
            ShowWindowAsync(hwnd as HWND, SW_RESTORE);
        }
        SetForegroundWindow(hwnd as HWND);
    }
}

pub struct PauseKey {
    id: u32,
    worker: Option<JoinHandle<()>>,
}

impl PauseKey {
    pub fn register(hwnd: isize, watch: Weak<Mutex<Watch>>) -> io::Result<Self> {
        let (start, ready) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("Pause Signal".into())
            .spawn(move || unsafe {
                if RegisterHotKey(
                    null_mut(),
                    1,
                    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                    b'P' as u32,
                ) == 0
                {
                    let _ = start.send(Err(io::Error::last_os_error()));
                    return;
                }
                let mut msg = MSG::default();
                PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
                if start.send(Ok(GetCurrentThreadId())).is_ok() {
                    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                        if msg.message == WM_HOTKEY && msg.wParam == 1 {
                            if let Some(watch) = watch.upgrade()
                                && let Ok(watch) = watch.lock()
                            {
                                watch.stop();
                                activate(hwnd);
                            }
                            break;
                        }
                    }
                }
                UnregisterHotKey(null_mut(), 1);
            })?;
        let id = ready.recv().map_err(io::Error::other)??;
        Ok(Self {
            id,
            worker: Some(worker),
        })
    }
}

impl Drop for PauseKey {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            if !worker.is_finished() {
                unsafe { PostThreadMessageW(self.id, WM_QUIT, 0, 0) };
            }
            let _ = worker.join();
        }
    }
}
