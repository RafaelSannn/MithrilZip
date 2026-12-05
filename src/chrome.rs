use crate::theme::{Theme, rgb};
use eframe::egui::{
    self, Atom, Atoms, Color32, Id, Painter, Pos2, Rect, Response, RichText, Shape, Stroke, Ui,
    Vec2, pos2, vec2,
};

#[derive(Clone, Copy)]
pub enum Icon {
    Open,
    New,
    Stack,
    Globe,
    Settings,
    #[cfg(any(windows, test))]
    Update,
    Extract,
    Selection,
    Copy,
    Plus,
    Trash,
    Shield,
    Folder,
    File,
    Lock,
    Up,
    Search,
    Chevron,
    Brand,
    #[cfg(windows)]
    Minimize,
    #[cfg(windows)]
    Maximize,
    #[cfg(windows)]
    Restore,
    #[cfg(windows)]
    Close,
}

impl Icon {
    fn glyph(self) -> &'static str {
        use egui_phosphor::light as glyphs;

        match self {
            Self::Open => glyphs::FOLDER_OPEN,
            Self::New => glyphs::FILE_PLUS,
            Self::Stack => glyphs::STACK,
            Self::Globe => glyphs::GLOBE,
            Self::Settings => glyphs::GEAR,
            #[cfg(any(windows, test))]
            Self::Update => glyphs::ARROWS_CLOCKWISE,
            Self::Extract => glyphs::DOWNLOAD_SIMPLE,
            Self::Selection => glyphs::SELECTION,
            Self::Copy => glyphs::COPY,
            Self::Plus => glyphs::PLUS,
            Self::Trash => glyphs::TRASH,
            Self::Shield => glyphs::SHIELD_CHECK,
            Self::Folder => glyphs::FOLDER,
            Self::File => glyphs::FILE,
            Self::Lock => glyphs::LOCK,
            Self::Up => glyphs::ARROW_UP,
            Self::Search => glyphs::MAGNIFYING_GLASS,
            Self::Chevron => glyphs::CARET_DOWN,
            Self::Brand => glyphs::PACKAGE,
            #[cfg(windows)]
            Self::Minimize => glyphs::MINUS,
            #[cfg(windows)]
            Self::Maximize => glyphs::SQUARE,
            #[cfg(windows)]
            Self::Restore => glyphs::COPY_SIMPLE,
            #[cfg(windows)]
            Self::Close => glyphs::X,
        }
    }

    pub fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        if matches!(self, Self::Open) {
            let scale = rect.size().min_elem() / 16.0;
            let origin = rect.center() - Vec2::splat(8.0 * scale);
            let point = |x, y| origin + vec2(x, y) * scale;
            let stroke = Stroke::new(1.1 * scale, color);
            painter.add(Shape::closed_line(
                vec![
                    point(2.0, 12.8),
                    point(2.0, 4.6),
                    point(2.7, 3.9),
                    point(6.2, 3.9),
                    point(7.5, 5.4),
                    point(12.0, 5.4),
                    point(12.6, 6.0),
                    point(12.6, 7.4),
                    point(14.2, 7.4),
                    point(12.5, 12.8),
                ],
                stroke,
            ));
            painter.add(Shape::line(
                vec![point(2.0, 12.8), point(3.7, 7.4), point(12.6, 7.4)],
                stroke,
            ));
            return;
        }
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            self.glyph(),
            egui::FontId::proportional(rect.size().min_elem()),
            color,
        );
    }
}

pub fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Light);
    ctx.set_fonts(fonts);
}

