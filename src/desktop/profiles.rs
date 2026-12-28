use super::*;
use serde::{Deserialize, Serialize};
use wyrmchime::audio::{Settings, MEASURE_BLOCKS};

const MARKS: [&str; 6] = [
    icons::SERVER,
    icons::SWORDS,
    icons::DICES,
    icons::BEER,
    icons::LANDMARK,
    icons::SHIELD,
];
/// Local snapshots only. No private key, invitation payload or server privileges.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Favorite {
    title: String,
    mark: usize,
    name: String,
    server: String,
    file: String,
    audio: Settings,
}
/// A damaged entry must not cost the other settings: it is left out alone.
pub fn readable<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Favorite>, D::Error> {
    let serde_json::Value::Array(all) = serde_json::Value::deserialize(d)? else {
        return Ok(vec![]);
    };
    Ok(all
        .into_iter()
        .filter_map(|v| serde_json::from_value::<Favorite>(v).ok())
        .filter(|f| !f.title.trim().is_empty())
        .collect())
}
/// Upper and lower case make no difference.
fn same_title(all: &[Favorite], title: &str) -> Option<usize> {
    let title = title.trim().to_lowercase();
    all.iter().position(|f| f.title.to_lowercase() == title)
}
impl Favorite {
    /// Takes the place of an older entry, which keeps its spelling.
    fn replacing(mut self, old: &Self) -> Self {
        self.title = old.title.clone();
        self
    }
    fn new(p: &Profile, title: &str, mark: usize) -> Option<Self> {
        let name = p.name.trim();
        let server = p.server.trim();
        if title.trim().is_empty()
            || valid_name(name.as_bytes()).is_none()
            || name.is_empty()
            || server.is_empty()
            || p.file.trim().is_empty()
        {
            return None;
        }
        Some(Self {
            title: title.trim().into(),
            mark,
            name: name.into(),
            server: server.into(),
            file: p.file.clone(),
            audio: p.settings.clone(),
        })
    }
    fn load(&self, p: &mut Profile) {
        p.name = self.name.clone();
        p.file = self.file.clone();
        p.server = self.server.clone();
        p.settings = self.audio.clone();
    }
}
#[derive(Default)]
pub(super) struct Editor {
    name: String,
    /// Only what was clicked. Otherwise a replaced profile keeps its symbol.
    mark: Option<usize>,
    remove: Option<usize>,
    error: String,
}
impl App {
    pub(super) fn profiles_dialog(&mut self, ctx: &Context) {
        let e = &mut self.favorites;
        let mut open = None;
        let mut remove = None;
        let mut add = None;
        let mut replace = None;
        let (close, ()) = modal(ctx, icons::SERVER, "Serverprofile", 430., |ui| {
            let w = ui.available_width();
            ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 390.).max(105.))
                .show(ui, |ui| {
                    for (i, f) in self.profile.favorites.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let (r, response) = ui.allocate_exact_size(
                                vec2(ui.available_width() - 48., 55.),
                                Sense::click(),
                            );
                            let p = ui.painter();
                            p.rect_filled(
                                r,
                                round(10),
                                if response.hovered() {
                                    look().edge
                                } else {
                                    look().bg
                                },
                            );
                            symbol(
                                p,
                                r.left_center() + vec2(23., 0.),
                                MARKS.get(f.mark).copied().unwrap_or(icons::SERVER),
                                20.,
                                look().gold,
                            );
                            let at = r.left_center() + vec2(46., 0.);
                            line(
                                p,
                                at - vec2(0., 10.),
                                r.width() - 55.,
                                &f.title,
                                bold(15.),
                                look().text,
                            );
                            line(
                                p,
                                at + vec2(0., 10.),
                                r.width() - 55.,
                                &format!("{} · {}", f.name, f.server),
                                FontId::proportional(13.),
                                look().dim,
                            );
                            if response
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(t("Profil öffnen"))
                                .clicked()
                            {
                                open = Some(i)
                            }
                            let armed = e.remove == Some(i);
                            if ui
                                .add(icon_btn(
                                    if armed { icons::CHECK } else { icons::TRASH_2 },
                                    if armed {
                                        "Löschen bestätigen"
                                    } else {
                                        "Profil löschen"
                                    },
                                    if armed { Tone::Off } else { Tone::Ghost },
                                ))
                                .clicked()
                            {
                                if armed {
                                    remove = Some(i)
                                } else {
                                    e.remove = Some(i)
                                }
                            }
                        });
                    }
                });
            ui.add_space(6.);
            hint(ui, "Aktuelle Anmeldung und Audiowerte lokal speichern.");
            field(
                ui,
                "favorite",
                icons::USER,
                &mut e.name,
                "Profilname",
                w,
                false,
            );
            let duplicate = same_title(&self.profile.favorites, &e.name);
            let kept = duplicate.map_or(0, |i| self.profile.favorites[i].mark);
            let mark = e.mark.unwrap_or(kept);
            ui.horizontal(|ui| {
                for (i, icon) in MARKS.iter().enumerate() {
                    if ui
                        .add(icon_btn(
                            icon,
                            "Symbol",
                            if mark == i { Tone::On } else { Tone::Plain },
                        ))
                        .clicked()
                    {
                        e.mark = Some(i)
                    }
                }
            });
            if !e.error.is_empty() {
                ui.colored_label(look().red, &e.error);
            }
            let f = Favorite::new(&self.profile, &e.name, mark);
            if ui
                .add_enabled(
                    f.is_some(),
                    btn(
                        icons::SAVE,
                        if duplicate.is_some() {
                            "Profil ersetzen"
                        } else {
                            "Speichern"
                        },
                        if duplicate.is_some() {
                            Tone::Off
                        } else {
                            Tone::Primary
                        },
                    )
                    .width(w),
                )
                .clicked()
            {
                replace = duplicate;
                add = f
            }
        });
        if let Some(i) = open {
            self.profile.favorites[i].clone().load(&mut self.profile);
            self.toast.clear();
            if !std::path::Path::new(&self.profile.file).is_file() {
                self.say(format!(
                    "{} · {}",
                    t("Einladung nicht gefunden"),
                    t("Einladung auswählen")
                ));
            }
            self.v.error.clear();
        }
        if open.is_some() || close {
            self.dialog = Dialog::None;
            return;
        }
        if remove.is_some() || add.is_some() {
            let mut updated = self.profile.clone();
            if let Some(i) = remove {
                updated.favorites.remove(i);
            }
            if let Some(f) = add {
                if let Some(i) = replace {
                    updated.favorites[i] = f.replacing(&updated.favorites[i])
                } else {
                    updated.favorites.push(f)
                }
            }
            match updated.save() {
                Ok(()) => {
                    self.profile = updated;
                    self.favorites = Editor::default();
                }
                Err(err) => {
                    self.favorites.error =
                        tf("Einstellungen nicht gespeichert: {}", &[&err.to_string()])
                }
            }
        }
    }
}

