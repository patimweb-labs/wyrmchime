// The server returns every message it accepted to its author. What did not
// come back when the connection broke was perhaps never read by anybody. It
// is shown and can be sent again, but never on its own: it could appear twice.
use super::*;
#[derive(Clone)]
pub struct Unsent {
    pub id: u64,
    room: u8,
    /// The person it was meant for, 0 for the room.
    uid: i64,
    pub text: String,
    since: Instant,
    pub failed: bool,
}
#[derive(Clone, Default)]
pub struct Outbox {
    next: u64,
    pub all: Vec<Unsent>,
}
/// Dice come back as a result.
fn same(sent: &str, shown: &str) -> bool {
    sent == shown || sent.starts_with('/') && shown.starts_with('\u{2}')
}
impl Outbox {
    pub fn add(&mut self, room: u8, uid: i64, text: &str) {
        if self.all.len() >= 50 {
            self.all.remove(0);
        }
        self.next += 1;
        self.all.push(Unsent {
            id: self.next,
            room,
            uid,
            text: text.into(),
            since: Instant::now(),
            failed: false,
        })
    }
    /// The server keeps the order, so older ones were dealt with as well.
    pub fn arrived(&mut self, uid: i64, shown: &str) {
        let hit = |p: &Unsent| !p.failed && p.uid == uid && same(&p.text, shown);
        if let Some(id) = self.all.iter().find(|p| hit(p)).map(|p| p.id) {
            self.all.retain(|p| p.failed || p.id > id)
        }
    }
    /// It did arrive, only the answer was lost.
    pub fn in_history(&mut self, room: u8, shown: &str) {
        let hit = |p: &Unsent| p.failed && p.uid == 0 && p.room == room && same(&p.text, shown);
        if let Some(i) = self.all.iter().position(hit) {
            self.all.remove(i);
        }
    }
    /// There were no keys to seal it with.
    pub fn fail(&mut self, uid: i64, text: &str) {
        let hit = |p: &&mut Unsent| !p.failed && p.uid == uid && p.text == text;
        if let Some(p) = self.all.iter_mut().find(hit) {
            p.failed = true
        }
    }
    pub fn lost(&mut self) {
        for p in &mut self.all {
            p.failed = true
        }
    }
    /// Everything before a change of room was dealt with.
    pub fn moved(&mut self) {
        self.all.retain(|p| p.failed)
    }
    /// A connection that lives this long afterwards has delivered it. The
    /// server refused it then and has said why.
    pub fn tidy(&mut self) {
        self.all
            .retain(|p| p.failed || p.since.elapsed() < Duration::from_secs(30))
    }
    pub fn take(&mut self, id: u64) -> Option<Unsent> {
        let i = self.all.iter().position(|p| p.id == id)?;
        Some(self.all.remove(i))
    }
}
impl Unsent {
    /// The slot it can go to now.
    pub fn slot(&self, v: &View) -> Option<u8> {
        if !v.ready || v.lost || !self.failed {
            None
        } else if self.uid == 0 {
            (self.room == v.room).then_some(0)
        } else {
            v.people.iter().find(|p| p.1.uid == self.uid).map(|p| *p.0)
        }
    }
    pub fn message(&self, slot: u8) -> Vec<u8> {
        let mut m = if slot == 0 { vec![4] } else { vec![15, slot] };
        m.extend(self.text.as_bytes());
        m
    }
}
impl App {
    pub(super) fn unsent(&mut self, ui: &mut Ui) {
        let late = |p: &&Unsent| p.failed || p.since.elapsed() > Duration::from_secs(2);
        for p in self.v.outbox.all.iter().filter(late).take(4) {
            ui.horizontal(|ui| {
                ui.allocate_space(vec2(0., 40.));
                let (icon, color, label) = if p.failed {
                    (icons::CIRCLE_ALERT, look().red, "Nicht angekommen")
                } else {
                    (icons::SEND_HORIZONTAL, look().dim, "Wird gesendet …")
                };
                icon_label(ui, icon, 15., color);
                let w = (ui.available_width() - 100.).max(40.);
                ui.allocate_ui_with_layout(
                    vec2(w, 40.),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_width(w);
                        ui.label(RichText::new(t(label)).font(bold(13.)).color(color));
                        ui.add(Label::new(RichText::new(&p.text).size(13.)).truncate());
                    },
                );
                if p.failed {
                    if ui
                        .add_enabled(
                            p.slot(&self.v).is_some(),
                            icon_btn(icons::REFRESH_CW, "Erneut senden", Tone::On),
                        )
                        .clicked()
                    {
                        self.session.act(Action::Resend(p.id))
                    }
                    if ui
                        .add(icon_btn(icons::X, "Verwerfen", Tone::Ghost))
                        .clicked()
                    {
                        self.session.act(Action::Discard(p.id))
                    }
                }
            });
        }
    }
}
#[test]
fn only_messages_without_an_answer_stay() {
    let mut o = Outbox::default();
    for (uid, text) in [(0, "refused"), (0, "/w 2w20"), (7, "private"), (0, "gone")] {
        o.add(1, uid, text)
    }
    o.arrived(0, "\u{2}2w20\u{2}17");
    assert_eq!(o.all.len(), 2);
    o.arrived(0, "private");
    assert_eq!(o.all.len(), 2);
    o.lost();
    o.moved();
    o.tidy();
    // A later message with the same words does not hide the lost one.
    o.arrived(0, "gone");
    assert_eq!(o.all.len(), 2);
    o.in_history(2, "gone");
    assert_eq!(o.all.len(), 2);
    let mut v = View {
        ready: true,
        room: 1,
        ..Default::default()
    };
    assert_eq!(o.all[0].slot(&v), None);
    let person = Person {
        uid: 7,
        ..Default::default()
    };
    v.people.insert(9, person);
    assert_eq!(o.all[0].slot(&v), Some(9));
    assert_eq!(o.all[0].message(9), b"\x0f\x09private");
    assert_eq!(o.all[1].slot(&v), Some(0));
    v.room = 2;
    assert_eq!(o.all[1].slot(&v), None);
    o.in_history(1, "gone");
    assert_eq!(o.all.len(), 1);
}
