//! Plex Media Server: settings, the few library calls the player needs, and a worker thread so
//! the windows never wait on the network.
//!
//! Settings come from the environment (PLEX_URL, PLEX_TOKEN) or ~/.config/inampway/plex.env.

use crate::audio::Source;
use crate::core::Entry;
use anyhow::{anyhow, Result};
use serde_json::Value;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Config {
    pub url: String,
    pub token: String,
}

pub fn config_path() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
        .unwrap_or_default();
    let dir = base.join("inampway");
    // settings from before the rename (pmaniw) move over once
    let old = base.join("pmaniw");
    if !dir.exists() && old.is_dir() {
        let _ = std::fs::rename(&old, &dir);
    }
    dir.join("plex.env")
}

impl Config {
    pub fn load() -> Option<Config> {
        let mut url = std::env::var("PLEX_URL").ok();
        let mut token = std::env::var("PLEX_TOKEN").ok();
        if url.is_none() || token.is_none() {
            if let Ok(t) = std::fs::read_to_string(config_path()) {
                for l in t.lines() {
                    let Some((k, v)) = l.split_once('=') else { continue };
                    let v = v.trim().trim_matches('"').to_string();
                    match k.trim() {
                        "PLEX_URL" if url.is_none() => url = Some(v),
                        "PLEX_TOKEN" if token.is_none() => token = Some(v),
                        _ => {}
                    }
                }
            }
        }
        let url = url?.trim_end_matches('/').to_string();
        let token = token?;
        (!url.is_empty() && !token.is_empty()).then_some(Config { url, token })
    }
}

/// What a list row stands for.
#[derive(Clone, Debug)]
pub enum Node {
    Artists,
    Albums,
    Playlists,
    Recent,
    Artist(String),
    Album(String),
    Playlist(String),
    Track(Entry),
}

#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    /// right-aligned: a length or a count
    pub right: String,
    pub node: Node,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// replace the playlist with its songs and play
    Play,
    /// add its songs to the playlist
    Add,
}

pub enum Reply {
    List { id: u64, items: Vec<Item> },
    Tracks { purpose: Purpose, entries: Vec<Entry> },
    Error { id: u64, msg: String },
}

pub struct Client {
    agent: ureq::Agent,
    cfg: Config,
    section: Option<String>,
}

