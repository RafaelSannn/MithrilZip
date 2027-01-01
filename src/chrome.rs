use crate::theme::{Theme, rgb};
use eframe::egui::{
    self, Atom, Atoms, Color32, Id, Painter, Pos2, Rect, Response, RichText, Shape, Stroke, Ui,
    Vec2, pos2, vec2,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Open,
    New,
    Stack,
    Globe,
    Settings,
    Update,
    Extract,
    Selection,
    Copy,
    Plus,
    Trash,
    Shield,
    Eye,
    ExternalOpen,
    Scissors,
    Clipboard,
    FolderPlus,
    Menu,
    Columns,
    Comment,
    Folder,
    File,
    Archive,
    Lock,
    Up,
    Back,
    Forward,
    Refresh,
    Drive,
    Home,
    Desktop,
    Pictures,
    Music,
    Videos,
    Pin,
    Edit,
    Search,
    Chevron,
    SortUp,
    Brand,
    #[cfg(windows)]
    Minimize,
    #[cfg(windows)]
    Maximize,
    #[cfg(windows)]
    Restore,
    Close,
}

fn snap(painter: &Painter, value: f32) -> f32 {
    let scale = painter.pixels_per_point().max(0.5);
    (value * scale).round() / scale
}

fn snap_pos(painter: &Painter, pos: Pos2) -> Pos2 {
    pos2(snap(painter, pos.x), snap(painter, pos.y))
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
            Self::Update => glyphs::ARROWS_CLOCKWISE,
            Self::Extract => glyphs::DOWNLOAD_SIMPLE,
            Self::Selection => glyphs::SELECTION,
            Self::Copy => glyphs::COPY,
            Self::Plus => glyphs::PLUS,
            Self::Trash => glyphs::TRASH,
            Self::Shield => glyphs::SHIELD_CHECK,
            Self::Eye => glyphs::EYE,
            Self::ExternalOpen => glyphs::ARROW_SQUARE_OUT,
            Self::Scissors => glyphs::SCISSORS,
            Self::Clipboard => glyphs::CLIPBOARD,
            Self::FolderPlus => glyphs::FOLDER_PLUS,
            Self::Menu => glyphs::LIST,
            Self::Columns => glyphs::COLUMNS,
            Self::Comment => glyphs::CHAT_TEXT,
            Self::Folder => glyphs::FOLDER,
            Self::File => glyphs::FILE,
            Self::Archive => glyphs::FILE_ARCHIVE,
            Self::Lock => glyphs::LOCK,
            Self::Up => glyphs::ARROW_UP,
            Self::Back => glyphs::ARROW_LEFT,
            Self::Forward => glyphs::ARROW_RIGHT,
            Self::Refresh => glyphs::ARROW_COUNTER_CLOCKWISE,
            Self::Drive => glyphs::HARD_DRIVES,
            Self::Home => glyphs::HOUSE,
            Self::Desktop => glyphs::DESKTOP,
            Self::Pictures => glyphs::IMAGE,
            Self::Music => glyphs::MUSIC_NOTE,
            Self::Videos => glyphs::FILM_STRIP,
            Self::Pin => glyphs::PUSH_PIN,
            Self::Edit => glyphs::PENCIL_SIMPLE,
            Self::Search => glyphs::MAGNIFYING_GLASS,
            Self::Chevron => glyphs::CARET_DOWN,
            Self::SortUp => glyphs::CARET_UP,
            Self::Brand => glyphs::PACKAGE,
            #[cfg(windows)]
            Self::Minimize => glyphs::MINUS,
            #[cfg(windows)]
            Self::Maximize => glyphs::SQUARE,
            #[cfg(windows)]
            Self::Restore => glyphs::COPY_SIMPLE,
            Self::Close => glyphs::X,
        }
    }

    pub fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        let center = snap_pos(painter, rect.center());
        if matches!(self, Self::Open) {
            let scale = rect.size().min_elem() / 16.0;
            let origin = center - Vec2::splat(8.0 * scale);
            let point = |x, y| snap_pos(painter, origin + vec2(x, y) * scale);
            let stroke = Stroke::new((1.1 * scale).max(1.0 / painter.pixels_per_point()), color);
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
            center,
            egui::Align2::CENTER_CENTER,
            self.glyph(),
            egui::FontId::proportional(snap(painter, rect.size().min_elem())),
            color,
        );
    }
}

pub fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Light);
    register_system_fallback_fonts(&mut fonts);
    ctx.set_fonts(fonts);
    ctx.options_mut(|options| {
        options.tessellation_options.feathering_size_in_pixels = 1.25;
        options.tessellation_options.bezier_tolerance = 0.05;
    });
}

