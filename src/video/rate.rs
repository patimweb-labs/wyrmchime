//! Finds the bit rate a line can carry. The round trip growing beyond its
//! usual value means a queue is filling up somewhere, and that would delay the
//! voices too. So the picture gives way before anything is lost.
use crate::net::Health;
use std::time::{Duration, Instant};

const STEP: Duration = Duration::from_millis(500);
pub struct Rate {
    pub bps: u32,
    min: u32,
    max: u32,
    /// Smallest round trip of this and the previous ten seconds.
    base: [Duration; 2],
    turned: Instant,
    checked: Instant,
    good_since: Instant,
    seen: Health,
}
impl Rate {
    pub fn new(start: u32, min: u32, max: u32, now: Instant) -> Self {
        Self {
            bps: start.clamp(min, max),
            min,
            max,
            base: [Duration::MAX; 2],
            turned: now,
            checked: now,
            good_since: now,
            seen: Health::default(),
        }
    }
    pub fn due(&self, now: Instant) -> bool {
        now.duration_since(self.checked) >= STEP
    }
    /// `used` is what was really sent, `held` whether pictures had to wait.
    pub fn update(&mut self, h: Health, used: u32, held: bool, now: Instant) {
        self.checked = now;
        if now.duration_since(self.turned) >= Duration::from_secs(10) {
            self.base = [Duration::MAX, self.base[0]];
            self.turned = now;
        }
        self.base[0] = self.base[0].min(h.rtt);
        let base = self.base[0].min(self.base[1]);
        let sent = h.sent.saturating_sub(self.seen.sent);
        let lost = h.lost.saturating_sub(self.seen.lost);
        let first = self.seen.sent == 0;
        self.seen = h;
        let queue = h.rtt.saturating_sub(base);
        let lossy = !first && sent >= 20 && lost * 100 >= sent * 8;
        if lossy || held || queue > (base / 2).max(Duration::from_millis(50)) {
            self.reduce(used, now);
        } else if now.duration_since(self.good_since) >= Duration::from_millis(1500)
            // Room that was never used says nothing about the line.
            && used as u64 * 2 > self.bps as u64
        {
            self.bps = (self.bps + self.bps / 12 + 20_000).min(self.max);
        }
    }
    pub fn reduce(&mut self, used: u32, now: Instant) {
        let from = self.bps.min(used.max(self.bps / 2));
        self.bps = (from / 100 * 78).clamp(self.min, self.max);
        self.good_since = now;
    }
}
#[test]
fn rate_follows_the_line() {
    // A line with 1 Mbit/s and 40 ms: what does not fit waits in a queue.
    let mut now = Instant::now();
    let mut r = Rate::new(2_500_000, 150_000, 4_000_000, now);
    let (mut queue, mut sent, mut worst) = (0f32, 0, 0f32);
    let mut line = 1_000_000f32;
    let mut sum = 0.;
    for i in 0..240 {
        if i == 120 {
            line = 3_000_000.;
        }
        now += STEP;
        queue = (queue + (r.bps as f32 - line) / 2.).max(0.);
        sent += (r.bps.min(line as u32) / 2 / 9600) as u64;
        let rtt = Duration::from_secs_f32(0.04 + queue / line);
        if i > 20 && i < 120 {
            worst = worst.max(queue / line);
            sum += r.bps as f32 / 99.;
        }
        let h = Health { rtt, sent, lost: 0 };
        r.update(h, r.bps, false, now);
    }
    assert!(sum > 650_000. && sum < 1_050_000., "{sum}");
    assert!(worst < 0.25, "{worst}");
    assert!(r.bps > 1_800_000, "{}", r.bps);
}
