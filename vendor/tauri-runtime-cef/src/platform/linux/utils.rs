// Copyright 2019-2024 Tauri Programme within The Commons Conservancy
// SPDX-License-Identifier: Apache-2.0
// SPDX-License-Identifier: MIT

use std::{
  cell::RefCell,
  ffi::CString,
  os::raw::{c_long, c_ulong},
  sync::LazyLock,
};
use x11_dl::xlib;

const NET_WM_STATE_REMOVE: c_long = 0;
const NET_WM_STATE_ADD: c_long = 1;
const NET_ACTIVE_WINDOW_SOURCE_PAGER: c_long = 2;
const CURRENT_TIME: c_long = 0;
const CLIENT_MESSAGE: i32 = 33;
const SUBSTRUCTURE_REDIRECT_MASK: c_long = 1 << 20;
const SUBSTRUCTURE_NOTIFY_MASK: c_long = 1 << 19;

static XLIB: LazyLock<Option<xlib::Xlib>> = LazyLock::new(|| xlib::Xlib::open().ok());

struct Display(*mut xlib::Display);

thread_local! {
  static DISPLAY: RefCell<Option<Display>> = const { RefCell::new(None) };
}

pub(super) fn with_cef_display<R>(
  default: R,
  f: impl FnOnce(&xlib::Xlib, *mut xlib::Display) -> R,
) -> R {
  let Some(xlib) = XLIB.as_ref() else {
    return default;
  };
  let display = cef::get_xdisplay() as *mut xlib::Display;
  if display.is_null() {
    return default;
  }

  let result = f(xlib, display);
  unsafe {
    (xlib.XFlush)(display);
  }
  result
}

pub(super) fn with_x11<R>(default: R, f: impl FnOnce(&xlib::Xlib, *mut xlib::Display) -> R) -> R {
  let Some(xlib) = XLIB.as_ref() else {
    return default;
  };

  DISPLAY.with(|cell| {
    let mut guard = cell.borrow_mut();
    if guard.is_none() {
      let display = unsafe { (xlib.XOpenDisplay)(std::ptr::null()) };
      if display.is_null() {
        return default;
      }
      *guard = Some(Display(display));
    }

    let display = guard.as_ref().unwrap().0;
    let result = f(xlib, display);
    unsafe {
      (xlib.XFlush)(display);
    }
    result
  })
}

pub(super) fn atom(xlib: &xlib::Xlib, display: *mut xlib::Display, name: &str) -> c_ulong {
  let cname = CString::new(name).unwrap();
  unsafe { (xlib.XInternAtom)(display, cname.as_ptr(), 0) }
}

/// Ask the window manager to make `xid` the active window.
///
/// The source indication is `2` ("pager"): EWMH tells window managers to treat
/// those requests as if they came from the user, which is what gets past the
/// focus-stealing prevention that would otherwise turn the request into a
/// taskbar highlight. `1` ("application") would need a valid user input
/// timestamp we do not have when a window is created.
pub(super) fn activate_window(xid: c_ulong) {
  with_x11((), |xlib, display| {
    let net_active_window = atom(xlib, display, "_NET_ACTIVE_WINDOW");

    unsafe {
      (xlib.XRaiseWindow)(display, xid);

      let root = (xlib.XDefaultRootWindow)(display);
      let mut event: xlib::XEvent = std::mem::zeroed();
      event.client_message = xlib::XClientMessageEvent {
        type_: CLIENT_MESSAGE,
        serial: 0,
        send_event: 1,
        display,
        window: xid,
        message_type: net_active_window,
        format: 32,
        data: xlib::ClientMessageData::from([
          NET_ACTIVE_WINDOW_SOURCE_PAGER,
          CURRENT_TIME,
          // No requestor window: the request is about our own window.
          0,
          0,
          0,
        ]),
      };
      (xlib.XSendEvent)(
        display,
        root,
        0,
        SUBSTRUCTURE_REDIRECT_MASK | SUBSTRUCTURE_NOTIFY_MASK,
        &mut event,
      );
    }
  });
}

/// CEF receives clicks on foreign X11 children, so GTK has no current button
/// event to use with GdkToplevel::begin_move/begin_resize. Hand the active CEF
/// pointer grab directly to the window manager using the EWMH protocol.
pub(super) fn start_move_resize(xid: c_ulong, direction: c_long) -> bool {
  with_cef_display(false, |xlib, display| {
    move_resize_on_display(xlib, display, xid, direction)
  })
}

fn move_resize_on_display(
  xlib: &xlib::Xlib,
  display: *mut xlib::Display,
  xid: c_ulong,
  direction: c_long,
) -> bool {
  unsafe {
    let root = (xlib.XDefaultRootWindow)(display);
    let (mut root_return, mut child_return) = (0, 0);
    let (mut root_x, mut root_y, mut win_x, mut win_y) = (0, 0, 0, 0);
    let mut mask = 0;
    if (xlib.XQueryPointer)(
      display,
      root,
      &mut root_return,
      &mut child_return,
      &mut root_x,
      &mut root_y,
      &mut win_x,
      &mut win_y,
      &mut mask,
    ) == 0
      || mask & xlib::Button1Mask == 0
    {
      return false;
    }
    let mut event: xlib::XEvent = std::mem::zeroed();
    event.client_message = xlib::XClientMessageEvent {
      type_: CLIENT_MESSAGE,
      serial: 0,
      send_event: 1,
      display,
      window: xid,
      message_type: atom(xlib, display, "_NET_WM_MOVERESIZE"),
      format: 32,
      data: xlib::ClientMessageData::from([root_x as c_long, root_y as c_long, direction, 1, 1]),
    };
    // Release on the connection that owns the browser's implicit pointer grab.
    (xlib.XUngrabPointer)(display, xlib::CurrentTime);
    (xlib.XSendEvent)(
      display,
      root,
      0,
      SUBSTRUCTURE_REDIRECT_MASK | SUBSTRUCTURE_NOTIFY_MASK,
      &mut event,
    ) != 0
  }
}

