#[allow(dead_code)]
mod attach;
mod icons;
mod lang;
mod panels;
mod profiles;
mod react;
mod session;
mod stage;
mod theme;
mod unsent;
mod widgets;
mod window;
use attach::Fit;
use crossbeam_channel::Receiver;
use eframe::egui::*;
use lang::{server_text, t, tf};
use session::{Action, Kind, Profile, Session, View};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use theme::{look, round, Tone};
use widgets::*;
use wyrmchime::audio::deck;
use wyrmchime::keys;
use wyrmchime::server::{valid_name, Person, LOBBY, MUTE};
use wyrmchime::update::{self, State, Updater};

const LOGO: &[u8] = include_bytes!("../../assets/icon.png");
const FULL: (Vec2, Vec2) = (vec2(360., 600.), vec2(1140., 740.));
const COMPACT: (Vec2, Vec2) = (vec2(360., 240.), vec2(400., 320.));

/// Below this width everything moves into one column.
const ONE_COLUMN: f32 = 860.;

fn image_data(b: &[u8]) -> ColorImage {
    let img = image::load_from_memory(b).unwrap().to_rgba8();
    ColorImage::from_rgba_unmultiplied([img.width() as _, img.height() as _], img.as_raw())
}
/// Logo and background in the colours of the theme.
fn pictures(ctx: &Context) -> [TextureHandle; 2] {
    let smooth = TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear));
    let art = include_bytes!("../../assets/valley.png");
    [("Dragon", LOGO), ("Valley", art)].map(|(name, bytes)| {
        let mut img = image_data(bytes);
        look().tint(&mut img);
        ctx.load_texture(name, img, smooth)
    })
}
/// Fills `area` with the picture. `focus` picks the part that survives cropping.
fn cover(ui: &Ui, texture: &TextureHandle, area: Rect, focus: Vec2) {
    let p = ui.painter().with_clip_rect(area);
    let ratio = area.aspect_ratio() / texture.aspect_ratio();
    let size = vec2(ratio.min(1.), (1. / ratio).min(1.));
    let from = pos2((1. - size.x) * focus.x, (1. - size.y) * focus.y);
    p.image(
        texture.id(),
        area,
        Rect::from_min_size(from, size),
        Color32::WHITE,
    );
}
fn shade(ui: &Ui, area: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(area.left_top(), top);
    mesh.colored_vertex(area.right_top(), top);
    mesh.colored_vertex(area.right_bottom(), bottom);
    mesh.colored_vertex(area.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().with_clip_rect(area).add(mesh);
}
pub fn open() -> anyhow::Result<()> {
    let icon = image::load_from_memory(LOGO)?.to_rgba8();
    let viewport = ViewportBuilder::default()
        .with_title("Wyrmchime")
        .with_app_id("wyrmchime")
        .with_inner_size(FULL.1)
        .with_min_inner_size(FULL.0)
        // Only the overlay is, but all windows share this choice.
        .with_transparent(true)
        .with_icon(IconData {
            width: icon.width(),
            height: icon.height(),
            rgba: icon.into_raw(),
        });
    eframe::run_native(
        "Wyrmchime",
        eframe::NativeOptions {
            viewport: window::WindowState::load().apply(viewport),
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}
/// The one dialog that may be open.
#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    None,
    Audio,
    Profiles,
    Admin,
    Person(u8),
    NewRoom,
    DropRoom(u8),
    Ban(u8),
    Share,
    Camera,
    /// One picture from the chat, large.
    Picture([u8; 16], u64),
    Film,
    Sounds,
}
/// What came back from a system dialog.
enum Picked {
    Invite(Option<PathBuf>),
    /// Something went wrong with a picture.
    Backgrounds(Option<String>),
    Saved(Option<String>),
    Sounds(Option<String>),
    /// False when the file was no pointer.
    Pointer(bool),
    Files(Vec<PathBuf>, session::Destination),
    Target(session::Shared, Option<PathBuf>),
}
struct App {
    normal: window::WindowState,
    favorites: profiles::Editor,
    before_audio: wyrmchime::audio::Settings,
    calibration: profiles::Wizard,
    profile: Profile,
    session: Session,
    v: View,
    logo: TextureHandle,
    art: TextureHandle,
    pointers: theme::Pointers,
    updater: Updater,
    /// Name and life of the next invitation link.
    guest: String,
    /// Password for a backup, and the answers seen when it was asked for.
    secret: String,
    packing: Option<u32>,
    days: usize,
    /// Own sounds, and whether the next one repeats.
    sounds: Vec<String>,
    again: bool,
    /// Number of dice and bonus.
    dice: (u8, i8),
    /// The session tells about new messages.
    telling: bool,
    /// When to look for a new version again.
    search_at: Instant,
    /// Version whose note was closed.
    later: String,
    dialog: Dialog,
    tab: usize,
    compact: bool,
    held: bool,
    /// Number of the running key recording, 0 for none, and the last one used.
    recording: u32,
    recordings: u32,
    /// Key the window saw meanwhile. It knows the layout.
    heard: Option<Key>,
    /// Second click needed before someone is banned.
    armed: bool,
    op: usize,
    target: String,
    code: String,
    new_room: String,
    min_rank: usize,
    draft: String,
    /// Counts dropped drafts, so that undo cannot bring one back elsewhere.
    draft_no: u64,
    /// One-column layout: people and rooms instead of the chat.
    show_rooms: bool,
    dm: u8,
    /// Move the cursor to the chat once no dialog holds the focus.
    focus_chat: bool,
    toast: String,
    toast_at: Instant,
    textures: stage::Textures,
    /// The picture someone clicked to see it large.
    focus: Option<wyrmchime::video::viewer::Source>,
    /// Pictures instead of the chat.
    theater: bool,
    /// The transcript instead of the chat.
    reading: bool,
    /// Said no to the running transcript.
    declined: bool,
    previewing: bool,
    previews: attach::Previews,
    picking: react::Picking,
    /// The video in the player, and the player once it is loaded.
    film: Option<attach::Film>,
    /// Dialog to open when the current one has closed.
    next: Option<Dialog>,
    thumbs: Vec<(wyrmchime::video::Background, TextureHandle)>,
    thumb_rx: Option<Receiver<(wyrmchime::video::Background, ColorImage)>>,
    picker: Option<Receiver<Picked>>,
}
impl App {
    fn new(ctx: &Context) -> Self {
        update::tidy();
        let profile = Profile::load();
        theme::set(&profile.theme);
        style(ctx);
        lang::set(&profile.lang);
        let [logo, art] = pictures(ctx);
        Self {
            normal: window::WindowState::load(),
            favorites: Default::default(),
            before_audio: profile.settings.clone(),
            calibration: Default::default(),
            session: Session::start(profile.clone()),
            profile,
            v: View::default(),
            logo,
            art,
            pointers: Default::default(),
            updater: Default::default(),
            guest: String::new(),
            secret: String::new(),
            packing: None,
            days: 1,
            sounds: vec![],
            again: false,
            dice: (1, 0),
            telling: false,
            search_at: Instant::now(),
            later: String::new(),
            dialog: Dialog::None,
            tab: 0,
            compact: false,
            held: false,
            recording: 0,
            recordings: 0,
            heard: None,
            armed: false,
            op: 0,
            target: String::new(),
            code: String::new(),
            new_room: String::new(),
            min_rank: 0,
            draft: String::new(),
            draft_no: 0,
            show_rooms: false,
            dm: 0,
            focus_chat: false,
            toast: String::new(),
            toast_at: Instant::now(),
            textures: Default::default(),
            focus: None,
            theater: false,
            reading: false,
            declined: false,
            previewing: false,
            previews: Default::default(),
            picking: Default::default(),
            film: None,
            next: None,
            thumbs: vec![],
            thumb_rx: None,
            picker: None,
        }
    }
    fn say(&mut self, text: impl Into<String>) {
        self.toast = text.into();
        self.toast_at = Instant::now();
    }
    fn show(&mut self, dialog: Dialog) {
        self.dialog = dialog;
        self.tab = 0;
        self.armed = false;
        if dialog == Dialog::Audio {
            self.before_audio = self.profile.settings.clone();
        }
        if matches!(dialog, Dialog::Audio | Dialog::Camera) {
            self.session.act(Action::Refresh)
        }
    }
    fn save(&mut self) {
        // Language and theme changes can save while the microphone preview is open.
        let result = if self.dialog == Dialog::Audio {
            let mut committed = self.profile.clone();
            committed.settings = self.before_audio.clone();
            committed.save()
        } else {
            self.profile.save()
        };
        match result {
            Ok(()) => self.toast.clear(),
            Err(e) => self.say(tf("Einstellungen nicht gespeichert: {}", &[&e.to_string()])),
        }
    }
    fn send(&self, kind: u8, s: &str) {
        let mut m = vec![kind];
        m.extend(s.as_bytes());
        self.session.act(Action::Send(m))
    }
    fn me(&self) -> Person {
        self.v.people.get(&self.v.me).cloned().unwrap_or_default()
    }
    fn target_chat(&mut self, to: u8) {
        if self.dm != to {
            self.drop_draft();
            self.dm = to;
        }
    }
    fn drop_draft(&mut self) {
        self.draft.clear();
        self.draft_no += 1;
    }
    fn send_chat(&self, msg: Vec<u8>) {
        self.session
            .act(Action::Chat(self.v.destination(self.dm), msg))
    }
    fn connect(&mut self) {
        self.profile.name = self.profile.name.trim().to_owned();
        self.profile.server = self.profile.server.trim().to_owned();
        if self.profile.name.is_empty() {
            self.say(t("Bitte einen Anzeigenamen eingeben."))
        } else if valid_name(self.profile.name.as_bytes()).is_none() {
            self.say(t("Der Name ist zu lang oder enthält unsichtbare Zeichen."))
        } else if self.profile.server.is_empty() || self.profile.file.is_empty() {
            self.say(t("Bitte Server und Einladung angeben."))
        } else {
            self.save();
            self.session
                .act(Action::Connect(Box::new(self.profile.clone())));
        }
    }
    fn login(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0, look().side);
        look().backdrop(ui.painter(), full);
        let narrow = full.width() < ONE_COLUMN;
        let width = if narrow {
            full.width()
        } else {
            (full.width() * 0.42).clamp(400., 500.)
        };
        // Picture beside the form, or as a band above it.
        let left = if narrow {
            let h = (full.height() - 510.).clamp(100., 240.);
            Rect::from_min_size(full.min, vec2(full.width(), h))
        } else {
            Rect::from_min_max(full.min, pos2(full.right() - width, full.bottom()))
        };
        cover(ui, &self.art, left, vec2(0.08, 0.5));
        shade(
            ui,
            Rect::from_min_max(pos2(left.left(), left.center().y), left.max),
            Color32::TRANSPARENT,
            look().bg.gamma_multiply(0.92),
        );
        let p = ui.painter();
        if narrow {
            look().seam(p, left.left_bottom(), left.right_bottom());
        } else {
            look().seam(p, left.right_top(), left.right_bottom());
        }
        let corner = left.left_bottom() + if narrow { vec2(-12., 28.) } else { Vec2::ZERO };
        p.image(
            self.logo.id(),
            Rect::from_min_size(corner + vec2(36., -112.), vec2(68., 68.)),
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
        p.text(
            corner + vec2(120., -90.),
            Align2::LEFT_CENTER,
            "Wyrmchime",
            bold(31.),
            look().text,
        );
        let tag = t("Sprachchat für deine Spielrunde");
        let font = FontId::proportional(15.);
        let available = left.right() - corner.x - 133.;
        let tw = p.layout_no_wrap(tag.into(), font, look().text).size().x;
        p.text(
            corner + vec2(121., -58.),
            Align2::LEFT_CENTER,
            tag,
            FontId::proportional(15. * (available / tw).min(1.)),
            look().text.gamma_multiply(0.85),
        );
        let row = if narrow {
            (width - 48.).min(460.)
        } else {
            width - 80.
        };
        let origin = if narrow {
            pos2(full.center().x - row / 2., left.bottom() + 18.)
        } else {
            let top = ((full.height() - 530.) * 0.5).max(16.);
            pos2(left.right() + 40., full.top() + top)
        };
        let area = Rect::from_min_size(origin, vec2(row, (full.bottom() - origin.y - 6.).max(40.)));
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ScrollArea::vertical().id_salt("login-form").show(ui, |ui| {
                let row = row.min(ui.available_width());
                ui.set_width(row);
                ui.label(title("Der Runde beitreten", if narrow { 23. } else { 27. }));
                let problem = if self.v.connecting {
                    String::new()
                } else if self.toast.is_empty() || self.toast == t("Gespeichert") {
                    server_text(&self.v.error)
                } else {
                    self.toast.clone()
                };
                // In a small window the space below the buttons may be cut off.
                if narrow && !problem.is_empty() {
                    callout(ui, icons::CIRCLE_ALERT, look().red, &problem);
                } else {
                    hint(
                        ui,
                        "Danach entscheidest du selbst, wann du in einen Sprachraum gehst.",
                    );
                }
                ui.add_space(12.);
                let mut enter = false;
                let mut entry = |ui: &mut Ui, id, icon, label, value: &mut String, ph, w| {
                    hint(ui, label);
                    let r = field(ui, id, icon, value, ph, w, false);
                    enter |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.add_space(3.);
                };
                let p = &mut self.profile;
                entry(
                    ui,
                    "name",
                    icons::USER,
                    "Anzeigename",
                    &mut p.name,
                    "Dein Name",
                    row,
                );
                entry(
                    ui,
                    "server",
                    icons::SERVER,
                    "Server",
                    &mut p.server,
                    "name.example:7443",
                    row,
                );
                hint(ui, "Einladung");
                ui.horizontal(|ui| {
                    let r = field(
                        ui,
                        "file",
                        icons::TICKET,
                        &mut p.file,
                        "einladung.wc",
                        row - 48.,
                        false,
                    );
                    enter |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if ui
                        .add_enabled(
                            self.picker.is_none(),
                            icon_btn(icons::FOLDER_OPEN, "Einladung auswählen", Tone::Plain),
                        )
                        .clicked()
                    {
                        self.picker =
                            Some(pick(ui.ctx().clone(), || Picked::Invite(invite_dialog())));
                    }
                });
                ui.add_space(8.);
                if self.v.connecting {
                    if ui
                        .add(btn(icons::X, "Verbindung abbrechen", Tone::Plain).width(row))
                        .clicked()
                    {
                        self.session.act(Action::Leave)
                    }
                    ui.horizontal(|ui| {
                        ui.add(Spinner::new().size(16.).color(look().gold));
                        hint(ui, "Verbinde …");
                    });
                } else if ui
                    .add(btn(icons::LOG_IN, "Verbinden", Tone::Primary).width(row))
                    .clicked()
                    || enter
                {
                    self.connect()
                }
                ui.horizontal(|ui| {
                    let half = (row - 8.) / 2.;
                    if ui
                        .add(btn(icons::SETTINGS_2, "Einstellungen", Tone::Plain).width(half))
                        .clicked()
                    {
                        self.show(Dialog::Audio)
                    }
                    self.language(ui, half);
                });
                if ui
                    .add_enabled(
                        !self.v.connecting,
                        btn(icons::SERVER, "Serverprofile", Tone::Ghost).width(row),
                    )
                    .clicked()
                {
                    self.favorites = Default::default();
                    self.show(Dialog::Profiles);
                }
                if !narrow && !problem.is_empty() {
                    ui.add_space(4.);
                    callout(ui, icons::CIRCLE_ALERT, look().red, &problem);
                }
            });
        });
    }
    fn toggle(&mut self, ctx: &Context) {
        self.compact = !self.compact;
        self.session.act(Action::Test(false));
        self.dialog = Dialog::None;
        ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        let (min, size) = if self.compact {
            COMPACT
        } else {
            (FULL.0, self.normal.size())
        };
        // A small window is only useful while it stays in sight.
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if self.compact {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        }));
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(min));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        if !self.compact && self.normal.maximized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
    }
    fn ptt(&mut self, ui: &mut Ui, wide: bool) {
        let active = !self.v.muted && !self.v.deaf && !self.v.away;
        let mut held = false;
        if self.profile.settings.ptt && active {
            let s = &self.profile.settings;
            let tone = if self.held || self.v.talking {
                Tone::On
            } else {
                Tone::Plain
            };
            let label = if wide {
                tf("Halten: {}", &[&s.ptt_name])
            } else {
                s.ptt_name.clone()
            };
            let key = match s.ptt_key {
                0 => Some(Key::F8),
                n => n
                    .checked_sub(keys::WINDOW)
                    .and_then(|i| Key::ALL.get(i as usize).copied()),
            };
            let r = ui
                .add(btn(icons::RADIO, &label, tone))
                .on_hover_text(t("Zum Sprechen gedrückt halten"));
            held = r.is_pointer_button_down_on()
                || ui.input(|i| i.focused && key.is_some_and(|k| i.key_down(k)));
        }
        if held != self.held {
            self.held = held;
            self.session.act(Action::Hold(held));
        }
    }
    fn record_key(&mut self, on: bool) {
        self.recordings += on as u32;
        self.recording = if on { self.recordings } else { 0 };
        self.heard = None;
        self.session.act(Action::Record(self.recording));
    }
    /// Takes the next key for push-to-talk. No key reaches the dialog meanwhile.
    fn recording(&mut self, ctx: &Context) {
        if self.recording == 0 {
            // The recorded key may still be down and would now press buttons.
            if self.heard.is_some_and(|k| !ctx.input(|i| i.key_down(k))) {
                self.heard = None
            }
            if self.heard.is_none() {
                return;
            }
        }
        let seen = ctx.input_mut(|i| {
            let key = i.events.iter().find_map(|e| match e {
                Event::Key {
                    key, pressed: true, ..
                } => Some(*key),
                _ => None,
            });
            i.events
                .retain(|e| !matches!(e, Event::Key { .. } | Event::Text(_)));
            key
        });
        if self.recording == 0 {
            return;
        }
        self.heard = seen.or(self.heard);
        let code = if self.v.recorded.0 == self.recording {
            self.v.recorded.1
        } else if self.v.everywhere {
            return;
        } else {
            let Some(k) = self.heard else { return };
            let place = Key::ALL.iter().position(|x| *x == k);
            place
                .filter(|_| k != Key::Escape)
                .map(|i| keys::WINDOW + i as u16)
        };
        if let Some(code) = code {
            let s = &mut self.profile.settings;
            s.ptt_key = code;
            s.ptt_name = match (keys::name(code), self.heard) {
                (Some(name), _) => name.into(),
                (None, Some(k)) => k.name().into(),
                _ => format!("#{code}"),
            };
        }
        self.recording = 0;
        self.session.act(Action::Record(0));
    }
    /// Someone on this server and the room they are in.
    fn find(&self, id: u8) -> Option<(u8, Person)> {
        if let Some(p) = self.v.people.get(&id) {
            return Some((self.v.room, p.clone()));
        }
        self.v.rooms.iter().find_map(|(&r, room)| {
            let g = room.people.iter().find(|g| g.id == id)?;
            Some((r, panels::seen(g)))
        })
    }
    fn in_call(&self) -> bool {
        self.v.room != LOBBY
    }
    /// First out of the call, then off the server.
    fn leave_button(&mut self, ui: &mut Ui, named: bool) {
        let button = if named { btn } else { icon_btn };
        let (icon, label, tone, action) = if self.in_call() {
            (icons::LOG_OUT, "Verlassen", Tone::Off, Action::HangUp)
        } else {
            (icons::X, "Trennen", Tone::Plain, Action::Leave)
        };
        if ui.add(button(icon, label, tone)).clicked() {
            self.session.act(action)
        }
    }
    /// Microphone, sound and push-to-talk. Shared by both window sizes.
    fn voice_buttons(&mut self, ui: &mut Ui, wide: bool, named: bool) {
        if !self.in_call() {
            return;
        }
        let locked = self.me().rights & MUTE != 0;
        let (icon, label, tone) = if locked {
            (icons::MIC_OFF, "Gesperrt", Tone::Off)
        } else if self.v.muted {
            (icons::MIC_OFF, "Mikro aus", Tone::Off)
        } else {
            (icons::MIC, "Mikro an", Tone::On)
        };
        let button = if named {
            btn(icon, label, tone)
        } else {
            icon_btn(icon, label, tone)
        };
        let mic = ui.add_enabled(!locked, button);
        if mic
            .on_disabled_hover_text(t("Ein Moderator hat dein Mikrofon gesperrt."))
            .clicked()
        {
            self.session.act(Action::Mute)
        }
        let (icon, label, tone) = if self.v.deaf {
            (icons::HEADPHONE_OFF, "Ton aus", Tone::Off)
        } else {
            (icons::HEADPHONES, "Ton an", Tone::Plain)
        };
        let button = if named {
            btn(icon, label, tone)
        } else {
            icon_btn(icon, label, tone)
        };
        if ui.add(button).clicked() {
            self.session.act(Action::Deaf)
        }
        self.ptt(ui, wide);
    }
    fn mini(&mut self, ui: &mut Ui) {
        if self.has_stage() {
            CentralPanel::default()
                .frame(Frame::new().fill(look().bg))
                .show(ui, |ui| self.mini_stage(ui));
            return;
        }
        CentralPanel::default()
            .frame(Frame::new().fill(look().side).inner_margin(14))
            .show(ui, |ui| {
                look().backdrop(ui.painter(), ui.max_rect().expand(14.));
                ui.horizontal(|ui| {
                    ui.image((self.logo.id(), vec2(36., 36.)));
                    let (r, _) = ui
                        .allocate_exact_size(vec2(ui.available_width() - 48., 40.), Sense::hover());
                    line(
                        ui.painter(),
                        r.left_top() + vec2(0., 12.),
                        r.width(),
                        &self.room_name(),
                        bold(18.),
                        look().text,
                    );
                    line(
                        ui.painter(),
                        r.left_top() + vec2(0., 31.),
                        r.width(),
                        &format!("{} · {} ms", people(self.v.people.len()), self.v.rtt),
                        FontId::proportional(12.),
                        look().dim,
                    );
                    if ui
                        .add(icon_btn(icons::MAXIMIZE_2, "Großes Fenster", Tone::Ghost))
                        .clicked()
                    {
                        self.toggle(ui.ctx());
                    }
                });
                ui.add_space(2.);
                let h = (ui.available_height() - 66.).max(30.);
                ScrollArea::vertical()
                    .max_height(h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.;
                        for (&id, p) in &self.v.people {
                            self.person_row(ui, id, p, None);
                        }
                    });
                meter(ui, self.v.level, 4.);
                ui.add_space(2.);
                ui.horizontal(|ui| self.mini_buttons(ui));
            });
    }
    fn room_name(&self) -> String {
        self.v
            .rooms
            .get(&self.v.room)
            .map(|r| shown_room(self.v.room, r))
            .unwrap_or_default()
    }
    /// Choice of language. Takes effect at once.
    fn language(&mut self, ui: &mut Ui, width: f32) {
        let mut chosen = self.profile.lang.clone();
        ui.allocate_ui(vec2(width, 40.), |ui| {
            ui.set_width(width);
            choice(ui, "language", lang::name(&chosen), |ui| {
                ui.selectable_value(&mut chosen, String::new(), lang::name(""));
                for (code, name) in lang::ALL {
                    ui.selectable_value(&mut chosen, code.to_owned(), name);
                }
            });
        });
        if chosen != self.profile.lang {
            lang::set(&chosen);
            self.profile.lang = chosen;
            self.save()
        }
    }
    fn search_update(&mut self, ctx: &Context, quiet: bool) {
        self.search_at = Instant::now() + Duration::from_secs(6 * 3600);
        let ctx = ctx.clone();
        self.updater.search(quiet, move || ctx.request_repaint());
    }
    /// While the connection is being made again.
    fn lost(&mut self, ctx: &Context) {
        if !self.v.lost {
            return;
        }
        self.dialog = Dialog::None;
        Area::new(Id::unique("lost"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(look().side)
                    .stroke(Stroke::new(1., look().gold))
                    .corner_radius(round(11))
                    .inner_margin(18)
                    .show(ui, |ui| {
                        ui.set_width(270.);
                        ui.vertical_centered(|ui| {
                            ui.add(Spinner::new().size(24.).color(look().gold));
                            ui.label(title("Verbindung verloren", 17.));
                            hint(ui, "Wird automatisch wiederhergestellt …");
                            ui.add_space(4.);
                            if ui.add(btn(icons::X, "Trennen", Tone::Plain)).clicked() {
                                self.session.act(Action::Leave)
                            }
                        });
                    });
            });
    }
    /// Note at the top of the window. Also there when the server refuses this
    /// version, because it does not depend on a connection.
    fn updates(&mut self, ctx: &Context) {
        if self.profile.updates && Instant::now() >= self.search_at {
            self.search_update(ctx, true)
        }
        let state = self.updater.state();
        let (icon, color, text) = match &state {
            State::Found(v) if *v != self.later => {
                (icons::DOWNLOAD, look().gold, tf("Version {} ist da", &[v]))
            }
            State::Loading(p) => {
                let p = p.to_string();
                (
                    icons::DOWNLOAD,
                    look().gold,
                    tf("Update wird geladen: {} %", &[&p]),
                )
            }
            State::Ready => (
                icons::CHECK,
                look().mint,
                t("Update installiert").to_owned(),
            ),
            State::Failed(e) if *e != self.later => {
                (icons::CIRCLE_ALERT, look().red, server_text(e))
            }
            _ => return,
        };
        if self.compact || self.dialog != Dialog::None {
            return;
        }
        let width = (ctx.content_rect().width() - 24.).min(560.);
        Area::new(Id::unique("update"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_TOP, vec2(0., 12.))
            .show(ctx, |ui| {
                Frame::new()
                    .fill(look().side)
                    .stroke(Stroke::new(1., color))
                    .corner_radius(round(11))
                    .inner_margin(Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.set_width(width - 28.);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            self.update_buttons(ui, &state);
                            let (r, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 40.),
                                Sense::hover(),
                            );
                            let p = ui.painter();
                            symbol(p, r.left_center() + vec2(9., 0.), icon, 18., color);
                            let at = r.left_center() + vec2(28., 0.);
                            let font = FontId::proportional(14.);
                            line(p, at, r.width() - 28., &text, font, look().text);
                            ui.interact(r, ui.scope_id().with("text"), Sense::hover())
                                .on_hover_text(text);
                        });
                    });
            });
    }
    fn update_buttons(&mut self, ui: &mut Ui, state: &State) {
        let key = match state {
            State::Found(v) => v.clone(),
            State::Failed(e) => e.clone(),
            _ => String::new(),
        };
        if !key.is_empty() && ui.add(icon_btn(icons::X, "Später", Tone::Ghost)).clicked() {
            self.later = key;
        }
        match state {
            State::Found(_) => {
                let b = btn(icons::DOWNLOAD, "Jetzt aktualisieren", Tone::Primary);
                if ui.add(b).clicked() {
                    let ctx = ui.ctx().clone();
                    self.updater.install(move || ctx.request_repaint());
                }
            }
            State::Ready => {
                let b = btn(icons::REFRESH_CW, "Neu starten", Tone::Primary);
                if ui.add(b).clicked() {
                    match self.updater.restart() {
                        Ok(()) => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                        Err(e) => self.say(e.to_string()),
                    }
                }
            }
            State::Failed(_) => {
                let b = btn(icons::EXTERNAL_LINK, "Download-Seite", Tone::Plain);
                if ui.add(b).clicked() {
                    ui.ctx().open_url(OpenUrl::new_tab(update::PAGE));
                }
            }
            _ => (),
        }
    }
    /// Every theme shows itself in its own colours and font.
    fn themes(&mut self, ui: &mut Ui) {
        let mut chosen = None;
        let w = (ui.available_width() - 8.) / 2.;
        for pair in theme::ALL.chunks(2) {
            ui.horizontal(|ui| {
                for t in pair {
                    if theme_card(ui, t, w) {
                        chosen = Some(t.id)
                    }
                }
            });
        }
        if let Some(id) = chosen.filter(|id| *id != look().id) {
            theme::set(id);
            self.profile.theme = id.into();
            style(ui.ctx());
            [self.logo, self.art] = pictures(ui.ctx());
            self.save()
        }
    }
    fn active(&self, id: u8) -> bool {
        self.v
            .speaking
            .get(&id)
            .is_some_and(|t| t.elapsed() < Duration::from_millis(250))
    }
}
fn people(n: usize) -> String {
    // Languages with several plural forms get along with a colon.
    if n == 1 {
        t("1 Person").into()
    } else {
        tf("{} Personen", &[&n.to_string()])
    }
}
/// The built-in rooms have names in every language, own rooms keep theirs.
fn shown_room(id: u8, r: &wyrmchime::server::Room) -> String {
    if id <= 3 || id == LOBBY {
        t(&r.name).to_owned()
    } else {
        r.name.clone()
    }
}
/// System dialogs block, so they get their own thread and the window stays
/// alive. macOS allows them on the main thread only.
fn pick(ctx: Context, dialog: impl FnOnce() -> Picked + Send + 'static) -> Receiver<Picked> {
    let (tx, rx) = crossbeam_channel::bounded(1);
    if cfg!(target_os = "macos") {
        let _ = tx.send(dialog());
    } else {
        std::thread::spawn(move || {
            let _ = tx.send(dialog());
            ctx.request_repaint();
        });
    }
    rx
}
fn invite_dialog() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(t("Einladung auswählen"))
        .add_filter(t("Einladung"), &["wc"])
        .pick_file()
}
impl eframe::App for App {
    /// The window can be transparent for the sake of the overlay, but is not.
    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        look().bg.to_normalized_gamma_f32()
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.normal.store()
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        if !self.compact {
            self.normal.rescue(ui.ctx());
            self.normal.observe(ui.ctx())
        }
        let next = self.session.view.lock().unwrap().clone();
        if let Some(choice) = self.picker.as_ref().map(|rx| rx.try_recv()) {
            match choice {
                Ok(done) => {
                    self.picker = None;
                    match done {
                        Picked::Invite(Some(path)) => {
                            self.profile.file = path.display().to_string();
                            self.toast.clear();
                        }
                        Picked::Invite(None) => (),
                        Picked::Backgrounds(e) => {
                            self.thumb_rx = None;
                            if let Some(e) = e {
                                self.say(server_text(&e))
                            }
                        }
                        Picked::Sounds(e) => {
                            self.sounds = deck::own();
                            if let Some(e) = e {
                                self.say(server_text(&e))
                            }
                        }
                        Picked::Pointer(true) => self.pointers = Default::default(),
                        Picked::Pointer(false) => {
                            self.say(t("Dieses Bild passt nicht als Zeiger.").to_owned())
                        }
                        Picked::Saved(Some(e)) => self.say(tf("Nicht gespeichert: {}", &[&e])),
                        Picked::Saved(None) | Picked::Target(_, None) => (),
                        Picked::Files(f, to)
                            if !f.is_empty() && to != next.destination(self.dm) =>
                        {
                            self.say(t("Empfänger geändert. Versand abgebrochen."));
                        }
                        Picked::Files(f, to) => self.session.act(Action::Files(f, to)),
                        Picked::Target(f, Some(to)) => self.session.act(Action::Save(f, to)),
                    }
                }
                Err(crossbeam_channel::TryRecvError::Disconnected) => self.picker = None,
                Err(_) => (),
            }
        }
        if self.v.room != next.room || self.v.generation != next.generation {
            if !self.v.keeps_draft(&next, self.dm) {
                self.drop_draft();
            }
            self.dm = 0;
            if self.dialog == Dialog::Audio {
                self.profile.settings = self.before_audio.clone();
                self.record_key(false);
                self.session.act(Action::Test(false));
                self.session
                    .act(Action::Apply(self.profile.settings.clone()));
            }
            self.dialog = Dialog::None;
            self.focus = None;
            self.reading = false;
        }
        // Back again: go on typing where it broke off.
        if self.v.lost && next.ready && !next.lost && !self.draft.is_empty() {
            self.focus_chat = true;
        }
        if next.transcript != 1 {
            self.declined = false;
        }
        if next.transcript == 3 {
            self.reading = false;
        }
        if self.v.ready != next.ready {
            self.toast.clear();
            if !next.ready && self.compact {
                self.toggle(ui.ctx());
            }
        }
        if next.notices != self.v.notices && next.notices != 0 {
            if let Some(m) = next.chat.iter().rev().find(|m| m.kind == Kind::System) {
                self.say(server_text(&m.text));
            }
        }
        if self.dm != 0
            && !next.lost
            && self.v.people.get(&self.dm).map(|p| p.uid)
                != next.people.get(&self.dm).map(|p| p.uid)
        {
            self.dm = 0;
            self.drop_draft();
            self.say(t("Die Person hat den Raum verlassen."));
        }
        // Perhaps there is a version by now that fits the server.
        if next.error != self.v.error && next.error.contains("verschiedene Versionen") {
            self.later.clear();
            self.search_update(ui.ctx(), true);
        }
        self.v = next;
        let tell = self.profile.notify && !ui.input(|i| i.focused);
        if tell != self.telling {
            self.telling = tell;
            self.session.act(Action::Tell(tell));
        }
        let preview = self.dialog == Dialog::Camera
            || self.dialog == Dialog::Share && self.profile.video.overlay.on;
        if preview != self.previewing {
            self.previewing = preview;
            self.session.act(Action::Preview(preview));
        }
        if self.theater && (!self.has_stage() || ui.input(|i| i.key_pressed(Key::Escape))) {
            self.theater = false;
        }
        if ui.input(|i| i.key_pressed(Key::F11)) {
            let on = ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
            ui.ctx().send_viewport_cmd(ViewportCommand::Fullscreen(!on));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(
            if ui.input(|i| i.viewport().minimized == Some(true)) && self.profile.overlay == 0 {
                250
            } else if self.dialog == Dialog::Audio
                || self.has_stage()
                || self.dialog == Dialog::Camera
                || self.dialog == Dialog::Share
                || self.dialog == Dialog::Film
            {
                32
            } else if !ui.input(|i| i.focused) && !self.compact && self.profile.overlay == 0 {
                180
            } else if self.v.ready {
                60
            } else {
                100
            },
        ));
        if self.v.lost {
            // Nothing would arrive.
            ui.disable();
        }
        if !self.v.ready {
            self.login(ui)
        } else if self.compact {
            self.mini(ui)
        } else {
            self.meeting(ui)
        }
        if self.dialog != Dialog::Audio && self.calibration.active() {
            self.calibration = Default::default();
            self.session.act(Action::Test(false));
        }
        self.dialogs(ui);
        self.updates(ui.ctx());
        self.lost(ui.ctx());
        self.overlay(ui.ctx());
        if !self.profile.plain_pointer {
            self.pointers.apply(ui.ctx());
        }
    }
}