fn mmss(ms: u64) -> String {
    let s = (ms + 500) / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

fn s(v: &Value, k: &str) -> String {
    match &v[k] {
        Value::String(x) => x.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

impl Client {
    pub fn new(cfg: Config) -> Client {
        let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(8)).timeout_read(Duration::from_secs(60)).build();
        Client { agent, cfg, section: None }
    }

    fn get(&self, path: &str, size: Option<usize>) -> Result<Value> {
        let mut r = self.agent.get(&format!("{}{}", self.cfg.url, path)).set("Accept", "application/json").set("X-Plex-Token", &self.cfg.token);
        if let Some(n) = size {
            r = r.set("X-Plex-Container-Start", "0").set("X-Plex-Container-Size", &n.to_string());
        }
        let v: Value = r
            .call()
            .map_err(|e| anyhow!("{}", crate::http_source::redact(&e.to_string()).replace(&self.cfg.token, "***")))?
            .into_json()?;
        Ok(v["MediaContainer"].clone())
    }

    fn music_section(&mut self) -> Result<String> {
        if let Some(s) = &self.section {
            return Ok(s.clone());
        }
        let mc = self.get("/library/sections", None)?;
        let sec = mc["Directory"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|d| d["type"] == "artist")
            .map(|d| s(d, "key"))
            .ok_or_else(|| anyhow!("no music library on this server"))?;
        self.section = Some(sec.clone());
        Ok(sec)
    }

    fn entry(&self, t: &Value) -> Option<Entry> {
        let media = &t["Media"][0];
        let key = media["Part"][0]["key"].as_str()?;
        let ext = media["container"].as_str().unwrap_or("mp3").to_string();
        let url = format!("{}{}?X-Plex-Token={}", self.cfg.url, key, self.cfg.token);
        let artist = [s(t, "originalTitle"), s(t, "grandparentTitle")].into_iter().find(|a| !a.is_empty()).unwrap_or_default();
        let title = s(t, "title");
        Some(Entry {
            source: Source::Url { url, ext },
            title: if artist.is_empty() { title } else { format!("{artist} - {title}") },
            duration: t["duration"].as_u64().map(|ms| ms as f64 / 1000.0),
            known: true,
        })
    }

    fn metadata(mc: &Value) -> Vec<Value> {
        mc["Metadata"].as_array().cloned().unwrap_or_default()
    }

    /// The songs under a node.
    pub fn tracks(&mut self, node: &Node) -> Result<Vec<Entry>> {
        let mc = match node {
            Node::Track(e) => return Ok(vec![e.clone()]),
            Node::Artist(k) => self.get(&format!("/library/metadata/{k}/allLeaves"), None)?,
            Node::Album(k) => self.get(&format!("/library/metadata/{k}/children"), None)?,
            Node::Playlist(k) => self.get(&format!("/playlists/{k}/items"), Some(5000))?,
            _ => return Ok(Vec::new()),
        };
        Ok(Self::metadata(&mc).iter().filter_map(|t| self.entry(t)).collect())
    }

    /// A list to browse.
    pub fn list(&mut self, node: &Node) -> Result<Vec<Item>> {
        let item = |label: String, right: String, node: Node| Item { label, right, node };
        Ok(match node {
            Node::Artists => {
                let sec = self.music_section()?;
                let mc = self.get(&format!("/library/sections/{sec}/all?type=8"), None)?;
                Self::metadata(&mc).iter().map(|a| item(s(a, "title"), String::new(), Node::Artist(s(a, "ratingKey")))).collect()
            }
            Node::Albums | Node::Recent => {
                let sec = self.music_section()?;
                let (path, size) = if matches!(node, Node::Recent) {
                    (format!("/library/sections/{sec}/all?type=9&sort=addedAt:desc"), Some(100))
                } else {
                    (format!("/library/sections/{sec}/all?type=9&sort=artist.titleSort,year"), None)
                };
                let mc = self.get(&path, size)?;
                Self::metadata(&mc)
                    .iter()
                    .map(|a| {
                        let year = s(a, "year");
                        item(format!("{} - {}", s(a, "parentTitle"), s(a, "title")), year, Node::Album(s(a, "ratingKey")))
                    })
                    .collect()
            }
            Node::Playlists => {
                let mc = self.get("/playlists?playlistType=audio", None)?;
                Self::metadata(&mc)
                    .iter()
                    .map(|p| item(s(p, "title"), s(p, "leafCount"), Node::Playlist(s(p, "ratingKey"))))
                    .collect()
            }
            Node::Artist(k) => {
                let mc = self.get(&format!("/library/metadata/{k}/children"), None)?;
                Self::metadata(&mc).iter().map(|a| item(s(a, "title"), s(a, "year"), Node::Album(s(a, "ratingKey")))).collect()
            }
            Node::Album(_) | Node::Playlist(_) => {
                let album = matches!(node, Node::Album(_));
                let mc = match node {
                    Node::Album(k) => self.get(&format!("/library/metadata/{k}/children"), None)?,
                    Node::Playlist(k) => self.get(&format!("/playlists/{k}/items"), Some(5000))?,
                    _ => unreachable!(),
                };
                Self::metadata(&mc)
                    .iter()
                    .filter_map(|t| {
                        let e = self.entry(t)?;
                        let label = if album { format!("{}. {}", s(t, "index"), s(t, "title")) } else { e.title.clone() };
                        Some(item(label, t["duration"].as_u64().map(mmss).unwrap_or_default(), Node::Track(e)))
                    })
                    .collect()
            }
            Node::Track(_) => Vec::new(),
        })
    }
}

pub enum Req {
    List(u64, Node),
    Tracks(Purpose, Node),
}

/// Starts the worker; None if Plex isn't set up.
pub fn start() -> Option<(Sender<Req>, Receiver<Reply>)> {
    let cfg = Config::load()?;
    let (tx, rx) = channel::<Req>();
    let (rtx, rrx) = channel();
    std::thread::Builder::new()
        .name("plex".into())
        .spawn(move || {
            let mut c = Client::new(cfg);
            for req in rx {
                let reply = match req {
                    Req::List(id, node) => match c.list(&node) {
                        Ok(items) => Reply::List { id, items },
                        Err(e) => Reply::Error { id, msg: format!("{e:#}") },
                    },
                    Req::Tracks(purpose, node) => match c.tracks(&node) {
                        Ok(entries) => Reply::Tracks { purpose, entries },
                        Err(e) => Reply::Error { id: 0, msg: format!("{e:#}") },
                    },
                };
                if rtx.send(reply).is_err() {
                    return;
                }
            }
        })
        .ok()?;
    Some((tx, rrx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_entry_from_json() {
        let c = Client::new(Config { url: "http://h:32400".into(), token: "TOK".into() });
        let t: Value = serde_json::json!({
            "title": "Big Guns", "grandparentTitle": "Skid Row", "duration": 218000,
            "Media": [{"container": "flac", "Part": [{"key": "/library/parts/1/2/file.flac"}]}]
        });
        let e = c.entry(&t).unwrap();
        assert_eq!(e.title, "Skid Row - Big Guns");
        assert_eq!(e.duration, Some(218.0));
        assert_eq!(e.source, Source::Url { url: "http://h:32400/library/parts/1/2/file.flac?X-Plex-Token=TOK".into(), ext: "flac".into() });
        assert_eq!(mmss(218_400), "3:38");
    }
}
