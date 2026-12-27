//! Push-to-talk while another window is in front, for example a game.
//!
//! Nothing is hooked or swallowed: this only asks whether a key is down. So a
//! lost release cannot leave the microphone open, the game still gets the key,
//! and Windows has no hook to remove silently. Apart from recording a new key,
//! only the one chosen key is ever looked at.
use std::time::{Duration, Instant};

/// Keys known to the window only, by their place in `egui::Key::ALL`. Used where
/// the system does not let the app look at the keyboard.
pub const WINDOW: u16 = 0x2000;
/// Windows invents a left Ctrl with every AltGr. Both arrive within this time.
const SETTLE: Duration = Duration::from_millis(30);

#[derive(Default)]
pub struct Keys {
    system: system::Keyboard,
    /// Keys that were down before recording began.
    ignored: Vec<u16>,
    first: Option<(Instant, u16)>,
}
impl Keys {
    /// Can keys be seen while another window is active?
    pub fn global(&mut self) -> bool {
        self.system.ready()
    }
    pub fn down(&mut self, code: u16) -> bool {
        if code >= WINDOW {
            return false;
        }
        let code = if code == 0 { system::DEFAULT } else { code };
        self.system.down(code) && !(code == system::CTRL_L && self.system.down(system::ALT_GR))
    }
    pub fn record(&mut self) {
        self.system.ask();
        self.ignored = self.system.pressed();
        self.first = None;
    }
    /// The next key that goes down, or `Some(None)` for Escape.
    pub fn recorded(&mut self) -> Option<Option<u16>> {
        let now = self.system.pressed();
        self.ignored.retain(|k| now.contains(k));
        let new: Vec<u16> = now
            .into_iter()
            .filter(|k| !self.ignored.contains(k))
            .collect();
        self.pick(&new, Instant::now())
    }
    fn pick(&mut self, new: &[u16], now: Instant) -> Option<Option<u16>> {
        if self.first.is_none() {
            self.first = new.first().map(|k| (now, *k));
        }
        let (since, first) = self.first?;
        if new.contains(&system::ALT_GR) {
            return Some(Some(system::ALT_GR));
        }
        if now.duration_since(since) < SETTLE {
            return None;
        }
        Some((first != system::ESCAPE).then_some(first))
    }
}
/// Keys without a letter. Letters depend on the layout, the window knows them.
pub fn name(code: u16) -> Option<&'static str> {
    if code == 0 {
        return Some("F8");
    }
    system::NAMES.iter().find(|n| n.0 == code).map(|n| n.1)
}

#[cfg(target_os = "linux")]
mod system {
    //! Wayland shows no keys to windows in the background. The kernel does, if
    //! the user is in the group `input`.
    use std::os::fd::AsRawFd;
    use std::time::{Duration, Instant};
    pub const DEFAULT: u16 = 66;
    pub const ESCAPE: u16 = 1;
    pub const CTRL_L: u16 = 29;
    pub const ALT_GR: u16 = 100;
    /// Bytes for every key the kernel knows (KEY_MAX is 0x2ff).
    const BYTES: usize = 96;
    /// EVIOCGKEY(BYTES): state of all keys.
    const STATE: libc::c_ulong = 0x8000_4518 | (BYTES as libc::c_ulong) << 16;

