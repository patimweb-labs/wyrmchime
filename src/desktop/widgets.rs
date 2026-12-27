// Shared look: colours, fonts and the few controls every screen is built from.
use super::{icons, lang::t};
use eframe::egui::*;
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(11, 20, 26);
pub const SIDE: Color32 = Color32::from_rgb(17, 30, 37);
pub const TILE: Color32 = Color32::from_rgb(28, 45, 53);
pub const EDGE: Color32 = Color32::from_rgb(45, 66, 74);
pub const GOLD: Color32 = Color32::from_rgb(247, 205, 130);
pub const MINT: Color32 = Color32::from_rgb(117, 222, 193);
pub const DIM: Color32 = Color32::from_rgb(160, 182, 187);
pub const TEXT: Color32 = Color32::from_rgb(240, 241, 234);
pub const RED: Color32 = Color32::from_rgb(255, 150, 134);
const MINT_BG: Color32 = Color32::from_rgb(25, 62, 60);
const RED_BG: Color32 = Color32::from_rgb(72, 38, 40);

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Bold".into()))
}
fn symbols(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Lucide".into()))
}
pub fn style(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (name, bytes) in [
        (
            "Inter",
            include_bytes!("../../assets/Inter-Regular.ttf") as &[u8],
        ),
        ("Bold", include_bytes!("../../assets/Inter-SemiBold.ttf")),
        ("Lucide", include_bytes!("../../assets/lucide.ttf")),
        ("Emoji", include_bytes!("../../assets/NotoColorEmoji.ttf")),
    ] {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
        let mut chain = vec![name.to_owned()];
        if name != "Lucide" && name != "Emoji" {
            // Before the single-colour ones that come with egui.
            chain.push("Emoji".into());
            chain.extend(fallback.iter().cloned());
        }
        let family = if name == "Inter" {
            FontFamily::Proportional
        } else {
            FontFamily::Name(name.into())
        };
        fonts.families.insert(family, chain);
    }
    ctx.set_fonts(fonts);

    let mut v = Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = SIDE;
    v.window_stroke = Stroke::new(1., EDGE);
    v.extreme_bg_color = BG;
    v.faint_bg_color = TILE;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = Color32::from_rgb(40, 94, 92);
    v.selection.stroke = Stroke::new(1., MINT);
    v.hyperlink_color = MINT;
    v.handle_shape = style::HandleShape::Circle;
    v.slider_trailing_fill = true;
    v.menu_corner_radius = 10.into();
    let radius = CornerRadius::same(8);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = radius;
        w.bg_stroke = Stroke::new(1., EDGE);
        w.bg_fill = TILE;
        w.weak_bg_fill = TILE;
        w.expansion = 0.;
    }
    v.widgets.hovered.bg_fill = EDGE;
    v.widgets.hovered.weak_bg_fill = EDGE;
    v.widgets.active.bg_stroke = Stroke::new(1., MINT);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(8., 8.);
        s.spacing.button_padding = vec2(12., 8.);
        s.spacing.interact_size.y = 30.;
        s.spacing.slider_rail_height = 5.;
        s.spacing.scroll = style::ScrollStyle::thin();
        s.interaction.tooltip_delay = 0.35;
        for t in [TextStyle::Button, TextStyle::Body] {
            s.text_styles.insert(t, FontId::proportional(14.5));
        }
    });
}

