use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    path::Path,
};

pub const DEFAULT_CONFIG: &str = include_str!("../tabtps.toml");
const MAX_SIZE: u64 = 128 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Tab,
    Bossbar,
    Actionbar,
}
impl Channel {
    pub const ALL: [Self; 3] = [Self::Tab, Self::Bossbar, Self::Actionbar];
    pub fn label(self) -> &'static str {
        match self {
            Self::Tab => "tab",
            Self::Bossbar => "bossbar",
            Self::Actionbar => "actionbar",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Module {
    Tps,
    Mspt,
    Ping,
    Players,
    Memory,
    Cpu,
}
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Fill {
    Mspt,
    Tps,
    ReverseMspt,
    ReverseTps,
}
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum BarColor {
    Pink,
    Blue,
    Red,
    Green,
    Yellow,
    Purple,
    White,
}
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
pub enum Division {
    #[serde(rename = "PROGRESS")]
    Progress,
    #[serde(rename = "NOTCHED_6")]
    Six,
    #[serde(rename = "NOTCHED_10")]
    Ten,
    #[serde(rename = "NOTCHED_12")]
    Twelve,
    #[serde(rename = "NOTCHED_20")]
    Twenty,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(try_from = "String")]
pub struct Color(pub u8, pub u8, pub u8);
impl TryFrom<String> for Color {
    type Error = String;
    fn try_from(name: String) -> Result<Self, String> {
        let raw = match name.to_ascii_lowercase().as_str() {
            "black" => 0x000000,
            "dark_blue" => 0x0000aa,
            "dark_green" => 0x00aa00,
            "dark_aqua" => 0x00aaaa,
            "dark_red" => 0xaa0000,
            "dark_purple" => 0xaa00aa,
            "gold" => 0xffaa00,
            "gray" => 0xaaaaaa,
            "dark_gray" => 0x555555,
            "blue" => 0x5555ff,
            "green" => 0x55ff55,
            "aqua" => 0x55ffff,
            "red" => 0xff5555,
            "light_purple" => 0xff55ff,
            "yellow" => 0xffff55,
            "white" => 0xffffff,
            s if s.len() == 7
                && s.starts_with('#')
                && s[1..].bytes().all(|c| c.is_ascii_hexdigit()) =>
            {
                u32::from_str_radix(&s[1..], 16).map_err(|e| e.to_string())?
            }
            _ => {
                return Err(format!(
                    "expected named Minecraft color or #RRGGBB, got {name}"
                ));
            }
        };
        Ok(Self((raw >> 16) as u8, (raw >> 8) as u8, raw as u8))
    }
}
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub text: Color,
    pub secondary: Color,
    pub good: [Color; 2],
    pub medium: [Color; 2],
    pub low: [Color; 2],
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Display {
    pub allow: bool,
    pub enable_on_login: bool,
    pub theme: String,
    pub separator: String,
    pub update_ms: u64,
    #[serde(default)]
    pub header: Vec<Module>,
    pub modules: Vec<Module>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub permission: String,
    pub tab: Display,
    pub bossbar: Display,
    pub actionbar: Display,
    pub fill: Fill,
    pub division: Division,
    pub colors: [BarColor; 3],
}
impl Profile {
    pub fn display(&self, c: Channel) -> &Display {
        match c {
            Channel::Tab => &self.tab,
            Channel::Bossbar => &self.bossbar,
            Channel::Actionbar => &self.actionbar,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, Deserialize, PartialEq, Eq)]
pub enum TpsWindow {
    #[serde(rename = "current")]
    Current,
    #[serde(rename = "5s")]
    FiveSeconds,
    #[default]
    #[serde(rename = "1m")]
    Minute,
    #[serde(rename = "5m")]
    FiveMinutes,
    #[serde(rename = "15m")]
    FifteenMinutes,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub tps_window: TpsWindow,
    pub themes: BTreeMap<String, Theme>,
    pub profiles: Vec<Profile>,
}
impl Config {
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut cfg: Self = toml::from_str(s).map_err(|e| e.to_string())?;
        if !(1..=32).contains(&cfg.profiles.len()) || !cfg.themes.contains_key("default") {
            return Err("expected 1..32 profiles and a default theme".into());
        }
        let mut names = BTreeSet::new();
        let n = cfg.profiles.len();
        for (i, p) in cfg.profiles.iter_mut().enumerate() {
            if p.permission == "tabtps.defaultdisplay" {
                p.permission = "tabtps:defaultdisplay".into();
            }
            let perm = &p.permission;
            if !perm.is_empty()
                && perm != "tabtps:defaultdisplay"
                && !perm
                    .strip_prefix("tabtps:profile.")
                    .is_some_and(|s| !s.is_empty() && !s.contains(':'))
            {
                return Err(
                    "use tabtps:defaultdisplay, tabtps:profile.<name>, or an empty fallback".into(),
                );
            }
            if perm.len() > 128
                || !perm
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-:".contains(&c))
                || !names.insert(perm)
                || (perm.is_empty() && i + 1 != n)
            {
                return Err(format!(
                    "invalid, duplicate or misplaced profile permission {perm:?}"
                ));
            }
            for c in Channel::ALL {
                let d = p.display(c);
                if !cfg.themes.contains_key(&d.theme)
                    || !(50..=60_000).contains(&d.update_ms)
                    || (c != Channel::Tab && !d.header.is_empty())
                    || (d.allow && d.modules.is_empty() && d.header.is_empty())
                    || d.separator.len() > 64
                    || d.separator.chars().any(char::is_control)
                    || d.modules.len() > 16
                    || d.header.len() > 16
                {
                    return Err(format!(
                        "invalid display settings: profiles[{i}].{}",
                        c.label()
                    ));
                }
            }
        }
        Ok(cfg)
    }
    pub fn load(dir: &Path, create: bool) -> Result<Self, String> {
        let file = dir.join("tabtps.toml");
        match fs::metadata(&file) {
            Err(e) if create && e.kind() == ErrorKind::NotFound => {
                fs::create_dir_all(dir)
                    .map_err(|e| format!("cannot create plugin directory: {e}"))?;
                fs::write(&file, DEFAULT_CONFIG)
                    .map_err(|e| format!("cannot create tabtps.toml: {e}"))?;
            }
            Err(e) => return Err(format!("cannot read tabtps.toml: {e}")),
            Ok(m) if !m.is_file() || m.len() > MAX_SIZE => {
                return Err("expected tabtps.toml <=128 KiB".into());
            }
            Ok(_) => {}
        }
        Self::parse(&fs::read_to_string(file).map_err(|e| e.to_string())?)
    }
}