pub(super) fn set_wm_state(xid: c_ulong, add: bool, atom1: &str, atom2: Option<&str>) {
  with_x11((), |xlib, display| {
    let wm_state = atom(xlib, display, "_NET_WM_STATE");
    let a1 = atom(xlib, display, atom1);
    let a2 = atom2.map(|name| atom(xlib, display, name)).unwrap_or(0);
    let action = if add {
      NET_WM_STATE_ADD
    } else {
      NET_WM_STATE_REMOVE
    };

    unsafe {
      let root = (xlib.XDefaultRootWindow)(display);
      let mut event: xlib::XEvent = std::mem::zeroed();
      event.client_message = xlib::XClientMessageEvent {
        type_: CLIENT_MESSAGE,
        serial: 0,
        send_event: 1,
        display,
        window: xid,
        message_type: wm_state,
        format: 32,
        data: xlib::ClientMessageData::from([action, a1 as c_long, a2 as c_long, 1, 0]),
      };
      (xlib.XSendEvent)(
        display,
        root,
        0,
        SUBSTRUCTURE_REDIRECT_MASK | SUBSTRUCTURE_NOTIFY_MASK,
        &mut event,
      );
    }
  });
}

#[cfg(test)]
mod move_resize_tests {
  use super::*;

  #[test]
  #[ignore = "requires an isolated Xvfb display and ELO_TEST_X11=1"]
  fn foreign_child_click_hands_its_grab_to_the_window_manager() {
    assert_eq!(std::env::var("ELO_TEST_X11").as_deref(), Ok("1"));
    let xlib = xlib::Xlib::open().unwrap();
    let xtest = x11_dl::xtest::Xf86vmode::open().unwrap();
    unsafe {
      let client = (xlib.XOpenDisplay)(std::ptr::null());
      let manager = (xlib.XOpenDisplay)(std::ptr::null());
      assert!(!client.is_null() && !manager.is_null());
      let root = (xlib.XDefaultRootWindow)(client);
      let target = (xlib.XCreateSimpleWindow)(client, root, 10, 10, 100, 100, 0, 0, 0);
      (xlib.XSelectInput)(
        client,
        target,
        xlib::ButtonPressMask | xlib::ButtonReleaseMask,
      );
      (xlib.XSelectInput)(
        manager,
        root,
        SUBSTRUCTURE_REDIRECT_MASK | SUBSTRUCTURE_NOTIFY_MASK,
      );
      (xlib.XMapWindow)(client, target);
      (xlib.XSync)(client, 0);
      // The fake WM must allow the requested map before generating mouse input.
      (xlib.XMapWindow)(manager, target);
      (xlib.XSync)(manager, 0);
      assert!(
        !move_resize_on_display(&xlib, client, target, 8),
        "no move without a held button"
      );
      (xtest.XTestFakeMotionEvent)(client, -1, 25, 30, 0);
      (xtest.XTestFakeButtonEvent)(client, 1, 1, 0);
      (xlib.XSync)(client, 0);
      assert_eq!(
        (xlib.XGrabPointer)(
          manager,
          root,
          0,
          0,
          xlib::GrabModeAsync,
          xlib::GrabModeAsync,
          0,
          0,
          xlib::CurrentTime
        ),
        xlib::AlreadyGrabbed
      );
      assert!(move_resize_on_display(&xlib, client, target, 8));
      (xlib.XSync)(client, 0);
      assert_eq!(
        (xlib.XGrabPointer)(
          manager,
          root,
          0,
          0,
          xlib::GrabModeAsync,
          xlib::GrabModeAsync,
          0,
          0,
          xlib::CurrentTime
        ),
        xlib::GrabSuccess
      );
      (xlib.XUngrabPointer)(manager, xlib::CurrentTime);
      (xlib.XSync)(manager, 0);
      let mut found = false;
      while (xlib.XPending)(manager) > 0 {
        let mut event: xlib::XEvent = std::mem::zeroed();
        (xlib.XNextEvent)(manager, &mut event);
        if event.get_type() == CLIENT_MESSAGE {
          let message = event.client_message;
          if message.message_type == atom(&xlib, manager, "_NET_WM_MOVERESIZE") {
            assert_eq!(message.window, target);
            assert_eq!(message.data.as_longs(), &[25, 30, 8, 1, 1]);
            found = true;
          }
        }
      }
      assert!(found, "window manager did not receive the move request");
      (xtest.XTestFakeButtonEvent)(client, 1, 0, 0);
      (xlib.XDestroyWindow)(client, target);
      (xlib.XCloseDisplay)(client);
      (xlib.XCloseDisplay)(manager);
    }
  }
}