#[cfg(windows)]
pub fn title_bar(ui: &mut Ui, title: &str, lang: crate::i18n::Lang, native: Option<(bool, bool)>) {
    use crate::window_chrome::{BUTTON_WIDTH, HEIGHT, INSET};
    use egui::ViewportCommand;

    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), egui::Sense::hover());
    let theme = Theme::current(ui);
    paint_surface(ui.painter(), rect, 0, theme, Surface::Header);
    let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
    let buttons = [
        (
            Icon::Minimize,
            lang.text("Minimizar", "Minimize", "Minimizar"),
            ViewportCommand::Minimized(true),
        ),
        (
            if maximized {
                Icon::Restore
            } else {
                Icon::Maximize
            },
            if maximized {
                lang.text("Restaurar", "Restore", "Restaurar")
            } else {
                lang.text("Maximizar", "Maximize", "Maximizar")
            },
            ViewportCommand::Maximized(!maximized),
        ),
        (
            Icon::Close,
            lang.text("Fechar", "Close", "Cerrar"),
            ViewportCommand::Close,
        ),
    ];
    let interior = rect.shrink(INSET);
    let button_start = interior.right() - BUTTON_WIDTH * buttons.len() as f32;
    if native.is_none() {
        let caption = Rect::from_min_max(interior.min, pos2(button_start, interior.bottom()));
        let response = ui.interact(
            caption,
            ui.id().with("caption"),
            egui::Sense::click_and_drag(),
        );
        if response.double_clicked() {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        } else if response.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }
    let label_rect = Rect::from_min_max(
        interior.min + vec2(13.0, 0.0),
        pos2(button_start - 8.0, interior.bottom()),
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(label_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.add(
                egui::Label::new(RichText::new(title).color(theme.heading_color()))
                    .truncate()
                    .selectable(false),
            )
        },
    );
    for (index, (icon, label, command)) in buttons.into_iter().enumerate() {
        let button = Rect::from_min_size(
            pos2(button_start + index as f32 * BUTTON_WIDTH, interior.top()),
            vec2(BUTTON_WIDTH, interior.height()),
        );
        let visual_state = if index == 1 {
            native.unwrap_or_default()
        } else {
            (false, false)
        };
        if caption_button(ui, button, icon, label, visual_state).clicked() {
            ui.ctx().send_viewport_cmd(command);
        }
    }
}

