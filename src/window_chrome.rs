use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::Cell, rc::Rc};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{
        Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetClientRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTLEFT, HTMAXBUTTON,
            HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed, WM_CANCELMODE, WM_NCDESTROY,
            WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE,
            WM_NCMOUSEMOVE,
        },
    },
};

pub(crate) const HEIGHT: f32 = 34.0;
pub(crate) const BUTTON_WIDTH: f32 = 44.0;
pub(crate) const INSET: f32 = 5.0;

pub(crate) struct WindowChrome {
    ctx: egui::Context,
    scale: Cell<f32>,
    maximize_hovered: Cell<bool>,
    maximize_pressed: Cell<bool>,
}

impl WindowChrome {
    pub(crate) fn attach(cc: &eframe::CreationContext<'_>) -> Option<Rc<Self>> {
        let RawWindowHandle::Win32(window) = cc.window_handle().ok()?.as_raw() else {
            return None;
        };
        let state = Rc::new(Self {
            ctx: cc.egui_ctx.clone(),
            scale: Cell::new(cc.egui_ctx.pixels_per_point()),
            maximize_hovered: Cell::new(false),
            maximize_pressed: Cell::new(false),
        });
        let callback_state = Rc::into_raw(state.clone());
        // The GUI thread owns the window. The subclass keeps one Rc until WM_NCDESTROY.
        if unsafe {
            SetWindowSubclass(
                window.hwnd.get() as HWND,
                Some(window_proc),
                0,
                callback_state as usize,
            )
        } == 0
        {
            unsafe { drop(Rc::from_raw(callback_state)) };
            return None;
        }
        Some(state)
    }

    pub(crate) fn maximize_state(&self) -> (bool, bool) {
        self.scale.set(self.ctx.pixels_per_point());
        (self.maximize_hovered.get(), self.maximize_pressed.get())
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let pointer = data as *const WindowChrome;
    if message == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(window_proc), id);
            drop(Rc::from_raw(pointer));
            return DefSubclassProc(hwnd, message, wparam, lparam);
        }
    }

    let state = unsafe { &*pointer };
    match message {
        WM_NCHITTEST => {
            let mut point = POINT {
                x: lparam as i16 as i32,
                y: (lparam >> 16) as i16 as i32,
            };
            let mut bounds = RECT::default();
            if unsafe {
                ScreenToClient(hwnd, &mut point) != 0 && GetClientRect(hwnd, &mut bounds) != 0
            } {
                let scale = state.scale.get();
                if let Some(hit) = hit_test(
                    (bounds.right - bounds.left) as f32 / scale,
                    (bounds.bottom - bounds.top) as f32 / scale,
                    point.x as f32 / scale,
                    point.y as f32 / scale,
                    unsafe { IsZoomed(hwnd) } != 0,
                ) {
                    return hit as LRESULT;
                }
            }
        }
        WM_NCMOUSEMOVE | WM_NCMOUSELEAVE => {
            let hovered = message == WM_NCMOUSEMOVE && wparam == HTMAXBUTTON as usize;
            if !hovered && state.maximize_pressed.replace(false) {
                state.ctx.request_repaint();
            }
            if state.maximize_hovered.replace(hovered) != hovered {
                if hovered {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_NONCLIENT | TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe { TrackMouseEvent(&mut track) };
                }
                state.ctx.request_repaint();
            }
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wparam == HTMAXBUTTON as usize => {
            state.maximize_pressed.set(true);
            state.ctx.request_repaint();
            return 0;
        }
        WM_NCLBUTTONUP if state.maximize_pressed.replace(false) => {
            state.ctx.request_repaint();
            if wparam == HTMAXBUTTON as usize {
                state
                    .ctx
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(
                        unsafe { IsZoomed(hwnd) } == 0,
                    ));
                return 0;
            }
        }
        WM_CANCELMODE => {
            if state.maximize_pressed.replace(false) {
                state.ctx.request_repaint();
            }
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

fn hit_test(width: f32, height: f32, x: f32, y: f32, maximized: bool) -> Option<u32> {
    if x < 0.0 || x >= width || y < 0.0 || y >= height {
        return None;
    }
    if !maximized {
        let horizontal = if x < INSET {
            -1
        } else {
            i8::from(x >= width - INSET)
        };
        let vertical = if y < INSET {
            -1
        } else {
            i8::from(y >= height - INSET)
        };
        match (horizontal, vertical) {
            (-1, -1) => return Some(HTTOPLEFT),
            (0, -1) => return Some(HTTOP),
            (1, -1) => return Some(HTTOPRIGHT),
            (-1, 0) => return Some(HTLEFT),
            (1, 0) => return Some(HTRIGHT),
            (-1, 1) => return Some(HTBOTTOMLEFT),
            (0, 1) => return Some(HTBOTTOM),
            (1, 1) => return Some(HTBOTTOMRIGHT),
            _ => {}
        }
    }
    if !(INSET..HEIGHT - INSET).contains(&y) {
        return None;
    }
    let edge = width - INSET;
    if x < edge - 3.0 * BUTTON_WIDTH {
        Some(HTCAPTION)
    } else if (edge - 2.0 * BUTTON_WIDTH..edge - BUTTON_WIDTH).contains(&x) {
        Some(HTMAXBUTTON)
    } else {
        None
    }
}

#[cfg(test)]
#[test]
fn caption_and_resize_regions_keep_other_buttons_clickable() {
    let region = |x, y, maximized| hit_test(860.0, 505.0, x, y, maximized);
    assert_eq!(region(200.0, 17.0, false), Some(HTCAPTION));
    assert_eq!(region(786.0, 17.0, true), Some(HTMAXBUTTON));
    assert_eq!(region(743.0, 17.0, false), None);
    assert_eq!(region(835.0, 17.0, false), None);
    assert_eq!(region(2.0, 2.0, false), Some(HTTOPLEFT));
    assert_eq!(region(858.0, 500.0, false), Some(HTBOTTOMRIGHT));
    assert_eq!(region(858.0, 500.0, true), None);
    assert_eq!(region(400.0, 250.0, false), None);
}
