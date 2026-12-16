use std::{fs, path::PathBuf};
use tabtps::{
    config::{BarColor, Channel, Color, Config, DEFAULT_CONFIG, Fill, Module, TpsWindow},
    metrics::{
        Grade, History, HostStats, Snapshot, mspt_grade, ping_grade, ping_page, tick_times,
        tps_grade,
    },
    preferences::Preferences,
    render::render,
};

fn defaults() -> Config {
    Config::parse(DEFAULT_CONFIG).unwrap()
}
fn scratch(case: &str) -> PathBuf {
    std::env::temp_dir().join(format!("tabtps-{case}-{}", std::process::id()))
}

#[test]
fn display_defaults_match_upstream() {
    let cfg = defaults();
    let p = &cfg.profiles[0];
    assert_eq!(cfg.tps_window, TpsWindow::Minute);
    assert_eq!(p.tab.modules, [Module::Tps, Module::Mspt]);
    assert!(p.tab.header.is_empty());
    assert_eq!(p.bossbar.modules, [Module::Tps, Module::Mspt, Module::Ping]);
    assert_eq!(p.actionbar.modules, p.bossbar.modules);
    for c in Channel::ALL {
        let d = p.display(c);
        assert!(d.allow && !d.enable_on_login);
        assert_eq!(d.update_ms, 250);
    }
}

#[test]
fn named_rgb_and_gradients() {
    assert_eq!(
        Color::try_from("DARK_AQUA".to_string()).unwrap(),
        Color(0, 170, 170)
    );
    assert_eq!(
        Color::try_from("#aB30ef".to_string()).unwrap(),
        Color(171, 48, 239)
    );
    for bad in ["green!", "x", "§f", "#ABC", "#✕123", "#+00000", "#xx1212"] {
        assert!(Color::try_from(bad.to_string()).is_err());
    }
    let cfg = defaults();
    let theme = &cfg.themes["default"];
    let render = render(
        &Snapshot::new(10000., 42., 20., false),
        &[Module::Tps, Module::Mspt],
        " | ",
        theme,
    );
    assert_eq!(render[2].colors, theme.good);
    assert_eq!(render[6].colors, theme.low);
    assert_eq!(
        render.into_iter().map(|s| s.text).collect::<String>(),
        "TPS: 20.00 | MSPT: 42.00"
    );
}

#[test]
fn config_rejects_malformed_settings() {
    for (from, to) in [
        ("tps_window = \"1m\"", "tps_window = \"4m\""),
        ("update_ms = 250", "update_ms = 0"),
        ("update_ms = 250", "update_ms = 60001"),
        ("enable_on_login = false", "unlisted = true"),
        ("NOTCHED_20", "NOTCHED_4"),
        ("tabtps:defaultdisplay", "tabtps:reload"),
        ("tabtps:defaultdisplay", "tabtps:profile.bad/path"),
        ("tabtps:defaultdisplay", "tabtps:profile.bad:node"),
        ("theme = \"default\"", "theme = \"other\""),
        ("\"ping\"", "\"unknown\""),
        ("separator = \" \"", "separator = \"\\n\""),
    ] {
        assert!(
            Config::parse(&DEFAULT_CONFIG.replace(from, to)).is_err(),
            "{to}"
        );
    }
}

#[test]
fn profile_order_empty_fallback_and_duplicate_protection() {
    let section = &DEFAULT_CONFIG[DEFAULT_CONFIG.find("[[profiles]]").unwrap()..];
    let multiple = format!(
        "{}\n{}",
        DEFAULT_CONFIG.replace("tabtps:defaultdisplay", "tabtps:profile.vip"),
        section.replace("tabtps:defaultdisplay", "")
    );
    let cfg = Config::parse(&multiple).unwrap();
    assert_eq!(cfg.profiles[0].permission, "tabtps:profile.vip");
    assert_eq!(cfg.profiles[1].permission, "");
    assert!(Config::parse(&format!("{multiple}\n{section}")).is_err());
    assert!(Config::parse(&format!("{DEFAULT_CONFIG}\n{section}")).is_err());
    assert_eq!(
        Config::parse(&DEFAULT_CONFIG.replace("tabtps:defaultdisplay", "tabtps.defaultdisplay"))
            .unwrap()
            .profiles[0]
            .permission,
        "tabtps:defaultdisplay"
    );
}

