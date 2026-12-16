use super::{Player, Runtime, Server, Text, id, lock};
use crate::{
    config::{BarColor, Channel, Color, Config, Display, Division, Module, Profile, Theme},
    metrics::Snapshot,
    preferences::Preferences,
    render::render,
};
use pumpkin_plugin_api::{
    boss_bar::{BossBar, BossBarColor, BossBarDivision},
    common::RgbColor,
};
use std::{
    collections::BTreeSet,
    sync::{Arc, atomic::Ordering},
};

impl From<BarColor> for BossBarColor {
    fn from(c: BarColor) -> Self {
        match c {
            BarColor::Pink => Self::Pink,
            BarColor::Blue => Self::Blue,
            BarColor::Red => Self::Red,
            BarColor::Green => Self::Green,
            BarColor::Yellow => Self::Yellow,
            BarColor::Purple => Self::Purple,
            BarColor::White => Self::White,
        }
    }
}
impl From<Division> for BossBarDivision {
    fn from(c: Division) -> Self {
        match c {
            Division::Progress => Self::NoDivision,
            Division::Six => Self::Notches6,
            Division::Ten => Self::Notches10,
            Division::Twelve => Self::Notches12,
            Division::Twenty => Self::Notches20,
        }
    }
}
fn rgb(Color(r, g, b): Color) -> RgbColor {
    RgbColor { r, g, b }
}
pub(super) fn line(
    snapshot: &Snapshot,
    modules: &[Module],
    separator: &str,
    theme: &Theme,
) -> Text {
    let mut result = Text::text("");
    for span in render(snapshot, modules, separator, theme) {
        let child = Text::text(&span.text);
        result = result.add_child(if span.colors[0] == span.colors[1] {
            child.color_rgb(rgb(span.colors[0]))
        } else {
            child.gradient(&span.colors.map(rgb))
        });
    }
    result
}

struct VisibleBar {
    handle: BossBar,
    progress: f32,
    color: BarColor,
}
#[derive(Default)]
pub(super) struct Session {
    cfg: Option<Arc<Config>>,
    prefs: Preferences,
    profile: Option<usize>,
    check_at: u64,
    next: [u64; 3],
    visible: [bool; 3],
    boss: Option<VisibleBar>,
}
impl Session {
    fn hide(&mut self, p: &Player, c: Channel) {
        let index = c as usize;
        if std::mem::take(&mut self.visible[index]) {
            match c {
                Channel::Tab => p.set_tab_list_header_footer(Text::text(""), Text::text("")),
                Channel::Actionbar => p.show_actionbar(Text::text("")),
                // Pumpkin removes every viewer on resource drop.
                Channel::Bossbar => self.boss = None,
            }
        }
        self.next[index] = 0;
    }
    pub(super) fn clear(&mut self, p: &Player) {
        for c in Channel::ALL {
            self.hide(p, c);
        }
    }
    async fn bar(
        &mut self,
        p: &Player,
        server: &Server,
        profile: &Profile,
        v: &Snapshot,
        title: Text,
    ) {
        let (progress, color) = v.bar(profile);
        if let Some(b) = &mut self.boss {
            b.handle.set_title(title).await;
            if b.progress != progress {
                b.handle.set_health(progress).await;
                b.progress = progress;
            }
            if b.color != color {
                b.handle.set_color(color.into()).await;
                b.color = color;
            }
        } else if let Some(viewer) = server.get_player_by_uuid(p.get_id()) {
            let handle = BossBar::new(title, color.into(), profile.division.into());
            handle.set_health(progress).await;
            handle.add_player(viewer).await;
            self.boss = Some(VisibleBar {
                handle,
                progress,
                color,
            });
        }
    }
    fn due(&self, now: u64) -> bool {
        self.check_at <= now
            || self
                .visible
                .iter()
                .zip(self.next)
                .any(|(v, t)| *v && now >= t)
    }
}

