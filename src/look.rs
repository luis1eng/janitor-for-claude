//! Colors, fonts and the pieces that the window is made of.
use crate::icon::{self, Icon};
use crate::lang::t;
use crate::system;
use eframe::egui::{self, Color32, FontFamily, FontId, Margin, RichText, Stroke, TextStyle, Vec2, vec2};
use std::sync::Arc;

pub struct Look {
    pub page: Color32,
    pub menu: Color32,
    pub card: Color32,
    pub soft: Color32,
    pub softer: Color32,
    pub off: Color32,
    pub line: Color32,
    pub ink: Color32,
    pub dim: Color32,
    pub blue: Color32,
    pub violet: Color32,
    pub teal: Color32,
    pub orange: Color32,
    pub on_blue: Color32,
    pub on_violet: Color32,
    pub on_teal: Color32,
    pub on_orange: Color32,
}

const fn hex(color: u32) -> Color32 {
    Color32::from_rgb((color >> 16) as u8, (color >> 8) as u8, color as u8)
}

const DARK: Look = Look {
    page: hex(0x21211d),
    menu: hex(0x131311),
    card: hex(0x2c2c28),
    soft: hex(0x3a3a36),
    softer: hex(0x4a4a45),
    off: hex(0x6e6e68),
    line: hex(0x42423e),
    ink: hex(0xf9f9f8),
    dim: hex(0xc1c1bf),
    blue: hex(0x7cbcf2),
    violet: hex(0xbba9f7),
    teal: hex(0x5fcbb0),
    orange: hex(0xf29a62),
    on_blue: hex(0x1d3047),
    on_violet: hex(0x302a48),
    on_teal: hex(0x1b3731),
    on_orange: hex(0x43291b),
};
const LIGHT: Look = Look {
    page: hex(0xf9f9f8),
    menu: hex(0xf2f2f1),
    card: hex(0xffffff),
    soft: hex(0xeeeeec),
    softer: hex(0xdfdfdd),
    off: hex(0x9b9b97),
    line: hex(0xe2e2e0),
    ink: hex(0x131311),
    dim: hex(0x55554f),
    blue: hex(0x1b64be),
    violet: hex(0x6a4fc4),
    teal: hex(0x12705b),
    orange: hex(0xb84a14),
    on_blue: hex(0xdfeefd),
    on_violet: hex(0xece6fc),
    on_teal: hex(0xdbf4ec),
    on_orange: hex(0xfde8dc),
};
/// Dark enough for white text on top.
pub const BLUE: Color32 = hex(0x1b64be);
pub const RED: Color32 = hex(0xb02020);
/// Neighbours, also the last and the first, checked for color blindness on both backgrounds.
pub const SLICES: [Color32; 5] = [hex(0x3987e5), hex(0xd95926), hex(0x199e70), hex(0x9085e9), hex(0xc98500)];

/// Height of whatever can be pressed.
const TALL: f32 = 40.0;
pub const SMALL: f32 = 13.5;

pub fn of(ui: &egui::Ui) -> &'static Look {
    if ui.visuals().dark_mode { &DARK } else { &LIGHT }
}

fn medium() -> FontFamily {
    FontFamily::Name("medium".into())
}

fn heavy() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn bold(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).family(heavy()).size(size)
}

pub fn dim(ui: &egui::Ui, text: impl Into<String>) -> RichText {
    RichText::new(text).size(SMALL).color(of(ui).dim)
}

/// Chinese, Japanese and what else Figtree lacks come from the fonts of egui and of the system.
pub fn fonts(ctx: &egui::Context, japanese: bool) {
    static FIGTREE: &[u8] = include_bytes!("../assets/figtree/Figtree.ttf");
    let mut fonts = egui::FontDefinitions::default();
    let mut others = fonts.families[&FontFamily::Proportional].clone();
    // The two languages draw some shared characters differently: the first font wins.
    let languages: &[bool] = if japanese { &[true, false] } else { &[false] };
    for language in languages {
        let name = format!("japanese {language}");
        if let Some((bytes, index)) = system::font(*language) {
            fonts.font_data.insert(name.clone(), Arc::new(egui::FontData { index, ..egui::FontData::from_owned(bytes) }));
            others.push(name);
        }
    }
    for (family, weight) in [(FontFamily::Proportional, 400.0), (medium(), 500.0), (heavy(), 600.0)] {
        let tweak = egui::FontTweak { coords: egui::epaint::text::VariationCoords::new([(b"wght", weight)]), ..Default::default() };
        let name = format!("figtree {weight}");
        fonts.font_data.insert(name.clone(), Arc::new(egui::FontData::from_static(FIGTREE).tweak(tweak)));
        fonts.families.insert(family, std::iter::once(name).chain(others.iter().cloned()).collect());
    }
    ctx.set_fonts(fonts);
}

