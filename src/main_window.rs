//! The main window: 275×116, every piece at the classic 2.x position from the skin's sprite sheets.
//! Phase 1: real layout, buttons, sliders and toggles, with a simulated clock instead of audio.

use crate::gfx::Bitmap;
use crate::skin::{draw_text, Skin};
use std::time::Instant;

pub const W: usize = 275;
pub const H: usize = 116;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Ctrl {
    Options,
    Minimize,
    Shade,
    Close,
    Clutter,
    Time,
    Volume,
    Balance,
    Eq,
    Pl,
    Seek,
    Prev,
    Play,
    Pause,
    Stop,
    Next,
    Eject,
    Shuffle,
    Repeat,
    TitleBar,
}

/// Hit areas, first match wins (the title bar is last so its buttons come first).
const RECTS: &[(Ctrl, i32, i32, i32, i32)] = &[
    (Ctrl::Options, 6, 3, 9, 9),
    (Ctrl::Minimize, 244, 3, 9, 9),
    (Ctrl::Shade, 254, 3, 9, 9),
    (Ctrl::Close, 264, 3, 9, 9),
    (Ctrl::Clutter, 10, 22, 8, 43),
    (Ctrl::Time, 36, 26, 63, 13),
    (Ctrl::Volume, 107, 57, 68, 13),
    (Ctrl::Balance, 177, 57, 38, 13),
    (Ctrl::Eq, 219, 58, 23, 12),
    (Ctrl::Pl, 242, 58, 23, 12),
    (Ctrl::Seek, 16, 72, 248, 10),
    (Ctrl::Prev, 16, 88, 23, 18),
    (Ctrl::Play, 39, 88, 23, 18),
    (Ctrl::Pause, 62, 88, 23, 18),
    (Ctrl::Stop, 85, 88, 23, 18),
    (Ctrl::Next, 108, 88, 22, 18),
    (Ctrl::Eject, 136, 89, 22, 16),
    (Ctrl::Shuffle, 164, 89, 47, 15),
    (Ctrl::Repeat, 210, 89, 28, 15),
    (Ctrl::TitleBar, 0, 0, 275, 14),
];

pub fn hit(x: i32, y: i32) -> Option<Ctrl> {
    RECTS
        .iter()
        .find(|&&(_, rx, ry, rw, rh)| x >= rx && y >= ry && x < rx + rw && y < ry + rh)
        .map(|r| r.0)
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum PlayState {
    Stopped,
    Playing,
    Paused,
}

/// What a button press asks the app to do beyond this window.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    Minimize,
    DragWindow,
    ToggleDouble,
}

struct Track {
    artist: &'static str,
    title: &'static str,
    secs: f64,
}

// placeholders until phase 2 plays real files
const DEMO: &[Track] = &[
    Track { artist: "pmAniW-rs", title: "Phase 1 skin renderer test", secs: 245.0 },
    Track { artist: "Demo Artist", title: "A second track", secs: 187.0 },
    Track { artist: "Demo Artist", title: "Short one", secs: 42.0 },
];

pub struct MainWindow {
    pub state: PlayState,
    pub pos: f64,
    pub volume: f64,  // 0..=100
    pub balance: f64, // -100..=100
    pub shuffle: bool,
    pub repeat: bool,
    pub eq_on: bool,
    pub pl_on: bool,
    pub remaining: bool,
    pub focused: bool,
    pub double: bool,
    track: usize,
    pressed: Option<Ctrl>,
    hover: Option<Ctrl>,
    seek_preview: Option<f64>,
    marquee_px: usize,
    marquee_at: Instant,
    started: Instant,
}

impl Default for MainWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl MainWindow {
    pub fn new() -> Self {
        let now = Instant::now();
        MainWindow {
            state: PlayState::Stopped,
            pos: 0.0,
            volume: 75.0,
            balance: 0.0,
            shuffle: false,
            repeat: false,
            eq_on: false,
            pl_on: false,
            remaining: false,
            focused: true,
            double: false,
            track: 0,
            pressed: None,
            hover: None,
            seek_preview: None,
            marquee_px: 0,
            marquee_at: now,
            started: now,
        }
    }

    fn len(&self) -> f64 {
        DEMO[self.track].secs
    }

    fn song_title(&self) -> String {
        let t = &DEMO[self.track];
        let s = t.secs as u32;
        format!("{}. {} - {} ({}:{:02})", self.track + 1, t.artist, t.title, s / 60, s % 60)
    }