#[derive(Default, Clone)]
pub struct Reading {
    pub id: u64,
    pub blocks: usize,
    level: f32,
    peak: f32,
}
impl Reading {
    pub fn complete(&self) -> bool {
        self.blocks == MEASURE_BLOCKS
    }
    pub fn finish(&mut self, samples: &[(f32, f32)]) {
        let steady = &samples[50..];
        let mut levels: Vec<_> = steady.iter().map(|s| s.0).collect();
        levels.sort_unstable_by(f32::total_cmp);
        self.level = levels[levels.len() * 85 / 100];
        self.peak = steady.iter().map(|s| s.1).fold(0., f32::max);
    }
    fn suggest(&self, noise: f32) -> Option<(f32, f32)> {
        if !self.level.is_finite()
            || !noise.is_finite()
            || self.level < 0.003
            || self.level < noise * 3.16
            || self.peak >= 0.999
        {
            return None;
        }
        // Aim for -18 dB RMS with peak headroom. Keep the gate between floor and voice.
        let gain = (0.126 / self.level)
            .min(0.90 / self.peak.max(0.001))
            .clamp(0.1, 3.);
        let db = |v: f32| 20. * (v * gain).max(0.00001).log10();
        let gate = (db(noise) + 6.)
            .max(db(self.level) - 18.)
            .min(db(self.level) - 5.)
            .clamp(-80., -18.);
        if gate <= db(noise) + 2. {
            return None;
        }
        Some((gain, gate))
    }
}
#[derive(Default)]
pub(super) enum Wizard {
    #[default]
    Off,
    Ready(Option<f32>),
    Running(u64, Instant, Option<f32>),
    Result(Option<(f32, f32)>),
}
impl Wizard {
    pub fn active(&self) -> bool {
        !matches!(self, Self::Off)
    }
    pub fn start(&mut self) {
        *self = Self::Ready(None)
    }
}
impl App {
    pub(super) fn wizard(&mut self, ui: &mut Ui) {
        use Wizard::*;
        let w = ui.available_width();
        let a = &mut self.calibration;
        ui.label(title("Mikrofon einrichten", 18.));
        let input = &self.profile.settings.input;
        ui.add(
            Label::new(
                RichText::new(if input.is_empty() {
                    t("Systemstandard")
                } else {
                    input
                })
                .color(look().mint),
            )
            .truncate(),
        );
        ui.add_space(4.);
        hint(ui, "Nur Pegel. Es wird nichts gesendet.");
        ui.add_space(8.);
        match *a {
            Off => return,
            Ready(noise) | Running(_, _, noise) => {
                let text = if noise.is_none() {
                    "1 · Bitte still sein"
                } else {
                    "2 · Jetzt normal sprechen"
                };
                ui.label(title(text, 16.));
                if let Running(id, at, _) = *a {
                    let r = &self.v.reading;
                    let current = id == r.id;
                    meter(ui, self.v.level, 9.);
                    let progress = if current {
                        r.blocks as f32 / MEASURE_BLOCKS as f32
                    } else {
                        0.
                    };
                    ui.add(
                        ProgressBar::new(progress)
                            .fill(look().mint)
                            .desired_height(10.),
                    );
                    if current && r.complete() {
                        *a = match noise {
                            None => Ready(Some(r.level)),
                            Some(floor) => Result(r.suggest(floor)),
                        };
                    } else if (current && !self.v.testing) || at.elapsed() > Duration::from_secs(8)
                    {
                        self.session.act(Action::Test(false));
                        *a = Result(None);
                    }
                } else if ui
                    .add(btn(icons::MIC, "Messen · 2,5 s", Tone::On).width(w))
                    .clicked()
                {
                    use std::sync::atomic::{AtomicU64, Ordering};
                    static NEXT: AtomicU64 = AtomicU64::new(1);
                    let id = NEXT.fetch_add(1, Ordering::Relaxed);
                    self.session
                        .act(Action::Measure(id, self.profile.settings.clone()));
                    *a = Running(id, Instant::now(), noise)
                }
            }
            Result(result) => {
                if let Some((gain, gate)) = result {
                    let s = &mut self.profile.settings;
                    ui.label(format!(
                        "{}    {:.0} % → {:.0} %",
                        t("Verstärkung"),
                        s.gain * 100.,
                        gain * 100.
                    ));
                    if !s.ptt {
                        ui.label(format!(
                            "{}    {:.0} → {:.0} dB",
                            t("Sprachschwelle"),
                            s.gate_db,
                            gate
                        ));
                    }
                    if ui
                        .add(btn(icons::CHECK, "Werte einsetzen", Tone::Primary).width(w))
                        .clicked()
                    {
                        s.gain = gain;
                        if !s.ptt {
                            s.gate_db = gate
                        }
                        *a = Off;
                    }
                } else {
                    hint(ui, "Kein klarer Pegel. Abstand und Mikrofon prüfen.")
                }
                if ui
                    .add(btn(icons::REFRESH_CW, "Wiederholen", Tone::Plain).width(w))
                    .clicked()
                {
                    a.start()
                }
            }
        }
        if ui
            .add(btn(icons::X, "Abbrechen", Tone::Ghost).width(w))
            .clicked()
        {
            self.session.act(Action::Test(false));
            *a = Off;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_settings_and_roundtrip() {
        let mut profile: Profile =
            serde_json::from_str(r#"{"name":"Mira","server":"tower:7443"}"#).unwrap();
        assert!(profile.favorites.is_empty());
        profile.settings.input = "USB".into();
        assert!(Favorite::new(&profile, "  ", 0).is_none());
        profile
            .favorites
            .push(Favorite::new(&profile, " DSA ", 1).unwrap());
        let data = serde_json::to_string(&profile).unwrap();
        let mut p: Profile = serde_json::from_str(&data).unwrap();
        let f = p.favorites.pop().unwrap();
        assert_eq!(f.title, "DSA");
        p.name.clear();
        p.settings.input.clear();
        p.theme = "other".into();
        f.load(&mut p);
        assert_eq!(p.settings.input, "USB");
        assert_eq!(p.name, "Mira");
        assert_eq!(p.theme, "other");
    }
    #[test]
    fn damaged_entries_cost_nothing_else() {
        let p: Profile = serde_json::from_str(
            r#"{"name":"Mira","server":"tower:7443","favorites":[
                {"title":"DSA","name":"Mira"}, {"title":"X","mark":"?"}, 7, {},
                {"title":"Taverne","mark":3,"later":true}]}"#,
        )
        .unwrap();
        assert_eq!((&*p.name, &*p.server), ("Mira", "tower:7443"));
        let titles: Vec<_> = p.favorites.iter().map(|f| &*f.title).collect();
        assert_eq!(titles, ["DSA", "Taverne"]);
        let p: Profile = serde_json::from_str(r#"{"name":"Mira","favorites":null}"#).unwrap();
        assert_eq!(p.name, "Mira");
    }
    #[test]
    fn replacing_keeps_the_spelling() {
        let profile: Profile =
            serde_json::from_str(r#"{"name":"Mira","server":"tower:7443","file":"a.wc"}"#).unwrap();
        let old = Favorite::new(&profile, "DSA", 1).unwrap();
        assert_eq!(same_title(std::slice::from_ref(&old), " dsa "), Some(0));
        assert_eq!(same_title(std::slice::from_ref(&old), "ds"), None);
        let new = Favorite::new(&profile, "dsa", 4).unwrap().replacing(&old);
        assert_eq!((&*new.title, new.mark), ("DSA", 4));
    }
    #[test]
    fn ignore_warmup_and_limit_peaks() {
        let mut r = Reading::default();
        let mut data = [(0.04, 0.6); MEASURE_BLOCKS];
        data[..50].fill((1., 1.));
        r.finish(&data);
        let (gain, gate) = r.suggest(0.002).unwrap();
        assert!((gain - 1.5).abs() < 0.001);
        assert!((-50. ..-29.).contains(&gate));
        assert!(r.suggest(0.025).is_none());
        assert!(Reading::default().suggest(0.).is_none());
        data[52].1 = 1.;
        r.finish(&data);
        assert!(r.suggest(0.001).is_none());
    }
}