pub fn style(ctx: &egui::Context) {
    for (theme, look) in [(egui::Theme::Dark, &DARK), (egui::Theme::Light, &LIGHT)] {
        ctx.style_mut_of(theme, |style| {
            style.text_styles = [
                (TextStyle::Small, FontId::proportional(SMALL)),
                (TextStyle::Body, FontId::proportional(15.0)),
                (TextStyle::Button, FontId::new(14.0, medium())),
                (TextStyle::Heading, FontId::new(21.0, heavy())),
                (TextStyle::Monospace, FontId::monospace(14.0)),
            ]
            .into();
            style.spacing.item_spacing = vec2(10.0, 6.0);
            style.spacing.button_padding = vec2(16.0, 8.0);
            style.spacing.icon_width = 20.0;
            style.spacing.icon_width_inner = 12.0;
            style.visuals.disabled_alpha = 0.45;
            let visuals = &mut style.visuals;
            visuals.panel_fill = look.page;
            visuals.window_fill = look.card;
            visuals.window_stroke = Stroke::new(1.0, look.line);
            visuals.menu_corner_radius = 12.into();
            visuals.override_text_color = Some(look.ink);
            visuals.weak_text_color = Some(look.dim);
            visuals.hyperlink_color = look.blue;
            visuals.warn_fg_color = look.orange;
            visuals.error_fg_color = look.orange;
            visuals.extreme_bg_color = look.card;
            visuals.selection.bg_fill = look.on_blue;
            visuals.selection.stroke = Stroke::new(1.5, look.blue);
            for (widget, fill) in [(&mut visuals.widgets.inactive, look.soft), (&mut visuals.widgets.hovered, look.softer), (&mut visuals.widgets.active, look.softer), (&mut visuals.widgets.open, look.softer)] {
                widget.weak_bg_fill = fill;
                widget.bg_fill = fill;
                widget.bg_stroke = Stroke::NONE;
                widget.fg_stroke = Stroke::new(1.5, look.ink);
                widget.corner_radius = 10.into();
                widget.expansion = 0.0;
            }
            // Where the keyboard is.
            visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, look.off);
            visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, look.line);
        });
    }
}

pub fn button<'a>(text: &str) -> egui::Button<'a> {
    egui::Button::new(text.to_string()).wrap_mode(egui::TextWrapMode::Extend).min_size(vec2(0.0, TALL))
}

pub fn filled<'a>(text: &str, color: Color32) -> egui::Button<'a> {
    egui::Button::new(RichText::new(text).color(Color32::WHITE)).wrap_mode(egui::TextWrapMode::Extend).min_size(vec2(0.0, TALL)).fill(color)
}

pub fn link(ui: &mut egui::Ui, text: &str, page: &str) {
    ui.hyperlink_to(RichText::new(text).size(14.0).color(of(ui).blue), page).on_hover_text(page);
}

/// `label` says what it does to those who cannot see it, and to the rest when they stop on it.
pub fn icon_button(ui: &mut egui::Ui, icon: &Icon, side: f32, frame: bool, label: &str) -> egui::Response {
    let look = of(ui);
    let mut button = egui::Button::new("").min_size(Vec2::splat(side));
    if frame {
        button = button.fill(look.card).stroke(Stroke::new(1.0, look.line)).corner_radius(12);
    } else {
        button = button.fill(Color32::TRANSPARENT);
    }
    let response = ui.add(button);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    icon.paint(ui, egui::Rect::from_center_size(response.rect.center(), Vec2::splat(20.0)), look.ink, Some(&response));
    response.on_hover_text(label)
}

pub fn card(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    let look = of(ui);
    egui::Frame::new().fill(look.card).stroke(Stroke::new(1.0, look.line)).corner_radius(14).inner_margin(Margin::symmetric(16, 13)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        content(ui);
    });
}

/// Blue when ticked, so that both states are clear on any background.
pub fn tick(ui: &mut egui::Ui, ticked: &mut bool, text: impl Into<egui::WidgetText>) -> egui::Response {
    let look = of(ui);
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        for widget in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active] {
            widget.bg_fill = if *ticked { BLUE } else { look.card };
            widget.bg_stroke = Stroke::new(1.5, if *ticked { BLUE } else { look.off });
            widget.fg_stroke = Stroke::new(2.0, Color32::WHITE);
            widget.corner_radius = 5.into();
        }
        ui.add(egui::Checkbox::new(ticked, text.into()))
    })
    .inner
}

/// A line of buttons at the right.
pub fn at_right<R>(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), TALL), egui::Layout::right_to_left(egui::Align::Center), content).inner
}

/// A quiet box inside a card or a dialog, or a notice.
pub fn boxed<R>(ui: &mut egui::Ui, fill: Color32, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(12)
        .inner_margin(Margin::symmetric(14, 11))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            content(ui)
        })
        .inner
}

/// What can be done with a row. `show` returns the position of the one that was pressed.
pub enum Control<'a> {
    /// Whether it is on, and what pressing it does.
    Switch(bool, String),
    Link(&'a str, &'a str),
    Button(&'a str),
    Primary(&'a str),
}

pub struct Row<'a> {
    pub icon: &'a Icon,
    pub tint: Color32,
    pub ink: Color32,
    pub name: &'a str,
    pub name_ink: Color32,
    pub meta: String,
    pub notes: Vec<(String, Color32)>,
    pub controls: Vec<Control<'a>>,
}