    /// Advances the simulated clock and the scrolling title. Returns true if anything moved.
    pub fn tick(&mut self, dt: f64, now: Instant) -> bool {
        let mut moved = false;
        if self.state == PlayState::Playing {
            self.pos += dt;
            if self.pos >= self.len() {
                self.next();
            }
            moved = true;
        }
        if self.state == PlayState::Paused {
            moved = true; // blinking time
        }
        if now.duration_since(self.marquee_at).as_millis() >= 200 {
            self.marquee_at = now;
            self.marquee_px += 5;
            moved = true;
        }
        moved
    }

    // ---- transport
    pub fn play(&mut self) {
        if self.state != PlayState::Paused {
            self.pos = 0.0;
        }
        self.state = PlayState::Playing;
    }
    pub fn pause(&mut self) {
        self.state = match self.state {
            PlayState::Playing => PlayState::Paused,
            PlayState::Paused => PlayState::Playing,
            s => s,
        };
    }
    pub fn stop(&mut self) {
        self.state = PlayState::Stopped;
        self.pos = 0.0;
    }
    fn change_track(&mut self, i: usize) {
        self.track = i;
        self.pos = 0.0;
        self.marquee_px = 0;
    }
    pub fn next(&mut self) {
        if self.track + 1 < DEMO.len() {
            self.change_track(self.track + 1);
        } else if self.repeat {
            self.change_track(0);
        } else {
            self.change_track(self.track);
            self.state = PlayState::Stopped;
        }
    }
    pub fn prev(&mut self) {
        self.change_track(self.track.checked_sub(1).unwrap_or(if self.repeat { DEMO.len() - 1 } else { 0 }));
    }
    pub fn seek_by(&mut self, d: f64) {
        if self.state != PlayState::Stopped {
            self.pos = (self.pos + d).clamp(0.0, self.len());
        }
    }
    pub fn volume_by(&mut self, d: f64) {
        self.volume = (self.volume + d).clamp(0.0, 100.0);
    }

    // ---- mouse
    fn slider(&mut self, c: Ctrl, x: i32) {
        match c {
            Ctrl::Volume => self.volume = ((x - 107 - 7) as f64 / 54.0 * 100.0).clamp(0.0, 100.0),
            Ctrl::Balance => {
                let b = ((x - 177 - 7) as f64 / 24.0 * 200.0 - 100.0).clamp(-100.0, 100.0);
                self.balance = if b.abs() < 15.0 { 0.0 } else { b }; // snaps to the middle
            }
            Ctrl::Seek => self.seek_preview = Some(((x - 16 - 14) as f64 / 219.0).clamp(0.0, 1.0) * self.len()),
            _ => {}
        }
    }

    pub fn mouse_down(&mut self, x: i32, y: i32) -> Action {
        let Some(c) = hit(x, y) else { return Action::None };
        if c == Ctrl::TitleBar {
            return Action::DragWindow;
        }
        if c == Ctrl::Seek && self.state == PlayState::Stopped {
            return Action::None;
        }
        self.pressed = Some(c);
        self.hover = Some(c);
        self.slider(c, x);
        Action::None
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) -> bool {
        let Some(c) = self.pressed else { return false };
        self.hover = hit(x, y);
        self.slider(c, x);
        true
    }

    pub fn mouse_up(&mut self, x: i32, y: i32) -> Action {
        let Some(c) = self.pressed.take() else { return Action::None };
        if c == Ctrl::Seek {
            if let Some(p) = self.seek_preview.take() {
                self.pos = p;
            }
        }
        if hit(x, y) != Some(c) {
            return Action::None;
        }
        match c {
            Ctrl::Close => return Action::Close,
            Ctrl::Minimize => return Action::Minimize,
            Ctrl::Prev => self.prev(),
            Ctrl::Play => self.play(),
            Ctrl::Pause => self.pause(),
            Ctrl::Stop => self.stop(),
            Ctrl::Next => self.next(),
            Ctrl::Shuffle => self.shuffle = !self.shuffle,
            Ctrl::Repeat => self.repeat = !self.repeat,
            Ctrl::Eq => self.eq_on = !self.eq_on,
            Ctrl::Pl => self.pl_on = !self.pl_on,
            Ctrl::Time => self.remaining = !self.remaining,
            // the D of the clutter bar: double size
            Ctrl::Clutter if (47..55).contains(&y) => return Action::ToggleDouble,
            _ => {}
        }
        Action::None
    }

    fn is_pressed(&self, c: Ctrl) -> bool {
        self.pressed == Some(c) && self.hover == Some(c)
    }

