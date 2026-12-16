use crate::config::{BarColor, Fill, Profile, TpsWindow};
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grade {
    Good,
    Medium,
    Low,
    Neutral,
}

/// Match the Java text thresholds exactly (its bar boundaries differ).
pub fn tps_grade(tps: f64) -> Grade {
    if tps >= 18.5 {
        Grade::Good
    } else if tps > 15. {
        Grade::Medium
    } else {
        Grade::Low
    }
}
pub fn mspt_grade(mspt: f64) -> Grade {
    if mspt <= 25. {
        Grade::Good
    } else if mspt <= 40. {
        Grade::Medium
    } else {
        Grade::Low
    }
}
pub fn ping_grade(ping: u32) -> Grade {
    if ping < 100 {
        Grade::Good
    } else if ping < 250 {
        Grade::Medium
    } else {
        Grade::Low
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HostStats {
    pub cpus: Option<u32>,
    pub ram_bytes: Option<(u64, u64)>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Snapshot {
    pub tps: f64,
    pub mspt: f64,
    pub target: f64,
    pub ping: u32,
    pub players: u32,
    pub max_players: u32,
    pub host: HostStats,
}

impl Snapshot {
    /// Pumpkin get_tps() is a throughput estimate (1000 / MSPT); an idle server
    /// can report thousands of TPS unless capped like its built-in /tps command.
    pub fn new(capacity: f64, mspt: f64, target: f64, frozen: bool) -> Self {
        let target = if target.is_finite() && target > 0. {
            target
        } else {
            20.
        };
        let tps = if frozen || !capacity.is_finite() {
            0.
        } else {
            capacity.clamp(0., target)
        };
        let mspt = if mspt.is_finite() { mspt.max(0.) } else { 0. };
        Self {
            tps,
            mspt,
            target,
            ..Self::default()
        }
    }
    pub fn bar(&self, profile: &Profile) -> (f32, BarColor) {
        let is_tps = matches!(profile.fill, Fill::Tps | Fill::ReverseTps);
        let x = if is_tps {
            self.tps / self.target
        } else {
            self.mspt * self.target / 1000.
        };
        let x = x.clamp(0., 1.);
        let progress = if matches!(profile.fill, Fill::ReverseTps | Fill::ReverseMspt) {
            1. - x
        } else {
            x
        };
        // Normalize the original thresholds to the configured Pumpkin tick rate.
        let idx = if is_tps {
            if x > 0.925 {
                0
            } else if x > 0.75 {
                1
            } else {
                2
            }
        } else if x < 0.5 {
            0
        } else if x < 0.8 {
            1
        } else {
            2
        };
        (progress as f32, profile.colors[idx])
    }
}

/// Wall-clock TPS windows use completed ticks, never 1000 / average work time.
/// Keep one observation near each 250 ms, including when no players are online.
#[derive(Default, Debug)]
pub struct History {
    points: VecDeque<(u64, i32)>,
    latest: Option<(u64, i32)>,
    // Server capacity changes or freezing invalidate the rolling display window.
    rate_since: Option<(f64, u64)>,
}
pub const WINDOWS: [u64; 4] = [5, 60, 300, 900];
impl History {
    pub fn push(&mut self, now: u64, count: i32) {
        if self.latest.is_some_and(|(t, n)| count < n || now < t) {
            self.points.clear();
            self.rate_since = None;
        }
        // Retain the live endpoint even if a 250 ms sample isn't due yet.
        self.latest = Some((now, count));
        if self.points.back().is_none_or(|(t, _)| now - t >= 250) {
            self.points.push_back((now, count));
            while self.points.len() > 3602
                || self.points.get(1).is_some_and(|(t, _)| now - t >= 900_000)
            {
                self.points.pop_front();
            }
        }
    }
    /// For the original one-minute display use observed wall time, not merely
    /// the inverse of CPU time. Never mix periods at two different tick rates.
    pub fn observe(
        &mut self,
        now: u64,
        count: i32,
        s: &mut Snapshot,
        frozen: bool,
        window: TpsWindow,
    ) {
        self.push(now, count);
        if frozen {
            self.rate_since = None;
            s.tps = 0.;
            return;
        }
        let (rate, since) = *self.rate_since.get_or_insert((s.target, now));
        if rate != s.target {
            self.rate_since = Some((s.target, now));
            return;
        }
        let i = match window {
            TpsWindow::Current => return,
            TpsWindow::FiveSeconds => 0,
            TpsWindow::Minute => 1,
            TpsWindow::FiveMinutes => 2,
            TpsWindow::FifteenMinutes => 3,
        };
        if now - since >= WINDOWS[i] * 1000
            && let Some(measured) = self.windows()[i]
        {
            s.tps = measured.clamp(0., s.target);
        }
    }

    pub fn windows(&self) -> [Option<f64>; 4] {
        WINDOWS.map(|secs| {
            let (now, n) = self.latest?;
            let start = now.checked_sub(secs * 1000)?;
            let pos = self.points.partition_point(|(t, _)| *t <= start);
            let &(then, m) = self.points.get(pos.checked_sub(1)?)?;
            // Interpolate across the two samples straddling the requested instant,
            // not across a different (and variable) elapsed window.
            let &(after, k) = self.points.get(pos)?;
            let fraction = (start - then) as f64 / (after - then) as f64;
            let baseline = f64::from(m) + (f64::from(k) - f64::from(m)) * fraction;
            Some((f64::from(n) - baseline) / secs as f64)
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TickTimes {
    pub samples: usize,
    pub min: f64,
    pub mean: f64,
    pub max: f64,
}
pub fn tick_times(nanos: &[i64]) -> Option<TickTimes> {
    // Pumpkin's 100-element ring starts out zero-filled.
    let mut times = nanos
        .iter()
        .copied()
        .filter(|&n| n > 0)
        .map(|n| n as f64 / 1e6);
    let first = times.next()?;
    let mut r = TickTimes {
        samples: 1,
        min: first,
        mean: first,
        max: first,
    };
    for t in times {
        r.samples += 1;
        r.min = r.min.min(t);
        r.max = r.max.max(t);
        r.mean += t;
    }
    r.mean /= r.samples as f64;
    Some(r)
}

#[derive(Debug, PartialEq)]
pub struct PingPage {
    pub rows: Vec<(String, u32)>,
    pub total: usize,
    pub pages: usize,
    pub average: u64,
}
pub fn ping_page(mut players: Vec<(String, u32)>, page: usize) -> Option<PingPage> {
    let total = players.len();
    let pages = total.div_ceil(10).max(1);
    if page == 0 || page > pages {
        return None;
    }
    players.sort_unstable_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
    let sum: u64 = players.iter().map(|p| u64::from(p.1)).sum();
    let average = (sum + total as u64 / 2) / total.max(1) as u64;
    Some(PingPage {
        rows: players.into_iter().skip((page - 1) * 10).take(10).collect(),
        total,
        pages,
        average,
    })
}