type Content<'a> = &'a mut dyn FnMut(&mut egui::Ui);

impl Row<'_> {
    /// `below` is always in sight and `more`, only when it is opened.
    pub fn show(self, ui: &mut egui::Ui, id: impl std::hash::Hash, tick: Option<&mut bool>, below: Option<Content>, more: Option<Content>) -> Option<usize> {
        const TILE: f32 = 44.0;
        const SWITCH: Vec2 = vec2(54.0, TALL);
        let look = of(ui);
        let id = ui.scope_id().with(egui::Id::unique(("row", egui::util::hash(id))));
        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
        let mut pressed = None;
        card(ui, |ui| {
            let width = |ui: &egui::Ui, text: &str| ui.painter().layout_no_wrap(text.into(), TextStyle::Button.resolve(ui.style()), look.ink).size().x;
            let gap = ui.spacing().item_spacing.x;
            let needed: f32 = self.controls.iter().map(|control| gap + match control {
                Control::Switch(..) => SWITCH.x,
                Control::Link(text, _) => width(ui, text) + 8.0,
                Control::Button(text) | Control::Primary(text) => width(ui, text) + 32.0,
            }).sum::<f32>() + if more.is_some() { gap + TALL } else { 0.0 };
            let mut controls = |ui: &mut egui::Ui, state: &mut egui::collapsing_header::CollapsingState| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                if more.is_some() {
                    let label = format!("{}: {}", t("What it stores and where"), self.name);
                    let turned = (Vec2::ZERO, 180.0 * state.openness(ui.ctx()), 1.0);
                    let response = ui.add(egui::Button::new("").min_size(Vec2::splat(TALL)).fill(Color32::TRANSPARENT));
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
                    icon::MORE.turned(ui, egui::Rect::from_center_size(response.rect.center(), Vec2::splat(20.0)), look.ink, turned);
                    if response.on_hover_text(label).clicked() {
                        state.toggle(ui);
                    }
                }
                // From right to left.
                for (i, control) in self.controls.iter().enumerate().rev() {
                    let clicked = match control {
                        Control::Switch(on, label) => switch(ui, SWITCH, *on, &format!("{label}: {}", self.name)).clicked(),
                        Control::Link(text, page) => {
                            link(ui, text, page);
                            false
                        }
                        Control::Button(text) => ui.add(button(text)).clicked(),
                        Control::Primary(text) => ui.add(filled(text, BLUE)).clicked(),
                    };
                    if clicked {
                        pressed = Some(i);
                    }
                }
            };
            let before = TILE + gap + if tick.is_some() { 20.0 + gap } else { 0.0 };
            let one_line = ui.available_width() - before - needed >= 180.0;
            ui.horizontal(|ui| {
                if let Some(ticked) = tick {
                    let layout = egui::Layout::left_to_right(egui::Align::Center);
                    let response = ui.allocate_ui_with_layout(vec2(24.0, TILE), layout, |ui| self::tick(ui, ticked, "")).inner;
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *ticked, self.name));
                }
                let (tile, _) = ui.allocate_exact_size(Vec2::splat(TILE), egui::Sense::hover());
                ui.painter().rect_filled(tile, 12, self.tint);
                self.icon.paint(ui, egui::Rect::from_center_size(tile.center(), Vec2::splat(22.0)), self.ink, None);
                let room = ui.available_width() - if one_line { needed } else { 0.0 };
                ui.allocate_ui_with_layout(vec2(room, TILE), egui::Layout::top_down(egui::Align::Min).with_main_align(egui::Align::Center), |ui| {
                    ui.set_width(room);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(bold(self.name, 15.5).color(self.name_ink));
                    if !self.meta.is_empty() {
                        ui.label(dim(ui, &self.meta));
                    }
                    for (note, color) in &self.notes {
                        ui.label(RichText::new(note).size(SMALL).color(*color));
                    }
                });
                if one_line {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| controls(ui, &mut state));
                }
            });
            if !one_line && needed > 0.0 {
                ui.allocate_ui_with_layout(vec2(ui.available_width(), TALL), egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true), |ui| controls(ui, &mut state));
            }
            if let Some(below) = below {
                below(ui);
            }
            if let Some(more) = more {
                state.show_body_unindented(ui, |ui| {
                    ui.add_space(6.0);
                    more(ui);
                });
            }
        });
        pressed
    }
}

fn switch(ui: &mut egui::Ui, size: Vec2, on: bool, label: &str) -> egui::Response {
    let (area, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label));
    let look = of(ui);
    let track = egui::Rect::from_center_size(area.center(), vec2(38.0, 22.0));
    let share = ui.ctx().animate_bool(response.id, on);
    ui.painter().rect_filled(track, 11, look.off.lerp_to_gamma(hex(0x2474d6), share));
    ui.painter().circle_filled(track.left_center() + vec2(11.0 + 16.0 * share, 0.0), 8.0, Color32::WHITE);
    if response.has_focus() || response.hovered() {
        ui.painter().rect_stroke(track.expand(2.0), 13, Stroke::new(1.5, look.blue), egui::StrokeKind::Outside);
    }
    response.on_hover_text(label)
}
