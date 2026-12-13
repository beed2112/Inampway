//! The player itself, shared by every window: the playlist, play / pause / stop, next / previous
//! with shuffle and repeat, volume, balance and the equalizer settings.

use crate::audio::{is_audio, Engine, Source, TrackInfo};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum PlayState {
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub source: Source,
    /// "Artist - Title" once known, else the file name
    pub title: String,
    pub duration: Option<f64>,
    /// metadata already read (from the file or the server)
    pub known: bool,
}

impl Entry {
    pub fn file(p: PathBuf) -> Entry {
        let title = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        Entry { source: Source::File(p), title, duration: None, known: false }
    }
}

pub fn display_title(info: &TrackInfo, fallback: &str) -> String {
    match (&info.artist, &info.title) {
        (Some(a), Some(t)) => format!("{a} - {t}"),
        (None, Some(t)) => t.clone(),
        _ => fallback.to_string(),
    }
}

/// Audio files in a folder and its subfolders, sorted by path.
pub fn scan_dir(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if is_audio(&p) {
                out.push(p);
            }
        }
    }
    out.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    out
}

pub fn expand_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in paths {
        if p.is_dir() {
            out.extend(scan_dir(p));
        } else if is_audio(p) {
            out.push(p.clone());
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("m3u") || e.eq_ignore_ascii_case("m3u8")) {
            out.extend(read_m3u(p));
        }
    }
    out
}

fn read_m3u(p: &Path) -> Vec<PathBuf> {
    let base = p.parent().unwrap_or(Path::new("."));
    std::fs::read_to_string(p)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let q = PathBuf::from(l);
            if q.is_absolute() {
                q
            } else {
                base.join(q)
            }
        })
        .filter(|q| is_audio(q))
        .collect()
}

pub struct Core {
    pub engine: Engine,
    pub playlist: Vec<Entry>,
    pub cur: usize,
    pub state: PlayState,
    pub shuffle: bool,
    pub repeat: bool,
    pub volume: f64,  // 0..=100
    pub balance: f64, // -100..=100
    pub eq_on: bool,
    pub eq_auto: bool,
    pub eq_pre: f64,       // dB, -12..=12
    pub eq_bands: [f64; 10], // dB
    pub info: Option<TrackInfo>,
    /// a message for the scrolling title (errors), until the given time
    pub notice: Option<(String, std::time::Instant)>,
    history: Vec<usize>,
    rng: u64,
    scan_tx: Sender<Source>,
    scan_rx: Receiver<(Source, Option<TrackInfo>)>,
}

/// A thread that reads tags and lengths of songs added to the playlist, one at a time.
fn start_scanner() -> (Sender<Source>, Receiver<(Source, Option<TrackInfo>)>) {
    let (tx, rx) = channel::<Source>();
    let (rtx, rrx) = channel();
    std::thread::Builder::new()
        .name("scanner".into())
        .spawn(move || {
            for src in rx {
                // only local files: streamed songs get their details from the server
                let info = match &src {
                    Source::File(_) => crate::audio::probe(&src).ok(),
                    Source::Url { .. } => None,
                };
                if rtx.send((src, info)).is_err() {
                    return;
                }
            }
        })
        .expect("scanner thread");
    (tx, rrx)
}

