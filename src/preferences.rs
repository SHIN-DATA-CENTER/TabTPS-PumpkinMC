use crate::config::{Channel, Profile};
use std::{
    fs,
    io::{self, ErrorKind},
    path::Path,
};

/// Store just three overrides, never player names. '-' follows the profile default.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Preferences([Option<bool>; 3]);
impl Preferences {
    /// Do not silently opt someone back into a display on damaged storage.
    pub const HIDDEN: Self = Self([Some(false); 3]);

    pub fn enabled(&self, c: Channel, p: &Profile) -> bool {
        let d = p.display(c);
        d.allow && self.0[c as usize].unwrap_or(d.enable_on_login)
    }
    pub fn toggled(mut self, c: Channel, p: &Profile) -> Option<Self> {
        if !p.display(c).allow {
            return None;
        }
        self.0[c as usize] = Some(!self.enabled(c, p));
        Some(self)
    }
    pub fn read(dir: &Path, id: u128) -> io::Result<Self> {
        let file = dir.join("players").join(format!("{id:032x}.txt"));
        match fs::metadata(&file) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
            Ok(m) if m.len() != 3 || !m.is_file() => {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "expected three display flags",
                ));
            }
            Ok(_) => {}
        }
        let bytes: [u8; 3] = fs::read(file)?
            .try_into()
            .map_err(|_| io::Error::from(ErrorKind::InvalidData))?;
        let mut prefs = Self::default();
        for (slot, b) in prefs.0.iter_mut().zip(bytes) {
            *slot = match b {
                b'-' => None,
                b'1' => Some(true),
                b'0' => Some(false),
                _ => return Err(io::Error::from(ErrorKind::InvalidData)),
            };
        }
        Ok(prefs)
    }
    pub fn write(&self, dir: &Path, id: u128) -> io::Result<()> {
        let root = dir.join("players");
        fs::create_dir_all(&root)?;
        let file = root.join(format!("{id:032x}.txt"));
        let tmp = file.with_extension("tmp");
        let bytes = self.0.map(|v| match v {
            None => b'-',
            Some(false) => b'0',
            Some(true) => b'1',
        });
        fs::write(&tmp, bytes)?;
        fs::rename(tmp, file)
    }
}