pub fn symbol(p: &Painter, at: Pos2, icon: &str, size: f32, color: Color32) {
    // The font's line box sits a little high around the glyph.
    let at = at + vec2(0., size * 0.07);
    p.text(at, Align2::CENTER_CENTER, icon, symbols(size), color);
}
pub fn icon_label(ui: &mut Ui, icon: &str, size: f32, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(size + 2., size + 4.), Sense::hover());
    symbol(ui.painter(), r.center(), icon, size, color);
}
/// One line, cut with an ellipsis instead of running into its neighbour.
pub fn line(p: &Painter, at: Pos2, width: f32, text: &str, font: FontId, color: Color32) -> f32 {
    let mut job = text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = text::TextWrapping::truncate_at_width(width.max(8.));
    let galley = p.layout_job(job);
    let used = galley.size().x;
    p.galley(at - vec2(0., galley.size().y / 2.), galley, color);
    used
}
pub fn title(s: &str, size: f32) -> RichText {
    RichText::new(t(s)).font(bold(size)).color(TEXT)
}
pub fn hint(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(t(s)).color(DIM).size(13.));
}
pub fn eyebrow(ui: &mut Ui, s: &str) {
    ui.label(
        RichText::new(t(s))
            .color(GOLD)
            .font(bold(11.))
            .extra_letter_spacing(1.3),
    );
}
/// Inline message with an icon, for errors and important notes.
pub fn callout(ui: &mut Ui, icon: &str, color: Color32, text: &str) {
    Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(Stroke::new(1., color.gamma_multiply(0.45)))
        .corner_radius(9)
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                icon_label(ui, icon, 16., color);
                ui.add(Label::new(RichText::new(t(text)).size(13.5)).wrap());
            });
        });
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Primary,
    Plain,
    Ghost,
    On,
    Off,
}
pub struct Btn<'a> {
    icon: &'a str,
    label: &'a str,
    tone: Tone,
    width: Option<f32>,
    named: bool,
}
pub fn btn<'a>(icon: &'a str, label: &'a str, tone: Tone) -> Btn<'a> {
    Btn {
        icon,
        label: t(label),
        tone,
        width: None,
        named: true,
    }
}
/// Square button. The label becomes tooltip and accessible name.
pub fn icon_btn<'a>(icon: &'a str, label: &'a str, tone: Tone) -> Btn<'a> {
    Btn {
        named: false,
        ..btn(icon, label, tone)
    }
}
impl Btn<'_> {
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }
}
impl Widget for Btn<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        const H: f32 = 40.;
        let font = bold(14.);
        let (fill, over, fg) = match self.tone {
            Tone::Primary => (GOLD, Color32::from_rgb(255, 221, 158), BG),
            Tone::Plain => (TILE, EDGE, TEXT),
            Tone::Ghost => (Color32::TRANSPARENT, TILE, DIM),
            Tone::On => (MINT_BG, Color32::from_rgb(33, 78, 75), MINT),
            Tone::Off => (RED_BG, Color32::from_rgb(92, 47, 49), RED),
        };
        let galley = self.named.then(|| {
            ui.painter()
                .layout_no_wrap(self.label.into(), font.clone(), fg)
        });
        let text = galley.as_ref().map_or(0., |g| g.size().x);
        let gap = if self.icon.is_empty() || !self.named {
            0.
        } else {
            8.
        };
        let mark = if self.icon.is_empty() { 0. } else { 17. };
        let inner = mark + gap + text;
        let width = self
            .width
            .unwrap_or(if self.named { inner + 30. } else { H });
        let (rect, resp) = ui.allocate_exact_size(vec2(width, H), Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), self.label));
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            let hot = ui.ctx().animate_bool(resp.id, resp.hovered());
            let body = if resp.is_pointer_button_down_on() {
                rect.shrink(1.)
            } else {
                rect
            };
            p.rect_filled(body, 9, fill.lerp_to_gamma(over, hot));
            if resp.has_focus() {
                p.rect_stroke(
                    rect.expand(2.),
                    11,
                    Stroke::new(1.5, MINT),
                    StrokeKind::Middle,
                );
            }
            let fg = if self.tone == Tone::Ghost && resp.hovered() {
                TEXT
            } else {
                fg
            };
            let mut x = body.center().x - inner / 2.;
            if !self.icon.is_empty() {
                symbol(p, pos2(x + mark / 2., body.center().y), self.icon, 17.5, fg);
                x += mark + gap;
            }
            if let Some(g) = galley {
                p.galley(pos2(x, body.center().y - g.size().y / 2.), g, fg);
            }
        }
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        if self.named {
            resp
        } else {
            resp.on_hover_text(self.label)
        }
    }
}
/// Text field with leading icon and a visible focus border.
pub fn field(
    ui: &mut Ui,
    id: &str,
    icon: &str,
    value: &mut String,
    placeholder: &str,
    width: f32,
    password: bool,
) -> Response {
    let id = Id::unique(("field", id));
    let focus = ui.memory(|m| m.has_focus(id));
    Frame::new()
        .fill(BG)
        .stroke(Stroke::new(1., if focus { MINT } else { EDGE }))
        .corner_radius(9)
        .inner_margin(Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.set_width(width - 26.);
            ui.horizontal(|ui| {
                icon_label(ui, icon, 16., if focus { MINT } else { DIM });
                ui.add(
                    TextEdit::singleline(value)
                        .id(id)
                        .frame(Frame::NONE)
                        .password(password)
                        .hint_text(RichText::new(t(placeholder)).color(DIM.gamma_multiply(0.75)))
                        .margin(Margin::ZERO)
                        .align(Align2::LEFT_CENTER)
                        .min_size(vec2(0., 30.))
                        .desired_width(ui.available_width()),
                )
            })
            .inner
        })
        .inner
}
/// Switch with its label on the left, using the full row.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let label = t(label);
    let (rect, mut resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *on, label));
    let p = ui.painter();
    line(
        p,
        rect.left_center(),
        rect.width() - 50.,
        label,
        FontId::proportional(14.5),
        TEXT,
    );
    let t = ui.ctx().animate_bool(resp.id, *on);
    let track = Rect::from_center_size(rect.right_center() - vec2(20., 0.), vec2(38., 22.));
    p.rect_filled(track, 11, EDGE.lerp_to_gamma(MINT, t));
    if resp.has_focus() || resp.hovered() {
        p.rect_stroke(
            track.expand(2.),
            13,
            Stroke::new(1., MINT),
            StrokeKind::Middle,
        );
    }
    let x = lerp(track.left() + 11. ..=track.right() - 11., t);
    p.circle_filled(pos2(x, track.center().y), 8., TEXT.lerp_to_gamma(BG, t));
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
/// Equal segments. Returns the index that was clicked.
pub fn segments(ui: &mut Ui, labels: &[&str], selected: Option<usize>) -> Option<usize> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.), Sense::hover());
    ui.painter().rect_filled(rect, 9, BG);
    let w = (rect.width() - 6.) / labels.len().max(1) as f32;
    let mut hit = None;
    for (i, label) in labels.iter().map(|l| t(l)).enumerate() {
        let r = Rect::from_min_size(
            rect.min + vec2(3. + w * i as f32, 3.),
            vec2(w, rect.height() - 6.),
        );
        let resp = ui
            .interact(
                r,
                ui.scope_id().with(("segment", labels[0], i)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        let on = selected == Some(i);
        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, label));
        if on || resp.hovered() || resp.has_focus() {
            ui.painter()
                .rect_filled(r, 7, if on { MINT_BG } else { TILE });
        }
        let (font, color) = (bold(13.), if on { MINT } else { DIM });
        let g = ui
            .painter()
            .layout_no_wrap(label.into(), font.clone(), color);
        let w = g.size().x.min(r.width() - 8.);
        let at = r.center() - vec2(w / 2., 0.);
        line(ui.painter(), at, r.width() - 8., label, font, color);
        if resp.clicked() {
            hit = Some(i);
        }
    }
    hit
}
/// Full-width slider under a caption with its current value.
pub fn slide(ui: &mut Ui, label: &str, value: String, slider: Slider<'_>) -> Response {
    ui.horizontal(|ui| {
        ui.label(t(label));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(value).font(bold(13.)).color(MINT));
        });
    });
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = ui.available_width();
        ui.spacing_mut().interact_size.y = 20.;
        let v = ui.visuals_mut();
        v.widgets.inactive.bg_fill = EDGE;
        v.selection.bg_fill = MINT;
        v.widgets.inactive.fg_stroke = Stroke::new(1., MINT);
        ui.add(slider.show_value(false))
    })
    .inner
}
pub fn choice(ui: &mut Ui, id: &str, current: &str, body: impl FnOnce(&mut Ui)) {
    ComboBox::from_id_salt(id)
        .width(ui.available_width())
        .truncate()
        .selected_text(current)
        .icon(|ui, rect, _, _| symbol(ui.painter(), rect.center(), icons::CHEVRON_DOWN, 16., DIM))
        .show_ui(ui, body);
}
pub fn meter(ui: &mut Ui, value: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let p = ui.painter();
    let filled = ((value.max(0.0001).log10() * 20. + 60.) / 60.).clamp(0., 1.);
    let count = (rect.width() / 8.).max(1.) as usize;
    let dx = rect.width() / count as f32;
    for i in 0..count {
        let at = i as f32 / count as f32;
        let c = if at >= filled {
            EDGE.gamma_multiply(0.7)
        } else if at > 0.92 {
            RED
        } else if at > 0.76 {
            GOLD
        } else {
            MINT
        };
        p.rect_filled(
            Rect::from_min_size(rect.min + vec2(i as f32 * dx, 0.), vec2(dx - 2., height)),
            2,
            c,
        );
    }
}
/// Initial on a colour that belongs to the server-assigned ID, not the name.
pub fn avatar(p: &Painter, at: Pos2, r: f32, name: &str, uid: i64, speaking: bool) {
    const HUES: [(u8, u8, u8); 7] = [
        (43, 92, 98),
        (104, 72, 50),
        (74, 70, 112),
        (54, 95, 68),
        (112, 60, 72),
        (52, 82, 122),
        (106, 90, 48),
    ];
    let (red, green, blue) = HUES[uid.rem_euclid(HUES.len() as i64) as usize];
    p.circle_filled(at, r, Color32::from_rgb(red, green, blue));
    if speaking {
        p.circle_stroke(at, r + 2., Stroke::new(2., MINT));
    }
    let initial = name
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    p.text(at, Align2::CENTER_CENTER, initial, bold(r * 0.95), TEXT);
}
/// A key as it looks on the keyboard.
pub fn key_cap(ui: &mut Ui, name: &str, waiting: bool) {
    let color = if waiting { MINT } else { TEXT };
    let g = ui.painter().layout_no_wrap(name.into(), bold(14.), color);
    let (r, _) = ui.allocate_exact_size(vec2((g.size().x + 26.).max(44.), 40.), Sense::hover());
    let p = ui.painter();
    let edge = Stroke::new(1., if waiting { MINT } else { EDGE });
    p.rect_filled(r.shrink2(vec2(0., 2.)).translate(vec2(0., 2.)), 8, EDGE);
    p.rect(r.shrink2(vec2(0., 3.)), 8, BG, edge, StrokeKind::Inside);
    p.galley(r.center() - g.size() / 2., g, color);
}
/// Row in a context menu.
pub fn entry(ui: &mut Ui, icon: &str, label: &str, color: Color32) -> bool {
    let label = t(label);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let p = ui.painter();
    if resp.hovered() || resp.has_focus() {
        p.rect_filled(rect, 7, EDGE);
    }
    let left = rect.left_center();
    symbol(p, left + vec2(17., 0.), icon, 15.5, color);
    let font = FontId::proportional(14.);
    line(
        p,
        left + vec2(34., 0.),
        rect.width() - 42.,
        label,
        font,
        color,
    );
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
/// Small round button inside a row.
pub fn small_btn(ui: &mut Ui, rect: Rect, icon: &str, label: &str, color: Color32) -> bool {
    let label = t(label);
    let resp = ui.interact(
        rect,
        ui.scope_id().with((label, rect.top() as i32)),
        Sense::click(),
    );
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let p = ui.painter();
    if resp.hovered() || resp.has_focus() {
        p.rect_filled(rect, 7, EDGE);
    }
    symbol(p, rect.center(), icon, 16., color);
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label)
        .clicked()
}
/// Dialog over a dimmed window. Closes with X, Escape or a click outside.
pub fn modal<R>(
    ctx: &Context,
    icon: &str,
    heading: &str,
    width: f32,
    body: impl FnOnce(&mut Ui) -> R,
) -> (bool, R) {
    let mut x = false;
    let shown = Modal::new(Id::unique("modal"))
        .backdrop_color(Color32::from_black_alpha(165))
        .frame(
            Frame::new()
                .fill(SIDE)
                .inner_margin(22)
                .corner_radius(16)
                .stroke(Stroke::new(1., EDGE))
                .shadow(Shadow {
                    offset: [0, 12],
                    blur: 40,
                    spread: 0,
                    color: Color32::from_black_alpha(140),
                }),
        )
        .show(ctx, |ui| {
            ui.set_width(width.min(ctx.content_rect().width() - 64.));
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(24., 40.), Sense::hover());
                symbol(ui.painter(), r.center(), icon, 21., GOLD);
                ui.add_sized([ui.available_width() - 50., 40.], |ui: &mut Ui| {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(Label::new(title(heading, 20.)).truncate())
                    })
                    .inner
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    x = ui
                        .add(icon_btn(icons::X, "Schließen", Tone::Ghost))
                        .clicked();
                });
            });
            ui.add_space(6.);
            body(ui)
        });
    (shown.should_close() || x, shown.inner)
}
