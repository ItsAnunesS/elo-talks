//! Native startup window. No webviews, account profiles or credentials are opened here.
use crate::launcher_state::{Action, Display};
use anyhow::{ensure, Result};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
};
use windows_sys::Win32::UI::{Controls::*, Input::KeyboardAndMouse::EnableWindow};
use windows_sys::Win32::{Foundation::*, System::LibraryLoader::*, UI::WindowsAndMessaging::*};
struct State {
    input: mpsc::Sender<Action>,
    output: mpsc::Receiver<Display>,
    title: HWND,
    text: HWND,
    retry: HWND,
    recover: HWND,
    quit: HWND,
    progress: HWND,
    installing: bool,
    shutdown: Arc<AtomicBool>,
}
unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let pointer = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut State;
        if !pointer.is_null() {
            let state = &mut *pointer;
            if message == WM_COMMAND {
                let action = match wparam as u16 {
                    1 => Some(Action::Retry),
                    2 => Some(Action::Recover),
                    3 if !state.installing => Some(Action::Quit),
                    _ => None,
                };
                if let Some(action) = action {
                    let _ = state.input.send(action);
                }
                return 0;
            }
            if message == WM_CLOSE {
                if !state.installing {
                    let _ = state.input.send(Action::Quit);
                }
                return 0;
            }
            if message == WM_TIMER {
                if state.shutdown.load(Ordering::Relaxed) {
                    DestroyWindow(window);
                    return 0;
                }
                loop {
                    match state.output.try_recv() {
                        Ok(display) => {
                            state.installing = display.installing;
                            ShowWindow(
                                state.progress,
                                if display.attention { SW_HIDE } else { SW_SHOW },
                            );
                            SendMessageW(
                                state.progress,
                                PBM_SETPOS,
                                (display.fraction.unwrap_or(0.0) * 100.0) as usize,
                                0,
                            );
                            SetWindowTextW(
                                state.title,
                                crate::windows::security::wide(display.title).as_ptr(),
                            );
                            SetWindowTextW(
                                state.text,
                                crate::windows::security::wide(display.text).as_ptr(),
                            );
                            EnableWindow(state.quit, (!display.installing) as i32);
                            ShowWindow(state.retry, if display.retry { SW_SHOW } else { SW_HIDE });
                            ShowWindow(
                                state.recover,
                                if display.recovery { SW_SHOW } else { SW_HIDE },
                            );
                        }
                        Err(mpsc::TryRecvError::Disconnected) => {
                            DestroyWindow(window);
                            break;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                    }
                }
                return 0;
            }
        }
        if message == WM_DESTROY {
            PostQuitMessage(0);
            return 0;
        }
        DefWindowProcW(window, message, wparam, lparam)
    }
}
fn control(window: HWND, class: &str, title: &str, bounds: [i32; 4], id: usize) -> HWND {
    let [x, y, width, height] = bounds;
    unsafe {
        CreateWindowExW(
            0,
            crate::windows::security::wide(class).as_ptr(),
            crate::windows::security::wide(title).as_ptr(),
            WS_CHILD | WS_VISIBLE | if id > 0 { WS_TABSTOP } else { 0 },
            x,
            y,
            width,
            height,
            window,
            id as HMENU,
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        )
    }
}
pub fn run(runtime: PathBuf) -> Result<()> {
    crate::desktop_identity::prepare();
    let (input, receiver) = mpsc::channel();
    let (output, updates) = mpsc::channel();
    let shutdown = Arc::new(AtomicBool::new(false));
    crate::windows::platform::monitor_shutdown(shutdown.clone())?;
    let name = crate::windows::security::wide(format!("EloTalksLauncher{}", std::process::id()));
    let mut class: WNDCLASSW = unsafe { std::mem::zeroed() };
    class.lpszClassName = name.as_ptr();
    class.lpfnWndProc = Some(procedure);
    class.hInstance = unsafe { GetModuleHandleW(std::ptr::null()) };
    class.hbrBackground = (windows_sys::Win32::Graphics::Gdi::COLOR_WINDOW + 1) as _;
    ensure!(
        unsafe { RegisterClassW(&class) } != 0,
        "Could not register the startup window"
    );
    let window = unsafe {
        CreateWindowExW(
            0,
            name.as_ptr(),
            crate::windows::security::wide("Elo Talks").as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            600,
            400,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            class.hInstance,
            std::ptr::null(),
        )
    };
    ensure!(!window.is_null(), "Could not create the startup window");
    unsafe {
        let controls = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS,
        };
        InitCommonControlsEx(&controls);
    }
    let progress = control(window, "msctls_progress32", "", [36, 245, 504, 12], 0);
    let title = control(window, "STATIC", "Welcome back", [36, 36, 520, 48], 0);
    let text = control(
        window,
        "STATIC",
        "Preparing your private space...",
        [36, 100, 520, 150],
        0,
    );
    let retry = control(window, "BUTTON", "Try again", [36, 280, 130, 36], 1);
    let recover = control(
        window,
        "BUTTON",
        "Retry vault closure",
        [180, 280, 170, 36],
        2,
    );
    let quit = control(window, "BUTTON", "Quit", [430, 280, 110, 36], 3);
    ensure!(
        [title, text, retry, recover, quit]
            .iter()
            .all(|h| !h.is_null()),
        "Could not create startup controls"
    );
    let state = Box::new(State {
        input,
        output: updates,
        title,
        text,
        retry,
        recover,
        quit,
        progress,
        installing: false,
        shutdown,
    });
    let pointer = Box::into_raw(state);
    let event = crate::windows::platform::stop_event(std::process::id())?;
    // Retain the event handle until this native loop exits.
    let _event = event;
    unsafe {
        SetWindowLongPtrW(window, GWLP_USERDATA, pointer as isize);
        ShowWindow(retry, SW_HIDE);
        ShowWindow(recover, SW_HIDE);
        SetTimer(window, 1, 100, None);
        ShowWindow(window, SW_SHOW);
    }
    crate::launcher_state::worker(runtime, receiver, output);
    let mut message: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            if IsDialogMessageW(window, &message) == 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    unsafe {
        drop(Box::from_raw(pointer));
    }
    Ok(())
}
