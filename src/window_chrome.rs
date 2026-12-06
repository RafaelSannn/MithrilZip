use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{
        Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetClientRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTLEFT, HTMAXBUTTON,
            HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed, WM_CANCELMODE,
            WM_DWMCOLORIZATIONCOLORCHANGED, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
            WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_SETTINGCHANGE,
        },
    },
};

pub(crate) const CAPTION_BUTTON_SIZE: egui::Vec2 = egui::vec2(44.0, 48.0);
pub(crate) const INSET: f32 = 5.0;

pub(crate) struct WindowChrome {
    ctx: egui::Context,
    scale: Cell<f32>,
    header_bottom: Cell<f32>,
    maximize_rect: Cell<Option<egui::Rect>>,
    interactive_rects: RefCell<Vec<egui::Rect>>,
    blocked: Cell<bool>,
    maximize_hovered: Cell<bool>,
    maximize_pressed: Cell<bool>,
    appearance_dirty: Cell<bool>,
}

impl WindowChrome {
    pub(crate) fn attach(cc: &eframe::CreationContext<'_>) -> Option<Rc<Self>> {
        let RawWindowHandle::Win32(window) = cc.window_handle().ok()?.as_raw() else {
            return None;
        };
        let state = Rc::new(Self {
            ctx: cc.egui_ctx.clone(),
            scale: Cell::new(cc.egui_ctx.pixels_per_point()),
            header_bottom: Cell::new(0.0),
            maximize_rect: Cell::new(None),
            interactive_rects: RefCell::new(Vec::new()),
            blocked: Cell::new(false),
            maximize_hovered: Cell::new(false),
            maximize_pressed: Cell::new(false),
            appearance_dirty: Cell::new(false),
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

    pub(crate) fn take_appearance_dirty(&self) -> bool {
        self.appearance_dirty.replace(false)
    }

    pub(crate) fn maximize_state(&self) -> (bool, bool) {
        self.scale.set(self.ctx.pixels_per_point());
        (self.maximize_hovered.get(), self.maximize_pressed.get())
    }

    pub(crate) fn update_header(
        &self,
        header_bottom: f32,
        maximize_rect: Option<egui::Rect>,
        interactive_rects: Vec<egui::Rect>,
        blocked: bool,
    ) {
        self.scale.set(self.ctx.pixels_per_point());
        self.header_bottom.set(header_bottom);
        self.maximize_rect.set(maximize_rect);
        self.blocked.set(blocked);
        if let Ok(mut rects) = self.interactive_rects.try_borrow_mut() {
            *rects = interactive_rects;
        }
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
                let scale = state.scale.get().max(0.1);
                let rects = state.interactive_rects.try_borrow().ok();
                if let Some(hit) = hit_test(
                    (bounds.right - bounds.left) as f32 / scale,
                    (bounds.bottom - bounds.top) as f32 / scale,
                    point.x as f32 / scale,
                    point.y as f32 / scale,
                    unsafe { IsZoomed(hwnd) } != 0,
                    state.header_bottom.get(),
                    state.maximize_rect.get(),
                    rects.as_deref().map_or(&[][..], Vec::as_slice),
                    state.blocked.get(),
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
        WM_CANCELMODE if state.maximize_pressed.replace(false) => {
            state.ctx.request_repaint();
        }
        WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
            state.appearance_dirty.set(true);
            state.ctx.request_repaint();
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

#[allow(clippy::too_many_arguments)]
fn hit_test(
    width: f32,
    height: f32,
    x: f32,
    y: f32,
    maximized: bool,
    header_bottom: f32,
    maximize_rect: Option<egui::Rect>,
    interactive_rects: &[egui::Rect],
    blocked: bool,
) -> Option<u32> {
    if x < 0.0 || x >= width || y < 0.0 || y >= height {
        return None;
    }
    let point = egui::pos2(x, y);
    if !blocked && y < header_bottom {
        if maximize_rect.is_some_and(|rect| rect.contains(point)) {
            return Some(HTMAXBUTTON);
        }
        if interactive_rects.iter().any(|rect| rect.contains(point)) {
            return None;
        }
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
    if blocked || y >= header_bottom {
        return None;
    }
    Some(HTCAPTION)
}

#[cfg(test)]
#[test]
fn caption_and_resize_regions_keep_other_buttons_clickable() {
    let header_bottom = 48.0;
    let max_rect = egui::Rect::from_min_size(
        egui::pos2(1060.0 - CAPTION_BUTTON_SIZE.x * 2.0, 0.0),
        CAPTION_BUTTON_SIZE,
    );
    let interactive = [
        egui::Rect::from_min_size(egui::pos2(180.0, 7.0), egui::vec2(110.0, 34.0)),
        egui::Rect::from_min_size(egui::pos2(300.0, 7.0), egui::vec2(86.0, 34.0)),
        egui::Rect::from_min_size(
            egui::pos2(1060.0 - CAPTION_BUTTON_SIZE.x * 3.0, 0.0),
            CAPTION_BUTTON_SIZE,
        ),
        egui::Rect::from_min_size(
            egui::pos2(1060.0 - CAPTION_BUTTON_SIZE.x, 0.0),
            CAPTION_BUTTON_SIZE,
        ),
    ];
    let region = |x, y, maximized, blocked| {
        hit_test(
            1060.0,
            675.0,
            x,
            y,
            maximized,
            header_bottom,
            Some(max_rect),
            &interactive,
            blocked,
        )
    };
    assert_eq!(region(700.0, 24.0, false, false), Some(HTCAPTION));
    assert_eq!(region(880.0, 24.0, false, false), Some(HTCAPTION));
    assert_eq!(region(220.0, 24.0, false, false), None);
    assert_eq!(region(320.0, 24.0, false, false), None);
    // Top-right Close button stays clickable flush at the corner in normal and maximized windows.
    assert_eq!(region(1059.0, 0.0, false, false), None);
    assert_eq!(region(1059.0, 0.0, true, false), None);
    assert_eq!(
        region(max_rect.center().x, 10.0, true, false),
        Some(HTMAXBUTTON)
    );
    assert_eq!(region(700.0, 24.0, false, true), None);
    assert_eq!(region(2.0, 2.0, false, false), Some(HTTOPLEFT));
    assert_eq!(region(700.0, 2.0, false, false), Some(HTTOP));
    assert_eq!(region(1058.0, 200.0, false, false), Some(HTRIGHT));
    assert_eq!(region(1058.0, 672.0, false, false), Some(HTBOTTOMRIGHT));
    assert_eq!(region(1058.0, 672.0, true, false), None);
    assert_eq!(region(400.0, 250.0, false, false), None);
}
