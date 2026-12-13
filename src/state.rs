//! What the player remembers between runs: settings and window places in
//! ~/.config/inampway/state, the playlist in ~/.config/inampway/playlist.tsv (private to the user:
//! Plex song addresses carry the token).

use crate::audio::Source;
use crate::core::Entry;
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;

pub fn dir() -> PathBuf {
    crate::plex::config_path().parent().map(|p| p.to_path_buf()).unwrap_or_default()
}

#[derive(Default, Debug)]
pub struct State(pub HashMap<String, String>);

impl State {
    pub fn load() -> State {
        let t = std::fs::read_to_string(dir().join("state")).unwrap_or_default();
        State(t.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect())
    }

    pub fn get<T: std::str::FromStr>(&self, k: &str) -> Option<T> {
        self.0.get(k).and_then(|v| v.parse().ok())
    }
    pub fn pair(&self, k: &str) -> Option<(i32, i32)> {
        let (a, b) = self.0.get(k)?.split_once(',')?;
        Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
    }
    pub fn list(&self, k: &str) -> Option<Vec<f64>> {
        self.0.get(k).map(|v| v.split(',').filter_map(|x| x.trim().parse().ok()).collect())
    }

    pub fn set(&mut self, k: &str, v: impl ToString) {
        self.0.insert(k.to_string(), v.to_string());
    }

    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(dir())?;
        let mut keys: Vec<_> = self.0.keys().collect();
        keys.sort();
        let mut out = String::from("# Inampway state, written on exit\n");
        for k in keys {
            out.push_str(&format!("{k}={}\n", self.0[k]));
        }
        std::fs::write(dir().join("state"), out)
    }
}

fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

pub fn save_playlist(entries: &[Entry]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::create_dir_all(dir())?;
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(dir().join("playlist.tsv"))?;
    for e in entries {
        let d = e.duration.map(|d| format!("{d:.2}")).unwrap_or_default();
        let line = match &e.source {
            Source::File(p) => format!("F\t{d}\t{}\t{}\n", clean(&e.title), p.display()),
            Source::Url { url, ext } => format!("U\t{d}\t{}\t{}\t{}\n", clean(&e.title), clean(ext), url),
        };
        f.write_all(line.as_bytes())?;
    }
    Ok(())
}

pub fn load_playlist() -> Vec<Entry> {
    let t = std::fs::read_to_string(dir().join("playlist.tsv")).unwrap_or_default();
    t.lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split('\t').collect();
            let duration = p.get(1).and_then(|d| d.parse().ok());
            match p.first()? {
                &"F" if p.len() >= 4 => Some(Entry { source: Source::File(PathBuf::from(p[3])), title: p[2].into(), duration, known: duration.is_some() }),
                &"U" if p.len() >= 5 => Some(Entry { source: Source::Url { url: p[4].into(), ext: p[3].into() }, title: p[2].into(), duration, known: true }),
                _ => None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_round_trip() {
        let mut s = State::default();
        s.set("volume", 62.5);
        s.set("pos_main", "10,-20");
        s.set("eq_bands", "1,2.5,-3");
        assert_eq!(s.get::<f64>("volume"), Some(62.5));
        assert_eq!(s.pair("pos_main"), Some((10, -20)));
        assert_eq!(s.list("eq_bands"), Some(vec![1.0, 2.5, -3.0]));
        assert_eq!(s.get::<bool>("missing"), None);
    }
}
