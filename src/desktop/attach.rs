//! Links and files in the chat.
use super::*;
use session::Shared;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use wyrmchime::net::files::Token;
use wyrmchime::video::player::Player;
use wyrmchime::web::Card;

pub enum Preview {
    Loading,
    Decoding(Receiver<Option<Pictures>>),
    /// Textures and the time at which each one ends.
    Ready(Vec<(TextureHandle, f32)>),
    Failed,
}
/// The pictures of a file, more than one if it moves.
type Pictures = Vec<(ColorImage, f32)>;
#[derive(Default)]
pub struct Previews {
    shown: HashMap<Token, (Instant, Preview)>,
    /// Known sizes keep the chat from jumping when pictures come back.
    sizes: HashMap<Token, Vec2>,
}
/// How a picture uses its space.
#[derive(Clone, Copy)]
pub enum Fit {
    Fill(Vec2),
    Whole(Vec2),
}
pub struct Film {
    file: Shared,
    player: Option<Arc<Player>>,
    picture: Option<(u64, TextureHandle)>,
}
/// Splits text into plain parts and web addresses.
fn parts(s: &str) -> Vec<(&str, bool)> {
    let mut out = vec![];
    let mut plain = 0;
    let mut at = 0;
    while let Some(c) = s[at..].chars().next() {
        let rest = &s[at..];
        let fresh = !s[..at]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric);
        let starts = |p: &str| {
            rest.get(..p.len())
                .is_some_and(|h| h.eq_ignore_ascii_case(p))
        };
        if fresh && (starts("https://") || starts("http://") || starts("www.")) {
            let end = rest.find(|c: char| c.is_whitespace() || "<>\"".contains(c));
            let mut link = &rest[..end.unwrap_or(rest.len())];
            // Punctuation behind an address belongs to the sentence.
            loop {
                let open = link.matches('(').count() < link.matches(')').count();
                match link.chars().next_back() {
                    Some(c) if ".,;:!?'*_".contains(c) || c == ')' && open => {
                        link = &link[..link.len() - c.len_utf8()]
                    }
                    _ => break,
                }
            }
            // Without a scheme it takes more than "www." to be an address.
            let named = link.contains("://") || link.matches('.').count() > 1;
            if named && host(link).is_some() {
                if plain < at {
                    out.push((&s[plain..at], false));
                }
                out.push((link, true));
                at += link.len();
                plain = at;
                continue;
            }
        }
        at += c.len_utf8();
    }
    if plain < s.len() {
        out.push((&s[plain..], false));
    }
    out
}
/// The part of an address that decides where it leads.
fn host(link: &str) -> Option<&str> {
    let rest = link.split_once("://").map_or(link, |(_, r)| r);
    let site = rest.split(['/', '?', '#', '\\']).next()?;
    let host = site.rsplit('@').next()?;
    (host.len() > 2 && !host.ends_with("www.")).then_some(host)
}
pub fn text(ui: &mut Ui, s: &str) {
    if let Some(r) = wyrmchime::dice::read(s) {
        ui.horizontal_wrapped(|ui| {
            icon_label(ui, icons::DICES, 20., look().gold);
            ui.label(RichText::new(r.total).font(bold(20.)).color(look().gold));
            ui.label(format!("{}  ·  {}", r.what, r.each));
        });
        return;
    }
    if react::jumbo(s) {
        ui.add(Label::new(RichText::new(s).size(34.)));
        return;
    }
    let parts = parts(s);
    if !parts.iter().any(|p| p.1) {
        ui.add(Label::new(s).wrap().selectable(true));
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        for (part, link) in parts {
            if !link {
                ui.add(Label::new(part).wrap().selectable(true));
                continue;
            }
            let r = ui
                .add(
                    Label::new(RichText::new(part).color(look().mint).underline())
                        .wrap()
                        .sense(Sense::click()),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(tf("Öffnet {}", &[host(part).unwrap_or(part)]));
            let url = if part.to_ascii_lowercase().starts_with("www.") {
                format!("https://{part}")
            } else {
                part.to_owned()
            };
            if r.clicked() {
                ui.ctx().open_url(OpenUrl::new_tab(&url));
            }
            r.context_menu(|ui| {
                if ui.button(t("Kopieren")).clicked() {
                    ui.ctx().copy_text(url.clone());
                    ui.close();
                }
            });
        }
    });
}
fn size(n: u64) -> String {
    match n {
        0..1_000 => format!("{n} B"),
        1_000..1_000_000 => format!("{} kB", n / 1_000),
        _ => format!("{:.1} MB", n as f64 / 1e6),
    }
}
/// Pictures come from others: limited in size, and decoded off the window.
fn decode(data: &[u8]) -> Option<Pictures> {
    use image::{AnimationDecoder, ImageDecoder};
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(200_000_000);
    let convert = |i: &image::RgbaImage| {
        let size = [i.width() as usize, i.height() as usize];
        ColorImage::from_rgba_unmultiplied(size, i)
    };
    if data.starts_with(b"GIF8") {
        let mut d = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(data)).ok()?;
        d.set_limits(limits).ok()?;
        let mut out: Pictures = vec![];
        let (mut end, mut kept, mut used) = (0., 0., 0);
        for f in d.into_frames().take(600) {
            let Ok(f) = f else { break };
            let (a, b) = f.delay().numer_denom_ms();
            let ms = a as f32 / b.max(1) as f32;
            // Browsers do the same with files that claim no delay at all.
            end += if ms < 20. { 0.1 } else { ms / 1000. };
            // Faster than the eye needs only costs memory.
            if let Some(last) = out.last_mut().filter(|_| end - kept < 0.045) {
                last.1 = end;
                continue;
            }
            kept = end;
            let mut i = f.into_buffer();
            if i.width() > 320 || i.height() > 320 {
                i = image::DynamicImage::ImageRgba8(i)
                    .thumbnail(320, 320)
                    .to_rgba8();
            }
            used += i.len();
            if used > 40_000_000 {
                break;
            }
            out.push((convert(&i), end));
        }
        return (!out.is_empty()).then_some(out);
    }
    let mut r = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    r.limits(limits);
    let img = r.decode().ok()?;
    let img = if img.width() > 1280 || img.height() > 1000 {
        img.thumbnail(1280, 1000)
    } else {
        img
    };
    Some(vec![(convert(&img.to_rgba8()), 0.)])
}
fn progress(ui: &mut Ui, part: f32, width: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(width, 5.), Sense::hover());
    ui.painter().rect_filled(r, round(3), look().bg);
    let done = r.with_max_x(r.left() + r.width() * part.clamp(0., 1.));
    ui.painter().rect_filled(done, round(3), look().mint);
}
impl App {
    pub fn attach_button(&mut self, ui: &mut Ui) {
        if ui
            .add(icon_btn(icons::PAPERCLIP, "Dateien senden", Tone::Plain))
            .clicked()
            && self.picker.is_none()
        {
            let to = self.v.destination(self.dm);
            self.picker = Some(pick(ui.ctx().clone(), move || {
                let files = rfd::FileDialog::new()
                    .set_title(t("Dateien senden"))
                    .pick_files();
                Picked::Files(files.unwrap_or_default(), to)
            }));
        }
        // Files dropped anywhere on the window mean the current chat.
        let dropped: Vec<PathBuf> = ui.input(|i| {
            let files = i.raw.dropped_files.iter();
            files.map(|f| f.path().to_owned()).collect()
        });
        if !dropped.is_empty() && ui.is_enabled() && self.dialog == Dialog::None {
            self.session
                .act(Action::Files(dropped, self.v.destination(self.dm)));
        }
    }
    /// The upload in progress, above the message field.
    pub fn sending(&mut self, ui: &mut Ui) {
        if ui.input(|i| !i.raw.hovered_files.is_empty()) {
            callout(ui, icons::PAPERCLIP, look().mint, "Loslassen zum Senden");
        }
        let Some((name, transfer, waiting)) = &self.v.upload else {
            return;
        };
        ui.horizontal(|ui| {
            icon_label(ui, icons::PAPERCLIP, 15., look().mint);
            let w = ui.available_width() - 48.;
            ui.vertical(|ui| {
                ui.set_width(w);
                ui.add_space(5.);
                let mut label = format!("{name} · {:.0} %", transfer.part() * 100.);
                if *waiting > 0 {
                    label += &format!(" · +{waiting}");
                }
                ui.add(Label::new(RichText::new(label).size(13.)).truncate());
                progress(ui, transfer.part(), w);
            });
            if ui
                .add(icon_btn(icons::X, "Senden abbrechen", Tone::Ghost))
                .clicked()
            {
                transfer.cancel.store(true, Ordering::Relaxed)
            }
        });
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
    /// A picture that lies on the server. It is loaded when it comes into view
    /// and forgotten a while after it left.
    pub fn image(&mut self, ui: &mut Ui, token: Token, size: u64, fit: Fit) -> Response {
        let known = self.previews.sizes.get(&token).copied();
        let area = match fit {
            Fit::Fill(area) => area,
            Fit::Whole(max) => {
                let real = known.unwrap_or(vec2(240., 135.));
                real * (max.x / real.x).min(max.y / real.y).min(1.)
            }
        };
        let (rect, resp) = ui.allocate_exact_size(area, Sense::click());
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let now = Instant::now();
        let session = &self.session;
        let shown = &mut self.previews.shown;
        if !shown.contains_key(&token) {
            shown.retain(|t, (seen, p)| {
                let keep = now.duration_since(*seen) < Duration::from_secs(30);
                if !keep && matches!(p, Preview::Loading) {
                    session.act(Action::Drop(*t))
                }
                keep
            });
            session.act(Action::Load(token, size));
        }
        let (seen, p) = shown.entry(token).or_insert((now, Preview::Loading));
        *seen = now;
        let soon = Duration::from_millis(80);
        match p {
            Preview::Loading => {
                ui.ctx().request_repaint_after(soon);
                if let Some(loaded) = self.v.previews.get(&token).filter(|l| !l.running()) {
                    let data = std::mem::take(&mut *loaded.data.lock().unwrap());
                    session.act(Action::Drop(token));
                    let (tx, rx) = crossbeam_channel::bounded(1);
                    std::thread::spawn(move || {
                        let _ = tx.send(decode(&data));
                    });
                    *p = Preview::Decoding(rx);
                }
            }
            Preview::Decoding(rx) => {
                ui.ctx().request_repaint_after(soon);
                match rx.try_recv() {
                    Ok(Some(all)) => {
                        let mut ready = vec![];
                        for (img, end) in all {
                            let t = ui.ctx().load_texture("Bild", img, TextureOptions::LINEAR);
                            ready.push((t, end));
                        }
                        self.previews.sizes.insert(token, ready[0].0.size_vec2());
                        *p = Preview::Ready(ready);
                    }
                    Err(crossbeam_channel::TryRecvError::Empty) => (),
                    _ => *p = Preview::Failed,
                }
            }
            _ => (),
        }
        ui.painter().rect_filled(rect, round(8), look().side);
        match p {
            Preview::Ready(all) => {
                let whole = all.last().map_or(0., |a| a.1);
                let mut i = 0;
                if all.len() > 1 {
                    let at = (ui.input(|i| i.time) % whole as f64) as f32;
                    i = all.partition_point(|a| a.1 <= at).min(all.len() - 1);
                    let wait = Duration::from_secs_f32((all[i].1 - at).max(0.01));
                    ui.ctx().request_repaint_after(wait);
                }
                stage::paint(ui, &all[i].0, rect, matches!(fit, Fit::Fill(_)), 8);
            }
            Preview::Failed => symbol(ui.painter(), rect.center(), icons::IMAGE, 22., look().dim),
            _ => {
                let r = Rect::from_center_size(rect.center(), Vec2::splat(20.));
                Spinner::new().color(look().gold).paint_at(ui, r)
            }
        }
        resp
    }
    /// Preview of a link. The whole card leads there.
    pub fn card(&mut self, ui: &mut Ui, c: &Card) {
        let width = ui.available_width().min(380.);
        let r = Frame::new()
            .fill(look().side)
            .stroke(Stroke::new(1., look().edge))
            .corner_radius(round(10))
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_width(width - 22.);
                let mut clicked = false;
                if let Some(p) = &c.picture {
                    let max = vec2(ui.available_width(), 220.);
                    let r = self.image(ui, p.token, p.size, Fit::Whole(max));
                    if c.video {
                        play_sign(ui, r.rect)
                    }
                    clicked |= r.on_hover_cursor(CursorIcon::PointingHand).clicked();
                }
                ui.horizontal(|ui| {
                    icon_label(ui, icons::EXTERNAL_LINK, 12., look().dim);
                    ui.add(
                        Label::new(RichText::new(&c.site).size(12.).color(look().dim)).truncate(),
                    );
                });
                if !c.title.is_empty() {
                    let title = RichText::new(&c.title).font(bold(13.5)).color(look().mint);
                    clicked |= ui
                        .add(Label::new(title).wrap().sense(Sense::click()))
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked();
                }
                clicked
            });
        if r.response.on_hover_text(&c.url).clicked() || r.inner {
            ui.ctx().open_url(OpenUrl::new_tab(&c.url))
        }
    }
    pub fn picture_dialog(&mut self, ctx: &Context, token: Token, size: u64) {
        let max = ctx.content_rect().size() - vec2(90., 150.);
        let (close, ()) = modal(ctx, icons::IMAGE, "Bild", max.x.min(1280.), |ui| {
            ui.vertical_centered(|ui| {
                let max = vec2(ui.available_width(), max.y);
                self.image(ui, token, size, Fit::Whole(max));
            });
        });
        if close {
            self.dialog = Dialog::None
        }
    }
    fn close_film(&mut self) {
        if let Some(f) = self.film.take() {
            if let Some(p) = f.player {
                p.stop()
            }
            self.session.act(Action::Sound(None));
            self.session.act(Action::Drop(f.file.token));
        }
    }
    pub fn film_dialog(&mut self, ctx: &Context) {
        let Some(mut f) = self.film.take() else {
            self.dialog = Dialog::None;
            return;
        };
        if f.player.is_none() {
            let loaded = self.v.previews.get(&f.file.token);
            if let Some(l) = loaded.filter(|l| l.finished()) {
                let p = Player::start(std::mem::take(&mut *l.data.lock().unwrap()));
                p.pause(false);
                self.session.act(Action::Drop(f.file.token));
                self.session.act(Action::Sound(Some(p.clone())));
                f.player = Some(p);
            }
        }
        let max = ctx.content_rect().size() - vec2(90., 230.);
        let mut save = false;
        let (close, ()) = modal(ctx, icons::PLAY, &f.file.name, max.x.min(1100.), |ui| {
            let ratio = f.picture.as_ref().map_or(16. / 9., |p| p.1.aspect_ratio());
            let w = ui.available_width().min(max.y.max(80.) * ratio);
            let full = vec2(ui.available_width(), w / ratio);
            let (area, r) = ui.allocate_exact_size(full, Sense::click());
            ui.painter().rect_filled(area, round(8), Color32::BLACK);
            let Some(p) = &f.player else {
                let l = self.v.previews.get(&f.file.token);
                if l.is_some_and(|l| !l.running()) {
                    hint(ui, "Nicht geladen. Dateien bleiben nur einen Tag.");
                } else {
                    let part = l.map_or(0., |l| l.part());
                    let w = ui.available_width();
                    progress(ui, part, w);
                }
                ctx.request_repaint_after(Duration::from_millis(50));
                return;
            };
            if p.failed() {
                symbol(
                    ui.painter(),
                    area.center(),
                    icons::VIDEO_OFF,
                    30.,
                    look().dim,
                );
                hint(ui, "Dieses Video lässt sich hier nicht abspielen. Speichere es und öffne es in deinem Videoplayer.");
                save = ui
                    .add(btn(icons::DOWNLOAD, "Speichern", Tone::Primary))
                    .clicked();
                return;
            }
            if let (n, Some(img)) = p.picture() {
                match &mut f.picture {
                    Some((old, t)) if *old != n => {
                        *old = n;
                        t.set(img, TextureOptions::LINEAR)
                    }
                    Some(_) => (),
                    None => {
                        let t = ctx.load_texture("Video", img, TextureOptions::LINEAR);
                        f.picture = Some((n, t))
                    }
                }
            }
            if let Some((_, t)) = &f.picture {
                stage::paint(ui, t, area, false, 8);
            }
            let on = p.playing();
            if !on {
                play_sign(ui, area)
            }
            let mut toggle = r.clicked() || ui.input(|i| i.key_pressed(Key::Space));
            ui.horizontal(|ui| {
                let b = if on {
                    icon_btn(icons::PAUSE, "Pause", Tone::Plain)
                } else {
                    icon_btn(icons::PLAY, "Abspielen", Tone::Plain)
                };
                toggle |= ui.add(b).clicked();
                let time = |s: f32| format!("{}:{:02}", s as u32 / 60, s as u32 % 60);
                let mut at = p.position();
                ui.label(RichText::new(time(at)).size(12.5).color(look().dim));
                let wide = ui.available_width() > 330.;
                let rest = if wide { 250. } else { 100. };
                ui.spacing_mut().slider_width = (ui.available_width() - rest).max(40.);
                let bar = Slider::new(&mut at, 0. ..=p.length()).show_value(false);
                if ui.add(bar).changed() {
                    p.seek(at)
                }
                ui.label(RichText::new(time(p.length())).size(12.5).color(look().dim));
                if wide {
                    let mut v = p.volume();
                    icon_label(ui, icons::VOLUME_2, 16., look().dim);
                    ui.spacing_mut().slider_width = 80.;
                    if ui
                        .add(Slider::new(&mut v, 0. ..=1.).show_value(false))
                        .changed()
                    {
                        p.set_volume(v)
                    }
                }
                save = ui
                    .add(icon_btn(icons::DOWNLOAD, "Speichern", Tone::Ghost))
                    .clicked();
            });
            if toggle {
                p.pause(on)
            }
            let wait = if p.playing() { 12 } else { 150 };
            ctx.request_repaint_after(Duration::from_millis(wait));
        });
        if save {
            self.save_file(ctx, &f.file)
        }
        self.film = Some(f);
        if close {
            self.close_film();
            self.dialog = Dialog::None
        }
    }
    pub(super) fn save_file(&mut self, ctx: &Context, f: &Shared) {
        if self.picker.is_some() {
            return;
        }
        let f = f.clone();
        self.picker = Some(pick(ctx.clone(), move || {
            let to = rfd::FileDialog::new()
                .set_title(t("Speichern"))
                .set_file_name(&f.name)
                .save_file();
            Picked::Target(f, to)
        }));
    }
    pub fn attachment(&mut self, ui: &mut Ui, f: &Shared) {
        if f.picture() {
            let max = vec2(ui.available_width().min(420.), 260.);
            let r = self.image(ui, f.token, f.size, Fit::Whole(max));
            if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.show(Dialog::Picture(f.token, f.size))
            }
        }
        let mut play = false;
        let width = ui.available_width().min(420.);
        let mut save = false;
        Frame::new()
            .fill(look().side)
            .stroke(Stroke::new(1., look().edge))
            .corner_radius(round(9))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(width - 22.);
                ui.horizontal(|ui| {
                    let icon = if f.picture() {
                        icons::IMAGE
                    } else {
                        if f.video() {
                            icons::VIDEO
                        } else {
                            icons::FILE_TEXT
                        }
                    };
                    icon_label(ui, icon, 20., look().gold);
                    let w = ui.available_width() - if f.video() { 96. } else { 48. };
                    let load = self.v.downloads.get(&f.token);
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.add(Label::new(RichText::new(&f.name).font(bold(13.5))).truncate())
                            .on_hover_text(&f.name);
                        match load {
                            Some(l) if l.running() => {
                                progress(ui, l.part(), w);
                                ui.ctx().request_repaint_after(Duration::from_millis(100));
                            }
                            Some(l) if l.finished() => {
                                hint(ui, "Gespeichert");
                            }
                            Some(l) if !l.cancel.load(Ordering::Relaxed) => {
                                hint(ui, "Nicht geladen. Dateien bleiben nur einen Tag.");
                            }
                            _ => {
                                hint(ui, &size(f.size));
                            }
                        }
                    });
                    if f.video() {
                        play = ui
                            .add(icon_btn(icons::PLAY, "Abspielen", Tone::Primary))
                            .clicked()
                    }
                    match load {
                        Some(l) if l.running() => {
                            if ui
                                .add(icon_btn(icons::X, "Laden abbrechen", Tone::Ghost))
                                .clicked()
                            {
                                l.cancel.store(true, Ordering::Relaxed)
                            }
                        }
                        _ => {
                            save = ui
                                .add(icon_btn(icons::DOWNLOAD, "Speichern", Tone::Plain))
                                .clicked()
                        }
                    }
                });
            });
        if save {
            self.save_file(ui.ctx(), f)
        }
        if play {
            self.close_film();
            self.session.act(Action::Load(f.token, f.size));
            self.film = Some(Film {
                file: f.clone(),
                player: None,
                picture: None,
            });
            self.show(Dialog::Film)
        }
    }
}
fn play_sign(ui: &Ui, area: Rect) {
    let r = (area.height() * 0.16).clamp(14., 34.);
    let p = ui.painter();
    p.circle_filled(area.center(), r, Color32::from_black_alpha(170));
    symbol(
        p,
        area.center() + vec2(r * 0.06, 0.),
        icons::PLAY,
        r,
        Color32::WHITE,
    );
}
#[test]
fn links_end_where_the_sentence_goes_on() {
    let links = |s| -> Vec<&str> { parts(s).into_iter().filter(|p| p.1).map(|p| p.0).collect() };
    assert_eq!(links("Siehe https://a.de/x?y=1."), ["https://a.de/x?y=1"]);
    assert_eq!(
        links("(www.a.de) und http://b.de!"),
        ["www.a.de", "http://b.de"]
    );
    assert_eq!(
        links("https://de.wikipedia.org/wiki/Drache_(Mythologie)"),
        ["https://de.wikipedia.org/wiki/Drache_(Mythologie)"]
    );
    assert_eq!(links("HTTPS://Ä.de/ü„x"), ["HTTPS://Ä.de/ü„x"]);
    for none in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://",
        "www.",
        "xhttp://a.de",
    ] {
        assert!(links(none).is_empty(), "{none}");
    }
    let s = "ä https://a.de b www.c.de";
    assert_eq!(parts(s).iter().map(|p| p.0).collect::<String>(), s);
    // The name before an @ is only decoration.
    assert_eq!(
        host("https://bank.de@evil.example/bank.de"),
        Some("evil.example")
    );
}
