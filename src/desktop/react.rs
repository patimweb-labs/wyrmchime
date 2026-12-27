//! Emoji, GIFs, reactions to messages and effects for the whole window.
use super::*;
use std::f32::consts::TAU;
use wyrmchime::server::{EFFECTS, FLYING, SILENT};

const QUICK: [&str; 8] = ["👍", "❤", "😂", "🎉", "🔥", "😮", "😢", "🐉"];
const NAMES: [(&str, &str); EFFECTS as usize] = [
    ("🎉", "Konfetti"),
    ("🎆", "Feuerwerk"),
    ("❤", "Herzen"),
    ("✨", "Funkeln"),
    ("🫧", "Seifenblasen"),
    ("🌠", "Sternschnuppen"),
];
fn all() -> impl Iterator<Item = (&'static str, &'static str)> {
    include_str!("../../assets/emoji.tsv")
        .lines()
        .filter_map(|l| l.split_once('\t'))
}
/// Up to five emoji and nothing else are shown large.
pub fn jumbo(s: &str) -> bool {
    let mut n = 0;
    s.chars().filter(|c| !c.is_whitespace()).all(|c| {
        n += (c != '\u{fe0f}') as usize;
        c == '\u{fe0f}' || wyrmchime::server::valid_emoji(c.to_string().as_bytes()).is_some()
    }) && (1..=5).contains(&n)
}
#[derive(Default)]
pub struct Picking {
    tab: usize,
    emoji: String,
    gif: String,
    /// The search that was sent, and when the field last changed.
    asked: Option<String>,
    typed: Option<Instant>,
    /// Message someone wants to react to, and where the choice opens.
    message: Option<(u32, Pos2)>,
}
fn emoji_button(ui: &mut Ui, e: &str, size: f32) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(size * 1.55), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, e));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, round(7), look().tile);
    }
    let font = FontId::proportional(size);
    ui.painter()
        .text(r.center(), Align2::CENTER_CENTER, e, font, Color32::WHITE);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