    // ---- drawing
    pub fn draw(&self, f: &mut Bitmap, skin: &Skin, now: Instant) {
        f.fill(0, 0, W as i32, H as i32, 0);
        skin.draw(f, "main", 0, 0, W as i32, H as i32, 0, 0);

        // title bar (its buttons are part of the picture; only their pressed look is separate)
        skin.draw(f, "titlebar", 27, if self.focused { 0 } else { 15 }, 275, 14, 0, 0);
        let tb: [(Ctrl, i32, i32, i32); 4] = [
            (Ctrl::Options, 0, 9, 6),
            (Ctrl::Minimize, 9, 9, 244),
            (Ctrl::Shade, 9, 18, 254),
            (Ctrl::Close, 18, 9, 264),
        ];
        for (c, sx, sy, dx) in tb {
            if self.is_pressed(c) {
                skin.draw(f, "titlebar", sx, sy, 9, 9, dx, 3);
            }
        }

        // clutter bar, with D lit in double size
        skin.draw(f, "titlebar", 304, 0, 8, 43, 10, 22);
        if self.double || (self.is_pressed(Ctrl::Clutter)) {
            skin.draw(f, "titlebar", 328, 69, 8, 8, 10, 47);
        }

        // play state
        let ps = match self.state {
            PlayState::Playing => 0,
            PlayState::Paused => 9,
            PlayState::Stopped => 18,
        };
        skin.draw(f, "playpaus", ps, 0, 9, 9, 26, 28);
        if self.state == PlayState::Playing {
            skin.draw(f, "playpaus", 36, 0, 3, 9, 24, 28); // the green "in sync" sliver (39 is the red "busy" one)
        }

        self.draw_time(f, skin, now);
        self.draw_marquee(f, skin);

        // kbps / kHz / stereo
        let playing = self.state != PlayState::Stopped;
        if playing {
            draw_text(f, skin, "128", 111, 43);
            draw_text(f, skin, "44", 156, 43);
        }
        skin.draw(f, "monoster", 29, 12, 27, 12, 212, 41); // mono: off
        skin.draw(f, "monoster", 0, if playing { 0 } else { 12 }, 29, 12, 239, 41);

        // volume: the background follows the value (28 frames, 15 px apart)
        let vf = (self.volume / 100.0 * 27.0).round() as i32;
        skin.draw(f, "volume", 0, vf * 15, 68, 13, 107, 57);
        let vt = if self.is_pressed(Ctrl::Volume) { 0 } else { 15 };
        skin.draw(f, "volume", vt, 422, 14, 11, 107 + (self.volume / 100.0 * 54.0).round() as i32, 58);

        // balance (falls back to the volume sheet, as the original did)
        let bal_sheet = if skin.sheet("balance").is_some() { "balance" } else { "volume" };
        let bf = (self.balance.abs() / 100.0 * 27.0).round() as i32;
        skin.draw(f, bal_sheet, 9, bf * 15, 38, 13, 177, 57);
        let bt = if self.is_pressed(Ctrl::Balance) { 0 } else { 15 };
        skin.draw(f, bal_sheet, bt, 422, 14, 11, 177 + ((self.balance + 100.0) / 200.0 * 24.0).round() as i32, 58);

        // EQ / PL toggles
        for (c, on, sx) in [(Ctrl::Eq, self.eq_on, 0), (Ctrl::Pl, self.pl_on, 23)] {
            let sx = sx + if self.is_pressed(c) { 46 } else { 0 };
            let dx = if c == Ctrl::Eq { 219 } else { 242 };
            skin.draw(f, "shufrep", sx, if on { 73 } else { 61 }, 23, 12, dx, 58);
        }

        // position bar: its thumb only while a song is loaded
        skin.draw(f, "posbar", 0, 0, 248, 10, 16, 72);
        if playing {
            let p = self.seek_preview.unwrap_or(self.pos) / self.len();
            let st = if self.is_pressed(Ctrl::Seek) { 278 } else { 248 };
            skin.draw(f, "posbar", st, 0, 29, 10, 16 + (p * 219.0).round() as i32, 72);
        }

        // transport buttons
        let cb: [(Ctrl, i32, i32, i32, i32, i32); 6] = [
            (Ctrl::Prev, 0, 23, 18, 16, 88),
            (Ctrl::Play, 23, 23, 18, 39, 88),
            (Ctrl::Pause, 46, 23, 18, 62, 88),
            (Ctrl::Stop, 69, 23, 18, 85, 88),
            (Ctrl::Next, 92, 22, 18, 108, 88),
            (Ctrl::Eject, 114, 22, 16, 136, 89),
        ];
        for (c, sx, w, h, dx, dy) in cb {
            skin.draw(f, "cbuttons", sx, if self.is_pressed(c) { h } else { 0 }, w, h, dx, dy);
        }

        // shuffle / repeat
        for (c, on, sx, w, dx) in [(Ctrl::Shuffle, self.shuffle, 28, 47, 164), (Ctrl::Repeat, self.repeat, 0, 28, 210)] {
            let sy = if on { 30 } else { 0 } + if self.is_pressed(c) { 15 } else { 0 };
            skin.draw(f, "shufrep", sx, sy, w, 15, dx, 89);
        }
    }