#[cfg(windows)]
pub(crate) fn resize_fallback(ui: &Ui, bounds: Rect) {
    use egui::{CursorIcon, ResizeDirection, ViewportCommand};
    if ui.input(|input| input.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let inset = crate::window_chrome::INSET;
    let xs = [
        bounds.left(),
        bounds.left() + inset,
        bounds.right() - inset,
        bounds.right(),
    ];
    let ys = [
        bounds.top(),
        bounds.top() + inset,
        bounds.bottom() - inset,
        bounds.bottom(),
    ];
    for (x, y, direction, cursor) in [
        (0, 0, ResizeDirection::NorthWest, CursorIcon::ResizeNwSe),
        (1, 0, ResizeDirection::North, CursorIcon::ResizeVertical),
        (2, 0, ResizeDirection::NorthEast, CursorIcon::ResizeNeSw),
        (0, 1, ResizeDirection::West, CursorIcon::ResizeHorizontal),
        (2, 1, ResizeDirection::East, CursorIcon::ResizeHorizontal),
        (0, 2, ResizeDirection::SouthWest, CursorIcon::ResizeNeSw),
        (1, 2, ResizeDirection::South, CursorIcon::ResizeVertical),
        (2, 2, ResizeDirection::SouthEast, CursorIcon::ResizeNwSe),
    ] {
        let area = Rect::from_min_max(pos2(xs[x], ys[y]), pos2(xs[x + 1], ys[y + 1]));
        let response = ui
            .interact(area, ui.id().with(("resize", x, y)), egui::Sense::drag())
            .on_hover_cursor(cursor);
        if response.drag_started() {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
}

#[cfg(windows)]
fn caption_button(
    ui: &mut Ui,
    rect: Rect,
    icon: Icon,
    label: &str,
    native: (bool, bool),
) -> Response {
    let close = matches!(icon, Icon::Close);
    ui.scope(|ui| {
        if close {
            let theme = Theme::current(ui);
            let visuals = ui.visuals_mut();
            let (hover_color, press_color) = match theme {
                Theme::SolarizedDark => (rgb(0xdc322f), rgb(0xdc322f)),
                Theme::OkabeItoProtanopia => (rgb(0xe69f00), rgb(0xd55e00)),
                _ => (visuals.error_fg_color, visuals.error_fg_color),
            };
            let hover = mix(visuals.window_fill, hover_color, 0.22);
            let pressed = mix(visuals.window_fill, press_color, 0.35);
            visuals.widgets.hovered.weak_bg_fill = hover;
            visuals.widgets.active.weak_bg_fill = pressed;
        }
        let mut button = egui::Button::new("")
            .min_size(rect.size())
            .frame_when_inactive(native.0 || native.1)
            .corner_radius(6);
        if native.1 {
            button = button.fill(ui.visuals().widgets.active.weak_bg_fill);
        } else if native.0 {
            button = button.fill(ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let response = ui.put(rect, button);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
        let visuals = ui.visuals();
        let color = if close && (response.hovered() || response.is_pointer_button_down_on()) {
            visuals.error_fg_color
        } else {
            visuals.text_color()
        };
        icon.paint(
            ui.painter(),
            Rect::from_center_size(response.rect.center(), Vec2::splat(16.0)),
            color,
        );
        response.on_hover_text(label)
    })
    .inner
}

#[derive(Clone, Copy, Default)]
pub enum ButtonStyle {
    #[default]
    Plain,
    Primary,
    Compact,
    Dropdown,
    Destructive,
}

pub fn action(ui: &mut Ui, icon: Icon, label: &str, enabled: bool, style: ButtonStyle) -> Response {
    let compact = matches!(style, ButtonStyle::Compact);
    let primary = matches!(style, ButtonStyle::Primary);
    let icon_id = Id::new("action-icon");
    let arrow_id = Id::new("action-arrow");
    let mut atoms = Atoms::new(Atom::custom(icon_id, Vec2::splat(16.0)));
    let theme = Theme::current(ui);
    let palette = theme.palette();
    let accent = theme.link_color();
    let ink = rgb(palette.accent_ink);
    if !compact {
        let text = RichText::new(label);
        atoms.push_right(if primary {
            text.strong().color(ink)
        } else {
            text
        });
    }
    if matches!(style, ButtonStyle::Dropdown) {
        atoms.push_right(Atom::custom(arrow_id, Vec2::splat(9.0)));
    }
    let button = egui::Button::new(atoms)
        .gap(6.0)
        .corner_radius(17)
        .min_size(vec2(if compact { 36.0 } else { 0.0 }, 34.0));
    let response = ui.add_enabled(enabled, |ui: &mut Ui| {
        let background = primary.then(|| ui.painter().add(Shape::Noop));
        let button = if primary {
            button.fill(Color32::TRANSPARENT).stroke(Stroke::NONE)
        } else {
            button
        };
        let result = button.atom_ui(ui);
        if let Some(index) = background {
            paint_accent(ui, index, theme, &result.response);
        }
        let okabe_hover = theme == Theme::OkabeItoProtanopia && result.response.hovered();
        let color = if !enabled {
            ui.visuals().weak_text_color()
        } else if primary {
            ink
        } else if matches!(style, ButtonStyle::Destructive) {
            let error = rgb(palette.error);
            if okabe_hover {
                mix(error, rgb(palette.warning), 0.16)
            } else {
                error
            }
        } else if okabe_hover {
            rgb(palette.text)
        } else {
            accent
        };
        if let Some(rect) = result.rect(icon_id) {
            icon.paint(ui.painter(), rect, color);
        }
        if let Some(rect) = result.rect(arrow_id) {
            Icon::Chevron.paint(ui.painter(), rect, ui.visuals().weak_text_color());
        }
        result.response
    });
    if compact {
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
        response.on_hover_text(label)
    } else {
        response
    }
}

pub fn frame(ui: &Ui, padding: egui::Margin, radius: u8) -> egui::Frame {
    let visuals = ui.visuals();
    egui::Frame::new()
        .fill(fade(
            visuals.window_fill,
            if visuals.dark_mode { 221 } else { 231 },
        ))
        .stroke(Stroke::new(1.0_f32, fade(visuals.window_stroke.color, 175)))
        .corner_radius(radius)
        .inner_margin(padding)
}

pub fn backdrop(ui: &Ui, acrylic: bool) {
    let bounds = ui.max_rect().intersect(ui.clip_rect());
    let theme = Theme::current(ui);
    let palette = theme.palette();
    let top = rgb(palette.top);
    let depth = rgb(palette.depth);
    let (start, end) = match (theme, acrylic) {
        (Theme::LiquidGlass, true) => (fade(top, 100), fade(depth, 158)),
        (Theme::LiquidGlassDark, true) => (fade(top, 130), fade(depth, 190)),
        (Theme::LiquidGlassDark, false) => (rgb(palette.base), top),
        (Theme::SolarizedDark, _) => (rgb(palette.base), rgb(0x04313c)),
        (Theme::OkabeItoProtanopia, _) => (rgb(palette.base), rgb(palette.list)),
        _ => (top, depth),
    };
    ui.painter()
        .add(gradient(ui.painter(), bounds, 0, start, end, false));
}

pub(crate) fn primary_colors(theme: Theme, weight: f32) -> [Color32; 2] {
    let p = theme.palette();
    let start = rgb(p.accent);
    let end = rgb(p.accent_end);
    match theme {
        Theme::SolarizedDark => [mix(start, end, weight), end],
        // Keep the original blue at the rim and lift the fill behind the dark label.
        Theme::OkabeItoProtanopia => {
            [start.lerp_to_gamma(end, 0.55), end].map(|color| mix(color, rgb(p.accent_ink), weight))
        }
        _ => [start, end].map(|color| mix(color, rgb(p.accent_ink), weight)),
    }
}

fn paint_accent(ui: &Ui, index: egui::layers::ShapeIdx, theme: Theme, response: &Response) {
    let p = theme.palette();
    let weight = if response.is_pointer_button_down_on() {
        0.13
    } else if response.hovered() {
        0.07
    } else {
        0.0
    };
    let rect = response.rect;
    let [start, end] = primary_colors(theme, weight);
    let painter = ui.painter();
    let shape = if theme == Theme::OkabeItoProtanopia {
        Shape::Vec(vec![
            gradient(painter, rect, 17, rgb(p.accent), rgb(p.accent_end), true),
            gradient(painter, rect.shrink(1.0), 16, start, end, true),
        ])
    } else {
        gradient(painter, rect, 17, start, end, true)
    };
    painter.set(index, shape);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(2.0),
            15,
            Stroke::new(1.0_f32, rgb(p.accent_ink)),
            egui::StrokeKind::Inside,
        );
    }
}

pub fn primary_text(ui: &mut Ui, label: &str) -> Response {
    let theme = Theme::current(ui);
    let ink = rgb(theme.palette().accent_ink);
    let index = ui.painter().add(Shape::Noop);
    let response = ui.add(
        egui::Button::new(RichText::new(label).strong().color(ink))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .min_size(vec2(95.0, 34.0)),
    );
    paint_accent(ui, index, theme, &response);
    response
}

#[derive(Clone, Copy)]
pub(crate) enum Surface {
    Header,
    Card,
    List,
    Overlay,
}

struct GlassMaterial {
    top: Color32,
    bottom: Color32,
    reflection: Color32,
    edge_alpha: u8,
    rim_alpha: u8,
}

fn glass(theme: Theme) -> GlassMaterial {
    if theme == Theme::LiquidGlassDark {
        GlassMaterial {
            top: Color32::from_rgba_unmultiplied(10, 22, 19, 175),
            bottom: Color32::from_rgba_unmultiplied(6, 13, 12, 215),
            reflection: rgb(0x9bffdc),
            edge_alpha: 45,
            rim_alpha: 75,
        }
    } else {
        GlassMaterial {
            top: Color32::from_rgba_unmultiplied(18, 28, 36, 130),
            bottom: Color32::from_rgba_unmultiplied(10, 18, 26, 175),
            reflection: Color32::WHITE,
            edge_alpha: 65,
            rim_alpha: 90,
        }
    }
}

pub(crate) fn surface_shape(
    painter: &Painter,
    rect: Rect,
    radius: u8,
    theme: Theme,
    surface: Surface,
) -> Shape {
    let p = theme.palette();
    let mut shapes = Vec::with_capacity(4);
    let (top, bottom, line, rim) = if theme.is_glass() {
        let glass = glass(theme);
        let (top, bottom) = match surface {
            Surface::List => (
                glass.top.lerp_to_gamma(rgb(p.list), 0.55),
                glass.bottom.lerp_to_gamma(rgb(p.list), 0.55),
            ),
            // Menus and modals can cover text in the file list. Tint the same material
            // more densely so the underlying text doesn't compete with their labels.
            Surface::Overlay => (
                glass.top.lerp_to_gamma(rgb(p.card), 0.72),
                glass.bottom.lerp_to_gamma(rgb(p.depth), 0.62),
            ),
            _ => (glass.top, glass.bottom),
        };
        if radius > 0 {
            shapes.push(
                egui::Shadow {
                    offset: [0, 4],
                    blur: 12,
                    spread: 0,
                    color: Color32::from_black_alpha(45),
                }
                .as_shape(rect, radius)
                .into(),
            );
        }
        (
            top,
            bottom,
            fade(glass.reflection, glass.edge_alpha),
            fade(glass.reflection, glass.rim_alpha),
        )
    } else {
        let (top, bottom) = match surface {
            Surface::Header => (p.top, p.base),
            Surface::Card | Surface::Overlay => (p.card, p.list),
            Surface::List => (p.list, p.list),
        };
        (
            rgb(top),
            rgb(bottom),
            rgb(p.line),
            fade(rgb(p.selected_line), 65),
        )
    };
    shapes.push(gradient(painter, rect, radius, top, bottom, false));
    shapes.push(Shape::rect_stroke(
        rect,
        radius,
        Stroke::new(1.0_f32, line),
        egui::StrokeKind::Inside,
    ));
    let inset = f32::from(radius).max(2.0);
    if rect.width() > 2.0 * inset {
        shapes.push(Shape::line_segment(
            [
                pos2(rect.left() + inset, rect.top() + 0.5),
                pos2(rect.right() - inset, rect.top() + 0.5),
            ],
            Stroke::new(1.0_f32, rim),
        ));
    }
    Shape::Vec(shapes)
}

pub(crate) fn paint_surface(
    painter: &Painter,
    rect: Rect,
    radius: u8,
    theme: Theme,
    surface: Surface,
) {
    painter.add(surface_shape(painter, rect, radius, theme, surface));
}

pub(crate) fn surface_frame(ui: &Ui) -> egui::Frame {
    let theme = Theme::current(ui);
    let p = theme.palette();
    let frame = egui::Frame::menu(ui.style());
    if theme.is_glass() {
        let glass = glass(theme);
        frame
            .fill(fade(
                rgb(p.card),
                if theme == Theme::LiquidGlassDark {
                    240
                } else {
                    231
                },
            ))
            .stroke(Stroke::new(
                1.0_f32,
                fade(glass.reflection, glass.rim_alpha),
            ))
            .shadow(egui::Shadow {
                offset: [0, 5],
                blur: 16,
                spread: 0,
                color: Color32::from_black_alpha(94),
            })
    } else {
        frame
    }
}

pub(crate) fn overlay_frame(theme: Theme, frame: egui::Frame) -> egui::Frame {
    if theme.is_glass() {
        frame
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(frame.stroke.width, Color32::TRANSPARENT))
            .shadow(egui::Shadow::NONE)
    } else {
        frame
    }
}

pub(crate) fn overlay_contents(ui: &mut Ui, frame: egui::Frame, content: impl FnOnce(&mut Ui)) {
    let theme = Theme::current(ui);
    if !theme.is_glass() {
        content(ui);
        return;
    }
    let background = ui.painter().add(Shape::Noop);
    // Submenus inherit these visuals when egui builds their frames.
    let visuals = ui.visuals_mut();
    visuals.window_fill = Color32::TRANSPARENT;
    visuals.window_stroke.color = Color32::TRANSPARENT;
    visuals.popup_shadow = egui::Shadow::NONE;
    content(ui);
    let bounds = frame.widget_rect(ui.min_rect());
    ui.painter().set(
        background,
        surface_shape(
            ui.painter(),
            bounds,
            frame.corner_radius.nw,
            theme,
            Surface::Overlay,
        ),
    );
}

pub(crate) fn popup(ui: &Ui, button: &Response, content: impl FnOnce(&mut Ui)) {
    let frame = overlay_frame(Theme::current(ui), egui::Frame::menu(ui.style()));
    egui::Popup::menu(button)
        .frame(frame)
        .show(|ui| overlay_contents(ui, frame, content));
}

pub(crate) fn submenu(ui: &mut Ui, label: &str, content: impl FnOnce(&mut Ui)) {
    let frame = egui::Frame::menu(ui.style());
    ui.menu_button(label, |ui| overlay_contents(ui, frame, content));
}

pub(crate) fn progress(ui: &mut Ui, fraction: Option<f32>) {
    progress_width(ui, fraction, 112.0);
}

pub(crate) fn progress_width(ui: &mut Ui, fraction: Option<f32>, width: f32) {
    let theme = Theme::current(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 8.0), egui::Sense::hover());
    paint_surface(ui.painter(), rect, 4, theme, Surface::Card);
    let (start, end) = if let Some(fraction) = fraction {
        (0.0, fraction.clamp(0.0, 1.0))
    } else {
        let time = ui.input(|input| input.time);
        let start = (time % 1.3) as f32 - 0.30;
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(25));
        (start.max(0.0), (start + 0.30).min(1.0))
    };
    let fill = Rect::from_min_max(
        pos2(rect.left() + rect.width() * start, rect.top()),
        pos2(rect.left() + rect.width() * end, rect.bottom()),
    );
    let [start, end] = theme.progress_colors();
    ui.painter()
        .add(gradient(ui.painter(), fill, 4, start, end, true));
}

