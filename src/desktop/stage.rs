//! Pictures: camera tiles, the shared screen, and the dialogs around them.
use super::*;
use std::collections::HashMap;
use wyrmchime::server::{AGREES, CAM, CAMERA, NO_SCRIBE, NO_VIDEO, SCREEN};
use wyrmchime::video::{scenes, viewer::Source, Background, Shape};

/// The own camera, which never travels through the server first.
const MIRROR: Source = (0, CAM);
#[derive(Default)]
pub struct Textures(HashMap<Source, (u64, TextureHandle)>);
impl Textures {
    fn update(&mut self, ctx: &Context, s: Source, n: u64, img: impl FnOnce() -> Arc<ColorImage>) {
        match self.0.get_mut(&s) {
            Some((old, _)) if *old == n => (),
            Some((old, t)) => {
                *old = n;
                t.set(img(), TextureOptions::LINEAR)
            }
            None => {
                let t = ctx.load_texture("Video", img(), TextureOptions::LINEAR);
                self.0.insert(s, (n, t));
            }
        }
    }
}
/// Splits an area into `n` tiles of 16:9 as large as possible.
pub fn grid(area: Rect, n: usize, gap: f32) -> Vec<Rect> {
    if n == 0 {
        return vec![];
    }
    let size = |cols: usize| {
        let rows = n.div_ceil(cols);
        let w = (area.width() - gap * (cols - 1) as f32) / cols as f32;
        let h = (area.height() - gap * (rows - 1) as f32) / rows as f32;
        w.min(h * 16. / 9.).max(1.)
    };
    let cols = (1..=n)
        .max_by(|a, b| size(*a).total_cmp(&size(*b)))
        .unwrap_or(1);
    let (w, rows) = (size(cols), n.div_ceil(cols));
    let h = w * 9. / 16.;
    let top = area.center().y - (rows as f32 * (h + gap) - gap) / 2.;
    (0..n)
        .map(|i| {
            let row = i / cols;
            let here = if row + 1 == rows {
                n - row * cols
            } else {
                cols
            };
            let left = area.center().x - (here as f32 * (w + gap) - gap) / 2.;
            let at = pos2(
                left + (i % cols) as f32 * (w + gap),
                top + row as f32 * (h + gap),
            );
            Rect::from_min_size(at, vec2(w, h))
        })
        .collect()
}
/// Paints a picture into the area, cropped (`fill`) or as a whole.
pub fn paint(ui: &Ui, t: &TextureHandle, area: Rect, fill: bool, radius: u8) -> Rect {
    let ratio = area.aspect_ratio() / t.aspect_ratio();
    let (rect, uv) = if fill {
        let size = vec2(ratio.min(1.), (1. / ratio).min(1.));
        (area, Rect::from_center_size(pos2(0.5, 0.5), size))
    } else {
        let w = area.width().min(area.height() * t.aspect_ratio());
        (
            Rect::from_center_size(area.center(), vec2(w, w / t.aspect_ratio())),
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        )
    };
    Image::new((t.id(), rect.size()))
        .uv(uv)
        .corner_radius(radius)
        .paint_at(ui, rect);
    rect
}
/// Small button on top of a picture.
fn floating(ui: &mut Ui, at: Pos2, icon: &str, label: &str) -> bool {
    let r = Rect::from_min_size(at, vec2(40., 40.));
    ui.painter()
        .rect_filled(r, round(9), look().bg.gamma_multiply(0.75));
    // A child of its own leaves the layout around it alone.
    let mut over = ui.new_child(UiBuilder::new().max_rect(r));
    over.add(icon_btn(icon, label, Tone::Ghost)).clicked()
}
/// Nobody should agree without knowing what it means.
const TRANSCRIPT_KEY: &str = "Für die Mitschrift bekommt der Server den Schlüssel deiner Stimme und hört sie unverschlüsselt. Chat und Bilder bleiben geschützt.";