    fn draw_time(&self, f: &mut Bitmap, skin: &Skin, now: Instant) {
        if self.state == PlayState::Stopped {
            return;
        }
        // paused: the time blinks
        if self.state == PlayState::Paused && (now.duration_since(self.started).as_millis() / 500) % 2 == 1 {
            return;
        }
        let shown = if self.remaining { self.len() - self.pos } else { self.pos }.max(0.0) as u32;
        let (m, s) = ((shown / 60).min(99), shown % 60);
        let ex = skin.sheet("nums_ex").is_some();
        let sheet = if ex { "nums_ex" } else { "numbers" };
        let digits = [m / 10, m % 10, s / 10, s % 10];
        for (d, x) in digits.iter().zip([48, 60, 78, 90]) {
            skin.draw(f, sheet, *d as i32 * 9, 0, 9, 13, x, 26);
        }
        if self.remaining {
            if ex {
                skin.draw(f, sheet, 99, 0, 9, 13, 36, 26);
            } else {
                skin.draw(f, sheet, 20, 6, 5, 1, 38, 32); // a slice of a digit's middle bar
            }
        }
    }

    fn draw_marquee(&self, f: &mut Bitmap, skin: &Skin) {
        const MX: i32 = 111;
        const MW: usize = 154;
        let text = match self.pressed {
            Some(Ctrl::Volume) => format!("Volume: {}%", self.volume.round()),
            Some(Ctrl::Balance) => match self.balance.round() as i32 {
                0 => "Balance: Center".to_string(),
                b if b < 0 => format!("Balance: {}% Left", -b),
                b => format!("Balance: {b}% Right"),
            },
            Some(Ctrl::Seek) => {
                let p = self.seek_preview.unwrap_or(self.pos);
                let (a, l) = (p as u32, self.len() as u32);
                format!("Seek to: {}:{:02}/{}:{:02} ({}%)", a / 60, a % 60, l / 60, l % 60, (p / self.len() * 100.0) as u32)
            }
            _ => String::new(),
        };
        let scrolling = text.is_empty() && self.song_title().chars().count() * 5 > MW;
        let text = if text.is_empty() { self.song_title() } else { text };
        if !scrolling {
            let mut strip = Bitmap::new(MW, 6);
            draw_text(&mut strip, skin, &text, 0, 0);
            if let Some(bg) = skin.sheet("text").and_then(|t| t.get(150, 0)) {
                strip.fill((text.chars().count() * 5) as i32, 0, MW as i32, 6, bg);
            }
            f.blit(&strip, 0, 0, MW as i32, 6, MX, 27);
            return;
        }
        let looped = format!("{text}  ***  ");
        let len_px = looped.chars().count() * 5;
        let mut strip = Bitmap::new(len_px * 2, 6);
        draw_text(&mut strip, skin, &looped, 0, 0);
        draw_text(&mut strip, skin, &looped, len_px as i32, 0);
        f.blit(&strip, (self.marquee_px % len_px) as i32, 0, MW as i32, 6, MX, 27);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_areas() {
        assert_eq!(hit(20, 95), Some(Ctrl::Prev));
        assert_eq!(hit(266, 5), Some(Ctrl::Close));
        assert_eq!(hit(100, 5), Some(Ctrl::TitleBar));
        assert_eq!(hit(140, 60), Some(Ctrl::Volume));
        assert_eq!(hit(5, 110), None);
    }

    #[test]
    fn click_play_then_stop() {
        let mut m = MainWindow::new();
        m.mouse_down(45, 95);
        assert_eq!(m.mouse_up(45, 95), Action::None);
        assert_eq!(m.state, PlayState::Playing);
        m.mouse_down(90, 95);
        m.mouse_up(90, 95);
        assert_eq!(m.state, PlayState::Stopped);
    }

    #[test]
    fn release_outside_cancels() {
        let mut m = MainWindow::new();
        m.mouse_down(45, 95);
        m.mouse_up(200, 30);
        assert_eq!(m.state, PlayState::Stopped);
    }

    #[test]
    fn volume_drag_clamps() {
        let mut m = MainWindow::new();
        m.mouse_down(110, 60);
        assert_eq!(m.volume, 0.0);
        m.mouse_move(400, 60);
        assert_eq!(m.volume, 100.0);
        m.mouse_up(400, 60);
    }

    #[test]
    fn close_button() {
        let mut m = MainWindow::new();
        m.mouse_down(267, 6);
        assert_eq!(m.mouse_up(267, 6), Action::Close);
    }
}