impl App {
    fn emoji_grid(&mut self, ui: &mut Ui, height: f32) -> Option<&'static str> {
        let w = ui.available_width();
        field(
            ui,
            "emoji",
            icons::SEARCH,
            &mut self.picking.emoji,
            "Emoji suchen",
            w,
            false,
        );
        let query = self.picking.emoji.trim().to_lowercase();
        let found: Vec<_> = all()
            .filter(|(_, words)| query.split_whitespace().all(|q| words.contains(q)))
            .map(|e| e.0)
            .collect();
        let size = 22. * 1.55;
        let cols = ((w - 14.) / size).floor().max(1.) as usize;
        let mut picked = None;
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ScrollArea::vertical()
            .id_salt("emoji-grid")
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show_rows(ui, size, found.len().div_ceil(cols), |ui, rows| {
                for row in rows {
                    ui.horizontal(|ui| {
                        for e in found.iter().skip(row * cols).take(cols) {
                            if emoji_button(ui, e, 22.).clicked() {
                                picked = Some(*e)
                            }
                        }
                    });
                }
            });
        picked
    }
    /// The button in the message field with emoji, GIFs and effects.
    pub fn emoji_menu(&mut self, ui: &mut Ui) {
        let b = ui.add(icon_btn(
            icons::SMILE,
            "Emojis, GIFs und Effekte",
            Tone::Plain,
        ));
        let screen = ui.ctx().content_rect();
        let height = (screen.height() - 330.).clamp(110., 300.);
        Popup::from_toggle_button_response(&b)
            .align(RectAlign::TOP_END)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width((screen.width() - 40.).min(372.));
                let mut tabs = vec!["Emojis", "Effekte"];
                if self.v.giphy {
                    tabs.insert(1, "GIFs")
                }
                self.picking.tab = self.picking.tab.min(tabs.len() - 1);
                if let Some(i) = segments(ui, &tabs, Some(self.picking.tab)) {
                    self.picking.tab = i
                }
                ui.add_space(4.);
                match tabs[self.picking.tab] {
                    "GIFs" => self.gif_tab(ui, height),
                    "Effekte" => self.effect_tab(ui),
                    _ => {
                        if let Some(e) = self.emoji_grid(ui, height) {
                            self.draft += e
                        }
                    }
                }
            });
    }
    fn gif_tab(&mut self, ui: &mut Ui, height: f32) {
        let w = ui.available_width();
        let before = self.picking.gif.clone();
        field(
            ui,
            "gif",
            icons::SEARCH,
            &mut self.picking.gif,
            "GIF suchen",
            w,
            false,
        );
        if before != self.picking.gif {
            self.picking.typed = Some(Instant::now())
        }
        let query = self.picking.gif.trim().to_owned();
        let calm = self
            .picking
            .typed
            .is_none_or(|t| t.elapsed() > Duration::from_millis(750));
        if self.picking.asked.as_ref() != Some(&query) {
            if calm && query.len() <= 80 {
                self.session
                    .act(Action::Send([&[29][..], query.as_bytes()].concat()));
                self.session.act(Action::ForgetGifs);
                self.picking.asked = Some(query);
            }
            ui.ctx().request_repaint_after(Duration::from_millis(200));
        }
        let mut sent = None;
        ScrollArea::vertical()
            .id_salt("gifs")
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| match self.v.gifs.clone() {
                None => {
                    ui.vertical_centered(|ui| {
                        ui.add_space(30.);
                        ui.add(Spinner::new().color(look().gold));
                    });
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                }
                Some(list) if list.is_empty() => {
                    hint(ui, "Nichts gefunden.");
                }
                Some(list) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6., 6.);
                        for g in &list {
                            let size = vec2(112., 84.);
                            let r =
                                self.image(ui, g.picture.token, g.picture.size, Fit::Fill(size));
                            if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                sent = Some(g.id.clone())
                            }
                        }
                    });
                }
            });
        // Required by the terms of the service.
        ui.label(
            RichText::new("Powered by GIPHY")
                .size(11.)
                .color(look().dim),
        );
        if let Some(id) = sent {
            let m = [&[31, self.dm][..], id.as_bytes()].concat();
            self.session.act(Action::Send(m));
            Popup::close_all(ui.ctx());
        }
    }
    fn effect_tab(&mut self, ui: &mut Ui) {
        hint(ui, "Lass ein Emoji für alle im Raum aufsteigen:");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            for e in QUICK {
                if emoji_button(ui, e, 24.).clicked() {
                    self.session
                        .act(Action::Send([&[28, FLYING][..], e.as_bytes()].concat()))
                }
            }
        });
        ui.add_space(4.);
        hint(ui, "Oder ein Effekt über das ganze Fenster:");
        let half = (ui.available_width() - 8.) / 2.;
        for pair in 0..NAMES.len() / 2 {
            ui.horizontal(|ui| {
                for i in [pair * 2, pair * 2 + 1] {
                    let (e, name) = NAMES[i];
                    if ui
                        .add_sized([half, 38.], |ui: &mut Ui| {
                            let r = ui.add(btn(" ", name, Tone::Plain).width(half));
                            let at = r.rect.left_center() + vec2(20., 0.);
                            let font = FontId::proportional(18.);
                            ui.painter()
                                .text(at, Align2::CENTER_CENTER, e, font, Color32::WHITE);
                            r
                        })
                        .clicked()
                    {
                        self.session.act(Action::Send(vec![28, i as u8]))
                    }
                }
            });
        }
        if !self.profile.effects {
            hint(
                ui,
                "Bei dir sind Effekte in den Einstellungen ausgeschaltet.",
            );
        }
    }
    /// Reactions below a message.
    pub fn reactions(&mut self, ui: &mut Ui, m: &session::Message) {
        if m.reactions.is_empty() {
            return;
        }
        let me = self.me().uid;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5., 4.);
            for (e, who) in &m.reactions {
                let mine = who.contains(&me);
                let label = who.len().to_string();
                let (r, resp) = ui
                    .allocate_exact_size(vec2(38. + 8. * label.len() as f32, 25.), Sense::click());
                resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, mine, e));
                let (fill, edge) = if mine {
                    (look().mint.gamma_multiply(0.18), look().mint)
                } else {
                    (
                        look().tile,
                        if resp.hovered() {
                            look().mint
                        } else {
                            look().edge
                        },
                    )
                };
                let p = ui.painter();
                p.rect(
                    r,
                    round(12),
                    fill,
                    Stroke::new(1., edge),
                    StrokeKind::Inside,
                );
                let font = FontId::proportional(15.);
                let at = r.left_center() + vec2(16., 0.);
                p.text(at, Align2::CENTER_CENTER, e, font, Color32::WHITE);
                let at = r.right_center() - vec2(9., 0.);
                p.text(at, Align2::RIGHT_CENTER, label, bold(12.5), look().text);
                let names: Vec<_> = who
                    .iter()
                    .map(|u| {
                        let known = self.v.people.values().find(|p| p.uid == *u);
                        known.map_or_else(|| format!("#{u}"), |p| p.name.clone())
                    })
                    .collect();
                if resp.on_hover_text(names.join(", ")).clicked() {
                    self.react(m.id, e)
                }
            }
        });
    }
    fn react(&self, id: u32, e: &str) {
        let m = [&[27][..], &id.to_be_bytes(), e.as_bytes()].concat();
        self.session.act(Action::Send(m))
    }
    /// Offers a reaction while the pointer is on a message.
    pub fn react_button(&mut self, ui: &mut Ui, id: u32, area: Rect) {
        let open = self.picking.message.is_some_and(|m| m.0 == id);
        if !open && !ui.rect_contains_pointer(area) || self.me().rights & SILENT != 0 {
            return;
        }
        let r = Rect::from_min_size(area.right_top() + vec2(-36., 2.), vec2(32., 28.));
        let resp = ui.interact(r, Id::unique(("react", id)), Sense::click());
        let edge = if resp.hovered() {
            look().mint
        } else {
            look().edge
        };
        ui.painter().rect(
            r,
            round(8),
            look().tile,
            Stroke::new(1., edge),
            StrokeKind::Inside,
        );
        symbol(ui.painter(), r.center(), icons::SMILE_PLUS, 16., look().dim);
        if resp.on_hover_text(t("Reagieren")).clicked() {
            self.picking.message = Some((id, r.right_bottom()));
            self.picking.emoji.clear();
        }
    }
    pub fn react_popup(&mut self, ctx: &Context) {
        let Some((id, at)) = self.picking.message else {
            return;
        };
        let mut picked = None;
        let shown = Area::new(Id::unique("reactions"))
            .order(Order::Foreground)
            .fixed_pos(at + vec2(0., 4.))
            .pivot(Align2::RIGHT_TOP)
            .constrain(true)
            .show(ctx, |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(300.);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.;
                        for e in QUICK {
                            if emoji_button(ui, e, 23.).clicked() {
                                picked = Some(e)
                            }
                        }
                    });
                    picked = picked.or(self.emoji_grid(ui, 150.));
                });
            });
        if let Some(e) = picked {
            self.react(id, e)
        }
        // The click that opened it is not one next to it.
        let away = shown.response.clicked_elsewhere()
            && ctx.input(|i| {
                i.pointer
                    .interact_pos()
                    .is_some_and(|p| p.distance(at) > 45.)
            });
        if picked.is_some() || away || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.picking.message = None
        }
    }
    /// Draws running effects over everything else.
    pub fn effects(&self, ctx: &Context) {
        if !self.profile.effects || self.v.effects.is_empty() {
            return;
        }
        let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("effects")));
        let area = ctx.content_rect();
        let mut running = false;
        for (i, (start, from, kind, emoji)) in self.v.effects.iter().enumerate() {
            let t = start.elapsed().as_secs_f32();
            let seed = i as u32 * 977 + *from as u32 * 31 + *kind as u32;
            if t < LASTS {
                running = true;
                if *kind == FLYING {
                    fly(&p, area, t, seed, emoji, &self.v.display(*from))
                } else {
                    draw(&p, area, t, seed, *kind)
                }
            }
        }
        if running {
            ctx.request_repaint()
        }
    }
}
pub const LASTS: f32 = 4.5;
fn random(seed: u32, i: u32, k: u32) -> f32 {
    let mut x = seed ^ i.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B);
    for _ in 0..2 {
        x = (x ^ x >> 15).wrapping_mul(0x2C1B_3C6D);
        x = (x ^ x >> 12).wrapping_mul(0x297A_2D39);
    }
    (x ^ x >> 15) as f32 / u32::MAX as f32
}
fn fade(t: f32) -> f32 {
    ((LASTS - t) / 0.8).clamp(0., 1.)
}
fn glyph(p: &Painter, at: Pos2, e: &str, size: f32, alpha: f32) {
    let c = Color32::WHITE.gamma_multiply(alpha);
    p.text(at, Align2::CENTER_CENTER, e, FontId::proportional(size), c);
}
fn fly(p: &Painter, area: Rect, t: f32, seed: u32, emoji: &str, name: &str) {
    let x0 = area.left() + area.width() * (0.25 + 0.5 * random(seed, 0, 9));
    for i in 0..5 {
        let r = |k| random(seed, i, k);
        let t = t - i as f32 * 0.14;
        if t < 0. {
            continue;
        }
        let rise = t / 3.2;
        let x = x0 + (r(1) - 0.5) * 130. + (t * 2.4 + r(2) * TAU).sin() * 16.;
        let y = area.bottom() - 80. - rise * area.height() * (0.65 + 0.25 * r(3));
        let size = if i % 2 == 0 { 40. } else { 28. };
        glyph(p, pos2(x, y), emoji, size, ((1. - rise) * 3.).clamp(0., 1.));
        if i == 0 && rise < 1. {
            let c = look().text.gamma_multiply(((1. - rise) * 3.).clamp(0., 1.));
            let g = p.layout_no_wrap(name.to_owned(), bold(12.), c);
            let r = Rect::from_center_size(pos2(x, y + 34.), g.size() + vec2(12., 5.));
            p.rect_filled(
                r,
                round(6),
                Color32::from_black_alpha(150).gamma_multiply(1. - rise),
            );
            p.galley(r.center() - g.size() / 2., g, c);
        }
    }
}
fn draw(p: &Painter, area: Rect, t: f32, seed: u32, kind: u8) {
    let colors = [
        look().gold,
        look().mint,
        look().red,
        Color32::from_rgb(129, 140, 248),
        Color32::from_rgb(244, 114, 182),
        Color32::from_rgb(56, 189, 248),
    ];
    let (w, h) = (area.width(), area.height());
    let at = |x: f32, y: f32| area.left_top() + vec2(x * w, y * h);
    let a = fade(t);
    match kind {
        0 => {
            for i in 0..150 {
                let r = |k| random(seed, i, k);
                let y = -0.35 * r(1) - 0.05 + t * (0.28 + 0.2 * r(2));
                let x = r(3) + (t * (1. + r(4)) + r(5) * TAU).sin() * 0.02;
                let spin = t * (3. + 6. * r(6)) + r(7) * TAU;
                let (s, c) = spin.sin_cos();
                let size = vec2(
                    5. + 5. * r(8),
                    (3. + 4. * r(9)) * (spin * 0.7).cos().abs().max(0.2),
                );
                let mid = at(x, y);
                let rot = |a: f32, b: f32| {
                    let v = vec2(a * size.x, b * size.y);
                    mid + vec2(v.x * c - v.y * s, v.x * s + v.y * c)
                };
                p.add(Shape::convex_polygon(
                    vec![rot(-1., -1.), rot(1., -1.), rot(1., 1.), rot(-1., 1.)],
                    colors[i as usize % 6].gamma_multiply(a),
                    Stroke::NONE,
                ));
            }
        }
        1 => {
            for b in 0..7 {
                let r = |k| random(seed, b, k);
                let t = t - b as f32 * 0.42;
                if !(0. ..1.9).contains(&t) {
                    continue;
                }
                let mid = at(0.12 + 0.76 * r(1), 0.14 + 0.36 * r(2));
                let color = colors[(b as usize + (seed % 6) as usize) % 6];
                let up = 0.45;
                if t < up {
                    let q = 1. - t / up;
                    let y = mid.y + q * q * (area.bottom() - mid.y);
                    p.line_segment(
                        [pos2(mid.x, y), pos2(mid.x, y + 16.)],
                        Stroke::new(2.5, color),
                    );
                    continue;
                }
                let t = t - up;
                let alpha = (1. - t / 1.4).clamp(0., 1.);
                for i in 0..46 {
                    let q = |k: u32| random(seed + b, i, k + 20);
                    let dir = Vec2::angled(TAU * (i as f32 + q(1)) / 46.);
                    let far =
                        (1. - (-3. * t).exp()) * (70. + 90. * q(2)) * (h / 700.).clamp(0.6, 1.4);
                    let end = mid + dir * far + vec2(0., 55. * t * t);
                    let tail = end - dir * 9. * alpha;
                    p.line_segment([tail, end], Stroke::new(2.2, color.gamma_multiply(alpha)));
                }
            }
        }
        2 | 3 => {
            for i in 0..if kind == 2 { 34 } else { 40 } {
                let r = |k| random(seed, i, k);
                let size = [20., 28., 40.][i as usize % 3];
                if kind == 2 {
                    let y = 1.1 + 0.5 * r(1) - t * (0.3 + 0.25 * r(2));
                    let x = r(3) + (t * 2. + r(4) * TAU).sin() * 0.018;
                    glyph(p, at(x, y), "❤", size, a);
                } else {
                    let phase = (t * (0.7 + 0.6 * r(1)) + r(2)).fract();
                    let place = (t * (0.7 + 0.6 * r(1)) + r(2)) as u32;
                    let spot = at(random(seed + place, i, 5), random(seed + place, i, 6));
                    glyph(p, spot, "✨", size, a * (phase * TAU / 2.).sin());
                }
            }
        }
        4 => {
            for i in 0..42 {
                let r = |k| random(seed, i, k);
                let y = 1.1 + 0.6 * r(1) - t * (0.26 + 0.22 * r(2));
                let mid = at(r(3) + (t * 1.7 + r(4) * TAU).sin() * 0.015, y);
                let size = 7. + 22. * r(5);
                let c = colors[[1, 5, 3][i as usize % 3]].gamma_multiply(a);
                p.circle(
                    mid,
                    size,
                    c.gamma_multiply(0.12),
                    Stroke::new(1.3, c.gamma_multiply(0.75)),
                );
                let shine = Color32::WHITE.gamma_multiply(0.7 * a);
                p.circle_filled(mid - vec2(size, size) * 0.36, size * 0.15, shine);
            }
        }
        _ => {
            for i in 0..20 {
                let r = |k| random(seed, i, k);
                let q = (t - r(1) * 3.) / (0.7 + 0.5 * r(2));
                if !(0. ..1.).contains(&q) {
                    continue;
                }
                let from = at(0.15 + 1.05 * r(3), -0.05 + 0.35 * r(4));
                let dir = vec2(-0.82, 0.57);
                let head = from + dir * q * w.max(h) * 0.6;
                let alpha = (q * TAU / 2.).sin();
                for k in 0..8 {
                    let far = k as f32 * 13.;
                    let c = look()
                        .gold
                        .lerp_to_gamma(Color32::WHITE, 0.5 - k as f32 * 0.06);
                    let c = c.gamma_multiply(alpha * (1. - k as f32 / 8.));
                    let ends = [head - dir * far, head - dir * (far + 13.)];
                    p.line_segment(ends, Stroke::new(3.2 - k as f32 * 0.35, c));
                }
                p.circle_filled(head, 2.6, Color32::WHITE.gamma_multiply(alpha));
            }
        }
    }
}
#[test]
fn every_emoji_is_accepted_by_the_server() {
    for e in all().map(|e| e.0).chain(QUICK) {
        assert!(
            wyrmchime::server::valid_emoji(e.as_bytes()).is_some(),
            "{e}"
        );
    }
    assert!(jumbo("🎉 ❤\u{fe0f}") && !jumbo("a🎉") && !jumbo("") && !jumbo("🎉🎉🎉🎉🎉🎉"));
}
