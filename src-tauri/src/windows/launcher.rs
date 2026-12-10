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
#[path = "launcher_theme.rs"]
mod style;
use style::{Font, Theme, Widget};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::EnableWindow};
use windows_sys::Win32::{Foundation::*, System::LibraryLoader::*, UI::WindowsAndMessaging::*};
struct State {
    theme: Theme,
    widgets: Vec<Widget>,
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
            // UI calls can re-enter this procedure. Do not retain a mutable State
            // reference across SendMessage, ShowWindow or SetWindowText.
            if message == WM_DPICHANGED && lparam != 0 {
                // Keep all fonts and controls aligned when moving between displays.
                if let Ok(theme) = Theme::new((wparam as u32 & 0xffff).max(96)) {
                    let old = std::mem::replace(&mut (*pointer).theme, theme);
                    let widgets = (*pointer).widgets.clone();
                    for widget in widgets {
                        let [x, y, width, height] =
                            widget.bounds.map(|v| (*pointer).theme.scale(v));
                        SetWindowPos(
                            widget.handle,
                            std::ptr::null_mut(),
                            x,
                            y,
                            width,
                            height,
                            SWP_NOZORDER,
                        );
                        SendMessageW(
                            widget.handle,
                            WM_SETFONT,
                            (*pointer).theme.font(widget.font) as usize,
                            1,
                        );
                    }
                    let suggested = *(lparam as *const RECT);
                    SetWindowPos(
                        window,
                        std::ptr::null_mut(),
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER,
                    );
                    InvalidateRect(window, std::ptr::null(), 1);
                    drop(old);
                }
                return 0;
            }
            if message == WM_PAINT {
                (*pointer).theme.paint(window);
                return 0;
            }
            if message == WM_CTLCOLORSTATIC {
                let dc = wparam as HDC;
                let child = lparam as HWND;
                let card = child == (*pointer).title || child == (*pointer).text;
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(
                    dc,
                    if child == (*pointer).title {
                        style::TEXT
                    } else {
                        style::MUTED
                    },
                );
                return if card {
                    (*pointer).theme.card
                } else {
                    (*pointer).theme.background
                } as LRESULT;
            }
            if message == WM_DRAWITEM && lparam != 0 {
                (*pointer).theme.button(&*(lparam as *const DRAWITEMSTRUCT));
                return 1;
            }
            if message == WM_COMMAND {
                let action = match wparam as u16 {
                    1 if !(*pointer).installing => Some(Action::Retry),
                    2 if !(*pointer).installing => Some(Action::Recover),
                    3 if !(*pointer).installing => Some(Action::Quit),
                    _ => None,
                };
                if let Some(action) = action {
                    let _ = (*pointer).input.send(action);
                }
                return 0;
            }
            if message == WM_CLOSE {
                if !(*pointer).installing {
                    let _ = (*pointer).input.send(Action::Quit);
                }
                return 0;
            }
            if message == WM_TIMER {
                if (*pointer).shutdown.load(Ordering::Relaxed) {
                    DestroyWindow(window);
                    return 0;
                }
                // Coalesce a bounded batch so status bursts cannot starve painting
                // and keyboard input. Installation state is applied before UI calls.
                let mut latest = None;
                let mut disconnected = false;
                for _ in 0..16 {
                    match (*pointer).output.try_recv() {
                        Ok(display) => latest = Some(display),
                        Err(mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                    }
                }
                if let Some(display) = latest {
                    (*pointer).installing = display.installing;
                    ShowWindow(
                        (*pointer).progress,
                        if display.attention { SW_HIDE } else { SW_SHOW },
                    );
                    let mut animate = 0i32;
                    SystemParametersInfoW(
                        SPI_GETCLIENTAREAANIMATION,
                        0,
                        (&mut animate as *mut i32).cast(),
                        0,
                    );
                    let marquee = display.fraction.is_none() && !display.attention && animate != 0;
                    SetWindowLongPtrW(
                        (*pointer).progress,
                        GWL_STYLE,
                        ((GetWindowLongPtrW((*pointer).progress, GWL_STYLE) as u32 & !PBS_MARQUEE)
                            | if marquee { PBS_MARQUEE } else { 0 })
                            as isize,
                    );
                    SendMessageW(
                        (*pointer).progress,
                        PBM_SETMARQUEE,
                        usize::from(marquee),
                        35,
                    );
                    SendMessageW(
                        (*pointer).progress,
                        PBM_SETPOS,
                        (display.fraction.unwrap_or(0.0) * 100.0) as usize,
                        0,
                    );
                    SetWindowTextW(
                        (*pointer).title,
                        crate::windows::security::wide(display.title).as_ptr(),
                    );
                    SetWindowTextW(
                        (*pointer).text,
                        crate::windows::security::wide(display.text).as_ptr(),
                    );
                    EnableWindow((*pointer).quit, (!display.installing) as i32);
                    EnableMenuItem(
                        GetSystemMenu(window, 0),
                        SC_CLOSE,
                        MF_BYCOMMAND
                            | if display.installing {
                                MF_GRAYED
                            } else {
                                MF_ENABLED
                            },
                    );
                    ShowWindow(
                        (*pointer).retry,
                        if display.retry { SW_SHOW } else { SW_HIDE },
                    );
                    ShowWindow(
                        (*pointer).recover,
                        if display.recovery { SW_SHOW } else { SW_HIDE },
                    );
                    InvalidateRect(window, std::ptr::null(), 0);
                }
                if disconnected {
                    DestroyWindow(window);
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
    run_with(move |input, output| crate::windows::prerequisites::worker(runtime, input, output))
}
pub(crate) fn run_with(
    start: impl FnOnce(mpsc::Receiver<Action>, mpsc::Sender<Display>),
) -> Result<()> {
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
    // The packaged bootstrap carries our application icon in this shared resource.
    class.hIcon = unsafe { LoadIconW(class.hInstance, IDI_APPLICATION) };
    ensure!(!class.hIcon.is_null(), "Startup window icon unavailable");
    class.hCursor = unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) };
    ensure!(
        unsafe { RegisterClassW(&class) } != 0,
        "Could not register the startup window"
    );
    let window = unsafe {
        CreateWindowExW(
            0,
            name.as_ptr(),
            crate::windows::security::wide("Elo Talks").as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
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
        ensure!(
            InitCommonControlsEx(&controls) != 0,
            "Startup progress control unavailable"
        );
    }
    let theme = Theme::new(unsafe { GetDpiForWindow(window) }.max(96))?;
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
    let mut bounds = theme.rect([0, 0, 600, 430]);
    ensure!(
        unsafe { AdjustWindowRectExForDpi(&mut bounds, style, 0, 0, theme.dpi) } != 0,
        "Could not size the startup window"
    );
    unsafe {
        SetWindowPos(
            window,
            std::ptr::null_mut(),
            0,
            0,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            SWP_NOMOVE | SWP_NOZORDER,
        );
    }
    unsafe {
        // Explicit icons cover caption, task switching and Windows ghost windows.
        for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            let size = GetSystemMetricsForDpi(metric, theme.dpi);
            let icon = LoadImageW(
                class.hInstance,
                IDI_APPLICATION,
                IMAGE_ICON,
                size,
                size,
                LR_SHARED,
            );
            ensure!(!icon.is_null(), "Startup window icon unavailable");
            SendMessageW(window, WM_SETICON, kind as usize, icon as isize);
        }
        // Older Windows versions may ignore this cosmetic attribute.
        let dark = 1i32;
        windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(
            window,
            20,
            (&dark as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
    }
    let mut widgets = Vec::new();
    let mut make = |class: &str, text: &str, bounds: [i32; 4], id, font| {
        let handle = control(window, class, text, bounds.map(|v| theme.scale(v)), id);
        unsafe {
            SendMessageW(handle, WM_SETFONT, theme.font(font) as usize, 0);
        }
        widgets.push(Widget {
            handle,
            bounds,
            font,
        });
        handle
    };
    let brand = make("STATIC", "Elo Talks", [96, 29, 450, 30], 0, Font::Brand);
    let subtitle = make(
        "STATIC",
        "Your conversations. Your space.",
        [96, 63, 450, 22],
        0,
        Font::Small,
    );
    let title = make(
        "STATIC",
        "Welcome back",
        [48, 132, 500, 42],
        0,
        Font::Heading,
    );
    let text = make(
        "STATIC",
        "Preparing your private space...",
        [48, 187, 500, 88],
        0,
        Font::Body,
    );
    let progress = make(
        "msctls_progress32",
        "Preparing Elo Talks",
        [48, 291, 500, 5],
        0,
        Font::Body,
    );
    let footer = make(
        "STATIC",
        "Updates are verified before Elo Talks opens.",
        [28, 329, 544, 22],
        0,
        Font::Small,
    );
    let retry = make("BUTTON", "Try again", [28, 369, 140, 38], 1, Font::Body);
    let recover = make(
        "BUTTON",
        "Retry vault closure",
        [180, 369, 200, 38],
        2,
        Font::Body,
    );
    let quit = make("BUTTON", "Quit", [462, 369, 110, 38], 3, Font::Body);
    ensure!(
        [brand, subtitle, title, text, progress, footer, retry, recover, quit]
            .iter()
            .all(|handle| !handle.is_null()),
        "Could not create startup controls"
    );
    unsafe {
        for button in [retry, recover, quit] {
            SetWindowLongPtrW(
                button,
                GWL_STYLE,
                (WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32) as isize,
            );
        }
        SetWindowTheme(
            progress,
            crate::windows::security::wide("").as_ptr(),
            crate::windows::security::wide("").as_ptr(),
        );
        SetWindowLongPtrW(
            progress,
            GWL_STYLE,
            (WS_CHILD | WS_VISIBLE | PBS_MARQUEE) as isize,
        );
        SendMessageW(progress, PBM_SETBKCOLOR, 0, style::BACKGROUND as isize);
        SendMessageW(progress, PBM_SETBARCOLOR, 0, style::ACCENT as isize);
    }
    let state = Box::new(State {
        theme,
        widgets,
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
    let event = crate::windows::platform::stop_event(std::process::id())?;
    // Retain the event handle until this native loop exits.
    let _event = event;
    ensure!(
        unsafe { SetTimer(window, 1, 100, None) } != 0,
        "Startup timer unavailable"
    );
    let pointer = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(window, GWLP_USERDATA, pointer as isize);
        ShowWindow(retry, SW_HIDE);
        ShowWindow(recover, SW_HIDE);
        ShowWindow(window, SW_SHOW);
        windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(quit);
    }
    start(receiver, output);
    let mut message: MSG = unsafe { std::mem::zeroed() };
    let result = loop {
        let received = unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) };
        if received == 0 {
            break Ok(());
        }
        if received == -1 {
            break Err(anyhow::anyhow!("Startup window message loop failed"));
        }
        unsafe {
            if IsDialogMessageW(window, &message) == 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    };
    unsafe {
        if IsWindow(window) != 0 {
            SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            DestroyWindow(window);
        }
        UnregisterClassW(name.as_ptr(), class.hInstance);
        drop(Box::from_raw(pointer));
    }
    result
}