#[test]
fn invalid_config_is_not_overwritten() {
    let dir = scratch("invalid");
    Config::load(&dir, true).unwrap();
    let path = dir.join("tabtps.toml");
    fs::write(&path, "broken ===").unwrap();
    for create in [false, true] {
        assert!(Config::load(&dir, create).is_err());
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), "broken ===");
    fs::write(&path, vec![b' '; 128 * 1024 + 1]).unwrap();
    assert!(Config::load(&dir, false).is_err());
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn preferences_survive_reopen_are_independent_and_follow_policy() {
    let dir = scratch("prefs");
    let mut p = defaults().profiles.remove(0);
    let mut prefs = Preferences::read(&dir, 42).unwrap();
    for c in Channel::ALL {
        assert!(!prefs.enabled(c, &p));
        prefs = prefs.toggled(c, &p).unwrap();
        prefs.write(&dir, 42).unwrap();
        assert_eq!(Preferences::read(&dir, 42).unwrap(), prefs);
        assert!(prefs.enabled(c, &p));
    }
    assert_eq!(Preferences::read(&dir, 55).unwrap(), Preferences::default());
    p.bossbar.allow = false;
    assert!(!prefs.enabled(Channel::Bossbar, &p));
    assert!(prefs.toggled(Channel::Bossbar, &p).is_none());
    p.tab.enable_on_login = true;
    assert!(Preferences::default().enabled(Channel::Tab, &p));
    assert!(!Preferences::HIDDEN.enabled(Channel::Tab, &p));
    assert!(
        !prefs
            .toggled(Channel::Tab, &p)
            .unwrap()
            .enabled(Channel::Tab, &p)
    );
    let path = dir.join("players/0000000000000000000000000000002a.txt");
    for value in ["0", "1x1", "1111"] {
        fs::write(&path, value).unwrap();
        assert!(Preferences::read(&dir, 42).is_err());
    }
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir.join("players")).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn java_color_boundaries() {
    assert_eq!(
        [15., 15.01, 18.49, 18.5].map(tps_grade),
        [Grade::Low, Grade::Medium, Grade::Medium, Grade::Good]
    );
    assert_eq!(
        [25., 25.01, 40., 40.01].map(mspt_grade),
        [Grade::Good, Grade::Medium, Grade::Medium, Grade::Low]
    );
    assert_eq!(
        [99, 100, 249, 250].map(ping_grade),
        [Grade::Good, Grade::Medium, Grade::Medium, Grade::Low]
    );
}

#[test]
fn bossbar_modes_thresholds_and_dynamic_tick_rate() {
    let mut p = defaults().profiles.remove(0);
    for (mode, expected, color) in [
        (Fill::Mspt, 0.5, BarColor::Yellow),
        (Fill::ReverseMspt, 0.5, BarColor::Yellow),
        (Fill::Tps, 0.75, BarColor::Red),
        (Fill::ReverseTps, 0.25, BarColor::Red),
    ] {
        p.fill = mode;
        assert_eq!(
            Snapshot::new(15., 25., 20., false).bar(&p),
            (expected, color)
        );
        assert_eq!(
            Snapshot::new(30., 12.5, 40., false).bar(&p),
            (expected, color)
        );
    }
    p.fill = Fill::Mspt;
    assert_eq!(
        Snapshot::new(8., 40., 20., false).bar(&p),
        (0.8, BarColor::Red)
    );
    p.fill = Fill::Tps;
    assert_eq!(
        Snapshot::new(18.5, 1., 20., false).bar(&p),
        (0.925, BarColor::Yellow)
    );
    p.fill = Fill::ReverseMspt;
    assert_eq!(
        Snapshot::new(3., 100., 20., false).bar(&p),
        (0., BarColor::Red)
    );
}

#[test]
fn idle_frozen_nan_and_infinite_samples() {
    let p = defaults().profiles.remove(0);
    assert_eq!(Snapshot::new(4321., 0.25, 20., false).tps, 20.);
    assert_eq!(Snapshot::new(19., 28., 20., true).tps, 0.);
    for x in [f64::NAN, f64::INFINITY, -10., 0.] {
        let s = Snapshot::new(x, x, x, false);
        assert_eq!((s.tps, s.mspt, s.target), (0., 0., 20.));
        assert!((0.0..=1.0).contains(&s.bar(&p).0));
    }
}

#[test]
fn true_rolling_windows_and_counter_reset() {
    let mut history = History::default();
    for tick in 0..=18000 {
        history.push(tick * 50, tick as i32);
    }
    assert_eq!(history.windows(), [Some(20.); 4]);
    for tick in 1..=50 {
        history.push(900_000 + tick * 100, 18000 + tick as i32);
    }
    let windows = history.windows();
    assert_eq!(windows[0], Some(10.));
    assert!(windows[1].unwrap() > 19.);
    history.push(905_500, 0);
    assert_eq!(history.windows(), [None; 4]);
    history.push(906_000, 10);
    history.push(905_000, 11);
    assert_eq!(history.windows(), [None; 4]);
}

