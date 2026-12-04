use eframe::egui::{
    self, Atom, Atoms, Color32, Id, Painter, Pos2, Rect, Response, RichText, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};

#[derive(Clone, Copy)]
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
    Folder,
    File,
    Lock,
    Up,
    Search,
    Chevron,
}

impl Icon {
    pub fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        let position = |x: f32, y: f32| {
            pos2(
                rect.left() + rect.width() * x / 24.0,
                rect.top() + rect.height() * y / 24.0,
            )
        };
        let stroke = Stroke::new(f32::max(rect.width() * 0.085, 1.0), color);
        let line = |points: &[(f32, f32)]| {
            let points = points.iter().map(|&(x, y)| position(x, y)).collect();
            painter.add(Shape::line(points, stroke));
        };
        let outline = |left, top, right, bottom| {
            painter.rect_stroke(
                Rect::from_min_max(position(left, top), position(right, bottom)),
                2.0,
                stroke,
                StrokeKind::Middle,
            );
        };
        let folder = || {
            let corners = [
                (2., 7.),
                (2., 5.),
                (9., 5.),
                (12., 8.),
                (22., 8.),
                (22., 19.),
                (2., 19.),
            ];
            painter.rect_filled(
                Rect::from_min_max(position(2., 8.), position(22., 19.)),
                2.0,
                fade(color, 27),
            );
            line(&[
                corners[0], corners[1], corners[2], corners[3], corners[4], corners[5], corners[6],
                corners[0],
            ]);
        };
        let circle = |radius: f32| {
            painter.circle_stroke(rect.center(), rect.width() * radius / 24.0, stroke);
        };
        match self {
            Self::Folder => folder(),
            Self::Open => {
                line(&[
                    (2., 18.),
                    (2., 5.),
                    (9., 5.),
                    (12., 8.),
                    (20., 8.),
                    (20., 11.),
                ]);
                line(&[
                    (2., 18.),
                    (6., 11.),
                    (23., 11.),
                    (19., 19.),
                    (2., 19.),
                    (2., 18.),
                ]);
            }
            Self::File | Self::New => {
                line(&[
                    (6., 3.),
                    (14., 3.),
                    (19., 8.),
                    (19., 21.),
                    (6., 21.),
                    (6., 3.),
                ]);
                line(&[(14., 3.), (14., 8.), (19., 8.)]);
                line(&[(9., 14.), (16., 14.)]);
                if matches!(self, Self::New) {
                    line(&[(12.5, 10.5), (12.5, 17.5)]);
                } else {
                    line(&[(9., 17.), (14., 17.)]);
                }
            }
            Self::Stack => {
                line(&[(2., 8.), (12., 3.), (22., 8.), (12., 13.), (2., 8.)]);
                line(&[(2., 12.), (12., 17.), (22., 12.)]);
                line(&[(2., 16.), (12., 21.), (22., 16.)]);
            }
            Self::Globe => {
                circle(9.);
                line(&[(3., 12.), (21., 12.)]);
                line(&[(12., 3.), (9., 7.), (8., 12.), (9., 17.), (12., 21.)]);
                line(&[(12., 3.), (15., 7.), (16., 12.), (15., 17.), (12., 21.)]);
            }
            Self::Settings => {
                let spokes = (0..32).map(|i| {
                    let angle = i as f32 * std::f32::consts::TAU / 32.0;
                    let r = if i % 4 == 1 || i % 4 == 2 { 10.0 } else { 8.0 };
                    (12.0 + r * angle.cos(), 12.0 + r * angle.sin())
                });
                let points = spokes.chain([(20., 12.)]).collect::<Vec<_>>();
                line(&points);
                circle(3.);
            }
            Self::Update => {
                line(&[
                    (20., 9.),
                    (17., 5.),
                    (13., 3.5),
                    (8., 4.5),
                    (4., 8.),
                    (3., 12.),
                ]);
                line(&[(20., 4.), (20., 9.), (15., 9.)]);
                line(&[
                    (4., 15.),
                    (7., 19.),
                    (11., 20.5),
                    (16., 19.5),
                    (20., 16.),
                    (21., 12.),
                ]);
                line(&[(4., 20.), (4., 15.), (9., 15.)]);
            }
            Self::Extract | Self::Selection => {
                line(&[(12., 2.), (12., 14.)]);
                line(&[(7.5, 10.), (12., 14.5), (16.5, 10.)]);
                line(&[(3., 15.), (3., 20.), (21., 20.), (21., 15.)]);
                if matches!(self, Self::Selection) {
                    line(&[(4., 4.), (4., 7.)]);
                    line(&[(20., 4.), (20., 7.)]);
                }
            }
            Self::Copy => {
                line(&[(6., 17.), (3., 17.), (3., 3.), (16., 3.), (16., 6.)]);
                outline(8., 8., 21., 21.);
            }
            Self::Plus => {
                circle(9.);
                line(&[(12., 7.), (12., 17.)]);
                line(&[(7., 12.), (17., 12.)]);
            }
            Self::Trash => {
                line(&[(3., 6.), (21., 6.)]);
                line(&[(9., 6.), (9., 3.), (15., 3.), (15., 6.)]);
                line(&[(6., 7.), (7., 20.), (17., 20.), (18., 7.)]);
                line(&[(10., 10.), (10., 16.)]);
                line(&[(14., 10.), (14., 16.)]);
            }
            Self::Shield => {
                line(&[
                    (12., 2.),
                    (21., 6.),
                    (20., 13.),
                    (17., 18.),
                    (12., 22.),
                    (7., 18.),
                    (4., 13.),
                    (3., 6.),
                    (12., 2.),
                ]);
                line(&[(8., 12.), (11., 15.), (16., 9.)]);
            }
            Self::Lock => {
                outline(5., 10., 19., 21.);
                line(&[
                    (8., 10.),
                    (8., 6.),
                    (10., 3.),
                    (14., 3.),
                    (16., 6.),
                    (16., 10.),
                ]);
                line(&[(12., 14.), (12., 17.)]);
            }
            Self::Up => {
                line(&[(12., 21.), (12., 4.)]);
                line(&[(6., 10.), (12., 4.), (18., 10.)]);
            }
            Self::Search => {
                painter.circle_stroke(position(10., 10.), rect.width() * 6.0 / 24.0, stroke);
                line(&[(14.5, 14.5), (21., 21.)]);
            }
            Self::Chevron => line(&[(4., 9.), (12., 17.), (20., 9.)]),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub enum ButtonStyle {
    #[default]
    Plain,
    Primary,
    Compact,
    Dropdown,
}

pub fn action(ui: &mut Ui, icon: Icon, label: &str, enabled: bool, style: ButtonStyle) -> Response {
    let compact = matches!(style, ButtonStyle::Compact);
    let primary = matches!(style, ButtonStyle::Primary);
    let icon_id = Id::new("action-icon");
    let arrow_id = Id::new("action-arrow");
    let mut atoms = Atoms::new(Atom::custom(icon_id, Vec2::splat(16.0)));
    let accent = ui.visuals().hyperlink_color;
    let ink = if ui.visuals().dark_mode {
        Color32::from_rgb(21, 28, 36)
    } else {
        Color32::WHITE
    };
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
    let mut button = egui::Button::new(atoms)
        .gap(6.0)
        .corner_radius(8)
        .min_size(vec2(if compact { 36.0 } else { 0.0 }, 34.0));
    if primary {
        button = button
            .fill(accent)
            .stroke(Stroke::new(1.0_f32, mix(accent, ink, 0.18)));
    }
    let response = ui.add_enabled(enabled, |ui: &mut Ui| {
        let result = button.atom_ui(ui);
        let color = if !enabled {
            ui.visuals().weak_text_color()
        } else if primary {
            ink
        } else {
            accent
        };
        if let Some(rect) = result.rect(icon_id) {
            icon.paint(ui.painter(), rect, color);
        }
        if let Some(rect) = result.rect(arrow_id) {
            Icon::Chevron.paint(ui.painter(), rect, ui.visuals().weak_text_color());
        }
        if enabled && ui.is_rect_visible(result.rect) {
            let rect = result.rect;
            ui.painter().line_segment(
                [
                    pos2(rect.left() + 9.0, rect.top() + 1.0),
                    pos2(rect.right() - 9.0, rect.top() + 1.0),
                ],
                Stroke::new(1.0_f32, fade(Color32::WHITE, if primary { 62 } else { 22 })),
            );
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

pub fn backdrop(ui: &Ui) {
    let bounds = ui.max_rect().intersect(ui.clip_rect());
    let painter = ui.painter().with_clip_rect(bounds);
    let visuals = ui.visuals();
    painter.rect_filled(bounds, 0.0, visuals.panel_fill);
    let strength = if visuals.dark_mode { 58 } else { 38 };
    glow(
        &painter,
        bounds.lerp_inside(vec2(0.18, 0.18)),
        bounds.size() * vec2(0.59, 0.79),
        visuals.hyperlink_color,
        strength,
    );
    glow(
        &painter,
        bounds.lerp_inside(vec2(0.86, 0.67)),
        bounds.size() * vec2(0.50, 0.72),
        Color32::from_rgb(63, 211, 174),
        strength - 10,
    );
}

fn glow(painter: &Painter, center: Pos2, radius: Vec2, color: Color32, opacity: u8) {
    const STEPS: u32 = 32;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, fade(color, opacity));
    for (size, alpha) in [(0.55, opacity / 3), (1.0, 0)] {
        for i in 0..STEPS {
            let angle = i as f32 * std::f32::consts::TAU / STEPS as f32;
            mesh.colored_vertex(
                center + vec2(angle.cos(), angle.sin()) * radius * size,
                fade(color, alpha),
            );
        }
    }
    for i in 0..STEPS {
        let current = i + 1;
        let next = (i + 1) % STEPS + 1;
        mesh.add_triangle(0, current, next);
        mesh.add_triangle(current, current + STEPS, next);
        mesh.add_triangle(next, current + STEPS, next + STEPS);
    }
    painter.add(Shape::mesh(mesh));
}

pub fn brand(ui: &mut Ui, size: f32) {
    let id = Id::new("mithrilzip-logo");
    let cached = ui
        .ctx()
        .data(|data| data.get_temp::<egui::TextureHandle>(id));
    let texture = cached.or_else(|| {
        let icon =
            eframe::icon_data::from_png_bytes(include_bytes!("../assets/mithrilzip.png")).ok()?;
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [icon.width as usize, icon.height as usize],
            &icon.rgba,
        );
        let texture = ui
            .ctx()
            .load_texture("MithrilZip logo", image, egui::TextureOptions::LINEAR);
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, texture.clone()));
        Some(texture)
    });
    if let Some(texture) = texture {
        ui.add(egui::Image::new((texture.id(), Vec2::splat(size))));
    } else {
        ui.allocate_space(Vec2::splat(size));
    }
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