/// Discovers and registers OS-provided fallback fonts into `egui`'s font definitions
/// so CJK and other scripts absent from the bundled default fonts render without tofu boxes.
///
/// The system fonts are appended to the end of both `Proportional` and `Monospace`
/// fallback chains, preserving `egui`'s default Latin fonts and `egui-phosphor` icons first.
/// Files larger than `MAX_FONT_FILE_BYTES` (e.g. giant multi-script SuperTTCs) are skipped
/// to avoid excessive memory usage and slow startup; at most `MAX_FALLBACK_FONTS` files are loaded.
fn register_system_fallback_fonts(fonts: &mut egui::FontDefinitions) {
    const MAX_FONT_FILE_BYTES: u64 = 64 * 1024 * 1024;
    const MAX_FALLBACK_FONTS: usize = 8;

    let mut added = 0usize;
    for path in crate::platform::system_fallback_font_paths() {
        if added >= MAX_FALLBACK_FONTS {
            break;
        }
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_FONT_FILE_BYTES {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let key = format!("system_fallback_{added}");
        fonts
            .font_data
            .insert(key.clone(), egui::FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .push(key.clone());
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .push(key);
        added += 1;
    }
}

#[cfg(windows)]
pub(crate) fn window_controls(
    ui: &mut Ui,
    lang: crate::i18n::Lang,
    native: Option<(bool, bool)>,
) -> (Vec<Rect>, Option<Rect>) {
    use crate::window_chrome::CAPTION_BUTTON_SIZE;
    use egui::ViewportCommand;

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
    let total = vec2(
        CAPTION_BUTTON_SIZE.x * buttons.len() as f32,
        CAPTION_BUTTON_SIZE.y,
    );
    let (group, _) = ui.allocate_exact_size(total, egui::Sense::hover());
    let mut non_maximize = Vec::with_capacity(2);
    let mut maximize = None;
    for (index, (icon, label, command)) in buttons.into_iter().enumerate() {
        let rect = Rect::from_min_size(
            pos2(
                group.left() + index as f32 * CAPTION_BUTTON_SIZE.x,
                group.top(),
            ),
            CAPTION_BUTTON_SIZE,
        );
        let visual_state = if index == 1 {
            maximize = Some(rect);
            native.unwrap_or_default()
        } else {
            non_maximize.push(rect);
            (false, false)
        };
        if caption_button(ui, rect, icon, label, visual_state).clicked() {
            ui.ctx().send_viewport_cmd(command);
        }
    }
    (non_maximize, maximize)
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
        let theme = Theme::current(ui);
        if close {
            let visuals = ui.visuals_mut();
            let (hover_color, press_color) = match theme {
                Theme::SolarizedDark => (rgb(0xdc322f), rgb(0xdc322f)),
                Theme::CyberpunkProtanopia => (rgb(0xffcc00), rgb(0xe6a800)),
                Theme::ArcaneProtanopia => (rgb(0xffcc4d), rgb(0xe6b84c)),
                Theme::PaulTolMuted => (rgb(0xcc6677), rgb(0x882255)),
                _ => (visuals.error_fg_color, visuals.error_fg_color),
            };
            let hover = match theme {
                Theme::LiquidGlass => rgb(0xdc2626),
                _ if theme.is_glass() => fade(hover_color, 36),
                _ => mix(visuals.window_fill, hover_color, 0.22),
            };
            let pressed = match theme {
                Theme::LiquidGlass => rgb(0xb91c1c),
                _ if theme.is_glass() => fade(press_color, 55),
                _ => mix(visuals.window_fill, press_color, 0.35),
            };
            visuals.widgets.hovered.weak_bg_fill = hover;
            visuals.widgets.active.weak_bg_fill = pressed;
        } else if theme == Theme::LiquidGlass {
            let visuals = ui.visuals_mut();
            visuals.widgets.hovered.weak_bg_fill = fade(rgb(0x10b981), 32);
            visuals.widgets.active.weak_bg_fill = fade(rgb(0x10b981), 52);
        }
        let radius = if close {
            egui::CornerRadius {
                nw: 0,
                ne: 0,
                sw: 6,
                se: 0,
            }
        } else {
            egui::CornerRadius {
                nw: 0,
                ne: 0,
                sw: 6,
                se: 6,
            }
        };
        let mut button = egui::Button::new("")
            .min_size(rect.size())
            .frame_when_inactive(native.0 || native.1)
            .corner_radius(radius);
        if native.1 {
            button = button.fill(ui.visuals().widgets.active.weak_bg_fill);
        } else if native.0 {
            button = button.fill(ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let response = ui.put(rect, button);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
        let visuals = ui.visuals();
        let active_close = close && (response.hovered() || response.is_pointer_button_down_on());
        let color = if active_close {
            if theme == Theme::LiquidGlass {
                Color32::WHITE
            } else {
                visuals.error_fg_color
            }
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
    let glass = theme.is_glass();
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
        let background = ui.painter().add(Shape::Noop);
        let button = button.fill(Color32::TRANSPARENT).stroke(Stroke::NONE);
        let result = button.atom_ui(ui);
        if primary {
            paint_accent(ui, background, theme, &result.response);
        } else if glass {
            let rim = control_reflection(&result.response);
            ui.painter().set(
                background,
                glass_surface(
                    ui.painter(),
                    result.response.rect,
                    17,
                    theme,
                    Surface::Card,
                    rim,
                ),
            );
        } else {
            paint_solid_pill(ui, background, theme, enabled, &result.response);
        }
        let color = if !enabled {
            ui.visuals().weak_text_color()
        } else if primary {
            ink
        } else if matches!(style, ButtonStyle::Destructive) {
            rgb(palette.error)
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
    if Theme::current(ui).is_glass() {
        return egui::Frame::new()
            .fill(visuals.extreme_bg_color)
            .stroke(Stroke::new(1.0_f32, fade(Color32::WHITE, 68)))
            .corner_radius(radius)
            .inner_margin(padding);
    }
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
    let [start, end] = backdrop_colors(theme, acrylic);
    let painter = ui.painter();
    painter.add(gradient(painter, bounds, 0, start, end, false));
    if !theme.is_glass() {
        painter.add(header_sheen_mesh(bounds, theme));
    }
}

pub(crate) fn backdrop_colors(theme: Theme, acrylic: bool) -> [Color32; 2] {
    let palette = theme.palette();
    let top = rgb(palette.top);
    let depth = rgb(palette.depth);
    match (theme, acrylic) {
        (Theme::LiquidGlass, true) => [fade(rgb(0xeefaf5), 108), fade(rgb(0xd8efe5), 115)],
        (Theme::LiquidGlassDark, true) => [fade(rgb(0x0b3027), 48), fade(rgb(0x040b09), 84)],
        (Theme::LiquidGlass, false) => [rgb(0xedf8f3), rgb(0xd8efe5)],
        (Theme::LiquidGlassDark, false) => [top, depth],
        (Theme::Light, _) => [rgb(0xf3f8f5), rgb(0xe4f0ea)],
        _ => [rgb(palette.base), depth],
    }
}

pub(crate) fn header_sheen(theme: Theme) -> (Color32, u8) {
    let p = theme.palette();
    if theme.is_light_mode() {
        (mix(rgb(p.top), rgb(p.accent), 0.08), 140)
    } else {
        let base_top = mix(rgb(p.card), rgb(p.top), 0.5);
        (mix(base_top, rgb(p.accent), 0.14), 145)
    }
}

fn header_sheen_mesh(bounds: Rect, theme: Theme) -> Shape {
    if !bounds.is_positive() {
        return Shape::Noop;
    }
    let band_height = 84.0_f32.min(bounds.height());
    let (tint, peak) = header_sheen(theme);
    let peak_alpha = f32::from(peak);
    // Smooth eased multi-stop fade avoids any perceptible horizontal step below the 48px header.
    let stops: [(f32, f32); 5] = [
        (0.00, 1.00),
        (0.28, 0.72),
        (0.55, 0.36),
        (0.78, 0.10),
        (1.00, 0.00),
    ];
    let mut mesh = egui::epaint::Mesh::default();
    for (frac, weight) in stops {
        let y = bounds.top() + band_height * frac;
        let alpha = (peak_alpha * weight).round() as u8;
        let color = fade(tint, alpha);
        mesh.colored_vertex(pos2(bounds.left(), y), color);
        mesh.colored_vertex(pos2(bounds.right(), y), color);
    }
    for row in 0..(stops.len() as u32 - 1) {
        let top = row * 2;
        let bot = top + 2;
        mesh.add_triangle(top, top + 1, bot + 1);
        mesh.add_triangle(top, bot + 1, bot);
    }
    Shape::mesh(mesh)
}

fn paint_solid_pill(
    ui: &Ui,
    index: egui::layers::ShapeIdx,
    theme: Theme,
    enabled: bool,
    response: &Response,
) {
    let p = theme.palette();
    let dark = ui.visuals().dark_mode;
    let pressed = enabled && response.is_pointer_button_down_on();
    let hovered = enabled && (response.hovered() || response.has_focus());
    let fill = if !enabled {
        fade(rgb(p.control), if dark { 110 } else { 130 })
    } else if pressed {
        rgb(p.selection)
    } else if hovered {
        rgb(p.hover)
    } else {
        fade(rgb(p.control), if dark { 198 } else { 210 })
    };
    let border = if !enabled {
        fade(rgb(p.line), if dark { 68 } else { 85 })
    } else if pressed || hovered {
        fade(rgb(p.selected_line), if dark { 185 } else { 195 })
    } else {
        fade(rgb(p.line), if dark { 118 } else { 142 })
    };
    let rect = response.rect;
    let mut shapes = vec![
        Shape::rect_filled(rect, 17, fill),
        Shape::rect_stroke(
            rect,
            17,
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        ),
    ];
    if response.has_focus() {
        shapes.push(Shape::rect_stroke(
            rect.expand(1.5),
            18,
            Stroke::new(1.0_f32, fade(rgb(p.selected_line), 210)),
            egui::StrokeKind::Outside,
        ));
    }
    ui.painter().set(index, Shape::Vec(shapes));
}

pub(crate) fn paint_table_header(ui: &Ui, rect: Rect) {
    let theme = Theme::current(ui);
    if theme.is_glass() {
        ui.painter()
            .rect_filled(rect, 7.0, ui.visuals().faint_bg_color);
        return;
    }
    let p = theme.palette();
    let dark = ui.visuals().dark_mode;
    let fill = fade(rgb(p.control), if dark { 150 } else { 170 });
    let border = fade(rgb(p.line), if dark { 75 } else { 95 });
    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );
}

pub(crate) fn primary_colors(theme: Theme, weight: f32) -> [Color32; 2] {
    let p = theme.palette();
    let start = rgb(p.accent);
    let end = rgb(p.accent_end);
    match theme {
        Theme::SolarizedDark => [mix(start, end, weight), end],
        // Keep the original palette colors at the rim, with a lighter fill under the label.
        Theme::CyberpunkProtanopia | Theme::ArcaneProtanopia => {
            [start.lerp_to_gamma(end, 0.62), end].map(|color| mix(color, rgb(p.accent_ink), weight))
        }
        Theme::PaulTolMuted => {
            [rgb(0x88ccee), end].map(|color| mix(color, rgb(p.accent_ink), weight))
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
    let shape = if theme.is_glass() {
        glass_surface(
            painter,
            rect,
            17,
            theme,
            Surface::Action,
            control_reflection(response),
        )
    } else if matches!(
        theme,
        Theme::CyberpunkProtanopia | Theme::ArcaneProtanopia | Theme::PaulTolMuted
    ) {
        Shape::Vec(vec![
            gradient(painter, rect, 17, rgb(p.accent), rgb(p.accent_end), true),
            gradient(painter, rect.shrink(1.0), 16, start, end, true),
        ])
    } else if let Some(accent_border) = p.border_accent {
        Shape::Vec(vec![
            gradient(painter, rect, 17, start, end, true),
            Shape::rect_stroke(
                rect,
                17,
                Stroke::new(1.0_f32, fade(rgb(accent_border), 192)),
                egui::StrokeKind::Inside,
            ),
        ])
    } else {
        gradient(painter, rect, 17, start, end, true)
    };
    painter.set(index, shape);
    if response.has_focus() {
        if matches!(theme, Theme::CyberpunkProtanopia | Theme::ArcaneProtanopia) {
            ui.painter().rect_stroke(
                rect.expand(2.0),
                19,
                Stroke::new(1.0_f32, rgb(p.selected_line)),
                egui::StrokeKind::Outside,
            );
        }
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
    Action,
}

pub(crate) fn glass_fill(theme: Theme, surface: Surface) -> [Color32; 2] {
    let dark = theme == Theme::LiquidGlassDark;
    match (surface, dark) {
        (Surface::Header, _) => [Color32::TRANSPARENT; 2],
        (Surface::Card, false) => [fade(Color32::WHITE, 160), fade(rgb(0xe2f5ed), 182)],
        (Surface::Card, true) => [fade(rgb(0x123b30), 60), fade(rgb(0x071712), 79)],
        (Surface::List, false) => [fade(Color32::WHITE, 152), fade(rgb(0xe2f5ed), 174)],
        (Surface::List, true) => [fade(rgb(0x123b30), 55), fade(rgb(0x071712), 69)],
        (Surface::Action, false) => [rgb(0x046c4e), rgb(0x047857)],
        (Surface::Action, true) => [fade(rgb(0x1f8867), 77), fade(rgb(0x0c4438), 95)],
        (Surface::Overlay, false) => [fade(rgb(0xf4fcf8), 216), fade(rgb(0xe6f6ef), 225)],
        (Surface::Overlay, true) => [fade(rgb(0x12362b), 184), fade(rgb(0x061b14), 201)],
    }
}

fn control_reflection(response: &Response) -> u8 {
    if response.is_pointer_button_down_on() || response.has_focus() {
        38
    } else if response.hovered() {
        24
    } else {
        0
    }
}

pub(crate) fn glass_surface(
    painter: &Painter,
    rect: Rect,
    radius: u8,
    theme: Theme,
    surface: Surface,
    reflection_boost: u8,
) -> Shape {
    if matches!(surface, Surface::Header) || !rect.is_positive() {
        return Shape::Noop;
    }
    let dark = theme == Theme::LiquidGlassDark;
    let [start, end] = glass_fill(theme, surface);
    let shadow = egui::Shadow {
        offset: [0, 3],
        blur: 10,
        spread: 0,
        color: Color32::from_black_alpha(if matches!(surface, Surface::Overlay) {
            if dark { 66 } else { 42 }
        } else {
            19
        }),
    };
    if !dark {
        let mut shapes = vec![shadow.as_shape(rect, radius).into()];
        if matches!(surface, Surface::Action) {
            let weight = f32::from(reflection_boost) / 300.0;
            let fill = [
                mix(start, rgb(0x059669), weight),
                mix(end, rgb(0x059669), weight),
            ];
            shapes.push(gradient(
                painter,
                rect,
                radius,
                rgb(0x059669),
                rgb(0x10b981),
                true,
            ));
            shapes.push(gradient(
                painter,
                rect.shrink(1.0),
                radius.saturating_sub(1),
                fill[0],
                fill[1],
                true,
            ));
            shapes.push(glass_rim(
                painter,
                rect.shrink(0.5),
                radius,
                Color32::WHITE,
                145_u8.saturating_add(reflection_boost),
            ));
            return Shape::Vec(shapes);
        }
        shapes.push(gradient(painter, rect, radius, start, end, false));
        if reflection_boost > 0 {
            let mint_alpha = if reflection_boost >= 30 { 42 } else { 32 };
            shapes.push(Shape::rect_filled(
                rect,
                radius,
                fade(rgb(0x10b981), mint_alpha),
            ));
        }
        shapes.push(gradient(
            painter,
            rect.shrink(1.0),
            radius.saturating_sub(1),
            fade(Color32::WHITE, 20 + reflection_boost / 2),
            Color32::TRANSPARENT,
            false,
        ));
        shapes.push(glass_rim(
            painter,
            rect.shrink(0.5),
            radius,
            Color32::WHITE,
            230,
        ));
        let outer = if reflection_boost > 0 {
            fade(rgb(0x059669), 95)
        } else {
            fade(rgb(0x0f4c3a), 48)
        };
        shapes.push(Shape::rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, outer),
            egui::StrokeKind::Inside,
        ));
        return Shape::Vec(shapes);
    }
    let reflection = rgb(0xa5ffe1);
    let peak: u8 = 120;
    let sheen: u8 = 8;
    Shape::Vec(vec![
        shadow.as_shape(rect, radius).into(),
        gradient(painter, rect, radius, start, end, false),
        gradient(
            painter,
            rect.shrink(1.0),
            radius.saturating_sub(1),
            fade(reflection, sheen + reflection_boost / 3),
            Color32::TRANSPARENT,
            false,
        ),
        glass_rim(painter, rect, radius, reflection, peak + reflection_boost),
    ])
}

pub(crate) fn surface_shape(
    painter: &Painter,
    rect: Rect,
    radius: u8,
    theme: Theme,
    surface: Surface,
) -> Shape {
    if theme.is_glass() {
        return glass_surface(painter, rect, radius, theme, surface, 0);
    }
    // Header integrates seamlessly into the continuous window backdrop gradient, matching Liquid Glass Dark.
    if matches!(surface, Surface::Header) || !rect.is_positive() {
        return Shape::Noop;
    }
    let p = theme.palette();
    let dark = !theme.is_light_mode();
    let (top, bottom) = match surface {
        Surface::Header => unreachable!(),
        Surface::Card => (rgb(p.card), mix(rgb(p.card), rgb(p.list), 0.45)),
        Surface::Overlay | Surface::Action => (rgb(p.card), rgb(p.list)),
        Surface::List => (rgb(p.list), rgb(p.list)),
    };
    let shadow = egui::Shadow {
        offset: [0, 2],
        blur: 10,
        spread: 0,
        color: Color32::from_black_alpha(if matches!(surface, Surface::Overlay) {
            if dark { 64 } else { 32 }
        } else if dark {
            34
        } else {
            14
        }),
    };
    let border_alpha = if matches!(surface, Surface::Overlay) {
        if dark { 195 } else { 205 }
    } else if dark {
        138
    } else {
        162
    };
    let outer_border = if let Some(accent_border) = p.border_accent {
        if matches!(surface, Surface::Overlay) {
            fade(rgb(accent_border), if dark { 128 } else { 112 })
        } else if let Some(subtle) = p.border_subtle {
            fade(rgb(subtle), border_alpha)
        } else {
            fade(rgb(accent_border), if dark { 72 } else { 82 })
        }
    } else {
        fade(rgb(p.line), border_alpha)
    };
    let mut shapes = vec![
        shadow.as_shape(rect, radius).into(),
        gradient(painter, rect, radius, top, bottom, false),
        Shape::rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, outer_border),
            egui::StrokeKind::Inside,
        ),
    ];
    let inset = f32::from(radius).max(2.0);
    if rect.width() > 2.0 * inset {
        let hairline = p.border_accent.unwrap_or(p.selected_line);
        let hairline_alpha = if p.border_accent.is_some() {
            if dark { 78 } else { 86 }
        } else if dark {
            42
        } else {
            46
        };
        shapes.push(Shape::line_segment(
            [
                pos2(rect.left() + inset, rect.top() + 0.5),
                pos2(rect.right() - inset, rect.top() + 0.5),
            ],
            Stroke::new(1.0_f32, fade(rgb(hairline), hairline_alpha)),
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
    egui::Frame::menu(ui.style())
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

pub(crate) fn menu_option(ui: &mut Ui, selected: bool, label: &str) -> Response {
    let check_id = Id::new("menu-option-check");
    let text = if selected {
        RichText::new(label).strong()
    } else {
        RichText::new(label)
    };
    let mut atoms = Atoms::new(Atom::custom(check_id, Vec2::splat(14.0)));
    atoms.push_right(text);
    let result = egui::Button::selectable(selected, atoms)
        .gap(8.0)
        .atom_ui(ui);
    if let Some(rect) = result.rect(check_id) {
        let theme = Theme::current(ui);
        let box_rect = Rect::from_center_size(rect.center(), Vec2::splat(14.0));
        if selected {
            let accent = theme.link_color();
            ui.painter().rect_filled(box_rect, 3.5, accent);
            let luma = u32::from(accent.r()) * 299
                + u32::from(accent.g()) * 587
                + u32::from(accent.b()) * 114;
            let ink = if luma > 128_000 {
                rgb(0x0b161a)
            } else {
                Color32::WHITE
            };
            let point = |x, y| {
                pos2(
                    box_rect.left() + box_rect.width() * x,
                    box_rect.top() + box_rect.height() * y,
                )
            };
            ui.painter().add(Shape::line(
                vec![point(0.22, 0.52), point(0.42, 0.72), point(0.78, 0.30)],
                Stroke::new(1.8_f32, ink),
            ));
        } else {
            ui.painter().rect_stroke(
                box_rect,
                3.5,
                Stroke::new(1.3_f32, ui.visuals().weak_text_color()),
                egui::StrokeKind::Inside,
            );
        }
    }
    result.response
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
    if let Some(accent_border) = theme.palette().border_accent {
        ui.painter().rect_stroke(
            rect,
            4.0,
            Stroke::new(1.0_f32, fade(rgb(accent_border), 86)),
            egui::StrokeKind::Inside,
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EtaDisplay {
    Calculating,
    Remaining(u64),
}

pub(crate) struct EtaEstimator {
    started_at: std::time::Instant,
    last_sample_at: Option<std::time::Instant>,
    last_fraction: f32,
    ema_rate: Option<f32>,
}

impl EtaEstimator {
    pub(crate) fn start() -> Self {
        Self::start_at(std::time::Instant::now())
    }

    pub(crate) fn start_at(started_at: std::time::Instant) -> Self {
        Self {
            started_at,
            last_sample_at: None,
            last_fraction: 0.0,
            ema_rate: None,
        }
    }

    pub(crate) fn update(&mut self, fraction: f32, now: std::time::Instant) -> EtaDisplay {
        let frac = fraction.clamp(0.0, 1.0);
        if frac >= 1.0 {
            return EtaDisplay::Remaining(0);
        }
        let elapsed = now.saturating_duration_since(self.started_at).as_secs_f32();
        if frac < 0.03 || elapsed < 1.5 {
            if self.last_sample_at.is_none() && frac > 0.0 {
                self.last_sample_at = Some(now);
                self.last_fraction = frac;
            }
            return EtaDisplay::Calculating;
        }

        if let Some(prev_at) = self.last_sample_at {
            let dt = now.saturating_duration_since(prev_at).as_secs_f32();
            let df = frac - self.last_fraction;
            if dt >= 0.15 && df > 0.002 {
                let inst_rate = df / dt;
                self.ema_rate = Some(match self.ema_rate {
                    Some(prev) => prev * 0.75 + inst_rate * 0.25,
                    None => (frac / elapsed) * 0.5 + inst_rate * 0.5,
                });
                self.last_sample_at = Some(now);
                self.last_fraction = frac;
            }
        } else {
            self.last_sample_at = Some(now);
            self.last_fraction = frac;
        }

        let rate = self.ema_rate.unwrap_or(frac / elapsed);
        if rate <= 1e-6 {
            return EtaDisplay::Calculating;
        }
        let secs = ((1.0 - frac) / rate).round().max(1.0) as u64;
        EtaDisplay::Remaining(secs)
    }
}

pub(crate) fn context_menu_item(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    shortcut: &str,
    enabled: bool,
    disabled_reason: Option<&str>,
) -> Response {
    let scale = crate::theme::FontScale::current(ui);
    let height = (28.0 * scale.factor()).round();
    let width = ui.available_width().max((224.0 * scale.factor()).round());
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, height),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    if enabled && response.hovered() {
        let fill = ui.visuals().selection.bg_fill;
        ui.painter().rect_filled(rect, 6.0, fill);
        ui.painter().rect_stroke(
            rect,
            6.0,
            Stroke::new(1.0_f32, ui.visuals().hyperlink_color.gamma_multiply(0.45)),
            egui::StrokeKind::Inside,
        );
    }
    let fg = if enabled {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color().gamma_multiply(0.6)
    };
    let icon_color = if enabled {
        ui.visuals().text_color().gamma_multiply(0.88)
    } else {
        ui.visuals().weak_text_color().gamma_multiply(0.5)
    };
    let icon_rect = Rect::from_center_size(
        pos2(rect.left() + 14.0, rect.center().y),
        Vec2::splat((15.0 * scale.factor()).round()),
    );
    icon.paint(ui.painter(), icon_rect, icon_color);
    ui.painter().text(
        pos2(rect.left() + 30.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(scale.size(13.5)),
        fg,
    );
    if !shortcut.is_empty() {
        ui.painter().text(
            pos2(rect.right() - 10.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            shortcut,
            egui::FontId::proportional(scale.size(12.0)),
            ui.visuals()
                .weak_text_color()
                .gamma_multiply(if enabled { 0.9 } else { 0.5 }),
        );
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if !enabled
        && let Some(reason) = disabled_reason
        && !reason.is_empty()
    {
        return response.on_hover_text(reason);
    }
    response
}

pub(crate) fn format_eta(seconds: u64) -> String {
    if seconds < 60 {
        format!("~{}s", seconds.max(1))
    } else if seconds < 3600 {
        format!("~{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("~{}h {:02}m", seconds / 3600, (seconds % 3600) / 60)
    }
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
        for (point, normal) in rounded_edge(rect, radius) {
            mesh.colored_vertex(point - normal * half_pixel, color_at(point));
            mesh.colored_vertex(point + normal * half_pixel, Color32::TRANSPARENT);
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

fn rounded_edge(rect: Rect, radius: f32) -> impl Iterator<Item = (Pos2, Vec2)> {
    let corners = [
        rect.right_top() + vec2(-radius, radius),
        rect.right_bottom() - Vec2::splat(radius),
        rect.left_bottom() + vec2(radius, -radius),
        rect.left_top() + Vec2::splat(radius),
    ];
    corners
        .into_iter()
        .enumerate()
        .flat_map(move |(quarter, center)| {
            (0..=24).map(move |step| {
                let angle =
                    (quarter as f32 - 1.0 + step as f32 / 24.0) * std::f32::consts::FRAC_PI_2;
                let normal = vec2(angle.cos(), angle.sin());
                (center + normal * radius, normal)
            })
        })
}

fn glass_rim(painter: &Painter, rect: Rect, radius: u8, color: Color32, peak: u8) -> Shape {
    let radius = f32::from(radius).min(rect.size().min_elem() * 0.5);
    let pixel = (1.0 / painter.pixels_per_point()).min(radius * 0.6);
    let mut mesh = egui::epaint::Mesh::default();
    for (point, normal) in rounded_edge(rect, radius) {
        let top = (1.0 - (point.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
        let diagonal = ((normal.x + normal.y).abs() * std::f32::consts::FRAC_1_SQRT_2).powi(4);
        let intensity = (0.24 + 0.45 * top + 0.54 * diagonal).min(1.0);
        mesh.colored_vertex(point + normal * (pixel * 0.25), Color32::TRANSPARENT);
        mesh.colored_vertex(
            point - normal * (pixel * 0.6),
            fade(color, (f32::from(peak) * intensity) as u8),
        );
        mesh.colored_vertex(point - normal * (pixel * 1.55), Color32::TRANSPARENT);
    }
    let count = mesh.vertices.len() as u32;
    for a in (0..count).step_by(3) {
        let b = (a + 3) % count;
        for edge in 0..2 {
            mesh.add_triangle(a + edge, b + edge, a + edge + 1);
            mesh.add_triangle(a + edge + 1, b + edge, b + edge + 1);
        }
    }
    Shape::mesh(mesh)
}

pub fn brand(ui: &mut Ui, size: f32) {
    let theme = Theme::current(ui);
    let p = theme.palette();
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    if theme.is_glass() {
        paint_surface(ui.painter(), rect, 15, theme, Surface::Action);
        let icon_color = if theme == Theme::LiquidGlass {
            rgb(p.accent_ink)
        } else {
            theme.link_color()
        };
        Icon::Brand.paint(ui.painter(), rect.shrink(size * 0.19), icon_color);
        return;
    }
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

pub(crate) fn drag_threshold() -> f32 {
    #[cfg(windows)]
    {
        crate::clipboard::drag_threshold()
    }
    #[cfg(not(windows))]
    {
        6.0
    }
}

pub(crate) fn should_start_drag(origin: Pos2, current: Pos2) -> bool {
    let threshold = drag_threshold();
    origin.distance_sq(current) >= threshold * threshold
}

pub(crate) fn search_field(
    ui: &mut Ui,
    id: Id,
    query: &mut String,
    hint: &str,
    width: f32,
) -> bool {
    let mut box_frame =
        frame(ui, egui::Margin::symmetric(8, 0), 8).fill(ui.visuals().extreme_bg_color);
    if ui.ctx().memory(|memory| memory.has_focus(id)) {
        box_frame = box_frame.stroke(Stroke::new(1.0_f32, ui.visuals().hyperlink_color));
    }
    let inner_width = (width - 18.0).max(40.0);
    let height = 32.0;
    box_frame
        .show(ui, |ui| {
            ui.set_max_width(inner_width);
            ui.allocate_ui_with_layout(
                vec2(inner_width, height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(15.0), egui::Sense::hover());
                    Icon::Search.paint(ui.painter(), rect, ui.visuals().weak_text_color());
                    let text_width = (inner_width - 23.0).max(24.0);
                    ui.add_sized(
                        [text_width, height],
                        egui::TextEdit::singleline(query)
                            .id(id)
                            .desired_width(text_width)
                            .hint_text(hint)
                            .margin(egui::Margin::ZERO)
                            .vertical_align(egui::Align::Center)
                            .frame(egui::Frame::NONE),
                    )
                    .changed()
                },
            )
            .inner
        })
        .inner
}

pub(crate) fn drag_ghost(
    ctx: &egui::Context,
    pos: Pos2,
    icon: Icon,
    label: &str,
    count: usize,
    theme: Theme,
) {
    let progress = ctx.animate_bool_with_time(Id::new("drag-ghost-scale"), true, 0.12);
    let offset = vec2(14.0, 14.0) + vec2(0.0, (1.0 - progress) * 4.0);
    let text = if count > 1 {
        format!("{count} · {label}")
    } else {
        label.to_owned()
    };
    egui::Area::new(Id::new("drag-ghost-badge"))
        .order(egui::Order::Tooltip)
        .interactable(false)
        .fixed_pos(pos + offset)
        .show(ctx, |ui| {
            let slot = ui.painter().add(Shape::Noop);
            let inner = egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (icon_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
                        icon.paint(ui.painter(), icon_rect, ui.visuals().hyperlink_color);
                        ui.add(
                            egui::Label::new(RichText::new(text).strong())
                                .truncate()
                                .selectable(false),
                        );
                    });
                });
            let shape = surface_shape(
                ui.painter(),
                inner.response.rect,
                12,
                theme,
                Surface::Overlay,
            );
            ui.painter().set(slot, shape);
        });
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

    #[cfg(windows)]
    #[test]
    fn unified_window_controls_align_with_header_actions() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1060.0, 675.0))),
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| {
            ui.horizontal(|ui| {
                brand(ui, 32.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (non_max, maximize) =
                        window_controls(ui, crate::i18n::Lang::Pt, Some((false, false)));
                    assert_eq!(non_max.len(), 2);
                    let max_rect = maximize.expect("maximize rect should be reported");
                    let action_btn =
                        action(ui, Icon::Open, "Abrir arquivo", true, ButtonStyle::Primary);
                    assert!(max_rect.height() >= action_btn.rect.height());
                    assert!(max_rect.left() > non_max[0].left());
                    assert!(non_max[1].left() > max_rect.left());
                });
            });
        });
    }

    #[test]
    fn menu_option_paints_checkmark_only_for_selected_item() {
        let ctx = egui::Context::default();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let active = menu_option(ui, true, "Turbo");
            let inactive = menu_option(ui, false, "Auto");
            assert!(active.rect.width() > 0.0);
            assert!(inactive.rect.width() > 0.0);
        });
        let count_checkmarks = |shapes: &[egui::epaint::ClippedShape]| -> usize {
            fn walk(shape: &Shape) -> usize {
                match shape {
                    Shape::Path(path) if path.points.len() == 3 && !path.closed => 1,
                    Shape::Vec(items) => items.iter().map(walk).sum(),
                    _ => 0,
                }
            }
            shapes.iter().map(|clipped| walk(&clipped.shape)).sum()
        };
        assert_eq!(count_checkmarks(&output.shapes), 1);
    }

    #[test]
    fn search_field_centers_icon_and_text_edit() {
        let ctx = egui::Context::default();
        let mut query = String::new();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let changed = search_field(
                ui,
                Id::new("test-search"),
                &mut query,
                "Filter this folder",
                200.0,
            );
            assert!(!changed);
        });
        let mut icon_cy = None;
        let mut text_cy = None;
        for placed in &output.shapes {
            if let Shape::Text(t) = &placed.shape {
                let s = t.galley.text();
                let cy = t.pos.y + t.galley.size().y * 0.5;
                if s == Icon::Search.glyph() {
                    icon_cy = Some(t.pos.y + t.galley.size().y * 0.5);
                } else if s == "Filter this folder" {
                    text_cy = Some(cy);
                }
            }
        }
        let diff = (icon_cy.unwrap() - text_cy.unwrap()).abs();
        assert!(diff <= 2.5, "icon_cy={icon_cy:?} vs text_cy={text_cy:?}");
    }

    #[test]
    fn seamless_header_has_no_border_and_sheen_fades_to_zero() {
        let ctx = egui::Context::default();
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(1060.0, 675.0));
        let header_rect = Rect::from_min_size(Pos2::ZERO, vec2(1060.0, 48.0));
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.painter();
            for theme in Theme::all() {
                assert!(matches!(
                    surface_shape(painter, header_rect, 0, theme, Surface::Header),
                    Shape::Noop
                ));
                if !theme.is_glass() {
                    let Shape::Mesh(mesh) = header_sheen_mesh(bounds, theme) else {
                        panic!(
                            "solid theme {} should render a header sheen mesh",
                            theme.key()
                        );
                    };
                    assert!(mesh.is_valid());
                    assert!(mesh.vertices.first().unwrap().color.a() > 0);
                    assert_eq!(mesh.vertices.last().unwrap().color.a(), 0);
                }
            }
        });
    }

    #[test]
    fn eta_estimator_smooths_and_formats_durations() {
        use std::time::{Duration, Instant};

        assert_eq!(format_eta(0), "~1s");
        assert_eq!(format_eta(18), "~18s");
        assert_eq!(format_eta(85), "~1m 25s");
        assert_eq!(format_eta(3840), "~1h 04m");

        let t0 = Instant::now();
        // Under 1.5s or <3% always reports Calculating.
        let mut early_low = EtaEstimator::start_at(t0);
        assert_eq!(
            early_low.update(0.02, t0 + Duration::from_secs(2)),
            EtaDisplay::Calculating
        );
        let mut eta = EtaEstimator::start_at(t0);
        assert_eq!(
            eta.update(0.10, t0 + Duration::from_millis(800)),
            EtaDisplay::Calculating
        );

        // Steady 10%/s -> at t=2s (20%), ~8-9s remaining.
        let sample1 = eta.update(0.20, t0 + Duration::from_secs(2));
        assert!(matches!(sample1, EtaDisplay::Remaining(s) if (7..=9).contains(&s)));

        // Sudden spike is smoothed by EMA rather than jumping erratically (4s vs unsmoothed 2s).
        let sample2 = eta.update(0.45, t0 + Duration::from_secs(3));
        assert!(matches!(sample2, EtaDisplay::Remaining(s) if (3..=6).contains(&s)));
        assert_eq!(
            eta.update(1.0, t0 + Duration::from_secs(6)),
            EtaDisplay::Remaining(0)
        );
    }

    #[test]
    fn configure_fonts_registers_system_fallback_with_cjk_glyphs() {
        let paths = crate::platform::system_fallback_font_paths();
        assert!(
            !paths.is_empty(),
            "expected at least one dynamically discovered system font path"
        );
        let ctx = egui::Context::default();
        configure_fonts(&ctx);
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            let font_id = egui::FontId::proportional(14.0);
            let missing_cjk: Vec<char> = "中文测试日本語かな"
                .chars()
                .filter(|&ch| !ui.fonts_mut(|f| f.has_glyph(&font_id, ch)))
                .collect();
            assert!(
                missing_cjk.is_empty(),
                "missing glyphs after configure_fonts: {missing_cjk:?} (discovered paths: {paths:?})"
            );
        });
    }
}