fn gradient(
    painter: &Painter,
    rect: Rect,
    radius: u8,
    start: Color32,
    end: Color32,
    horizontal: bool,
) -> Shape {
    if !rect.is_positive() {
        return Shape::Noop;
    }
    let radius = f32::from(radius).min(rect.size().min_elem() * 0.5);
    let color_at = |point: Pos2| {
        let t = if horizontal {
            (point.x - rect.left()) / rect.width()
        } else {
            (point.y - rect.top()) / rect.height()
        };
        start.lerp_to_gamma(end, t.clamp(0.0, 1.0))
    };
    let mut mesh = egui::epaint::Mesh::default();
    if radius == 0.0 {
        for point in [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ] {
            mesh.colored_vertex(point, color_at(point));
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
    } else {
        mesh.colored_vertex(rect.center(), color_at(rect.center()));
        // Meshes bypass egui's path antialiasing. Fade the rim over one physical pixel.
        let half_pixel = (0.5 / painter.pixels_per_point()).min(radius * 0.5);
        let corners = [
            rect.right_top() + vec2(-radius, radius),
            rect.right_bottom() - vec2(radius, radius),
            rect.left_bottom() + vec2(radius, -radius),
            rect.left_top() + vec2(radius, radius),
        ];
        for (quarter, center) in corners.into_iter().enumerate() {
            for step in 0..=8 {
                let angle =
                    (quarter as f32 - 1.0 + step as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
                let normal = vec2(angle.cos(), angle.sin());
                let color = color_at(center + normal * radius);
                mesh.colored_vertex(center + normal * (radius - half_pixel), color);
                mesh.colored_vertex(
                    center + normal * (radius + half_pixel),
                    Color32::TRANSPARENT,
                );
            }
        }
        let count = mesh.vertices.len() as u32;
        for inner in (1..count).step_by(2) {
            let next = if inner + 2 == count { 1 } else { inner + 2 };
            mesh.add_triangle(0, inner, next);
            mesh.add_triangle(inner, inner + 1, next);
            mesh.add_triangle(inner + 1, next + 1, next);
        }
    }
    Shape::mesh(mesh)
}

pub fn brand(ui: &mut Ui, size: f32) {
    let theme = Theme::current(ui);
    let p = theme.palette();
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    ui.painter().add(gradient(
        ui.painter(),
        rect,
        12,
        rgb(p.control),
        rgb(p.selection),
        true,
    ));
    ui.painter().rect_stroke(
        rect,
        12,
        Stroke::new(1.0_f32, fade(rgb(p.selected_line), 140)),
        egui::StrokeKind::Inside,
    );
    Icon::Brand.paint(ui.painter(), rect.shrink(size * 0.19), theme.link_color());
}

fn fade(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

fn mix(a: Color32, b: Color32, weight: f32) -> Color32 {
    let channel = |a, b| egui::lerp(f32::from(a)..=f32::from(b), weight).round() as u8;
    Color32::from_rgb(
        channel(a.r(), b.r()),
        channel(a.g(), b.g()),
        channel(a.b(), b.b()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_gradient_fades_over_one_physical_pixel() {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(1.25);
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.painter();
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(110.0, 34.0));
            let Shape::Mesh(mesh) =
                gradient(painter, rect, 17, Color32::WHITE, Color32::BLACK, true)
            else {
                panic!("a rounded gradient should render as a mesh");
            };
            assert!(mesh.is_valid());
            for edge in mesh.vertices[1..].as_chunks::<2>().0 {
                assert_eq!(edge[0].color.a(), 255);
                assert_eq!(edge[1].color.a(), 0);
                let physical_width = edge[0].pos.distance(edge[1].pos) * painter.pixels_per_point();
                assert!((physical_width - 1.0).abs() < 0.001);
            }
        });
    }

    #[test]
    fn language_control_lines_up_with_header_actions() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(860.0, 505.0))),
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| {
            ui.horizontal(|ui| {
                brand(ui, 37.0);
                let title = ui.label(RichText::new("MithrilZip").size(22.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for (icon, label, style) in [
                        (Icon::Open, "Abrir arquivo", ButtonStyle::Primary),
                        (Icon::New, "Criar arquivo", ButtonStyle::Plain),
                        (Icon::Stack, "Extrair em lote", ButtonStyle::Plain),
                        (Icon::Globe, "pt-BR", ButtonStyle::Dropdown),
                        (Icon::Update, "Atualizações", ButtonStyle::Compact),
                        (Icon::Settings, "Configurações", ButtonStyle::Compact),
                    ] {
                        let control = action(ui, icon, label, true, style);
                        assert_eq!(control.rect.height(), 34.0);
                        assert_eq!(control.rect.center().y, title.rect.center().y);
                        assert!(control.rect.left() >= title.rect.right());
                    }
                });
            });
        });
    }
}
