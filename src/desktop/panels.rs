use super::*;
use wyrmchime::audio::{deck, Settings};
use wyrmchime::server::{
    room_lock, Guest, Room, ACTIONS, AGREES, CAMERA, LOBBY, NO_COUNCIL, NO_GAME, NO_VIDEO, ROLES,
    SCRIBES, SILENT,
};
use wyrmchime_e2e::Trust;

const DEFAULT: &str = "Systemstandard";
const DOCK: f32 = 72.;
const SIDEBAR: f32 = 272.;

pub fn device(ui: &mut Ui, name: &str, items: &[String], chosen: &mut String, fallback: &str) {
    hint(ui, name);
    let current = if chosen.is_empty() {
        t(fallback).to_owned()
    } else {
        chosen.clone()
    };
    choice(ui, name, &current, |ui| {
        ui.selectable_value(chosen, String::new(), t(fallback));
        for x in items {
            ui.selectable_value(chosen, x.clone(), x);
        }
    });
}
fn room_icon(id: u8) -> &'static str {
    match id {
        1 => icons::BEER,
        2 => icons::SWORDS,
        3 => icons::LANDMARK,
        LOBBY => icons::MESSAGE_CIRCLE,
        _ => icons::DOOR_OPEN,
    }
}
fn role_icon(rank: i32) -> Option<(&'static str, Color32)> {
    match rank {
        4 => Some((icons::CROWN, look().gold)),
        3 => Some((icons::SHIELD_CHECK, look().gold)),
        2 => Some((icons::SHIELD, look().mint)),
        _ => None,
    }
}
/// Someone in another room: name and role are known, nothing else.
pub fn seen(g: &Guest) -> Person {
    Person {
        uid: g.uid,
        rights: g.rights,
        name: g.name.clone(),
        ..Default::default()
    }
}
/// A name on its way to another room.
struct Dragged {
    id: u8,
    from: u8,
    person: Person,
}
fn may_enter(p: &Person, id: u8, r: &Room) -> bool {
    p.rank() >= r.rank && p.rights & room_lock(id) == 0
}
fn manages(me: &Person, p: &Person) -> bool {
    me.rank() >= 2 && me.rank() > p.rank()
}
impl App {
    pub fn meeting(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        self.panels(ui);
        // Last, so no panel cuts the ornaments in half.
        let p = ui.ctx().layer_painter(ui.layer_id());
        let y = full.bottom() - DOCK;
        if full.width() >= ONE_COLUMN {
            let x = full.left() + SIDEBAR;
            look().seam(&p, pos2(x, full.top()), pos2(x, y));
        }
        look().seam(&p, pos2(full.left(), y), pos2(full.right(), y));
    }
    fn panels(&mut self, ui: &mut Ui) {
        let narrow = ui.available_width() < ONE_COLUMN;
        Panel::bottom("dock")
            .exact_size(DOCK)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(look().side)
                    .inner_margin(Margin::symmetric(16, 15)),
            )
            .show(ui, |ui| {
                look().backdrop(ui.painter(), ui.max_rect().expand2(vec2(16., 15.)));
                if narrow {
                    self.small_dock(ui)
                } else {
                    self.dock(ui)
                }
            });
        if narrow {
            self.top_bar(ui);
            if self.show_rooms {
                CentralPanel::default()
                    .frame(Frame::new().fill(look().side).inner_margin(16))
                    .show(ui, |ui| {
                        look().backdrop(ui.painter(), ui.max_rect().expand(16.));
                        self.places(ui)
                    });
                return;
            }
        } else {
            Panel::left("rooms")
                .exact_size(SIDEBAR)
                .resizable(false)
                .frame(Frame::new().fill(look().side).inner_margin(16))
                .show(ui, |ui| {
                    look().backdrop(ui.painter(), ui.max_rect().expand(16.));
                    self.sidebar(ui);
                });
        }
        CentralPanel::default()
            .frame(Frame::new().fill(look().bg))
            .show(ui, |ui| {
                look().grain(ui.painter(), ui.max_rect());
                if self.has_stage() {
                    self.stage_panel(ui);
                    if self.theater {
                        return;
                    }
                } else if !narrow {
                    self.banner(ui);
                }
                if self.reading {
                    CentralPanel::default()
                        .frame(Frame::new().inner_margin(Margin::symmetric(20, 12)))
                        .show(ui, |ui| {
                            self.share_card(ui);
                            self.transcript_banner(ui);
                            self.chat_or_transcript(ui, narrow);
                            self.transcript(ui);
                        });
                    return;
                }
                Panel::bottom("composer")
                    .resizable(false)
                    .show_separator_line(false)
                    .frame(Frame::new().inner_margin(Margin {
                        left: 20,
                        right: 20,
                        top: 8,
                        bottom: 16,
                    }))
                    .show(ui, |ui| self.composer(ui));
                CentralPanel::default()
                    .frame(Frame::new().inner_margin(Margin::symmetric(20, 12)))
                    .show(ui, |ui| {
                        self.share_card(ui);
                        self.transcript_banner(ui);
                        self.chat_or_transcript(ui, narrow);
                        self.chat(ui);
                    });
            });
    }
    /// Only if this server offers a transcript.
    fn chat_or_transcript(&mut self, ui: &mut Ui, narrow: bool) {
        if narrow || self.v.transcript == 3 {
            return;
        }
        let now = Some(self.reading as usize);
        ui.allocate_ui(vec2(300., 38.), |ui| {
            ui.set_max_width(300.);
            if let Some(i) = segments(ui, &["Chat", "Mitschrift"], now) {
                self.reading = i == 1
            }
        });
    }
    fn dock(&mut self, ui: &mut Ui) {
        let wide = ui.available_width() > 1080.;
        let me = self.me();
        ui.horizontal(|ui| {
            // Lines up with the sidebar above it.
            let (r, resp) =
                ui.allocate_exact_size(vec2(if wide { 240. } else { 176. }, 42.), Sense::click());
            let p = ui.painter();
            let live = self.active(self.v.me);
            avatar(
                p,
                r.left_center() + vec2(20., 0.),
                18.,
                &me.name,
                me.uid,
                live,
            );
            let left = r.left_top() + vec2(50., 0.);
            line(
                p,
                left + vec2(0., 10.),
                r.width() - 56.,
                &me.name,
                bold(14.5),
                look().text,
            );
            let (state, color) = if self.v.away {
                (t("Abwesend"), look().gold)
            } else if !self.in_call() {
                (t("Nicht im Gespräch"), look().dim)
            } else if live {
                (t("Du sprichst"), look().mint)
            } else if self.v.muted {
                (t("Mikrofon aus"), look().dim)
            } else if self.profile.settings.ptt {
                (t("Push-to-Talk bereit"), look().dim)
            } else {
                (t("Mikrofon bereit"), look().dim)
            };
            line(
                p,
                left + vec2(0., 27.),
                r.width() - 56.,
                state,
                FontId::proportional(12.),
                color,
            );
            let bar = Rect::from_min_size(left + vec2(0., 38.), vec2(r.width() - 70., 4.));
            ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
                meter(ui, self.v.level, 4.)
            });
            if resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(t("Deine Rolle und Rechte"))
                .clicked()
            {
                self.show(Dialog::Person(self.v.me))
            }
            ui.add_space(8.);
            self.voice_buttons(ui, wide, wide);
            self.camera_button(ui);
            self.status_buttons(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.leave_button(ui, wide);
                if ui
                    .add(icon_btn(
                        icons::PICTURE_IN_PICTURE_2,
                        "Kompaktes Fenster",
                        Tone::Ghost,
                    ))
                    .clicked()
                {
                    self.toggle(ui.ctx())
                }
                if ui
                    .add(icon_btn(icons::SHIELD, "Rechte und Räume", Tone::Ghost))
                    .clicked()
                {
                    self.show(Dialog::Admin)
                }
                if ui
                    .add(icon_btn(icons::SETTINGS_2, "Einstellungen", Tone::Ghost))
                    .clicked()
                {
                    self.show(Dialog::Audio)
                }
            });
        });
    }
    /// Away and screen sharing.
    fn status_buttons(&mut self, ui: &mut Ui) {
        let (icon, label, tone) = if self.v.away {
            (icons::COFFEE, "Wieder da", Tone::On)
        } else {
            (icons::COFFEE, "Abwesend melden", Tone::Plain)
        };
        if ui.add(icon_btn(icon, label, tone)).clicked() {
            self.session.act(Action::Away)
        }
        if !self.in_call() {
            return;
        }
        let tone = if self.session.deck.active() {
            Tone::On
        } else {
            Tone::Plain
        };
        let sounds = icon_btn(icons::MUSIC, "Klänge und Musik", tone);
        if ui.add(sounds).clicked() {
            self.sounds = deck::own();
            self.show(Dialog::Sounds)
        }
        if self.v.source == self.v.me {
            if ui
                .add(icon_btn(icons::MONITOR_OFF, "Freigabe beenden", Tone::On))
                .clicked()
            {
                self.session.act(Action::Share(false))
            }
        } else {
            let busy = self.v.source != 0;
            if ui
                .add_enabled(
                    !busy,
                    icon_btn(icons::MONITOR_UP, "Bildschirm teilen", Tone::Plain),
                )
                .on_disabled_hover_text(t("In diesem Raum läuft bereits eine Freigabe."))
                .clicked()
            {
                self.show(Dialog::Share)
            }
        }
    }
    fn small_dock(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            self.voice_buttons(ui, false, false);
            self.camera_button(ui);
            // In the smallest window push-to-talk needs the room.
            if ui.available_width() > 140. {
                self.status_buttons(ui);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.leave_button(ui, false)
            });
        });
    }
    fn top_bar(&mut self, ui: &mut Ui) {
        Panel::top("top")
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(look().side)
                    .inner_margin(Margin::symmetric(16, 12)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.image((self.logo.id(), vec2(40., 40.)));
                    let w = ui.available_width() - 144.;
                    let (r, _) = ui.allocate_exact_size(vec2(w, 40.), Sense::hover());
                    let p = ui.painter();
                    line(
                        p,
                        r.left_top() + vec2(0., 12.),
                        w,
                        &self.room_name(),
                        bold(18.),
                        look().text,
                    );
                    line(
                        p,
                        r.left_top() + vec2(0., 32.),
                        w,
                        &format!("{} · {} ms", self.profile.server, self.v.rtt),
                        FontId::proportional(12.),
                        look().dim,
                    );
                    if ui
                        .add(icon_btn(
                            icons::PICTURE_IN_PICTURE_2,
                            "Kompaktes Fenster",
                            Tone::Ghost,
                        ))
                        .clicked()
                    {
                        self.toggle(ui.ctx())
                    }
                    if ui
                        .add(icon_btn(icons::SETTINGS_2, "Einstellungen", Tone::Ghost))
                        .clicked()
                    {
                        self.show(Dialog::Audio)
                    }
                    if ui
                        .add(icon_btn(icons::SHIELD, "Rechte und Räume", Tone::Ghost))
                        .clicked()
                    {
                        self.show(Dialog::Admin)
                    }
                });
                ui.add_space(2.);
                let who = format!(
                    "{} · {}",
                    t("Leute"),
                    self.v.rooms.values().map(|r| r.people.len()).sum::<usize>()
                );
                let mut tabs = vec!["Chat", who.as_str()];
                if self.v.transcript != 3 {
                    tabs.push("Mitschrift")
                }
                let now = if self.show_rooms {
                    1
                } else {
                    2 * self.reading as usize
                };
                if let Some(i) = segments(ui, &tabs, Some(now)) {
                    self.show_rooms = i == 1;
                    self.reading = i == 2;
                }
            });
    }
    fn sidebar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.image((self.logo.id(), vec2(42., 42.)));
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.), Sense::hover());
            line(
                ui.painter(),
                r.left_top() + vec2(2., 13.),
                r.width(),
                "Wyrmchime",
                bold(19.),
                look().text,
            );
            line(
                ui.painter(),
                r.left_top() + vec2(2., 33.),
                r.width(),
                &self.profile.server,
                FontId::proportional(12.),
                look().dim,
            );
        });
        ui.add_space(10.);
        self.places(ui);
    }
    /// All rooms and who is in them.
    fn places(&mut self, ui: &mut Ui) {
        ScrollArea::vertical()
            .id_salt("left")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                let me = self.me();
                let rooms = self.v.rooms.clone();
                if let Some(r) = rooms.get(&LOBBY) {
                    self.place(ui, LOBBY, r, &me)
                }
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    eyebrow(ui, "SPRACHRÄUME");
                    if me.rank() >= 3 {
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::hover());
                        let at = Rect::from_center_size(
                            rect.right_center() - vec2(17., 0.),
                            vec2(28., 28.),
                        );
                        if small_btn(ui, at, icons::PLUS, "Neuer Raum", look().gold) {
                            self.show(Dialog::NewRoom)
                        }
                    }
                });
                for (&id, r) in rooms.range(..LOBBY) {
                    self.place(ui, id, r, &me)
                }
                self.carried(ui.ctx());
            });
    }
    /// One room with its people. Names can be dropped anywhere on it.
    fn place(&mut self, ui: &mut Ui, id: u8, r: &Room, me: &Person) {
        let top = ui.cursor().min;
        let width = ui.available_width();
        self.room_row(ui, id, r, me);
        for g in &r.people {
            let near = self.v.people.get(&g.id).filter(|_| id == self.v.room);
            let p = near.cloned().unwrap_or_else(|| seen(g));
            let own = g.id == self.v.me;
            let resp = self.person_row(ui, g.id, &p, Some(own || manages(me, &p)));
            if own || manages(me, &p) {
                resp.dnd_set_drag_payload(Dragged {
                    id: g.id,
                    from: id,
                    person: p.clone(),
                });
            }
            if resp.clicked() {
                self.show(Dialog::Person(g.id))
            }
            resp.context_menu(|ui| {
                ui.set_width(330.);
                ui.spacing_mut().item_spacing.y = 1.;
                let max = ui.ctx().content_rect().height() - 40.;
                ScrollArea::vertical()
                    .max_height(max)
                    .min_scrolled_height(max)
                    .show(ui, |ui| self.person_menu(ui, g.id, id, &p, me));
            });
        }
        let area = Rect::from_min_max(top, pos2(top.x + width, ui.min_rect().bottom()));
        let zone = ui.interact(area, ui.scope_id().with(("place", id)), Sense::hover());
        if let Some(d) = zone.dnd_hover_payload::<Dragged>() {
            if d.from != id {
                let color = if may_enter(&d.person, id, r) {
                    look().mint
                } else {
                    look().red
                };
                ui.painter().rect_stroke(
                    area,
                    round(9),
                    Stroke::new(1.5, color),
                    StrokeKind::Inside,
                );
            }
        }
        if let Some(d) = zone.dnd_release_payload::<Dragged>() {
            if d.from != id {
                self.relocate(d.id, d.person.uid, id)
            }
        }
    }
    fn relocate(&mut self, who: u8, uid: i64, room: u8) {
        if who == self.v.me {
            let m = [&[3, room][..], self.profile.name.as_bytes()].concat();
            self.session.act(Action::Send(m))
        } else {
            self.send(7, &format!("raum{room} {uid}"))
        }
    }
    /// The name under the pointer while it is being dragged.
    fn carried(&self, ctx: &Context) {
        let Some(d) = DragAndDrop::payload::<Dragged>(ctx) else {
            return;
        };
        let Some(at) = ctx.pointer_interact_pos() else {
            return;
        };
        ctx.set_cursor_icon(CursorIcon::Grabbing);
        let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("carried")));
        let r = Rect::from_min_size(at + vec2(10., 6.), vec2(180., 34.));
        p.rect(
            r,
            round(10),
            look().tile,
            Stroke::new(1., look().mint),
            StrokeKind::Inside,
        );
        let left = r.left_center();
        avatar(
            &p,
            left + vec2(19., 0.),
            11.,
            &d.person.name,
            d.person.uid,
            false,
        );
        line(
            &p,
            left + vec2(38., 0.),
            132.,
            &d.person.name,
            bold(13.5),
            look().text,
        );
    }
    fn person_menu(&mut self, ui: &mut Ui, id: u8, room: u8, p: &Person, me: &Person) {
        let own = id == self.v.me;
        let label = if own {
            "Deine Rolle und Rechte"
        } else {
            "Profil öffnen"
        };
        if entry(ui, icons::USER, label, look().text) {
            self.show(Dialog::Person(id))
        }
        if !own
            && room == self.v.room
            && entry(ui, icons::MESSAGE_CIRCLE, "Private Nachricht", look().text)
        {
            self.target_chat(id);
            self.show_rooms = false;
            self.focus_chat = true;
        }
        let allowed = manages(me, p);
        if allowed {
            for (bit, icon, lock, free) in [
                (
                    MUTE,
                    icons::MIC_OFF,
                    ("Mikrofon sperren", "stumm"),
                    ("Mikrofon freigeben", "sprechen"),
                ),
                (
                    SILENT,
                    icons::BAN,
                    ("Chat sperren", "chatstop"),
                    ("Chat freigeben", "chat"),
                ),
                (
                    NO_VIDEO,
                    icons::VIDEO_OFF,
                    ("Video sperren", "videostop"),
                    ("Video freigeben", "video"),
                ),
                (
                    SCRIBES,
                    icons::CAPTIONS,
                    ("Mitschrift erlauben", "schreiber"),
                    ("Mitschrift verbieten", "keinschreiber"),
                ),
            ] {
                // Admins may always write, and only they can hand it out.
                if bit == SCRIBES && (me.rank() < 3 || p.rank() >= 3) {
                    continue;
                }
                let (label, op) = if p.rights & bit != 0 { free } else { lock };
                if entry(ui, icon, label, look().text) {
                    self.send(7, &format!("{op} {}", p.uid))
                }
            }
            if entry(ui, icons::LOG_OUT, "Vom Server trennen", look().red) {
                self.send(7, &format!("kick {}", p.uid))
            }
        }
        if allowed && me.rank() >= 3 {
            if entry(ui, icons::BAN, "Identität sperren", look().red) {
                self.show(Dialog::Ban(id))
            }
            ui.add_space(6.);
            hint(ui, "Rolle");
            let now = p.rank() as usize;
            let roles = &ROLES[..me.rank().min(4) as usize];
            if let Some(i) = segments(ui, roles, Some(now)).filter(|i| *i != now) {
                let role = ["gast", "mitglied", "moderator", "admin"][i];
                self.send(7, &format!("{role} {}", p.uid));
                ui.close()
            }
        }
        if allowed || own {
            ui.add_space(6.);
            hint(ui, "Verschieben nach");
            let rooms = self.v.rooms.clone();
            for (&to, r) in rooms.range(LOBBY..).chain(rooms.range(..LOBBY)) {
                if to != room
                    && may_enter(p, to, r)
                    && entry(ui, room_icon(to), &shown_room(to, r), look().text)
                {
                    self.relocate(id, p.uid, to)
                }
            }
        }
    }
    fn room_row(&mut self, ui: &mut Ui, id: u8, r: &Room, me: &Person) {
        let selected = id == self.v.room;
        let allowed = may_enter(me, id, r);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.), Sense::click());
        resp.widget_info(|| WidgetInfo::selected(Role::Button, allowed, selected, &r.name));
        let inside = ui.rect_contains_pointer(rect);
        let p = ui.painter();
        if selected || inside || resp.has_focus() {
            let fill = if selected {
                look().gold.gamma_multiply(0.14)
            } else {
                look().tile
            };
            p.rect_filled(rect, round(9), fill);
        }
        let fg = if selected {
            look().gold
        } else if allowed {
            look().text
        } else {
            look().dim.gamma_multiply(0.7)
        };
        let mid = rect.center().y;
        let faded = if selected {
            look().gold
        } else {
            fg.gamma_multiply(0.8)
        };
        symbol(p, pos2(rect.left() + 20., mid), room_icon(id), 18., faded);
        line(
            p,
            pos2(rect.left() + 40., mid),
            rect.width() - 96.,
            &shown_room(id, r),
            if selected {
                bold(14.5)
            } else {
                FontId::proportional(14.5)
            },
            fg,
        );
        let deletes = me.rank() >= 3 && id != LOBBY;
        if deletes && inside && !DragAndDrop::has_any_payload(ui.ctx()) {
            let at = Rect::from_center_size(pos2(rect.right() - 20., mid), vec2(30., 30.));
            if small_btn(ui, at, icons::TRASH_2, "Raum löschen", look().red) {
                self.show(Dialog::DropRoom(id))
            }
        } else if !allowed {
            symbol(
                p,
                pos2(rect.right() - 18., mid),
                icons::LOCK,
                14.,
                look().dim,
            );
        } else if !r.people.is_empty() {
            let color = if selected { look().gold } else { look().dim };
            symbol(
                p,
                pos2(rect.right() - 34., mid),
                icons::USERS,
                13.,
                look().dim,
            );
            p.text(
                pos2(rect.right() - 12., mid),
                Align2::RIGHT_CENTER,
                r.people.len(),
                bold(12.5),
                color,
            );
        }
        resp.context_menu(|ui| {
            ui.set_width(200.);
            ui.spacing_mut().item_spacing.y = 1.;
            if selected {
                hint(ui, "Du bist in diesem Raum.");
            } else if !allowed {
                hint(ui, "Dieser Raum ist für dich gesperrt.");
            } else if entry(ui, icons::LOG_IN, "Beitreten", look().text) {
                self.relocate(self.v.me, me.uid, id)
            }
            if me.rank() >= 3 && entry(ui, icons::PLUS, "Neuer Raum", look().text) {
                self.show(Dialog::NewRoom)
            }
            if deletes && entry(ui, icons::TRASH_2, "Raum löschen", look().red) {
                self.show(Dialog::DropRoom(id))
            }
        });
        let role = ROLES.get(r.rank as usize).copied().unwrap_or("?");
        let tip = if me.rights & room_lock(id) != 0 {
            t("Dieser Raum ist für dich gesperrt.").to_owned()
        } else if r.rank > 0 {
            tf("Zutritt ab {}", &[t(role)])
        } else {
            t("Offen für alle").to_owned()
        };
        let resp = resp.on_hover_text(tip);
        if allowed && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !selected {
            self.relocate(self.v.me, me.uid, id)
        }
    }
    /// `drag` is None in the compact window, where names are only shown.
    pub fn person_row(&self, ui: &mut Ui, id: u8, p: &Person, drag: Option<bool>) -> Response {
        let live = self.active(id);
        let small = drag.is_none();
        let indent = if small { 0. } else { 22. };
        let h = if small { 32. } else { 34. };
        let (rect, resp) = ui.allocate_exact_size(
            vec2(ui.available_width(), h),
            match drag {
                None => Sense::hover(),
                Some(false) => Sense::click(),
                Some(true) => Sense::click_and_drag(),
            },
        );
        let rect = rect.with_min_x(rect.left() + indent);
        if !small {
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &p.name));
        }
        let paint = ui.painter();
        if !small && (resp.hovered() || resp.has_focus()) {
            paint.rect_filled(rect, round(9), look().tile);
        }
        let radius = 11.;
        let mid = rect.center().y;
        let at = pos2(rect.left() + radius + 5., mid);
        avatar(paint, at, radius, &p.name, p.uid, live);
        // Status symbols from the right, so the name gets what is left.
        // Ends where the numbers of the rooms end.
        let mut x = rect.right() - 19.;
        let who = self.v.who.get(&p.uid).filter(|_| id != self.v.me);
        let trust = who.map(|w| w.trust);
        let gone = p.state & 4 != 0;
        for (show, icon, color) in [
            (
                self.in_call() && p.state & 2 != 0,
                icons::HEADPHONE_OFF,
                look().red,
            ),
            (
                trust == Some(Trust::Changed),
                icons::CIRCLE_ALERT,
                look().red,
            ),
            (
                trust == Some(Trust::Checked),
                icons::SHIELD_CHECK,
                look().mint,
            ),
            (p.rights & MUTE != 0, icons::BAN, look().red),
            (
                self.in_call() && p.state & 1 != 0 && p.rights & MUTE == 0,
                icons::MIC_OFF,
                look().dim,
            ),
            (gone, icons::COFFEE, look().gold),
            (self.v.source == id, icons::MONITOR_UP, look().mint),
            (p.state & CAMERA != 0, icons::VIDEO, look().mint),
            (
                self.v.transcript == 1 && p.state & AGREES != 0,
                icons::CAPTIONS,
                look().gold,
            ),
        ] {
            if show {
                symbol(paint, pos2(x, mid), icon, 15., color);
                x -= 21.;
            }
        }
        let left = at.x + radius + 10.;
        let role = role_icon(p.rank());
        let room = x - left + 6. - if role.is_some() { 22. } else { 0. };
        let y = mid;
        let color = if live {
            look().mint
        } else if gone {
            look().dim
        } else {
            look().text
        };
        let used = line(
            paint,
            pos2(left, y),
            room,
            &if id == self.v.me {
                format!("{} ({})", p.name, t("Du"))
            } else if who.is_some_and(|w| w.trust != Trust::Outside && !w.app) {
                format!("{} · Browser", p.name)
            } else {
                p.name.clone()
            },
            bold(13.5),
            color,
        );
        if let Some((icon, c)) = role {
            symbol(paint, pos2(left + used + 13., y), icon, 13., c);
        }
        if small {
            return resp;
        }
        resp.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!(
                "{} · {} #{}{}",
                t(p.role()),
                t("Nutzer"),
                p.uid,
                if drag == Some(true) {
                    format!("\n{}", t("Zum Verschieben auf einen Raum ziehen"))
                } else {
                    String::new()
                }
            ))
    }
    fn banner(&mut self, ui: &mut Ui) {
        let h = 148.;
        let spacing = std::mem::take(&mut ui.spacing_mut().item_spacing.y);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        ui.spacing_mut().item_spacing.y = spacing;
        cover(ui, &self.art, rect, vec2(0.5, 0.15));
        shade(ui, rect, look().bg.gamma_multiply(0.16), look().bg);
        let p = ui.painter();
        let base = rect.left_bottom() + vec2(22., 0.);
        line(
            p,
            base - vec2(0., 42.),
            rect.width() - 190.,
            &self.room_name(),
            bold(28.),
            look().text,
        );
        p.text(
            base - vec2(-1., 13.),
            Align2::LEFT_CENTER,
            tf("{} im Raum", &[&people(self.v.people.len())]),
            FontId::proportional(13.),
            look().text.gamma_multiply(0.8),
        );
        // Connection quality
        let (color, word) = if self.v.loss >= 4 || self.v.rtt > 180 {
            (look().red, "Schlechte Verbindung")
        } else if self.v.loss > 0 || self.v.rtt > 100 {
            (look().gold, "Mittlere Verbindung")
        } else {
            (look().mint, "Gute Verbindung")
        };
        let text = p.layout_no_wrap(format!("{} ms", self.v.rtt), bold(12.5), color);
        let w = text.size().x + 42.;
        let pill = Rect::from_min_size(rect.right_top() + vec2(-w - 16., 16.), vec2(w, 28.));
        p.rect_filled(pill, round(14), look().bg.gamma_multiply(0.84));
        symbol(
            p,
            pill.left_center() + vec2(17., -1.),
            icons::SIGNAL,
            15.,
            color,
        );
        p.galley(
            pos2(pill.left() + 30., pill.center().y - text.size().y / 2.),
            text,
            color,
        );
        ui.interact(pill, Id::unique("quality"), Sense::hover())
            .on_hover_text(format!(
                "{}\n{}\n{}\n{}\n{}",
                t(word),
                tf(
                    "Laufzeit {} ms · Verlust {} %",
                    &[&self.v.rtt.to_string(), &self.v.loss.to_string()]
                ),
                tf(
                    "Sprache bis {} kbit/s",
                    &[&(self.v.rate / 1000).to_string()]
                ),
                tf(
                    "Video gesendet: {} kbit/s",
                    &[&(self.v.video_rate / 1000).to_string()]
                ),
                t(if self.v.sealed {
                    "Ende-zu-Ende verschlüsselt"
                } else {
                    "Schlüssel werden ausgetauscht …"
                })
            ));
    }
    fn share_card(&mut self, ui: &mut Ui) {
        if !self.v.audio_error.is_empty() {
            callout(
                ui,
                icons::CIRCLE_ALERT,
                look().red,
                &server_text(&self.v.audio_error),
            );
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(btn(icons::REFRESH_CW, "Erneut versuchen", Tone::On))
                    .clicked()
                {
                    self.session.act(Action::RetryAudio);
                }
                if ui
                    .add(btn(icons::SETTINGS_2, "Einstellungen", Tone::Plain))
                    .clicked()
                {
                    self.show(Dialog::Audio)
                }
            });
        }
        if self.v.whisper != 0 {
            let name = self.v.display(self.v.whisper);
            let text = tf("Du flüsterst mit {}. Nur ihr beide hört es.", &[&name]);
            callout(ui, icons::EAR, look().gold, &text);
            let end = btn(icons::X, "Nicht mehr flüstern", Tone::Plain);
            if ui.add(end).clicked() {
                self.session.act(Action::Whisper(0))
            }
        }
        if self.v.source == 0 {
            return;
        }
        let mine = self.v.source == self.v.me;
        let tight = ui.available_width() < 480.;
        let button = if tight { icon_btn } else { btn };
        Frame::new()
            .fill(look().side)
            .stroke(Stroke::new(1., look().edge))
            .corner_radius(round(11))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(
                        vec2(ui.available_width() - if tight { 104. } else { 290. }, 40.),
                        Sense::hover(),
                    );
                    let p = ui.painter();
                    symbol(
                        p,
                        r.left_center() + vec2(11., 0.),
                        icons::MONITOR,
                        20.,
                        look().mint,
                    );
                    let text = if mine {
                        t("Du teilst deinen Bildschirm").to_owned()
                    } else {
                        tf("{} teilt den Bildschirm", &[&self.v.display(self.v.source)])
                    };
                    let left = r.left_center() + vec2(34., 0.);
                    line(
                        p,
                        left - vec2(0., 9.),
                        r.width() - 34.,
                        &text,
                        bold(14.),
                        look().text,
                    );
                    let n = self.v.viewers;
                    line(
                        p,
                        left + vec2(0., 10.),
                        r.width() - 34.,
                        &match n {
                            0 => t("Noch niemand schaut zu").to_owned(),
                            _ => tf("Zuschauer: {}", &[&n.to_string()]),
                        },
                        FontId::proportional(12.),
                        look().dim,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if mine {
                            if ui
                                .add(button(
                                    icons::MONITOR_OFF,
                                    "Freigabe beenden",
                                    Tone::Primary,
                                ))
                                .clicked()
                            {
                                self.session.act(Action::Share(false))
                            }
                            if ui
                                .add(icon_btn(
                                    icons::PICTURE_IN_PICTURE_2,
                                    "Mich einblenden",
                                    if self.profile.video.overlay.on {
                                        Tone::On
                                    } else {
                                        Tone::Plain
                                    },
                                ))
                                .clicked()
                            {
                                self.show(Dialog::Camera);
                                self.tab = 2;
                            }
                            return;
                        }
                        let b = if self.v.watching {
                            button(icons::EYE_OFF, "Ausblenden", Tone::Plain)
                        } else {
                            button(icons::EYE, "Zuschauen", Tone::Primary)
                        };
                        if ui.add(b).clicked() {
                            self.session.act(Action::Watch(!self.v.watching))
                        }
                    });
                });
            });
        ui.add_space(4.);
    }
    fn chat(&mut self, ui: &mut Ui) {
        if self.v.chat.is_empty() {
            let h = ui.available_height();
            ui.vertical_centered(|ui| {
                ui.add_space((h * 0.5 - 62.).max(4.));
                let (r, _) = ui.allocate_exact_size(vec2(52., 52.), Sense::hover());
                ui.painter().circle_filled(r.center(), 26., look().side);
                symbol(
                    ui.painter(),
                    r.center(),
                    icons::MESSAGE_CIRCLE,
                    24.,
                    look().gold,
                );
                ui.label(title("Willkommen in der Runde", 19.));
                hint(
                    ui,
                    if self.in_call() {
                        "Für eine private Nachricht einen Namen auswählen."
                    } else {
                        "Hier wird nur geschrieben. Zum Reden wähle einen Sprachraum."
                    },
                );
            });
            return;
        }
        ScrollArea::vertical()
            .id_salt("chat")
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                if self.v.locked > 0 {
                    let n = self.v.locked.to_string();
                    let text = tf("{} ältere Nachrichten sind verschlüsselt und auf diesem Gerät nicht lesbar.", &[&n]);
                    hint(ui, &text);
                }
                let mut before: Option<&session::Message> = None;
                let chat = std::mem::take(&mut self.v.chat);
                for m in &chat {
                    let same = before
                        .is_some_and(|b| b.kind == m.kind && b.uid == m.uid && b.day() == m.day());
                    let drawn = ui.scope(|ui| {
                        message(ui, m, !same, &mut |ui| {
                            if let Some(f) = &m.file {
                                self.attachment(ui, f)
                            }
                            if let Some(c) = &m.card {
                                self.card(ui, c)
                            }
                            self.reactions(ui, m)
                        })
                    });
                    if m.id != 0 {
                        self.react_button(ui, m.id, drawn.response.rect)
                    }
                    before = Some(m);
                }
                self.v.chat = chat;
            });
    }
    /// Dice by click. By hand it is `/w 2w20+5`.
    fn dice_menu(&mut self, ui: &mut Ui) {
        let b = ui.add(icon_btn(icons::DICES, "Würfeln", Tone::Plain));
        Popup::from_toggle_button_response(&b)
            .align(RectAlign::TOP_START)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(250.);
                let row = vec2(ui.available_width(), 38.);
                ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
                    ui.label(t("Anzahl"));
                    ui.add(DragValue::new(&mut self.dice.0).range(1..=20));
                    ui.add_space(10.);
                    ui.label(t("Bonus"));
                    ui.add(DragValue::new(&mut self.dice.1).range(-50..=50));
                });
                ui.add_space(4.);
                let mut rolled = false;
                for row in [&[4, 6, 8, 10][..], &[12, 20, 100]] {
                    let gaps = 8. * (row.len() - 1) as f32;
                    let w = (ui.available_width() - gaps) / row.len() as f32;
                    ui.horizontal(|ui| {
                        for sides in row {
                            let label = format!("W{sides}");
                            let tone = if *sides == 20 {
                                Tone::Primary
                            } else {
                                Tone::Plain
                            };
                            if !ui.add(btn("", &label, tone).width(w)).clicked() {
                                continue;
                            }
                            let (n, bonus) = self.dice;
                            let text = match bonus {
                                0 => format!("/w {n}w{sides}"),
                                _ => format!("/w {n}w{sides}{bonus:+}"),
                            };
                            let mut msg = match self.dm {
                                0 => vec![4],
                                to => vec![15, to],
                            };
                            msg.extend(text.as_bytes());
                            self.send_chat(msg);
                            rolled = true;
                        }
                    });
                }
                hint(
                    ui,
                    "Oder schreib /w 2w20h1+5: zwei Würfel, der höhere zählt.",
                );
                if rolled {
                    ui.close()
                }
            });
    }
    fn sounds_dialog(&mut self, ctx: &Context) {
        let max = (ctx.content_rect().height() - 330.).max(110.);
        let deck = self.session.deck.clone();
        let (close, ()) = modal(ctx, icons::MUSIC, "Klänge und Musik", 420., |ui| {
            hint(
                ui,
                "Alle im Raum hören es über deine Stimme, auch wenn dein Mikrofon aus ist.",
            );
            if self.me().rights & MUTE != 0 {
                hint(ui, "Ein Moderator hat dein Mikrofon gesperrt.");
            }
            let mut v = deck.volume();
            let shown = format!("{:.0} %", v * 100.);
            if slide(ui, "Lautstärke", shown, Slider::new(&mut v, 0.0..=1.0)).changed() {
                deck.set_volume(v)
            }
            switch(ui, &mut self.again, "Wiederholen");
            ui.add_space(4.);
            let now = deck.names();
            let mut gone = None;
            ScrollArea::vertical()
                .max_height(max)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if self.sounds.is_empty() {
                        hint(
                            ui,
                            "Noch keine Klänge. Füge MP3, OGG, FLAC, WAV oder M4A hinzu.",
                        );
                    }
                    for name in &self.sounds {
                        let on = now.contains(name);
                        ui.horizontal(|ui| {
                            let (icon, label, tone) = if on {
                                (icons::SQUARE, "Stoppen", Tone::On)
                            } else {
                                (icons::PLAY, "Abspielen", Tone::Plain)
                            };
                            if ui.add(icon_btn(icon, label, tone)).clicked() {
                                if on {
                                    deck.stop(name)
                                } else {
                                    deck.play(&deck::folder().join(name), self.again)
                                }
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let b = icon_btn(
                                    icons::TRASH_2,
                                    "Aus der Sammlung löschen",
                                    Tone::Ghost,
                                );
                                if ui.add(b).clicked() {
                                    gone = Some(name.clone())
                                }
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    let short =
                                        name.rsplit_once('.').map_or(name.as_str(), |n| n.0);
                                    ui.add(Label::new(short).truncate());
                                });
                            });
                        });
                    }
                });
            if let Some(name) = gone {
                deck.stop(&name);
                deck::remove(&name);
                self.sounds = deck::own();
            }
            ui.add_space(6.);
            let w = ui.available_width();
            let add = btn(icons::PLUS, "Klänge hinzufügen", Tone::Primary).width(w);
            if ui.add_enabled(self.picker.is_none(), add).clicked() {
                let title = t("Klänge hinzufügen");
                self.picker = Some(pick(ui.ctx().clone(), move || {
                    let files = rfd::FileDialog::new()
                        .set_title(title)
                        .add_filter("Audio", &deck::ENDINGS)
                        .pick_files();
                    let mut problem = None;
                    for f in files.unwrap_or_default() {
                        if let Err(e) = deck::add(&f) {
                            problem = Some(e.to_string())
                        }
                    }
                    Picked::Sounds(problem)
                }));
            }
        });
        if close {
            self.dialog = Dialog::None
        }
    }
    /// A small window above the game. Clicks go through it.
    pub fn overlay(&mut self, ctx: &Context) {
        if self.profile.overlay == 0 || !self.in_call() {
            return;
        }
        let recent =
            |t: Option<&Instant>| t.is_some_and(|t| t.elapsed() < Duration::from_millis(700));
        let mut lines: Vec<_> = self
            .v
            .people
            .iter()
            .filter(|(id, _)| recent(self.v.speaking.get(id)))
            .map(|(id, p)| (p.name.clone(), p.uid, recent(self.v.whispers.get(id))))
            .collect();
        lines.truncate(8);
        // Without transparency this is a small dark box instead of a large one.
        let size = vec2(240., 40. * lines.len().max(1) as f32 + 2.);
        let screen = ctx
            .input(|i| i.viewport().monitor_size)
            .unwrap_or(vec2(1920., 1080.));
        let x = if self.profile.overlay == 1 {
            16.
        } else {
            (screen.x - size.x - 16.).max(0.)
        };
        let builder = ViewportBuilder::default()
            .with_title("Wyrmchime")
            .with_app_id("wyrmchime")
            .with_inner_size(size)
            .with_position(pos2(x, 90.))
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_taskbar(false)
            .with_active(false)
            .with_always_on_top()
            .with_visible(!lines.is_empty())
            .with_mouse_passthrough(true);
        ctx.show_viewport_immediate(ViewportId::from_hash_of("overlay"), builder, |ui, _| {
            let p = ui.painter().clone();
            for (i, (name, uid, whisper)) in lines.iter().enumerate() {
                let r = Rect::from_min_size(pos2(4., 4. + 40. * i as f32), vec2(size.x - 8., 34.));
                let fill = look().bg.gamma_multiply(0.82);
                p.rect_filled(r, round(9), fill);
                avatar(&p, r.left_center() + vec2(19., 0.), 11., name, *uid, true);
                let color = if *whisper { look().gold } else { look().text };
                let at = r.left_center() + vec2(38., 0.);
                line(&p, at, r.width() - 66., name, bold(14.), color);
                if *whisper {
                    let at = r.right_center() - vec2(16., 0.);
                    symbol(&p, at, icons::EAR, 15., look().gold);
                }
            }
        });
    }
    fn composer(&mut self, ui: &mut Ui) {
        const MAX: usize = wyrmchime::server::TEXT;
        self.sending(ui);
        self.unsent(ui);
        if self.dm != 0 {
            let name = self.v.display(self.dm);
            ui.horizontal(|ui| {
                ui.allocate_space(vec2(0., 40.));
                icon_label(ui, icons::LOCK, 14., look().gold);
                ui.label(
                    RichText::new(tf("Privat an {}", &[&name]))
                        .font(bold(13.))
                        .color(look().gold),
                );
                if ui.available_width() > 320. {
                    hint(ui, "· nur ihr beide könnt sie lesen");
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(icon_btn(icons::X, "Zurück zum Raumchat", Tone::Ghost))
                        .clicked()
                    {
                        self.target_chat(0)
                    }
                });
            });
        }
        let silent = self.me().rights & SILENT != 0;
        ui.add_enabled_ui(!silent, |ui| {
            ui.horizontal(|ui| {
                let placeholder = if silent {
                    t("Der Chat ist für dich gesperrt").to_owned()
                } else if self.dm == 0 {
                    if ui.available_width() < 390. {
                        t("Chat").to_owned()
                    } else {
                        tf("Nachricht an {}", &[&self.room_name()])
                    }
                } else {
                    t("Private Nachricht").to_owned()
                };
                self.attach_button(ui);
                self.emoji_menu(ui);
                self.dice_menu(ui);
                let w = ui.available_width() - 48.;
                let icon = if self.dm == 0 {
                    icons::MESSAGE_CIRCLE
                } else {
                    icons::LOCK
                };
                let resp = field(
                    ui,
                    ("chat", self.draft_no),
                    icon,
                    &mut self.draft,
                    &placeholder,
                    w,
                    false,
                );
                if self.focus_chat && self.dialog == Dialog::None {
                    self.focus_chat = false;
                    resp.request_focus();
                }
                let ready =
                    !self.v.lost && !self.draft.trim().is_empty() && self.draft.trim().len() <= MAX;
                let tone = if ready { Tone::Primary } else { Tone::Plain };
                let click = ui
                    .add_enabled(ready, icon_btn(icons::SEND_HORIZONTAL, "Senden", tone))
                    .clicked();
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if enter {
                    resp.request_focus();
                }
                if ready && (click || enter) {
                    let mut msg = if self.dm == 0 {
                        vec![4]
                    } else {
                        vec![15, self.dm]
                    };
                    msg.extend(self.draft.trim().as_bytes());
                    self.send_chat(msg);
                    self.draft.clear();
                    resp.request_focus();
                }
            });
        });
        let used = self.draft.trim().len();
        if used > MAX - 80 {
            ui.label(
                RichText::new(tf("{} von {} Byte", &[&used.to_string(), &MAX.to_string()]))
                    .size(12.)
                    .color(if used > MAX { look().red } else { look().dim }),
            );
        }
    }
    fn audio_panel(&mut self, ui: &mut Ui) {
        if self.calibration.active() {
            self.wizard(ui);
            return;
        }
        if let Some(i) = segments(
            ui,
            &["Mikrofon", "Ausgabe", "Filter", "Allgemein"],
            Some(self.tab),
        ) {
            self.tab = i
        }
        ui.add_space(8.);
        let mut record = None;
        let s = &mut self.profile.settings;
        match self.tab {
            0 => {
                device(ui, "Gerät", &self.v.devices.inputs, &mut s.input, DEFAULT);
                if ui
                    .add(
                        btn(icons::MIC, "Mikrofon einrichten", Tone::On)
                            .width(ui.available_width()),
                    )
                    .clicked()
                {
                    self.session.act(Action::Test(false));
                    self.calibration.start();
                }
                ui.add_space(4.);
                let v = format!("{:.0} %", s.gain * 100.);
                slide(ui, "Verstärkung", v, Slider::new(&mut s.gain, 0.0..=3.0));
                switch(ui, &mut s.ptt, "Push-to-Talk");
                if s.ptt {
                    let waiting = self.recording != 0;
                    ui.horizontal(|ui| {
                        let cap = if waiting { "…" } else { &s.ptt_name };
                        key_cap(ui, cap, waiting);
                        let b = if waiting {
                            btn(icons::X, "Taste drücken (Esc bricht ab)", Tone::On)
                        } else {
                            btn(icons::RADIO, "Taste aufnehmen", Tone::Plain)
                        };
                        let resp = ui.add(b);
                        if resp.clicked() {
                            // Otherwise the space bar would press it again.
                            resp.surrender_focus();
                            record = Some(!waiting)
                        }
                    });
                    if !self.v.everywhere || s.ptt_key >= wyrmchime::keys::WINDOW {
                        hint(ui, "Wirkt nur, solange das Wyrmchime-Fenster aktiv ist.");
                        if cfg!(target_os = "linux") {
                            hint(ui, "Damit die Taste überall wirkt, muss dein Benutzer in der Gruppe „input“ sein.");
                        } else if cfg!(target_os = "macos") {
                            hint(ui, "Erlaube Wyrmchime in den Datenschutz-Einstellungen die Eingabeüberwachung und nimm die Taste neu auf.");
                        }
                    } else {
                        hint(ui, "Tastatur oder Maus ab der mittleren Taste. Wirkt auch, wenn ein anderes Fenster aktiv ist, zum Beispiel ein Spiel.");
                        if cfg!(windows) {
                            hint(
                                ui,
                                "Läuft das Spiel als Administrator, muss Wyrmchime das auch.",
                            );
                        }
                    }
                } else {
                    let v = format!("{:.0} dB", s.gate_db);
                    slide(
                        ui,
                        "Sprachschwelle",
                        v,
                        Slider::new(&mut s.gate_db, -80.0..=-18.0),
                    );
                }
                ui.add_space(4.);
                meter(ui, self.v.level, 8.);
                ui.horizontal(|ui| {
                    let b = if self.v.testing {
                        btn(icons::SQUARE, "Test stoppen", Tone::On)
                    } else {
                        btn(icons::MIC, "Mikrofon testen", Tone::Plain)
                    };
                    if ui.add(b).clicked() {
                        if !self.v.testing {
                            self.session.act(Action::Apply(s.clone()));
                        }
                        self.session.act(Action::Test(!self.v.testing))
                    }
                    if self.v.testing {
                        hint(ui, "Nur Pegel. Es wird nichts gesendet.");
                    }
                });
            }
            1 => {
                device(
                    ui,
                    "Lautsprecher oder Kopfhörer",
                    &self.v.devices.outputs,
                    &mut s.output,
                    DEFAULT,
                );
                ui.add_space(4.);
                let v = format!("{:.0} %", s.volume * 100.);
                slide(
                    ui,
                    "Gesamtlautstärke",
                    v,
                    Slider::new(&mut s.volume, 0.0..=1.5),
                );
                ui.add_space(4.);
                meter(ui, self.v.played, 8.);
                if ui
                    .add(btn(icons::PLAY, "Testton abspielen", Tone::Plain))
                    .clicked()
                {
                    self.session.act(Action::Apply(s.clone()));
                    self.session.act(Action::Tone)
                }
            }
            2 => self.filter_panel(ui),
            _ => {
                hint(ui, "Design");
                self.themes(ui);
                ui.add_space(6.);
                hint(ui, "Mauszeiger");
                let now = self.profile.plain_pointer as usize;
                if let Some(i) = segments(ui, &["Vom Design", "Vom System"], Some(now)) {
                    self.profile.plain_pointer = i == 1;
                    // Looks for new files as well.
                    self.pointers = Default::default();
                    self.save();
                }
                if !self.profile.plain_pointer {
                    self.own_pointers(ui)
                }
                ui.add_space(6.);
                hint(ui, "Sprache");
                let w = ui.available_width();
                self.language(ui, w);
                ui.add_space(4.);
                switch(ui, &mut self.profile.effects, "Effekte im Fenster zeigen");
                ui.add_space(4.);
                switch(ui, &mut self.profile.notify, "Neue Nachrichten melden");
                ui.add_space(4.);
                let label = "Vorschau für meine Links (der Server sieht den Link)";
                if switch(ui, &mut self.profile.previews, label).changed() {
                    self.session.act(Action::Previews(self.profile.previews));
                }
                ui.add_space(4.);
                self.life_settings(ui);
                ui.add_space(4.);
                hint(ui, "Wer spricht, über dem Spiel zeigen");
                let sides = ["Aus", "Links", "Rechts"];
                if let Some(i) = segments(ui, &sides, Some(self.profile.overlay)) {
                    self.profile.overlay = i
                }
                if self.profile.overlay != 0 {
                    if cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some() {
                        hint(ui, "Unter Wayland bleibt das Fenster nicht von allein vorn. Starte Wyrmchime dafür mit WAYLAND_DISPLAY= wyrmchime.");
                    } else {
                        hint(ui, "Das Spiel muss dafür im Fenster oder randlos laufen.");
                    }
                }
                ui.add_space(4.);
                ui.add_space(4.);
                if self.v.ready
                    && ui
                        .add(btn(icons::VIDEO, "Kamera und Hintergrund", Tone::Plain).width(w))
                        .clicked()
                {
                    self.next = Some(Dialog::Camera)
                }
                switch(
                    ui,
                    &mut self.profile.updates,
                    "Automatisch nach Updates suchen",
                );
                let state = self.updater.state();
                ui.horizontal(|ui| match &state {
                    State::Found(_) | State::Ready => self.update_buttons(ui, &state),
                    _ => {
                        let b = btn(icons::REFRESH_CW, "Nach Updates suchen", Tone::Plain);
                        if ui.add_enabled(state != State::Searching, b).clicked() {
                            self.later.clear();
                            self.search_update(ui.ctx(), false);
                        }
                    }
                });
                let news = match &state {
                    State::Current => t("Du hast die neueste Version.").to_owned(),
                    State::Found(v) => tf("Version {} ist da", &[v]),
                    State::Loading(p) => tf("Update wird geladen: {} %", &[&p.to_string()]),
                    State::Failed(e) => server_text(e),
                    _ => String::new(),
                };
                if !news.is_empty() {
                    hint(ui, &news);
                }
                hint(ui, &format!("Wyrmchime {} · GPL-3.0", update::VERSION));
            }
        }
        if let Some(on) = record {
            self.record_key(on)
        }
    }
    /// Pointers from files, for the theme in use.
    fn own_pointers(&mut self, ui: &mut Ui) {
        hint(
            ui,
            "Eigene Bilder als PNG oder CUR, zum Beispiel die aus dem Spiel.",
        );
        let own = theme::has_own_pointers();
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 8. - if own { 48. } else { 0. }) / 2.;
            for (label, name) in [
                ("Normaler Zeiger", "zeiger"),
                ("Zeiger über Knöpfen", "hand"),
            ] {
                let b = btn("", label, Tone::Plain).width(w);
                if !ui.add_enabled(self.picker.is_none(), b).clicked() {
                    continue;
                }
                let (title, folder) = (t(label), theme::own_pointers());
                self.picker = Some(pick(ui.ctx().clone(), move || {
                    let file = rfd::FileDialog::new()
                        .set_title(title)
                        .add_filter(title, &["png", "cur"])
                        .pick_file();
                    Picked::Pointer(file.is_none_or(|f| theme::keep_pointer(&folder, name, &f)))
                }));
            }
            let back = icon_btn(icons::TRASH_2, "Eigene Zeiger entfernen", Tone::Ghost);
            if own && ui.add(back).clicked() {
                theme::drop_pointers();
                self.pointers = Default::default();
            }
        });
    }
    fn filter_panel(&mut self, ui: &mut Ui) {
        let s: &mut Settings = &mut self.profile.settings;
        switch(ui, &mut s.aec, "Echo entfernen");
        if s.aec {
            switch(ui, &mut s.denoise, "Hintergrundgeräusche reduzieren");
            device(
                ui,
                "Echo-Referenz",
                &self.v.devices.inputs,
                &mut s.reference,
                "Wyrmchime-Ausgabe",
            );
            hint(
                ui,
                "Damit auch der Ton anderer Programme gefiltert wird, hier einen Loopback- oder Monitor-Eingang wählen. Die Referenz wird nie gesendet.",
            );
            let v = format!("{} ms", s.delay_ms);
            slide(
                ui,
                "Startverzögerung",
                v,
                Slider::new(&mut s.delay_ms, 0..=250),
            );
        }
        let v = format!("{} kbit/s", s.bitrate / 1000);
        slide(
            ui,
            "Höchste Sprachqualität",
            v,
            Slider::new(&mut s.bitrate, 16000..=64000).step_by(2000.),
        );
    }
    fn audio_dialog(&mut self, ctx: &Context) {
        self.recording(ctx);
        let mut save = false;
        let max = if self.calibration.active() {
            318.
        } else {
            (ctx.content_rect().height() - 210.).max(220.)
        };
        let (close, ()) = modal(
            ctx,
            icons::SLIDERS_HORIZONTAL,
            "Einstellungen",
            460.,
            |ui| {
                ScrollArea::vertical()
                    .max_height(max)
                    .min_scrolled_height(max)
                    .show(ui, |ui| self.audio_panel(ui));
                if !self.v.audio_error.is_empty() {
                    callout(
                        ui,
                        icons::CIRCLE_ALERT,
                        look().red,
                        &server_text(&self.v.audio_error),
                    );
                }
                if self.calibration.active() {
                    return;
                }
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    if ui
                        .add(icon_btn(
                            icons::REFRESH_CW,
                            "Geräte neu einlesen",
                            Tone::Plain,
                        ))
                        .clicked()
                    {
                        self.session.act(Action::Refresh)
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        save = ui
                            .add(btn(icons::CHECK, "Übernehmen", Tone::Primary))
                            .clicked();
                    });
                });
            },
        );
        let next = self.next.take();
        if save || close || next.is_some() {
            self.calibration = Default::default();
            if save {
                if let Err(err) = self.profile.save() {
                    self.say(tf(
                        "Einstellungen nicht gespeichert: {}",
                        &[&err.to_string()],
                    ));
                    return;
                }
                self.before_audio = self.profile.settings.clone();
                self.say(t("Gespeichert"))
            } else {
                self.profile.settings = self.before_audio.clone()
            }
            self.record_key(false);
            self.session.act(Action::Test(false));
            self.session
                .act(Action::Apply(self.profile.settings.clone()));
            self.dialog = Dialog::None;
            if let Some(next) = next {
                self.show(next)
            }
        }
    }
    fn admin_dialog(&mut self, ctx: &Context) {
        let rank = self.me().rank();
        let mut tabs = vec![];
        if rank >= 2 {
            tabs.push("Nutzer")
        }
        if rank >= 3 {
            tabs.push("Räume");
            tabs.push("Einladen");
            tabs.push("Protokoll")
        }
        if rank == 4 {
            tabs.push("Sicherung")
        }
        if rank < 4 {
            tabs.push("Einmalcode")
        }
        let max = (ctx.content_rect().height() - 150.).max(220.);
        let (close, done) = modal(ctx, icons::SHIELD, "Rechte und Räume", 410., |ui| {
            self.tab = self.tab.min(tabs.len() - 1);
            if tabs.len() > 1 {
                // More than three do not fit beside each other in every language.
                for (row, some) in tabs.chunks(3).enumerate() {
                    let here = self.tab.checked_sub(row * 3).filter(|i| *i < 3);
                    if let Some(i) = segments(ui, some, here) {
                        self.tab = row * 3 + i
                    }
                }
                ui.add_space(8.);
            }
            ScrollArea::vertical()
                .max_height(max)
                .min_scrolled_height(max)
                .show(ui, |ui| match tabs[self.tab] {
                    "Nutzer" => self.users_tab(ui),
                    "Räume" => self.rooms_tab(ui),
                    "Einladen" => self.links_tab(ui),
                    "Protokoll" => self.log_tab(ui),
                    "Sicherung" => self.backup_tab(ui),
                    _ => self.claim_tab(ui),
                })
                .inner
        });
        if close || done {
            self.dialog = Dialog::None;
            self.code.clear();
        }
        if let Some(next) = self.next.take() {
            self.show(next)
        }
    }
    /// Asks the server once whenever a tab opens.
    fn ask_on_opening(&self, ui: &Ui, kind: u8) {
        let shown = Id::unique(("asked", kind));
        let pass = ui.ctx().cumulative_pass_nr();
        let last = ui.data_mut(|d| d.get_temp::<u64>(shown).unwrap_or(0));
        ui.data_mut(|d| d.insert_temp(shown, pass));
        if last == 0 || pass > last + 3 {
            self.session.act(Action::Send(vec![kind]));
        }
    }
    fn log_tab(&mut self, ui: &mut Ui) -> bool {
        self.ask_on_opening(ui, 37);
        hint(
            ui,
            "Was Moderatoren und Admins getan haben. Einträge bleiben 90 Tage.",
        );
        ui.add_space(4.);
        for (at, uid, name, what, about) in &self.v.log {
            let at = jiff::Timestamp::from_second(*at).unwrap_or_default();
            let at = at.to_zoned(jiff::tz::TimeZone::system());
            // Older servers left this empty for a move.
            let what = if what.is_empty() {
                "Person verschoben"
            } else {
                what
            };
            let mut line = t(what).to_owned();
            if !about.is_empty() {
                line += " · ";
                line += t(about);
            }
            ui.add(Label::new(line).wrap());
            hint(
                ui,
                &format!("{} · {name} #{uid}", at.strftime("%d.%m. %H:%M")),
            );
            ui.add_space(4.);
        }
        if self.v.log.is_empty() {
            hint(ui, "Noch keine Einträge.");
        }
        false
    }
    fn backup_tab(&mut self, ui: &mut Ui) -> bool {
        hint(ui, "Enthält Einladung, Serverschlüssel, Rollen, Räume und Chatverlauf. Wer Datei und Passwort hat, kann sich als dein Server ausgeben.");
        ui.add_space(4.);
        let w = ui.available_width();
        if let Some((token, size)) = self.v.backup {
            hint(ui, "Die Sicherung ist fertig und wartet 15 Minuten.");
            let save = btn(icons::SAVE, "Speichern", Tone::Primary).width(w);
            if ui.add(save).clicked() {
                let day = jiff::Zoned::now().strftime("%Y-%m-%d").to_string();
                self.save_file(
                    ui.ctx(),
                    &session::Shared {
                        token,
                        name: format!("wyrmchime-{day}.wcb"),
                        size,
                        key: None,
                    },
                );
            }
            return false;
        }
        if self.packing == Some(self.v.packed) {
            ui.add(Spinner::new().size(24.).color(look().gold));
            return false;
        }
        self.packing = None;
        let hint_text = "Neues Passwort, mindestens 10 Zeichen";
        field(
            ui,
            "secret",
            icons::KEY_ROUND,
            &mut self.secret,
            hint_text,
            w,
            true,
        );
        ui.add_space(4.);
        let good = self.secret.len() >= wyrmchime::backup::SHORTEST;
        let make = btn(icons::LOCK, "Sicherung erstellen", Tone::Primary).width(w);
        if ui.add_enabled(good, make).clicked() {
            self.send(36, &self.secret);
            self.packing = Some(self.v.packed);
            self.secret.clear();
        }
        hint(
            ui,
            "Merk dir das Passwort gut: Ohne es ist die Sicherung wertlos.",
        );
        false
    }
    fn links_tab(&mut self, ui: &mut Ui) -> bool {
        self.ask_on_opening(ui, 34);
        hint(
            ui,
            "Wer den Link öffnet, kommt mit dem Browser herein, ohne etwas zu installieren.",
        );
        ui.add_space(4.);
        let w = ui.available_width();
        let wanted = "Für wen? (freiwillig)";
        field(ui, "guest", icons::USER, &mut self.guest, wanted, w, false);
        if let Some((end, _)) = self.guest.char_indices().nth(30) {
            self.guest.truncate(end)
        }
        if let Some(i) = segments(ui, &["1 Tag", "7 Tage", "30 Tage"], Some(self.days)) {
            self.days = i
        }
        let make = btn(icons::TICKET, "Link erstellen", Tone::Primary).width(w);
        if ui.add(make).clicked() {
            let hours = [24u16, 24 * 7, 24 * 30][self.days];
            let mut m = vec![33];
            m.extend(hours.to_be_bytes());
            m.extend(self.guest.trim().as_bytes());
            self.session.act(Action::Send(m));
            self.guest.clear();
        }
        if !self.v.link.is_empty() {
            ui.add_space(4.);
            ui.add(Label::new(RichText::new(&self.v.link).color(look().mint)).wrap());
            hint(ui, "Der Link wird nur jetzt angezeigt.");
            if ui
                .add(btn(icons::COPY, "Link kopieren", Tone::Plain).width(w))
                .clicked()
            {
                ui.ctx().copy_text(self.v.link.clone());
                self.say(t("Link kopiert."));
            }
        }
        ui.add_space(8.);
        let now = jiff::Timestamp::now().as_second();
        for l in self.v.links.clone() {
            let over = l.revoked || l.ends <= now;
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !over
                        && ui
                            .add(icon_btn(icons::TRASH_2, "Widerrufen", Tone::Off))
                            .clicked()
                    {
                        let m = [&[35][..], &l.id.to_be_bytes()].concat();
                        self.session.act(Action::Send(m));
                    }
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        let name = if l.label.is_empty() {
                            t("Ohne Namen")
                        } else {
                            &l.label
                        };
                        let color = if over { look().dim } else { look().text };
                        ui.add(Label::new(RichText::new(name).color(color)).truncate());
                        let state = if l.revoked {
                            t("widerrufen").to_owned()
                        } else if over {
                            t("abgelaufen").to_owned()
                        } else {
                            let at = jiff::Timestamp::from_second(l.ends).unwrap_or_default();
                            let at = at.to_zoned(jiff::tz::TimeZone::system());
                            tf("bis {}", &[&at.strftime("%d.%m. %H:%M").to_string()])
                        };
                        let people = match l.guests {
                            1 => t("1 Person").to_owned(),
                            n => tf("{} Personen", &[&n.to_string()]),
                        };
                        hint(ui, &format!("{state} · {people}"));
                    });
                });
            });
        }
        if !self.v.links.is_empty() {
            hint(ui, "Widerrufen trennt auch Gäste, die über den Link gekommen sind. Mitglieder bleiben.");
        }
        false
    }
    fn new_room_dialog(&mut self, ctx: &Context) {
        let (close, done) = modal(ctx, icons::DOOR_OPEN, "Neuer Raum", 380., |ui| {
            self.room_form(ui)
        });
        if close || done {
            self.dialog = Dialog::None
        }
    }
    fn ban_dialog(&mut self, ctx: &Context, id: u8) {
        let Some((_, p)) = self.find(id) else {
            self.dialog = Dialog::None;
            return;
        };
        let (close, done) = modal(ctx, icons::BAN, "Identität sperren", 380., |ui| {
            ui.label(tf("„{}“ wirklich sperren?", &[&p.name]));
            hint(ui, "Sperrt diese Geräteidentität dauerhaft.");
            ui.add_space(8.);
            let w = ui.available_width();
            let go = ui
                .add(btn(icons::BAN, "Sperren", Tone::Off).width(w))
                .clicked();
            if go {
                self.send(7, &format!("sperren {}", p.uid))
            }
            go
        });
        if close || done {
            self.dialog = Dialog::None
        }
    }
    fn drop_room_dialog(&mut self, ctx: &Context, id: u8) {
        let Some(r) = self.v.rooms.get(&id).cloned() else {
            self.dialog = Dialog::None;
            return;
        };
        let (close, done) = modal(ctx, icons::TRASH_2, "Raum löschen", 380., |ui| {
            ui.label(tf("„{}“ wirklich löschen?", &[&shown_room(id, &r)]));
            if !r.people.is_empty() {
                hint(ui, "Wer gerade drin ist, kommt in die Vorhalle.");
            }
            ui.add_space(8.);
            let w = ui.available_width();
            let go = ui
                .add(btn(icons::TRASH_2, "Raum löschen", Tone::Off).width(w))
                .clicked();
            if go {
                self.session.act(Action::Send(vec![18, id]))
            }
            go
        });
        if close || done {
            self.dialog = Dialog::None
        }
    }
    fn users_tab(&mut self, ui: &mut Ui) -> bool {
        hint(
            ui,
            "Wer im Raum ist, lässt sich leichter per Klick auf den Namen verwalten. Hier geht es auch, wenn jemand offline ist.",
        );
        ui.add_space(4.);
        let w = ui.available_width();
        field(
            ui,
            "target",
            icons::HASH,
            &mut self.target,
            "Nutzer-ID, zum Beispiel 12",
            w,
            false,
        );
        choice(ui, "action", t(ACTIONS[self.op].1), |ui| {
            for (i, a) in ACTIONS.iter().enumerate() {
                ui.selectable_value(&mut self.op, i, t(a.1));
            }
        });
        ui.add_space(6.);
        let id = self.target.trim().trim_start_matches('#').to_owned();
        let valid = id.parse::<i64>().is_ok_and(|n| n > 0);
        let go = ui
            .add_enabled(valid, btn(icons::CHECK, "Anwenden", Tone::Primary).width(w))
            .clicked();
        if go {
            self.send(7, &format!("{} {id}", ACTIONS[self.op].0));
        }
        go
    }
    /// True once the room was ordered.
    fn room_form(&mut self, ui: &mut Ui) -> bool {
        const WHO: [&str; 4] = ["Alle", "Ab Mitglied", "Ab Moderator", "Ab Admin"];
        let mut done = false;
        let w = ui.available_width();
        let resp = field(
            ui,
            "room",
            icons::DOOR_OPEN,
            &mut self.new_room,
            "Raumname",
            w,
            false,
        );
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if self.dialog == Dialog::NewRoom && ui.memory(|m| m.focused().is_none()) {
            resp.request_focus()
        }
        hint(ui, "Zutritt");
        choice(ui, "min", t(WHO[self.min_rank]), |ui| {
            for (i, label) in WHO.iter().enumerate() {
                ui.selectable_value(&mut self.min_rank, i, t(label));
            }
        });
        ui.add_space(6.);
        let name = self.new_room.trim().to_owned();
        let valid = valid_name(name.as_bytes()).is_some();
        if ui
            .add_enabled(
                valid,
                btn(icons::PLUS, "Raum erstellen", Tone::Primary).width(w),
            )
            .clicked()
            || valid && enter
        {
            let mut d = vec![17, self.min_rank as u8];
            d.extend(name.as_bytes());
            self.session.act(Action::Send(d));
            self.new_room.clear();
            done = true;
        }
        done
    }
    fn rooms_tab(&mut self, ui: &mut Ui) -> bool {
        hint(ui, "Neuer Raum");
        let done = self.room_form(ui);
        ui.add_space(10.);
        eyebrow(ui, "SPRACHRÄUME");
        for (&i, r) in self.v.rooms.range(..LOBBY) {
            ui.horizontal(|ui| {
                icon_label(ui, room_icon(i), 16., look().dim);
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width() - 50., 40.), Sense::hover());
                line(
                    ui.painter(),
                    rect.left_center(),
                    rect.width(),
                    &shown_room(i, r),
                    FontId::proportional(14.5),
                    look().text,
                );
                if ui
                    .add(icon_btn(icons::TRASH_2, "Raum löschen", Tone::Off))
                    .clicked()
                {
                    self.next = Some(Dialog::DropRoom(i))
                }
            });
        }
        done
    }
    fn claim_tab(&mut self, ui: &mut Ui) -> bool {
        hint(
            ui,
            "Nur für die Ersteinrichtung: Der Einmalcode steht im Protokoll des Servers und macht dich zum Inhaber.",
        );
        ui.add_space(4.);
        let w = ui.available_width();
        field(
            ui,
            "code",
            icons::KEY_ROUND,
            &mut self.code,
            "WC-…",
            w,
            true,
        );
        ui.add_space(6.);
        let go = ui
            .add_enabled(
                !self.code.trim().is_empty(),
                btn(icons::CROWN, "Server übernehmen", Tone::Primary).width(w),
            )
            .clicked();
        if go {
            self.send(
                6,
                self.code.trim().trim_start_matches("WYRMCHIME_ADMIN_CODE="),
            );
        }
        go
    }
    fn person_dialog(&mut self, ctx: &Context, id: u8) {
        let Some((room, p)) = self.find(id) else {
            self.dialog = Dialog::None;
            return;
        };
        let rank = self.me().rank();
        let max = (ctx.content_rect().height() - 150.).max(220.);
        let mut next = self.dialog;
        let (close, ()) = modal(ctx, icons::USER, &p.name, 380., |ui| {
            ScrollArea::vertical()
                .max_height(max)
                .min_scrolled_height(max)
                .show(ui, |ui| {
                    hint(ui, &format!("{} · {} #{}", t(p.role()), t("Nutzer"), p.uid));
                    ui.add_space(6.);
                    let w = ui.available_width();
                    if id == self.v.me {
                        hint(
                            ui,
                            "Nenne einem Admin deine Nutzer-ID, damit er dir Rechte geben kann.",
                        );
                        ui.add_space(4.);
                        if ui
                            .add(btn(icons::SHIELD, "Rechte und Räume", Tone::Plain).width(w))
                            .clicked()
                        {
                            next = Dialog::Admin;
                        }
                        return;
                    }
                    if room == self.v.room {
                        self.safety(ui, &p);
                        let mut g = self.v.gains.get(&id).copied().unwrap_or(1.);
                        let v = format!("{:.0} %", g * 100.);
                        if slide(ui, "Lautstärke bei dir", v, Slider::new(&mut g, 0.0..=2.0))
                            .changed()
                        {
                            self.session.act(Action::Gain(id, g))
                        }
                        let mut quiet = g == 0.;
                        if switch(ui, &mut quiet, "Nur für mich stummschalten").changed() {
                            self.session
                                .act(Action::Gain(id, if quiet { 0. } else { 1. }))
                        }
                        ui.add_space(4.);
                        if self.in_call() {
                            let on = self.v.whisper == id;
                            let (label, tone) = if on {
                                ("Nicht mehr flüstern", Tone::On)
                            } else {
                                ("Flüstern", Tone::Plain)
                            };
                            if ui.add(btn(icons::EAR, label, tone).width(w)).clicked() {
                                self.session.act(Action::Whisper(if on { 0 } else { id }));
                                next = Dialog::None;
                            }
                        }
                        if ui
                            .add(
                                btn(icons::MESSAGE_CIRCLE, "Private Nachricht", Tone::Primary)
                                    .width(w),
                            )
                            .clicked()
                        {
                            self.target_chat(id);
                            self.show_rooms = false;
                            self.focus_chat = true;
                            next = Dialog::None;
                        }
                    }
                    if rank >= 2 && rank > p.rank() {
                        self.moderation(ui, id, room, &p, rank);
                    }
                });
        });
        if next != self.dialog {
            self.show(next)
        } else if close {
            self.dialog = Dialog::None
        }
    }
    /// Whether it is really this person, and nobody in between.
    fn safety(&mut self, ui: &mut Ui, p: &Person) {
        let Some(who) = self.v.who.get(&p.uid).cloned() else {
            return;
        };
        let w = ui.available_width();
        let (icon, color, text) = match who.trust {
            Trust::Outside => {
                hint(ui, "Noch ohne Schlüssel, liest nicht mit.");
                return;
            }
            Trust::Checked => (icons::SHIELD_CHECK, look().mint, "Geprüft"),
            Trust::Changed => (
                icons::CIRCLE_ALERT,
                look().red,
                "Achtung: Das ist ein anderes Gerät als bisher.",
            ),
            _ => (icons::SHIELD, look().dim, "Noch nicht geprüft"),
        };
        ui.horizontal(|ui| {
            icon_label(ui, icon, 15., color);
            ui.label(RichText::new(t("Sicherheitsnummer")).font(bold(13.5)));
            ui.add(Label::new(RichText::new(t(text)).size(13.).color(color)).wrap());
        });
        match &self.v.number {
            Some((uid, n)) if *uid == p.uid => {
                let groups: Vec<_> = n.split_whitespace().collect();
                for line in groups.chunks(4) {
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(line.join("  ")).monospace().size(15.))
                    });
                }
            }
            _ => {
                self.session.act(Action::Number(p.uid));
                ui.ctx().request_repaint_after(Duration::from_millis(60));
            }
        }
        hint(ui, "Vergleicht die Nummer über einen anderen Weg, am besten persönlich. Ist sie bei beiden gleich, liest niemand mit.");
        if !who.app {
            hint(ui, "Im Browser: Der Schutz vor dem Serverbetreiber ist schwächer, weil er die Seite selbst ausliefert.");
        }
        let checked = who.trust == Trust::Checked;
        let (label, tone) = if checked {
            ("Prüfung zurücknehmen", Tone::Plain)
        } else {
            ("Als geprüft markieren", Tone::On)
        };
        if ui
            .add(btn(icons::SHIELD_CHECK, label, tone).width(w))
            .clicked()
        {
            self.session.act(Action::Check(p.uid, !checked))
        }
        ui.add_space(8.);
    }
    /// The server checks every one of these again.
    fn moderation(&mut self, ui: &mut Ui, id: u8, room: u8, p: &Person, rank: i32) {
        let mut armed = self.armed;
        let order = |op: &str| self.send(7, &format!("{op} {}", p.uid));
        ui.add_space(12.);
        eyebrow(ui, "MODERATION");
        for (bit, label, lock, free, min) in [
            (MUTE, "Mikrofon sperren", "stumm", "sprechen", 2),
            (SILENT, "Chat sperren", "chatstop", "chat", 2),
            (NO_VIDEO, "Video sperren", "videostop", "video", 2),
            (NO_GAME, "Spielrunde sperren", "spielstop", "spiel", 3),
            (NO_COUNCIL, "Ratssaal sperren", "ruhestop", "ruhe", 3),
            (
                SCRIBES,
                "Mitschrift erlauben",
                "schreiber",
                "keinschreiber",
                3,
            ),
        ] {
            if bit == NO_GAME && !self.v.rooms.contains_key(&2)
                || bit == NO_COUNCIL && !self.v.rooms.contains_key(&3)
                || bit == SCRIBES && p.rank() >= 3
            {
                continue;
            }
            let mut on = p.rights & bit != 0;
            if rank >= min && switch(ui, &mut on, label).changed() {
                order(if on { lock } else { free })
            }
        }
        hint(ui, "Verschieben nach");
        let mut to = room;
        let name = |id: &u8| self.v.rooms.get(id).map(|r| shown_room(*id, r));
        choice(ui, "move", &name(&room).unwrap_or_default(), |ui| {
            for (&i, r) in &self.v.rooms {
                if may_enter(p, i, r) {
                    ui.selectable_value(&mut to, i, shown_room(i, r));
                }
            }
        });
        if to != room {
            self.relocate(id, p.uid, to)
        }
        let order = |op: &str| self.send(7, &format!("{op} {}", p.uid));
        if rank >= 3 {
            hint(ui, "Rolle");
            let n = rank.min(4) as usize;
            let now = p.rank() as usize;
            if let Some(i) = segments(ui, &ROLES[..n], Some(now)) {
                if i != now {
                    order(["gast", "mitglied", "moderator", "admin"][i])
                }
            }
        }
        ui.add_space(6.);
        let w = ui.available_width();
        ui.horizontal(|ui| {
            let half = if rank >= 3 { (w - 8.) / 2. } else { w };
            if ui
                .add(btn(icons::LOG_OUT, "Trennen", Tone::Plain).width(half))
                .on_hover_text(t("Trennt die Verbindung. Die Person kann wiederkommen."))
                .clicked()
            {
                order("kick")
            }
            if rank >= 3 {
                let label = if armed {
                    "Wirklich sperren?"
                } else {
                    "Sperren"
                };
                if ui
                    .add(btn(icons::BAN, label, Tone::Off).width(half))
                    .on_hover_text(t("Sperrt diese Geräteidentität dauerhaft."))
                    .clicked()
                {
                    if armed {
                        order("sperren")
                    }
                    armed = !armed
                }
            }
        });
        self.armed = armed;
    }
    pub fn dialogs(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        match self.dialog {
            Dialog::None => (),
            Dialog::Profiles => self.profiles_dialog(&ctx),
            Dialog::Audio => self.audio_dialog(&ctx),
            Dialog::Admin => self.admin_dialog(&ctx),
            Dialog::Person(id) => self.person_dialog(&ctx, id),
            Dialog::NewRoom => self.new_room_dialog(&ctx),
            Dialog::Ban(id) => self.ban_dialog(&ctx, id),
            Dialog::DropRoom(id) => self.drop_room_dialog(&ctx, id),
            Dialog::Share => self.share_dialog(&ctx),
            Dialog::Camera => self.camera_dialog(&ctx),
            Dialog::Picture(token, size) => self.picture_dialog(&ctx, token, size),
            Dialog::Film => self.film_dialog(&ctx),
            Dialog::Sounds => self.sounds_dialog(&ctx),
        }
        self.react_popup(&ctx);
        self.effects(&ctx);
        if (self.v.ready || self.dialog != Dialog::None || self.toast == t("Gespeichert"))
            && !self.toast.is_empty()
        {
            if self.toast_at.elapsed() > Duration::from_secs(5) {
                self.toast.clear();
                return;
            }
            Area::new(Id::unique("notice"))
                .anchor(Align2::CENTER_TOP, [0., 14.])
                .order(Order::Tooltip)
                .interactable(false)
                .show(&ctx, |ui| {
                    Frame::new()
                        .fill(look().tile)
                        .stroke(Stroke::new(1., look().edge))
                        .corner_radius(round(11))
                        .inner_margin(Margin::symmetric(14, 9))
                        .show(ui, |ui| {
                            ui.set_max_width((ctx.content_rect().width() - 60.).min(440.));
                            ui.horizontal(|ui| {
                                if self.toast == t("Gespeichert") {
                                    icon_label(ui, icons::CHECK, 16., look().mint)
                                } else {
                                    icon_label(ui, icons::INFO, 16., look().gold);
                                }
                                ui.add(Label::new(&self.toast).wrap());
                            });
                        });
                });
        }
    }
}
/// `more` draws what hangs below the text.
pub fn message(ui: &mut Ui, m: &session::Message, head: bool, more: &mut dyn FnMut(&mut Ui)) {
    if m.kind == Kind::System {
        ui.add_space(4.);
        ui.horizontal(|ui| {
            ui.add_space(8.);
            icon_label(ui, icons::INFO, 14., look().dim);
            ui.add(
                Label::new(
                    RichText::new(format!("{}  ·  {}", server_text(&m.text), m.time))
                        .size(13.)
                        .color(look().dim),
                )
                .wrap(),
            )
            .on_hover_text(t("Hinweis vom Server, nur für dich sichtbar"));
        });
        ui.add_space(4.);
        return;
    }
    let private = m.kind != Kind::Room;
    if head {
        ui.add_space(8.);
    }
    Frame::new()
        .fill(if private {
            look().gold.gamma_multiply(0.08)
        } else {
            Color32::TRANSPARENT
        })
        .corner_radius(round(9))
        .inner_margin(Margin::symmetric(8, if private { 6 } else { 0 }))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let (r, _) =
                    ui.allocate_exact_size(vec2(36., if head { 36. } else { 4. }), Sense::hover());
                if head {
                    avatar(ui.painter(), r.center(), 17., &m.name, m.uid, false);
                }
                ui.add_space(4.);
                ui.vertical(|ui| {
                    if head {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&m.name).font(bold(14.)).color(if private {
                                look().gold
                            } else {
                                look().mint
                            }))
                            .on_hover_text(format!(
                                "{} #{}",
                                t("Nutzer"),
                                m.uid
                            ));
                            if private {
                                icon_label(ui, icons::LOCK, 12., look().gold);
                                hint(
                                    ui,
                                    if m.kind == Kind::PrivateTo {
                                        "privat von dir"
                                    } else {
                                        "privat an dich"
                                    },
                                );
                            }
                            ui.label(
                                RichText::new(format!("#{} · {}", m.uid, m.time))
                                    .size(11.5)
                                    .color(look().dim.gamma_multiply(0.8)),
                            );
                            if m.open {
                                let r = ui
                                    .scope(|ui| icon_label(ui, icons::EYE, 12., look().dim))
                                    .response;
                                r.on_hover_text(t(
                                    "Vor der Verschlüsselung geschrieben, der Server konnte es lesen",
                                ));
                            }
                        });
                    }
                    if !m.text.is_empty() {
                        attach::text(ui, &m.text)
                    }
                    more(ui)
                });
            });
        });
}