impl Core {
    pub fn new() -> Core {
        let (scan_tx, scan_rx) = start_scanner();
        let c = Core {
            scan_tx,
            scan_rx,
            engine: Engine::new(),
            playlist: Vec::new(),
            cur: 0,
            state: PlayState::Stopped,
            shuffle: false,
            repeat: false,
            volume: 75.0,
            balance: 0.0,
            eq_on: false,
            eq_auto: false,
            eq_pre: 0.0,
            eq_bands: [0.0; 10],
            info: None,
            notice: None,
            history: Vec::new(),
            rng: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) | 1,
        };
        c.apply_volume();
        c
    }

    pub fn apply_volume(&self) {
        self.engine.set_volume((self.volume / 100.0) as f32);
        self.engine.set_balance((self.balance / 100.0) as f32);
    }

    pub fn apply_eq(&self) {
        let g = self.eq_bands.map(|v| v as f32);
        self.engine.shared.eq.lock().unwrap().set(self.eq_on, self.eq_pre as f32, g);
    }

    pub fn set_volume(&mut self, v: f64) {
        self.volume = v.clamp(0.0, 100.0);
        self.apply_volume();
    }
    pub fn set_balance(&mut self, b: f64) {
        self.balance = b.clamp(-100.0, 100.0);
        self.apply_volume();
    }

    pub fn current(&self) -> Option<&Entry> {
        self.playlist.get(self.cur)
    }

    pub fn position(&self) -> f64 {
        if self.state == PlayState::Stopped {
            0.0
        } else {
            self.engine.position()
        }
    }

    pub fn duration(&self) -> Option<f64> {
        self.info.as_ref().and_then(|i| i.duration).or_else(|| self.current().and_then(|e| e.duration))
    }

    // ---- playlist
    fn scan(&self, entries: &[Entry]) {
        for e in entries.iter().filter(|e| !e.known) {
            let _ = self.scan_tx.send(e.source.clone());
        }
    }

    pub fn set_playlist(&mut self, entries: Vec<Entry>, play: bool) {
        self.stop();
        self.scan(&entries);
        self.playlist = entries;
        self.cur = 0;
        self.history.clear();
        if play && !self.playlist.is_empty() {
            self.play_index(0);
        }
    }
    pub fn add(&mut self, entries: Vec<Entry>) {
        self.scan(&entries);
        self.playlist.extend(entries);
    }
    pub fn remove(&mut self, idx: &[usize]) {
        let mut idx = idx.to_vec();
        idx.sort_unstable();
        idx.dedup();
        let playing_removed = idx.contains(&self.cur);
        for &i in idx.iter().rev() {
            if i < self.playlist.len() {
                self.playlist.remove(i);
                if i < self.cur {
                    self.cur -= 1;
                }
            }
        }
        self.history.clear();
        if playing_removed {
            self.stop();
        }
        if self.cur >= self.playlist.len() {
            self.cur = self.playlist.len().saturating_sub(1);
        }
    }
    pub fn clear(&mut self) {
        self.set_playlist(Vec::new(), false);
    }

    // ---- transport
    pub fn play_index(&mut self, i: usize) {
        let Some(e) = self.playlist.get(i) else { return };
        if i != self.cur {
            self.history.push(self.cur);
        }
        self.cur = i;
        self.info = None;
        self.engine.load(e.source.clone(), true);
        self.state = PlayState::Playing;
    }

    /// Play: restarts the song if playing, resumes if paused.
    pub fn play(&mut self) {
        match self.state {
            PlayState::Paused => {
                self.engine.set_paused(false);
                self.state = PlayState::Playing;
            }
            _ => self.play_index(self.cur),
        }
    }
    pub fn pause(&mut self) {
        match self.state {
            PlayState::Playing => {
                self.engine.set_paused(true);
                self.state = PlayState::Paused;
            }
            PlayState::Paused => {
                self.engine.set_paused(false);
                self.state = PlayState::Playing;
            }
            PlayState::Stopped => {}
        }
    }
    pub fn stop(&mut self) {
        self.engine.stop();
        self.state = PlayState::Stopped;
    }
    pub fn seek(&mut self, secs: f64) {
        if self.state != PlayState::Stopped {
            let d = self.duration().unwrap_or(f64::MAX);
            self.engine.seek(secs.clamp(0.0, (d - 0.25).max(0.0)));
        }
    }
    pub fn seek_by(&mut self, d: f64) {
        self.seek(self.position() + d);
    }

    fn random(&mut self, n: usize) -> usize {
        // xorshift: good enough to pick a song
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng % n as u64) as usize
    }

    /// The song after this one, or None at the end of the list without repeat.
    fn next_index(&mut self) -> Option<usize> {
        let n = self.playlist.len();
        if n == 0 {
            return None;
        }
        if self.shuffle && n > 1 {
            let mut i = self.random(n);
            if i == self.cur {
                i = (i + 1) % n;
            }
            return Some(i);
        }
        if self.cur + 1 < n {
            Some(self.cur + 1)
        } else if self.repeat {
            Some(0)
        } else {
            None
        }
    }

    pub fn next(&mut self) {
        let playing = self.state != PlayState::Stopped;
        match self.next_index() {
            Some(i) if playing => self.play_index(i),
            Some(i) => {
                self.history.push(self.cur);
                self.cur = i;
                self.info = None;
            }
            None => {}
        }
    }

    pub fn prev(&mut self) {
        let n = self.playlist.len();
        if n == 0 {
            return;
        }
        let i = if self.shuffle {
            match self.history.pop() {
                Some(h) if h < n => h,
                _ => self.cur,
            }
        } else if self.cur > 0 {
            self.cur - 1
        } else if self.repeat {
            n - 1
        } else {
            0
        };
        if self.state != PlayState::Stopped {
            self.play_index(i);
            if self.shuffle {
                self.history.pop(); // going back isn't a step forward
            }
        } else {
            self.cur = i;
            self.info = None;
        }
    }

    /// Called often from the UI loop: picks up song info, errors and the end of a song.
    /// Returns true if something visible changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok((src, info)) = self.scan_rx.try_recv() {
            let Some(info) = info else { continue };
            for e in self.playlist.iter_mut().filter(|e| e.source == src && !e.known) {
                e.title = display_title(&info, &e.title);
                e.duration = info.duration.or(e.duration);
                e.known = true;
            }
            changed = true;
        }
        if self.info.is_none() && self.state != PlayState::Stopped {
            if let Some(info) = self.engine.info() {
                if let Some(e) = self.playlist.get_mut(self.cur) {
                    if !e.known {
                        e.title = display_title(&info, &e.title);
                        e.known = true;
                    }
                    if info.duration.is_some() {
                        e.duration = info.duration;
                    }
                }
                self.info = Some(info);
                changed = true;
            }
        }
        if let Some(err) = self.engine.take_error() {
            self.state = PlayState::Stopped;
            self.notice = Some((format!("Error: {err}"), std::time::Instant::now() + std::time::Duration::from_secs(6)));
            changed = true;
        }
        if self.engine.take_finished() {
            match self.next_index() {
                Some(i) => self.play_index(i),
                None => {
                    self.stop();
                    self.cur = 0;
                }
            }
            changed = true;
        }
        if self.notice.as_ref().is_some_and(|(_, until)| std::time::Instant::now() > *until) {
            self.notice = None;
            changed = true;
        }
        changed
    }
}

impl Default for Core {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(n: usize) -> Vec<Entry> {
        (0..n).map(|i| Entry::file(PathBuf::from(format!("/nonexistent/{i}.mp3")))).collect()
    }

    #[test]
    fn next_and_prev_without_playing() {
        let mut c = Core::new();
        c.set_playlist(entries(3), false);
        c.next();
        c.next();
        assert_eq!(c.cur, 2);
        c.next(); // end without repeat: stays
        assert_eq!(c.cur, 2);
        c.repeat = true;
        c.next();
        assert_eq!(c.cur, 0);
        c.prev();
        assert_eq!(c.cur, 2);
    }

    #[test]
    fn remove_keeps_current_song() {
        let mut c = Core::new();
        c.set_playlist(entries(5), false);
        c.cur = 3;
        c.remove(&[0, 1]);
        assert_eq!(c.cur, 1);
        assert_eq!(c.playlist.len(), 3);
    }

    #[test]
    fn shuffle_never_repeats_the_same_song() {
        let mut c = Core::new();
        c.set_playlist(entries(4), false);
        c.shuffle = true;
        for _ in 0..50 {
            let before = c.cur;
            c.next();
            assert_ne!(c.cur, before);
        }
    }
}
