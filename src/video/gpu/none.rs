//! Linux: many distributions leave H.264 out of their drivers, so the
//! processor does the work there.
use anyhow::{bail, Result};

pub enum Coder {}
impl Coder {
    pub fn open(_: usize, _: usize, _: f32, _: u32, _: bool) -> Result<Self> {
        bail!("not supported")
    }
    pub fn set_rate(&mut self, _: u32) {
        match *self {}
    }
    pub fn encode(&mut self, _: [&[u8]; 3], _: bool, _: u64) -> Result<Vec<Vec<u8>>> {
        match *self {}
    }
}