impl App {
    /// Everything there is to see, the shared screen first.
    fn visible(&self) -> Vec<Source> {
        let mut all = vec![];
        if self.v.watching && self.v.source != 0 {
            all.push((self.v.source, SCREEN));
        }
        for (&id, p) in &self.v.people {
            let on = if id == self.v.me {
                self.v.camera
            } else {
                p.state & CAMERA != 0 && self.profile.video.receive
            };
            if on {
                all.push((id, CAM))
            }
        }
        all
    }
    pub fn has_stage(&self) -> bool {
        !self.visible().is_empty()
    }
    fn refresh_textures(&mut self, ctx: &Context) {
        let pictures = self.session.pictures.lock().unwrap().clone();
        self.textures
            .0
            .retain(|s, _| *s == MIRROR || pictures.contains_key(s));
        for (s, (n, img)) in pictures {
            self.textures.update(ctx, s, n, || img);
        }
        self.refresh_mirror(ctx);
    }
    fn refresh_mirror(&mut self, ctx: &Context) {
        match self.session.mirror.get() {
            (n, Some(shot)) => self
                .textures
                .update(ctx, MIRROR, n, || Arc::new(shot.frame.image())),
            _ => {
                self.textures.0.remove(&MIRROR);
            }
        }
    }
    fn tile(&self, ui: &mut Ui, area: Rect, s: Source, small: bool) -> Response {
        let radius = if small { 8 } else { 11 };
        let resp = ui.interact(area, Id::unique(("tile", s)), Sense::click());
        let screen = s.1 == SCREEN;
        let mine = s == (self.v.me, CAM);
        let name = self.v.display(s.0);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
        ui.painter().rect_filled(
            area,
            radius,
            if screen { Color32::BLACK } else { look().tile },
        );
        let key = if mine { MIRROR } else { s };
        if let Some((_, t)) = self.textures.0.get(&key) {
            paint(ui, t, area, !screen, radius);
        } else {
            let uid = self.v.people.get(&s.0).map_or(0, |p| p.uid);
            let r = (area.height() * 0.2).clamp(12., 44.);
            avatar(ui.painter(), area.center(), r, &name, uid, false);
            Spinner::new().size(r).color(look().gold).paint_at(
                ui,
                Rect::from_center_size(area.center() + vec2(0., r * 1.9), vec2(r, r) * 0.8),
            );
        }
        let live = self.active(s.0) && !screen;
        let p = ui.painter();
        if live || resp.hovered() || resp.has_focus() {
            let edge = Stroke::new(
                if live { 2.5 } else { 1. },
                if live { look().mint } else { look().edge },
            );
            p.rect_stroke(area, radius, edge, StrokeKind::Inside);
        }
        // Name on a dark strip, readable on any picture.
        if area.height() > 60. {
            let muted = self.v.people.get(&s.0).is_some_and(|p| p.state & 1 != 0) && !screen;
            let room = area.width() - 24. - if muted { 20. } else { 0. };
            let label = if mine { t("Du").to_owned() } else { name };
            let mut job = text::LayoutJob::simple_singleline(label, bold(12.5), look().text);
            job.wrap = text::TextWrapping::truncate_at_width(room.max(10.));
            let g = p.layout_job(job);
            let extra = if muted || screen { 20. } else { 0. };
            let size = vec2(g.size().x + 14. + extra, 23.);
            let r = Rect::from_min_size(area.left_bottom() + vec2(7., -30.), size);
            p.rect_filled(r, round(6), look().bg.gamma_multiply(0.78));
            p.galley(r.left_center() + vec2(7., -g.size().y / 2.), g, look().text);
            let at = r.right_center() - vec2(14., 0.);
            if muted {
                symbol(p, at, icons::MIC_OFF, 13., look().red);
            } else if screen {
                symbol(p, at, icons::MONITOR, 13., look().mint);
            }
        }
        resp.on_hover_cursor(CursorIcon::PointingHand)
    }
    /// All pictures inside `area`. One may be large, the others beside it.
    pub fn stage(&mut self, ui: &mut Ui, area: Rect) {
        self.refresh_textures(ui.ctx());
        let all = self.visible();
        let large = self
            .focus
            .filter(|f| all.contains(f))
            .or_else(|| all.iter().copied().find(|s| s.1 == SCREEN))
            .filter(|_| all.len() > 1);
        let mut hit = None;
        if let Some(big) = large {
            let rest: Vec<_> = all.iter().copied().filter(|s| *s != big).collect();
            // The strip goes where the picture leaves more room.
            let side = area.aspect_ratio() > 1.95;
            let share = 0.22;
            let (main, strip) = if side {
                let w = (area.width() * share).clamp(110., 260.);
                area.split_left_right_at_x(area.right() - w)
            } else {
                let h = (area.height() * share).clamp(56., 150.);
                area.split_top_bottom_at_y(area.bottom() - h)
            };
            let main = if side {
                main.with_max_x(main.right() - 8.)
            } else {
                main.with_max_y(main.bottom() - 8.)
            };
            if self.tile(ui, main, big, false).clicked() {
                hit = Some(None)
            }
            for (r, s) in grid(strip, rest.len(), 6.).into_iter().zip(rest) {
                if self.tile(ui, r, s, true).clicked() {
                    hit = Some(Some(s))
                }
            }
        } else if let [only] = all[..] {
            let r = if only.1 == SCREEN {
                area
            } else {
                grid(area, 1, 0.)[0]
            };
            self.tile(ui, r, only, false);
        } else {
            for (r, s) in grid(area, all.len(), 8.).into_iter().zip(all) {
                if self.tile(ui, r, s, false).clicked() {
                    hit = Some(Some(s))
                }
            }
        }
        if let Some(f) = hit {
            self.focus = f
        }
    }
    /// Stage above the chat, or instead of it.
    pub fn stage_panel(&mut self, ui: &mut Ui) {
        let full = ui.available_size();
        let h = if self.theater {
            full.y
        } else {
            let h = (full.y * 0.58).min(full.x * 0.66).max(150.);
            let all = self.visible();
            if all.len() < 2 || self.focus.is_some() || all[0].1 == SCREEN {
                h
            } else {
                // Tiles side by side may need less.
                let area = Rect::from_min_size(Pos2::ZERO, vec2(full.x - 24., h - 24.));
                let tiles = grid(area, all.len(), 8.);
                tiles[all.len() - 1].bottom() - tiles[0].top() + 24.
            }
        };
        let (rect, _) = ui.allocate_exact_size(vec2(full.x, h), Sense::hover());
        ui.painter().rect_filled(rect, 0, look().bg);
        self.stage(ui, rect.shrink(12.));
        let (icon, label) = if self.theater {
            (icons::MINIMIZE_2, "Chat wieder zeigen")
        } else {
            (icons::MAXIMIZE_2, "Vergrößern")
        };
        if floating(ui, rect.right_top() + vec2(-60., 20.), icon, label) {
            self.theater = !self.theater
        }
    }
    pub fn camera_button(&mut self, ui: &mut Ui) {
        if !self.in_call() {
            return;
        }
        let locked = self.me().rights & NO_VIDEO != 0;
        let b = if self.v.camera {
            icon_btn(icons::VIDEO, "Kamera ausschalten", Tone::On)
        } else {
            icon_btn(icons::VIDEO_OFF, "Kamera einschalten", Tone::Plain)
        };
        if ui
            .add_enabled(!locked, b)
            .on_disabled_hover_text(t("Ein Moderator hat Video für dich gesperrt."))
            .clicked()
        {
            if self.v.camera {
                self.session.act(Action::Camera(false))
            } else {
                // First look at the own picture, then show it to others.
                if self.compact {
                    self.toggle(ui.ctx())
                }
                self.show(Dialog::Camera)
            }
        }
    }
    /// The compact window while there is something to see.
    pub fn mini_stage(&mut self, ui: &mut Ui) {
        let all = ui.available_rect_before_wrap();
        let bar = 56.;
        let area = all.with_max_y(all.bottom() - bar);
        self.stage(ui, area.shrink(6.));
        if floating(
            ui,
            area.right_top() + vec2(-50., 10.),
            icons::MAXIMIZE_2,
            "Großes Fenster",
        ) {
            self.toggle(ui.ctx())
        }
        let row = Rect::from_min_max(pos2(all.left() + 10., all.bottom() - bar + 6.), all.max);
        ui.scope_builder(UiBuilder::new().max_rect(row), |ui| {
            ui.horizontal(|ui| self.mini_buttons(ui))
        });
    }
    pub fn mini_buttons(&mut self, ui: &mut Ui) {
        self.voice_buttons(ui, false, false);
        self.camera_button(ui);
        if self.v.source == self.v.me
            && ui
                .add(icon_btn(icons::MONITOR_OFF, "Freigabe beenden", Tone::On))
                .clicked()
        {
            self.session.act(Action::Share(false))
        }
        self.leave_button(ui, false);
        let (r, _) = ui.allocate_exact_size(
            vec2((ui.available_width() - 10.).max(1.), 40.),
            Sense::hover(),
        );
        if r.width() > 50. {
            let at = r.left_top() + vec2(4., 11.);
            line(
                ui.painter(),
                at,
                r.width(),
                &self.room_name(),
                bold(13.),
                look().text,
            );
            let n = people(self.v.people.len());
            let small = FontId::proportional(12.);
            line(
                ui.painter(),
                at + vec2(0., 18.),
                r.width(),
                &n,
                small,
                look().dim,
            );
        }
    }

