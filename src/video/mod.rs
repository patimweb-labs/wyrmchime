//! Camera and screen pictures: capture, effects, H.264 and rate control.
//! Everything here runs on threads of its own, never on the voice thread.
pub mod camera;
pub mod codec;
pub mod effects;
pub mod frame;
pub mod gpu;
pub mod player;
pub mod publish;
pub mod rate;
pub mod scenes;
pub mod viewer;

use frame::Frame;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// What is seen behind the person.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Background {
    #[default]
    None,
    /// 1 light, 2 strong.
    Blur(u8),
    /// One of [`scenes::NAMES`].
    Scene(u8),
    /// File name inside the folder for own backgrounds.
    File(String),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    #[default]
    Card,
    Circle,
    /// Only the person, without any background.
    Cutout,
}
/// The own camera inside the shared screen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Overlay {
    pub on: bool,
    pub shape: Shape,
    /// 0 top left, 1 top right, 2 bottom left, 3 bottom right.
    pub corner: u8,
    /// 0 small to 2 large.
    pub size: u8,
}
impl Default for Overlay {
    fn default() -> Self {
        Self {
            on: false,
            shape: Shape::Card,
            corner: 3,
            size: 1,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Empty: the first camera.
    pub camera: String,
    pub hd: bool,
    pub background: Background,
    pub overlay: Overlay,
    /// Shared screen: smooth motion instead of sharp text.
    pub motion: bool,
    /// Encode on the graphics card, where that is possible.
    pub gpu: bool,
    /// Show the cameras of the others.
    pub receive: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            camera: String::new(),
            hd: false,
            background: Background::None,
            overlay: Overlay::default(),
            motion: false,
            gpu: false,
            receive: true,
        }
    }
}
/// A picture and, if an effect asked for it, where the person is.
pub struct Shot {
    pub frame: Frame,
    /// One byte per pixel, 255 for the person.
    pub mask: Option<Vec<u8>>,
}
/// Holds the newest picture only. Whoever is slow skips pictures.
#[derive(Default)]
pub struct Slot(Mutex<(u64, Option<Arc<Shot>>)>);
impl Slot {
    pub fn put(&self, shot: Shot) {
        let mut s = self.0.lock().unwrap();
        s.0 += 1;
        s.1 = Some(Arc::new(shot));
    }
    pub fn clear(&self) {
        self.0.lock().unwrap().1 = None;
    }
    pub fn get(&self) -> (u64, Option<Arc<Shot>>) {
        self.0.lock().unwrap().clone()
    }
}
pub type Live = Arc<Mutex<Settings>>;
