//! The app goes on while its window is closed.
use super::shell::{self, Event, Shell};
use super::*;
use std::cell::RefCell;
use std::rc::Rc;

pub(super) const PROGRAM: shell::Program = shell::Program {
    id: "wyrmchime",
    name: "Wyrmchime",
    bundle: "dev.patimweb.wyrmchime",
};
/// At login the panel with the symbols may come later than we do.
const PANEL: Duration = Duration::from_secs(30);

/// The window. There can be several one after the other for the same app.
struct Window {
    app: Rc<RefCell<App>>,
}
impl eframe::App for Window {
    /// The window can be transparent for the sake of the overlay, but is not.
    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        look().bg.to_normalized_gamma_f32()
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.app.borrow().normal.store()
    }
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.app.borrow_mut().life(ctx)
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.app.borrow_mut().frame(ui)
    }
}
pub fn open(in_tray: bool) -> anyhow::Result<()> {
    let picture = image::load_from_memory(LOGO)?.to_rgba8();
    let (w, h) = picture.dimensions();
    let shell = Shell::new(PROGRAM, picture.clone().into_raw(), w);
    if !shell.alone(&wyrmchime::profile_dir()) {
        return Ok(());
    }
    // Pictures and fonts follow with the first window.
    let app = Rc::new(RefCell::new(App::new(&Context::default(), shell)));
    app.borrow_mut().hidden = in_tray;
    if shell::REOPENS {
        let menu = app.borrow().menu();
        app.borrow_mut().shell.show(menu, in_tray);
    }
    loop {
        if shell::REOPENS && app.borrow().hidden && !app.borrow_mut().asleep() {
            return Ok(());
        }
        let viewport = ViewportBuilder::default()
            .with_title(PROGRAM.name)
            .with_app_id(PROGRAM.id)
            .with_inner_size(FULL.1)
            .with_min_inner_size(FULL.0)
            // Only the overlay is, but all windows share this choice.
            .with_transparent(true)
            .with_icon(IconData {
                width: w,
                height: h,
                rgba: picture.clone().into_raw(),
            });
        let options = eframe::NativeOptions {
            viewport: window::WindowState::load().apply(viewport),
            ..Default::default()
        };
        let window = Window { app: app.clone() };
        eframe::run_native(
            PROGRAM.name,
            options,
            Box::new(move |cc| {
                window.app.borrow_mut().awake(&cc.egui_ctx);
                Ok(Box::new(window))
            }),
        )
        .map_err(|e| anyhow::anyhow!("{e}"))?;
        if !(shell::REOPENS && app.borrow().hidden) {
            return Ok(());
        }
    }
}
impl App {
    fn menu(&self) -> shell::Menu {
        let v = self.session.view.lock().unwrap();
        let locked = v.people.get(&v.me).is_some_and(|p| p.rights & MUTE != 0);
        let call = v.ready && v.room != LOBBY;
        let room = v.rooms.get(&v.room).map(|r| shown_room(v.room, r));
        shell::Menu {
            show: t("Wyrmchime öffnen").into(),
            extra: (call && !locked).then(|| (t("Mikro an").into(), !v.muted)),
            quit: t("Wyrmchime beenden").into(),
            tip: room.filter(|_| call).unwrap_or_default(),
        }
    }
    /// Everything that belongs to the previous window is made anew.
    fn awake(&mut self, ctx: &Context) {
        if !shell::REOPENS {
            let menu = self.menu();
            self.shell.show(menu, self.hidden);
            let ctx = ctx.clone();
            self.shell.wake(move || ctx.request_repaint());
        } else {
            self.hidden = false;
        }
        style(ctx);
        [self.logo, self.art] = pictures(ctx);
        self.normal = window::WindowState::load();
        self.pointers = Default::default();
        self.textures = Default::default();
        self.previews = Default::default();
        self.thumbs.clear();
        self.thumb_rx = None;
        self.compact = false;
        self.frames = 0;
    }
    /// Nothing that needs somebody in front of the window goes on.
    fn rest(&mut self) {
        if self.dialog == Dialog::Audio {
            self.profile.settings = self.before_audio.clone();
            self.record_key(false);
            self.session
                .act(Action::Apply(self.profile.settings.clone()));
        }
        self.session.act(Action::Test(false));
        self.calibration = Default::default();
        self.dialog = Dialog::None;
        self.next = None;
        self.film = None;
        self.focus = None;
        self.theater = false;
        if std::mem::take(&mut self.previewing) {
            self.session.act(Action::Preview(false))
        }
        if std::mem::take(&mut self.held) {
            self.session.act(Action::Hold(false))
        }
        self.telling = self.profile.notify;
        self.session.act(Action::Tell(self.telling));
        if !self.profile.tray_known {
            self.profile.tray_known = true;
            self.save();
            session::notify(
                t("Wyrmchime läuft weiter").into(),
                t("Öffnen und beenden kannst du es über das Symbol im Tray.").into(),
            );
        }
    }
    /// Runs before every frame, and on Windows and macOS also while hidden.
    fn life(&mut self, ctx: &Context) {
        let menu = self.menu();
        self.shell.update(menu);
        while let Ok(e) = self.shell.events.try_recv() {
            match e {
                Event::Show => {
                    if std::mem::take(&mut self.hidden) {
                        shell::in_dock(true);
                        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    }
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                Event::Extra => self.session.act(Action::Mute),
                Event::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quitting
            && !self.hidden
            && self.profile.tray
            && self.shell.visible()
        {
            self.hidden = true;
            self.rest();
            if !shell::REOPENS {
                self.normal.store();
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                shell::in_dock(false);
            }
        }
        // Started at login: the window library insists on showing the first frame.
        if self.hidden && !shell::REOPENS {
            if self.frames < 3 {
                self.frames += 1;
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                shell::in_dock(false);
            }
            // For the menu and its tick.
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
    /// Waits without a window. False when the app shall end.
    fn asleep(&mut self) -> bool {
        let since = Instant::now();
        loop {
            match self.shell.events.recv_timeout(Duration::from_millis(500)) {
                Ok(Event::Show) => return true,
                Ok(Event::Extra) => self.session.act(Action::Mute),
                Ok(Event::Quit) => return false,
                Err(_) => (),
            }
            let menu = self.menu();
            self.shell.update(menu);
            // Without a symbol only the window is left.
            if !self.shell.visible() && since.elapsed() > PANEL {
                return true;
            }
        }
    }
    /// In the settings, under "Allgemein".
    pub(super) fn life_settings(&mut self, ui: &mut Ui) {
        switch(
            ui,
            &mut self.profile.tray,
            "Beim Schließen im Tray weiterlaufen",
        );
        ui.add_space(4.);
        let mut on = self.at_login;
        if switch(ui, &mut on, "Beim Anmelden starten").changed() {
            match shell::login::set(PROGRAM, on) {
                Ok(()) => self.at_login = on,
                Err(e) => self.say(tf("Autostart nicht geändert: {}", &[&e.to_string()])),
            }
        }
    }
}