    // ---- Dialogs ----

    fn preview(&mut self, ui: &mut Ui, max: f32) {
        self.refresh_mirror(ui.ctx());
        let w = ui.available_width().min(max * 16. / 9.);
        ui.vertical_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(w, w * 9. / 16.), Sense::hover());
            ui.painter().rect_filled(r, round(10), look().bg);
            if !self.v.camera_error.is_empty() {
                let e = server_text(&self.v.camera_error);
                symbol(
                    ui.painter(),
                    r.center() - vec2(0., 26.),
                    icons::VIDEO_OFF,
                    26.,
                    look().red,
                );
                let text = r.shrink2(vec2(24., 0.)).with_min_y(r.center().y);
                ui.new_child(UiBuilder::new().max_rect(text))
                    .vertical_centered(|ui| hint(ui, &e));
            } else if let Some((_, t)) = self.textures.0.get(&MIRROR) {
                paint(ui, t, r, true, 10);
            } else {
                Spinner::new()
                    .color(look().gold)
                    .paint_at(ui, Rect::from_center_size(r.center(), vec2(28., 28.)));
            }
        });
    }
    pub fn camera_dialog(&mut self, ctx: &Context) {
        let h = ctx.content_rect().height();
        let before = self.profile.video.clone();
        let mut done = false;
        let (close, ()) = modal(ctx, icons::VIDEO, "Kamera", 480., |ui| {
            self.preview(ui, (h * 0.34).clamp(110., 270.));
            ui.add_space(4.);
            let tabs = ["Kamera", "Hintergrund", "Im Bildschirm"];
            if let Some(i) = segments(ui, &tabs, Some(self.tab)) {
                self.tab = i
            }
            ui.add_space(4.);
            let room = (h - 330. - (h * 0.34).clamp(110., 270.)).clamp(90., 240.);
            ScrollArea::vertical()
                .id_salt(("camera", self.tab))
                .max_height(room)
                .min_scrolled_height(room)
                .auto_shrink([false, false])
                .show(ui, |ui| match self.tab {
                    0 => self.camera_tab(ui),
                    1 => self.background_tab(ui),
                    _ => self.overlay_tab(ui),
                });
            ui.add_space(6.);
            let w = ui.available_width();
            let b = if self.v.camera {
                btn(icons::VIDEO_OFF, "Kamera ausschalten", Tone::Off)
            } else {
                btn(icons::VIDEO, "Kamera einschalten", Tone::Primary)
            };
            let ok = self.v.camera_error.is_empty() && self.v.ready;
            if ui.add_enabled(ok, b.width(w)).clicked() {
                self.session.act(Action::Camera(!self.v.camera));
                done = true;
            }
        });
        self.video_changed(before);
        if close || done {
            self.save();
            self.dialog = Dialog::None
        }
    }
    fn video_changed(&mut self, before: wyrmchime::video::Settings) {
        if before != self.profile.video {
            self.session.act(Action::Video(self.profile.video.clone()));
            if before.camera != self.profile.video.camera && self.previewing {
                self.session.act(Action::Preview(true))
            }
        }
    }
    /// Encoding by the graphics card, on systems where we can use it.
    fn card_switch(&mut self, ui: &mut Ui) {
        if cfg!(target_os = "linux") {
            return;
        }
        let v = &mut self.profile.video;
        switch(ui, &mut v.gpu, "Video mit der Grafikkarte kodieren");
        if v.gpu {
            hint(
                ui,
                match wyrmchime::video::codec::card() {
                    None => "Entlastet den Prozessor. Die Karte wird beim Start kurz geprüft.",
                    Some(true) => "Die Grafikkarte hat die Prüfung bestanden.",
                    Some(false) => {
                        "Die Grafikkarte hat die Prüfung nicht bestanden. Der Prozessor übernimmt."
                    }
                },
            );
        }
    }
    fn camera_tab(&mut self, ui: &mut Ui) {
        let s = &mut self.profile.video;
        panels::device(
            ui,
            "Gerät",
            &self.v.cameras,
            &mut s.camera,
            "Erste gefundene Kamera",
        );
        switch(
            ui,
            &mut s.hd,
            "HD-Bild (braucht mehr Leitung und Rechenzeit)",
        );
        switch(ui, &mut s.receive, "Kameras der anderen anzeigen");
        if !self.v.camera_error.is_empty()
            && ui
                .add(btn(icons::REFRESH_CW, "Erneut versuchen", Tone::Plain))
                .clicked()
        {
            self.session.act(Action::Refresh);
            self.session.act(Action::Preview(true));
        }
    }
    /// Loads the small pictures for the choice without stopping the window.
    fn load_thumbs(&mut self, ctx: &Context) {
        let (tx, rx) = crossbeam_channel::unbounded();
        self.thumbs.clear();
        self.thumb_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let scenes = (0..scenes::NAMES.len()).map(|i| Background::Scene(i as u8));
            let own = scenes::own().into_iter().map(Background::File);
            for b in scenes.chain(own) {
                if let Ok(Some(f)) = scenes::load(&b, 192, 108) {
                    if tx.send((b, f.image())).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            }
        });
    }
    fn background_tab(&mut self, ui: &mut Ui) {
        if self.thumb_rx.is_none() {
            self.load_thumbs(ui.ctx())
        }
        if let Some(rx) = &self.thumb_rx {
            for (b, img) in rx.try_iter() {
                let t = ui
                    .ctx()
                    .load_texture("Hintergrund", img, TextureOptions::LINEAR);
                self.thumbs.push((b, t));
            }
        }
        let gap = 8.;
        let cols = (ui.available_width() / 118.).floor().max(2.);
        let w = ((ui.available_width() - gap * (cols - 1.)) / cols).floor();
        let size = vec2(w, (w * 9. / 16.).floor());
        let mut chosen = None;
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            for (b, icon, label) in [
                (Background::None, icons::BAN, "Ohne"),
                (Background::Blur(1), icons::CIRCLE_USER, "Leicht unscharf"),
                (Background::Blur(2), icons::CIRCLE_USER, "Stark unscharf"),
            ] {
                let on = self.profile.video.background == b;
                let r = card(ui, size, on, t(label));
                symbol(
                    ui.painter(),
                    r.rect.center() - vec2(0., 8.),
                    icon,
                    18.,
                    look().dim,
                );
                let font = FontId::proportional(11.5);
                ui.painter().text(
                    r.rect.center() + vec2(0., 14.),
                    Align2::CENTER_CENTER,
                    t(label),
                    font,
                    look().dim,
                );
                if r.clicked() {
                    chosen = Some(b)
                }
            }
            for (b, tex) in &self.thumbs {
                let on = self.profile.video.background == *b;
                let label = match b {
                    Background::Scene(i) => t(scenes::NAMES[*i as usize]).to_owned(),
                    Background::File(n) => n.trim_end_matches(".jpg").to_owned(),
                    _ => String::new(),
                };
                let r = card(ui, size, on, &label);
                paint(ui, tex, r.rect.shrink(if on { 3. } else { 0. }), true, 7);
                if let Background::File(n) = b {
                    let at =
                        Rect::from_min_size(r.rect.right_top() - vec2(26., -4.), Vec2::splat(22.));
                    if r.contains_pointer() {
                        let x = ui.interact(at, r.id.with("x"), Sense::click());
                        ui.painter().circle_filled(
                            at.center(),
                            11.,
                            Color32::from_black_alpha(190),
                        );
                        symbol(ui.painter(), at.center(), icons::TRASH_2, 12., look().red);
                        if x.on_hover_text(t("Bild entfernen")).clicked() {
                            remove = Some(n.clone());
                            continue;
                        }
                    }
                }
                if r.clicked() {
                    chosen = Some(b.clone())
                }
            }
            let r = card(ui, size, false, t("Eigene Bilder hinzufügen"));
            symbol(
                ui.painter(),
                r.rect.center(),
                icons::IMAGE_PLUS,
                20.,
                look().gold,
            );
            if r.clicked() && self.picker.is_none() {
                self.picker = Some(pick(ui.ctx().clone(), || {
                    let files = rfd::FileDialog::new()
                        .set_title(t("Eigene Bilder hinzufügen"))
                        .add_filter(t("Bilder"), &["jpg", "jpeg", "png"])
                        .pick_files()
                        .unwrap_or_default();
                    let results: Vec<_> = files.iter().map(|f| scenes::add(f)).collect();
                    let bad = results.iter().find_map(|r| r.as_ref().err());
                    Picked::Backgrounds(bad.map(|e| format!("{e:#}")))
                }));
            }
        });
        if let Some(b) = chosen {
            self.profile.video.background = b
        }
        if let Some(n) = remove {
            if self.profile.video.background == Background::File(n.clone()) {
                self.profile.video.background = Background::Blur(2)
            }
            scenes::remove(&n);
            self.thumb_rx = None;
        }
        ui.add_space(4.);
        hint(
            ui,
            "Die Personenerkennung läuft nur auf deinem Rechner. Gesendet wird das fertige Bild.",
        );
    }
    fn overlay_tab(&mut self, ui: &mut Ui) {
        let o = &mut self.profile.video.overlay;
        switch(ui, &mut o.on, "Mich beim Teilen einblenden");
        if !o.on {
            hint(
                ui,
                "Teilst du deinen Bildschirm, sitzt deine Kamera wie im Stream in einer Ecke.",
            );
            return;
        }
        let shapes = [Shape::Card, Shape::Circle, Shape::Cutout];
        let now = shapes.iter().position(|s| *s == o.shape);
        if let Some(i) = segments(ui, &["Karte", "Kreis", "Freigestellt"], now) {
            o.shape = shapes[i]
        }
        if o.shape == Shape::Cutout {
            hint(ui, "Nur du bist zu sehen, ganz ohne Hintergrund.");
        }
        ui.add_space(4.);
        let corners = ["Oben links", "Oben rechts", "Unten links", "Unten rechts"];
        for row in 0..2u8 {
            let now = (o.corner / 2 == row).then_some((o.corner % 2) as usize);
            if let Some(i) = segments(ui, &corners[row as usize * 2..][..2], now) {
                o.corner = row * 2 + i as u8
            }
        }
        ui.add_space(4.);
        if let Some(i) = segments(ui, &["Klein", "Mittel", "Groß"], Some(o.size as usize)) {
            o.size = i as u8
        }
    }
    pub fn share_dialog(&mut self, ctx: &Context) {
        let picks = cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some();
        let before = self.profile.video.clone();
        let h = ctx.content_rect().height();
        let (close, start) = modal(ctx, icons::MONITOR_UP, "Bildschirm teilen", 440., |ui| {
            if picks {
                hint(ui, "Im nächsten Schritt wählst du im Systemdialog ein Fenster oder einen Bildschirm. Alle im Raum können zuschauen.");
            } else {
                callout(ui, icons::CIRCLE_ALERT, look().gold, "Dein gesamter Hauptbildschirm wird für alle im Raum sichtbar, auch eingeblendete Benachrichtigungen.");
            }
            ui.add_space(4.);
            let motion = self.profile.video.motion;
            if let Some(i) = segments(
                ui,
                &["Scharfer Text", "Flüssige Bewegung"],
                Some(motion as usize),
            ) {
                self.profile.video.motion = i == 1
            }
            self.card_switch(ui);
            let room = (h - 330.).clamp(60., 420.);
            ScrollArea::vertical()
                .max_height(room)
                .min_scrolled_height(room.min(120.))
                .show(ui, |ui| {
                    self.overlay_tab(ui);
                    if self.profile.video.overlay.on {
                        ui.add_space(4.);
                        self.preview(ui, 130.);
                        if ui
                            .add(btn(icons::IMAGE, "Hintergrund wählen", Tone::Plain))
                            .clicked()
                        {
                            self.show(Dialog::Camera);
                            self.tab = 1;
                        }
                    }
                });
            ui.add_space(6.);
            let w = ui.available_width();
            ui.add(btn(icons::MONITOR_UP, "Freigabe starten", Tone::Primary).width(w))
                .clicked()
        });
        self.video_changed(before);
        if start {
            self.session.act(Action::Share(true));
        }
        if start || close || self.v.source != 0 {
            self.save();
            self.dialog = Dialog::None
        }
    }

    // ---- Transcript ----

    pub fn agrees(&self) -> bool {
        self.me().state & AGREES != 0
    }
    /// Tells everyone in the room, wherever they are looking.
    pub fn transcript_banner(&mut self, ui: &mut Ui) {
        if self.v.transcript != 1 || self.agrees() || self.declined {
            return;
        }
        Frame::new()
            .fill(look().gold.gamma_multiply(0.12))
            .stroke(Stroke::new(1., look().gold.gamma_multiply(0.45)))
            .corner_radius(round(11))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    icon_label(ui, icons::CAPTIONS, 18., look().gold);
                    ui.add(
                        Label::new(t(
                            "Hier läuft eine Mitschrift. Deine Stimme wird nur mitgeschrieben, wenn du zustimmst.",
                        ))
                        .wrap(),
                    );
                });
                hint(ui, TRANSCRIPT_KEY);
                ui.horizontal(|ui| {
                    if ui
                        .add(btn(icons::CHECK, "Zustimmen", Tone::Primary))
                        .clicked()
                    {
                        self.session.act(Action::Agree(true))
                    }
                    if ui
                        .add(btn(icons::X, "Nicht mitschreiben", Tone::Plain))
                        .clicked()
                    {
                        self.declined = true
                    }
                });
            });
        ui.add_space(4.);
    }
    fn transcript_text(&self) -> String {
        self.v
            .lines
            .iter()
            .map(|l| format!("[{}] {}: {}\n", time_of(l.start), l.name, l.text))
            .collect()
    }
    pub fn transcript(&mut self, ui: &mut Ui) {
        let running = self.v.transcript == 1;
        let allowed = self.me().scribes();
        if !running && self.v.lines.is_empty() {
            let h = ui.available_height();
            ui.vertical_centered(|ui| {
                ui.add_space((h * 0.5 - 100.).max(4.));
                let (r, _) = ui.allocate_exact_size(vec2(52., 52.), Sense::hover());
                ui.painter().circle_filled(r.center(), 26., look().side);
                symbol(ui.painter(), r.center(), icons::CAPTIONS, 24., look().gold);
                ui.label(title("Mitschrift", 19.));
                if self.v.transcript == 2 {
                    hint(ui, "Der Server lädt gerade das Sprachmodell. Das passiert nur einmal.");
                    ui.add(Spinner::new().color(look().gold));
                    return;
                }
                hint(ui, "Der Server schreibt mit, wer was sagt: jede Stimme einzeln, mit Namen und Uhrzeit. Nur wer zustimmt, wird mitgeschrieben. Nichts davon wird auf dem Server gespeichert.");
                hint(ui, TRANSCRIPT_KEY);
                ui.add_space(6.);
                if ui
                    .add_enabled(allowed, btn(icons::CAPTIONS, "Mitschrift starten", Tone::Primary))
                    .on_disabled_hover_text(t(NO_SCRIBE))
                    .clicked()
                {
                    self.session.act(Action::Send(vec![22, 1]))
                }
            });
            return;
        }
        ui.horizontal(|ui| {
            if running {
                let (r, _) = ui.allocate_exact_size(vec2(14., 40.), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.5, look().red);
                ui.label(RichText::new(t("Läuft")).font(bold(13.)).color(look().red));
            } else {
                hint(ui, "Beendet");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let wide = ui.available_width() > 420.;
                let b = if wide { btn } else { icon_btn };
                if running {
                    let stop = b(icons::SQUARE, "Beenden", Tone::Off);
                    if ui.add_enabled(allowed, stop).clicked() {
                        self.session.act(Action::Send(vec![22, 0]))
                    }
                } else if ui
                    .add_enabled(allowed, b(icons::CAPTIONS, "Neu starten", Tone::Primary))
                    .clicked()
                {
                    self.session.act(Action::Send(vec![22, 1]))
                }
                let some = !self.v.lines.is_empty();
                if ui
                    .add_enabled(some, b(icons::SAVE, "Speichern", Tone::Plain))
                    .clicked()
                    && self.picker.is_none()
                {
                    let (text, room) = (self.transcript_text(), self.room_name());
                    let day = jiff::Zoned::now().strftime("%Y-%m-%d").to_string();
                    self.picker = Some(pick(ui.ctx().clone(), move || {
                        let file = rfd::FileDialog::new()
                            .set_title(t("Mitschrift speichern"))
                            .set_file_name(format!("{} {room} {day}.txt", t("Mitschrift")))
                            .add_filter("Text", &["txt"])
                            .save_file();
                        Picked::Saved(
                            file.and_then(|f| std::fs::write(f, text).err())
                                .map(|e| e.to_string()),
                        )
                    }));
                }
                if ui
                    .add_enabled(some, icon_btn(icons::COPY, "Kopieren", Tone::Plain))
                    .clicked()
                {
                    ui.ctx().copy_text(self.transcript_text());
                    self.say(t("Mitschrift kopiert."));
                }
            });
        });
        if running {
            let mut on = self.agrees();
            if switch(ui, &mut on, "Meine Stimme mitschreiben").changed() {
                self.declined = !on;
                self.session.act(Action::Agree(on))
            }
            hint(ui, TRANSCRIPT_KEY);
        }
        ScrollArea::vertical()
            .id_salt("transcript")
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                if self.v.lines.is_empty() {
                    hint(ui, "Sobald jemand spricht, erscheint hier der Text.");
                }
                let mut before = 0;
                for l in &self.v.lines {
                    let m = session::Message {
                        open: false,
                        kind: Kind::Room,
                        uid: l.uid,
                        name: l.name.clone(),
                        text: l.text.clone(),
                        time: time_of(l.start),
                        file: None,
                        id: 0,
                        card: None,
                        reactions: vec![],
                    };
                    panels::message(ui, &m, before != l.uid, &mut |_| ());
                    before = l.uid;
                }
            });
    }
}
fn time_of(secs: u64) -> String {
    jiff::Timestamp::from_second(secs as i64).map_or_else(
        |_| String::new(),
        |t| {
            t.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%H:%M:%S")
                .to_string()
        },
    )
}
fn card(ui: &mut Ui, size: Vec2, on: bool, label: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, label));
    ui.painter().rect_filled(r, round(9), look().tile);
    let edge = if on {
        Stroke::new(2., look().mint)
    } else if resp.hovered() || resp.has_focus() {
        Stroke::new(1., look().mint)
    } else {
        Stroke::new(1., look().edge)
    };
    ui.painter()
        .rect_stroke(r, round(9), edge, StrokeKind::Outside);
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label)
}
#[test]
fn tiles_fit_and_do_not_overlap() {
    for n in 1..=17 {
        for size in [vec2(340., 120.), vec2(900., 400.), vec2(300., 900.)] {
            let area = Rect::from_min_size(pos2(5., 7.), size);
            let all = grid(area, n, 8.);
            assert_eq!(all.len(), n);
            for (i, a) in all.iter().enumerate() {
                assert!(area.expand(0.5).contains_rect(*a), "{n} {size} {a}");
                for b in &all[i + 1..] {
                    assert!(!a.shrink(0.5).intersects(*b));
                }
            }
        }
    }
}
