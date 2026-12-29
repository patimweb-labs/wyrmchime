//! What the server does for a room: decide which commit came first and keep
//! the way in for the next one. All of it is opaque to the server.
use anyhow::{ensure, Result};

/// 64 members with their keys, and room to spare.
const LARGEST: usize = 600_000;
const PART: usize = 50_000;
const PARTS: usize = 12;

#[derive(Default)]
pub struct Room {
    group: Option<(u64, Vec<u8>)>,
    /// Slots that got in with an accepted commit.
    inside: Vec<u8>,
}
/// Collects the parts of a message.
#[derive(Default, Clone)]
pub struct Parts(Vec<Vec<u8>>);
impl Parts {
    pub fn add(&mut self, d: &[u8]) -> Result<Option<Vec<u8>>> {
        let good = d.len() > 2 && d[0] < d[1] && d[1] as usize <= PARTS;
        if !good || d[0] != 0 && self.0.len() != d[0] as usize {
            self.0.clear();
            ensure!(false, "part");
        }
        if d[0] == 0 {
            self.0.clear();
        }
        self.0.push(d[2..].to_vec());
        Ok((self.0.len() == d[1] as usize).then(|| std::mem::take(&mut self.0).concat()))
    }
}
pub fn cut(kind: u8, d: &[u8]) -> Vec<Vec<u8>> {
    let n = d.chunks(PART).count() as u8;
    d.chunks(PART)
        .enumerate()
        .map(|(i, p)| [&[kind, i as u8, n][..], p].concat())
        .collect()
}
pub enum Answer {
    /// For the one who asked.
    Back(Vec<u8>),
    /// For all others inside, and that it was accepted.
    Pass(Vec<u8>),
    Nothing,
}
impl Room {
    pub fn leave(&mut self, slot: u8) {
        self.inside.retain(|s| *s != slot);
        // Nobody is left who holds the keys.
        if self.inside.is_empty() {
            self.group = None;
        }
    }
    pub fn inside(&self, slot: u8) -> bool {
        self.inside.contains(&slot)
    }
    pub fn take(&mut self, slot: u8, d: &[u8]) -> Answer {
        match d.split_first() {
            // Wants in, or starts over.
            Some((1, _)) => {
                self.leave(slot);
                let info = self.group.as_ref().map_or(&[][..], |g| &g.1);
                Answer::Back([&[1], info].concat())
            }
            Some((2, d)) if d.len() >= 12 && d.len() <= LARGEST => {
                let epoch = u64::from_be_bytes(d[..8].try_into().unwrap());
                let n = u32::from_be_bytes(d[8..12].try_into().unwrap()) as usize;
                if d.len() - 12 <= n {
                    return Answer::Nothing;
                }
                let (commit, info) = d[12..].split_at(n);
                let first = match &self.group {
                    None => commit.is_empty() && epoch == 0,
                    Some((now, _)) => !commit.is_empty() && *now == epoch,
                };
                if !first {
                    return Answer::Back(vec![4]);
                }
                let next = epoch + !commit.is_empty() as u64;
                self.group = Some((next, info.to_vec()));
                if !self.inside(slot) {
                    self.inside.push(slot)
                }
                Answer::Pass([&[2], commit].concat())
            }
            _ => Answer::Nothing,
        }
    }
}