fn needs_system(d: &Display) -> bool {
    d.modules
        .iter()
        .chain(&d.header)
        .any(|m| matches!(m, Module::Memory | Module::Cpu))
}
impl Runtime {
    pub(super) async fn refresh(&self, server: Server) {
        // WASI-P3 callbacks may overlap. Take exclusive ownership of the session
        // map for this frame, and skip overlapping frames rather than queuing.
        // No locks (or borrowed resources) are held while awaiting host calls.
        let now = self.ms();
        if !self.running.load(Ordering::Relaxed)
            || (now < *lock(&self.next_poll) && lock(&self.dirty).is_empty())
        {
            return;
        }
        let Some(mut sessions) = lock(&self.sessions).take() else {
            return;
        };
        // Probe new connections and sample history at least four times per second
        // at normal tick rates, without walking the player list on every tick.
        let mut next_poll = now + 250;
        let cfg = self.config();
        let dirty = std::mem::take(&mut *lock(&self.dirty));
        let info = server.get_tick_info();
        let mut snapshot = Self::snapshot(&server, &info);
        lock(&self.history).observe(
            now,
            info.tick_count,
            &mut snapshot,
            info.is_frozen,
            cfg.tps_window,
        );
        let mut live = BTreeSet::new();
        for p in server.get_all_players() {
            let key = id(&p);
            live.insert(key);
            let s = sessions.entry(key).or_default();
            let changed = s.cfg.as_ref().is_none_or(|v| !Arc::ptr_eq(v, &cfg));
            let toggled = dirty.contains(&key);
            if !changed && !toggled && !s.due(now) {
                continue;
            }
            if changed || toggled || s.check_at <= now {
                let profile = Self::profile(&cfg, &p).await;
                if changed || profile != s.profile {
                    s.clear(&p);
                }
                if changed || toggled {
                    s.prefs = Preferences::read(&self.dir, key).unwrap_or(Preferences::HIDDEN);
                    s.cfg = Some(cfg.clone());
                }
                s.profile = profile;
                s.check_at = now + 1000;
            }
            let Some(index) = s.profile else { continue };
            let profile = &cfg.profiles[index];
            snapshot.ping = p.get_ping();
            for c in Channel::ALL {
                let d = profile.display(c);
                let i = c as usize;
                if !s.prefs.enabled(c, profile) || (c == Channel::Tab && p.as_java().is_none()) {
                    s.hide(&p, c);
                    continue;
                }
                if now < s.next[i] {
                    continue;
                }
                if needs_system(d) {
                    snapshot.host = self.system(&server);
                }
                let theme = &cfg.themes[&d.theme];
                let message = line(&snapshot, &d.modules, &d.separator, theme);
                match c {
                    Channel::Tab => p.set_tab_list_header_footer(
                        line(&snapshot, &d.header, &d.separator, theme),
                        message,
                    ),
                    Channel::Actionbar => p.show_actionbar(message),
                    Channel::Bossbar => s.bar(&p, &server, profile, &snapshot, message).await,
                }
                s.visible[i] = true;
                s.next[i] = now + d.update_ms;
            }
            if !self.running.load(Ordering::Relaxed) {
                s.clear(&p);
            }
        }
        sessions.retain(|id, _| live.contains(id));
        if self.running.load(Ordering::Relaxed) {
            for key in std::mem::take(&mut *lock(&self.departed)) {
                sessions.remove(&key);
            }
            for s in sessions.values() {
                next_poll = next_poll.min(s.check_at);
                for (visible, time) in s.visible.iter().zip(s.next) {
                    if *visible {
                        next_poll = next_poll.min(time);
                    }
                }
            }
            *lock(&self.next_poll) = next_poll;
            *lock(&self.sessions) = Some(sessions);
        } else {
            for p in server.get_all_players() {
                if let Some(mut s) = sessions.remove(&id(&p)) {
                    s.clear(&p);
                }
            }
        }
    }
}