    #[derive(Default)]
    pub struct Keyboard {
        devices: Vec<std::fs::File>,
        names: Vec<std::ffi::OsString>,
        looked: Option<Instant>,
    }
    impl Keyboard {
        /// Notices keyboards that are plugged in later.
        fn look(&mut self) {
            if self
                .looked
                .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
            {
                return;
            }
            self.looked = Some(Instant::now());
            let Ok(dir) = std::fs::read_dir("/dev/input") else {
                return;
            };
            let mut names: Vec<_> = dir
                .flatten()
                .map(|e| e.file_name())
                .filter(|n| n.to_string_lossy().starts_with("event"))
                .collect();
            names.sort();
            if names == self.names && !self.devices.is_empty() {
                return;
            }
            self.devices = names
                .iter()
                .filter_map(|n| {
                    std::fs::File::open(std::path::Path::new("/dev/input").join(n)).ok()
                })
                .collect();
            self.names = names;
        }
        fn states(&mut self) -> Vec<[u8; BYTES]> {
            self.look();
            let mut all = vec![];
            self.devices.retain(|f| {
                let mut s = [0u8; BYTES];
                // SAFETY: the kernel writes at most the BYTES named in STATE.
                let n = unsafe { libc::ioctl(f.as_raw_fd(), STATE as _, s.as_mut_ptr()) };
                if n >= 0 {
                    all.push(s)
                }
                n >= 0
            });
            all
        }
        pub fn ready(&mut self) -> bool {
            self.look();
            !self.devices.is_empty()
        }
        pub fn ask(&mut self) {}
        pub fn down(&mut self, code: u16) -> bool {
            let (byte, bit) = (code as usize / 8, code % 8);
            byte < BYTES && self.states().iter().any(|s| s[byte] & 1 << bit != 0)
        }
        /// Keyboard, and mouse from the middle button on.
        pub fn pressed(&mut self) -> Vec<u16> {
            let states = self.states();
            (1..=255)
                .chain(0x112..=0x117)
                .filter(|c: &u16| {
                    states
                        .iter()
                        .any(|s| s[*c as usize / 8] & 1 << (c % 8) != 0)
                })
                .collect()
        }
    }
    pub const NAMES: &[(u16, &str)] = &[
        (59, "F1"),
        (60, "F2"),
        (61, "F3"),
        (62, "F4"),
        (63, "F5"),
        (64, "F6"),
        (65, "F7"),
        (66, "F8"),
        (67, "F9"),
        (68, "F10"),
        (87, "F11"),
        (88, "F12"),
        (183, "F13"),
        (184, "F14"),
        (185, "F15"),
        (186, "F16"),
        (187, "F17"),
        (188, "F18"),
        (189, "F19"),
        (190, "F20"),
        (191, "F21"),
        (192, "F22"),
        (193, "F23"),
        (194, "F24"),
        (29, "Ctrl L"),
        (97, "Ctrl R"),
        (42, "Shift L"),
        (54, "Shift R"),
        (56, "Alt L"),
        (100, "Alt Gr"),
        (125, "Super L"),
        (126, "Super R"),
        (127, "Menu"),
        (58, "Caps Lock"),
        (57, "Space"),
        (28, "Enter"),
        (15, "Tab"),
        (14, "Backspace"),
        (110, "Insert"),
        (111, "Delete"),
        (102, "Home"),
        (107, "End"),
        (104, "Page Up"),
        (109, "Page Down"),
        (103, "↑"),
        (108, "↓"),
        (105, "←"),
        (106, "→"),
        (69, "Num Lock"),
        (70, "Scroll Lock"),
        (99, "Print"),
        (119, "Pause"),
        (96, "Num Enter"),
        (82, "Num 0"),
        (79, "Num 1"),
        (80, "Num 2"),
        (81, "Num 3"),
        (75, "Num 4"),
        (76, "Num 5"),
        (77, "Num 6"),
        (71, "Num 7"),
        (72, "Num 8"),
        (73, "Num 9"),
        (78, "Num +"),
        (74, "Num -"),
        (55, "Num *"),
        (98, "Num /"),
        (83, "Num ,"),
        (0x112, "Mouse 3"),
        (0x113, "Mouse 4"),
        (0x114, "Mouse 5"),
        (0x115, "Mouse 6"),
        (0x116, "Mouse 7"),
        (0x117, "Mouse 8"),
    ];
}
#[cfg(windows)]
mod system {
    //! Asking needs no rights, except for windows of programs that run as
    //! administrator: their keys are visible to administrators only.
    pub const DEFAULT: u16 = 0x77;
    pub const ESCAPE: u16 = 0x1b;
    pub const CTRL_L: u16 = 0xa2;
    pub const ALT_GR: u16 = 0xa5;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(key: i32) -> i16;
    }
    #[derive(Default)]
    pub struct Keyboard;
    impl Keyboard {
        pub fn ready(&mut self) -> bool {
            true
        }
        pub fn ask(&mut self) {}
        pub fn down(&mut self, code: u16) -> bool {
            // SAFETY: a plain question. The highest bit means "down now"; the
            // lowest one, "pressed since the last call", is unreliable.
            unsafe { GetAsyncKeyState(code as i32) < 0 }
        }
        pub fn pressed(&mut self) -> Vec<u16> {
            // Without the left and right mouse button, and without the codes
            // for "any Shift", "any Ctrl" and "any Alt": those would hide which
            // side it was. 0xe7 is text from other programs, not a key.
            (4..=0xfe)
                .filter(|c| !matches!(c, 0x07 | 0x10..=0x12 | 0xe7))
                .filter(|c| self.down(*c))
                .collect()
        }
    }
    pub const NAMES: &[(u16, &str)] = &[
        (0x70, "F1"),
        (0x71, "F2"),
        (0x72, "F3"),
        (0x73, "F4"),
        (0x74, "F5"),
        (0x75, "F6"),
        (0x76, "F7"),
        (0x77, "F8"),
        (0x78, "F9"),
        (0x79, "F10"),
        (0x7a, "F11"),
        (0x7b, "F12"),
        (0x7c, "F13"),
        (0x7d, "F14"),
        (0x7e, "F15"),
        (0x7f, "F16"),
        (0x80, "F17"),
        (0x81, "F18"),
        (0x82, "F19"),
        (0x83, "F20"),
        (0x84, "F21"),
        (0x85, "F22"),
        (0x86, "F23"),
        (0x87, "F24"),
        (0xa0, "Shift L"),
        (0xa1, "Shift R"),
        (0xa2, "Ctrl L"),
        (0xa3, "Ctrl R"),
        (0xa4, "Alt L"),
        (0xa5, "Alt Gr"),
        (0x5b, "Win L"),
        (0x5c, "Win R"),
        (0x5d, "Menu"),
        (0x14, "Caps Lock"),
        (0x20, "Space"),
        (0x0d, "Enter"),
        (0x09, "Tab"),
        (0x08, "Backspace"),
        (0x2d, "Insert"),
        (0x2e, "Delete"),
        (0x24, "Home"),
        (0x23, "End"),
        (0x21, "Page Up"),
        (0x22, "Page Down"),
        (0x26, "↑"),
        (0x28, "↓"),
        (0x25, "←"),
        (0x27, "→"),
        (0x90, "Num Lock"),
        (0x91, "Scroll Lock"),
        (0x2c, "Print"),
        (0x13, "Pause"),
        (0x60, "Num 0"),
        (0x61, "Num 1"),
        (0x62, "Num 2"),
        (0x63, "Num 3"),
        (0x64, "Num 4"),
        (0x65, "Num 5"),
        (0x66, "Num 6"),
        (0x67, "Num 7"),
        (0x68, "Num 8"),
        (0x69, "Num 9"),
        (0x6b, "Num +"),
        (0x6d, "Num -"),
        (0x6a, "Num *"),
        (0x6f, "Num /"),
        (0x6e, "Num ,"),
        (0x04, "Mouse 3"),
        (0x05, "Mouse 4"),
        (0x06, "Mouse 5"),
    ];
}
#[cfg(target_os = "macos")]
mod system {
    //! Needs the permission "Input Monitoring". Until then only the window
    //! itself sees the key.
    pub const DEFAULT: u16 = 100;
    pub const ESCAPE: u16 = 53;
    pub const CTRL_L: u16 = 59;
    pub const ALT_GR: u16 = 61;
    /// Mouse buttons, counted from the left one.
    const MOUSE: u16 = 0x800;
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
        fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
        fn CGPreflightListenEventAccess() -> bool;
        fn CGRequestListenEventAccess() -> bool;
    }
    #[derive(Default)]
    pub struct Keyboard;
    impl Keyboard {
        pub fn ready(&mut self) -> bool {
            // SAFETY: plain questions without pointers, here and below.
            unsafe { CGPreflightListenEventAccess() }
        }
        pub fn ask(&mut self) {
            if !self.ready() {
                unsafe { CGRequestListenEventAccess() };
            }
        }
        pub fn down(&mut self, code: u16) -> bool {
            unsafe {
                if code >= MOUSE {
                    CGEventSourceButtonState(0, (code - MOUSE) as u32)
                } else {
                    CGEventSourceKeyState(0, code)
                }
            }
        }
        pub fn pressed(&mut self) -> Vec<u16> {
            (0..=127)
                .chain(MOUSE + 2..=MOUSE + 7)
                .filter(|c| self.down(*c))
                .collect()
        }
    }
    pub const NAMES: &[(u16, &str)] = &[
        (122, "F1"),
        (120, "F2"),
        (99, "F3"),
        (118, "F4"),
        (96, "F5"),
        (97, "F6"),
        (98, "F7"),
        (100, "F8"),
        (101, "F9"),
        (109, "F10"),
        (103, "F11"),
        (111, "F12"),
        (105, "F13"),
        (107, "F14"),
        (113, "F15"),
        (106, "F16"),
        (64, "F17"),
        (79, "F18"),
        (80, "F19"),
        (90, "F20"),
        (54, "Cmd R"),
        (55, "Cmd L"),
        (56, "Shift L"),
        (60, "Shift R"),
        (57, "Caps Lock"),
        (58, "Option L"),
        (61, "Option R"),
        (59, "Ctrl L"),
        (62, "Ctrl R"),
        (63, "Fn"),
        (49, "Space"),
        (36, "Enter"),
        (48, "Tab"),
        (51, "Backspace"),
        (117, "Delete"),
        (115, "Home"),
        (119, "End"),
        (116, "Page Up"),
        (121, "Page Down"),
        (126, "↑"),
        (125, "↓"),
        (123, "←"),
        (124, "→"),
        (0x802, "Mouse 3"),
        (0x803, "Mouse 4"),
        (0x804, "Mouse 5"),
        (0x805, "Mouse 6"),
        (0x806, "Mouse 7"),
        (0x807, "Mouse 8"),
    ];
}
#[test]
fn altgr_is_not_mistaken_for_ctrl() {
    use system::*;
    let now = Instant::now();
    let later = now + SETTLE;
    let mut k = Keys::default();
    assert_eq!(k.pick(&[], now), None);
    // The invented Ctrl comes first, the real AltGr a moment later.
    assert_eq!(k.pick(&[CTRL_L], now), None);
    assert_eq!(k.pick(&[CTRL_L, ALT_GR], now), Some(Some(ALT_GR)));
    // A short tap on a real Ctrl counts, too.
    k.first = None;
    assert_eq!(k.pick(&[CTRL_L], now), None);
    assert_eq!(k.pick(&[], later), Some(Some(CTRL_L)));
    k.first = None;
    assert_eq!(k.pick(&[ESCAPE], now), None);
    assert_eq!(k.pick(&[ESCAPE], later), Some(None));
    assert_eq!(name(0), name(DEFAULT));
}
/// Presses a key without meaning on a made-up keyboard.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "Needs access to /dev/uinput and the group input."]
fn sees_a_key_wherever_it_is_pressed() {
    use std::io::Write;
    use std::os::fd::AsRawFd;
    const KEY: u16 = 196;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/uinput")
        .unwrap();
    // UI_SET_EVBIT, UI_SET_KEYBIT, then name and ids as `uinput_user_dev`.
    let call = |request: libc::c_ulong, value: libc::c_int| {
        // SAFETY: these requests take a number, not a pointer.
        assert!(unsafe { libc::ioctl(f.as_raw_fd(), request as _, value) } >= 0);
    };
    call(0x4004_5564, 1);
    call(0x4004_5565, KEY as i32);
    let mut device = [0u8; 1116];
    device[..14].copy_from_slice(b"wyrmchime-test");
    device[80] = 6;
    f.write_all(&device).unwrap();
    assert!(unsafe { libc::ioctl(f.as_raw_fd(), 0x5501 as _) } >= 0);
    let send = |f: &mut std::fs::File, down: bool| {
        for (kind, code, value) in [(1u16, KEY, down as i32), (0, 0, 0)] {
            let mut e = [0u8; 24];
            e[16..18].copy_from_slice(&kind.to_ne_bytes());
            e[18..20].copy_from_slice(&code.to_ne_bytes());
            e[20..].copy_from_slice(&value.to_ne_bytes());
            f.write_all(&e).unwrap();
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    std::thread::sleep(Duration::from_millis(700));
    let mut k = Keys::default();
    assert!(k.global() && !k.down(KEY));
    k.record();
    assert_eq!(k.recorded(), None);
    send(&mut f, true);
    assert!(k.down(KEY));
    assert_eq!(k.recorded(), None);
    std::thread::sleep(SETTLE);
    assert_eq!(k.recorded(), Some(Some(KEY)));
    // Held when recording starts: not meant.
    k.record();
    std::thread::sleep(SETTLE);
    assert_eq!(k.recorded(), None);
    send(&mut f, false);
    assert!(!k.down(KEY));
}
