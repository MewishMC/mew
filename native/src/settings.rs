//! MEW's settings.json, shared with the current app. Keys this app does not know are kept.
use serde_json::{Map, Value};
use std::{fs, io, path::PathBuf};

pub fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("mew")
}

pub struct Settings {
    path: PathBuf,
    map: Map<String, Value>,
}

impl Settings {
    pub fn load(path: PathBuf) -> (Self, io::Result<()>) {
        let mut settings = Self { path, map: Map::new() };
        let result = settings.reload();
        (settings, result)
    }

    /// Takes over what another program saved meanwhile.
    pub fn reload(&mut self) -> io::Result<()> {
        match fs::read(&self.path) {
            Ok(data) => self.map = serde_json::from_slice(&data)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        Ok(())
    }

    pub fn on(&self, key: &str) -> bool {
        // The same defaults as NewApp in the Go code.
        let default = matches!(key, "discordRPC" | "skyPresets" | "recolorAutosave");
        self.map.get(key).and_then(Value::as_bool).unwrap_or(default)
    }

    pub fn text(&self, key: &str) -> String {
        match self.map.get(key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
            None if key == "skyPresetNames" => "starfield, sky1, sky2, starfield02, starfield03".into(),
            _ => String::new(),
        }
    }

    /// Re-reads first, so changes the current app made meanwhile survive. An unreadable file is never overwritten.
    pub fn set(&mut self, changes: &[(&str, Value)]) -> io::Result<()> {
        self.reload()?;
        for (key, value) in changes {
            self.map.insert((*key).into(), value.clone());
        }
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(&self.map)?)?;
        fs::rename(tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_unknown_keys_and_never_overwrites_a_broken_file() {
        let path = std::env::temp_dir().join(format!("mew-settings-{}.json", std::process::id()));
        fs::write(&path, r#"{"futureKey":[1],"autoImport":false}"#).unwrap();
        let (mut s, loaded) = Settings::load(path.clone());
        assert!(loaded.is_ok() && s.on("discordRPC") && !s.on("autoImport"));
        fs::write(&path, r#"{"futureKey":[2],"autoImport":false}"#).unwrap();
        s.set(&[("autoImport", true.into())]).unwrap();
        let (s2, _) = Settings::load(path.clone());
        assert!(s2.on("autoImport"));
        assert_eq!(s2.map["futureKey"][0], 2);

        fs::write(&path, "{broken").unwrap();
        assert!(s.set(&[("autoImport", false.into())]).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{broken");
        fs::remove_file(path).unwrap();
    }
}