#[test]
fn tick_stats_ignore_empty_slots_and_use_nanoseconds() {
    assert_eq!(tick_times(&[0, -2]), None);
    let t = tick_times(&[0, 250_000, 500_000, 750_000]).unwrap();
    assert_eq!((t.samples, t.min, t.mean, t.max), (3, 0.25, 0.5, 0.75));
}

#[test]
fn ping_summary_is_paginated_sorted_and_overflow_safe() {
    let users = (0..22)
        .rev()
        .map(|i| (format!("U{i:02}"), i))
        .collect::<Vec<_>>();
    let p = ping_page(users.clone(), 3).unwrap();
    assert_eq!((p.total, p.pages, p.average), (22, 3, 11));
    assert_eq!(p.rows, vec![("U20".into(), 20), ("U21".into(), 21)]);
    assert!(ping_page(users.clone(), 0).is_none());
    assert!(ping_page(users, 4).is_none());
    assert_eq!(ping_page(vec![], 1).unwrap().average, 0);
    assert_eq!(
        ping_page(vec![("B".into(), u32::MAX), ("A".into(), u32::MAX)], 1)
            .unwrap()
            .average,
        u64::from(u32::MAX)
    );
}

#[test]
fn optional_system_metrics_are_explicit_not_fabricated() {
    let cfg = defaults();
    let t = &cfg.themes["default"];
    let mut s = Snapshot::new(20., 30., 20., false);
    let format = |v: &Snapshot| {
        render(v, &[Module::Cpu, Module::Memory, Module::Players], " / ", t)
            .into_iter()
            .map(|s| s.text)
            .collect::<String>()
    };
    assert_eq!(format(&s), "Logical CPUs: N/A / Host RAM: N/A / Players: 0");
    s.host = HostStats {
        cpus: Some(9),
        ram_bytes: Some((1048576, 8388608)),
    };
    s.players = 3;
    s.max_players = 50;
    assert_eq!(
        format(&s),
        "Logical CPUs: 9 / Host RAM: 1/8 MiB / Players: 3/50"
    );
}

#[test]
fn synthetic_day_of_ticks_and_256_player_frames() {
    let mut h = History::default();
    for i in 0..=1_728_000 {
        h.push(i * 50, i as i32);
    }
    assert_eq!(h.windows(), [Some(20.); 4]);
    let cfg = defaults();
    let t = &cfg.themes["default"];
    let p = &cfg.profiles[0];
    let mut frames = 0;
    for i in 0..240 {
        let mut s = Snapshot::new(20., f64::from(i % 90), 20., false);
        for j in 0..256 {
            s.ping = j;
            for channel in Channel::ALL {
                let d = p.display(channel);
                let spans = render(&s, &d.modules, &d.separator, t);
                assert_eq!(spans.len(), d.modules.len() * 4 - 1);
                assert!((0.0..=1.0).contains(&s.bar(p).0));
                frames += 1;
            }
        }
    }
    assert_eq!(frames, 184_320);
}

#[test]
fn irregular_samples_interpolate_the_start_and_refresh_the_live_endpoint() {
    let mut h = History::default();
    for tick in 0..=102 {
        h.push(1000 + tick * 50, tick as i32);
        assert_eq!(h.windows()[0], (tick >= 100).then_some(20.));
    }
    h.push(6200, 100);
    assert_eq!(h.windows(), [None; 4]);
}

#[test]
fn lag_not_explained_by_mspt_is_visible_after_warmup() {
    for (window, secs) in [
        (TpsWindow::FiveSeconds, 5),
        (TpsWindow::Minute, 60),
        (TpsWindow::FiveMinutes, 300),
        (TpsWindow::FifteenMinutes, 900),
    ] {
        let mut h = History::default();
        let nominal = Snapshot::new(1000., 1., 20., false);
        let mut s = nominal;
        for tick in 0..=secs * 10 {
            s = nominal;
            h.observe(tick * 100, tick as i32, &mut s, false, window);
            if tick < secs * 10 {
                assert_eq!(s.tps, 20.);
            }
        }
        assert_eq!(s.tps, 10.);
        let now = secs * 1000;
        let tick = secs as i32 * 10;
        s = nominal;
        h.observe(now + 50, tick + 1, &mut s, false, TpsWindow::Current);
        assert_eq!(s.tps, 20.);
        s = Snapshot::new(500., 2., 12., false);
        h.observe(now + 150, tick + 2, &mut s, false, window);
        assert_eq!(s.tps, 12.);
        h.observe(now + 250, tick + 3, &mut s, true, window);
        assert_eq!(s.tps, 0.);
        s = nominal;
        h.observe(now + 300, tick + 4, &mut s, false, window);
        assert_eq!(s.tps, 20.);
    }
}
