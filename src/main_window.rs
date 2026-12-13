//! The main window: 275×116, every piece at the classic 2.x position from the skin's sprite sheets.

use crate::core::{Core, PlayState};
use crate::gfx::Bitmap;
use crate::skin::{draw_text, Skin};
use crate::vis::Vis;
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
    Logo,
    Vis,
    Mini(usize), // shade mode: prev play pause stop next eject
    MiniSeek,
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
    (Ctrl::Logo, 253, 91, 13, 15),
    (Ctrl::Vis, 24, 43, 76, 16),
    (Ctrl::TitleBar, 0, 0, 275, 14),
];

/// Windowshade mode: the 275×14 bar.
const SHADE_RECTS: &[(Ctrl, i32, i32, i32, i32)] = &[
    (Ctrl::Options, 6, 3, 9, 9),
    (Ctrl::Minimize, 244, 3, 9, 9),
    (Ctrl::Shade, 254, 3, 9, 9),
    (Ctrl::Close, 264, 3, 9, 9),
    (Ctrl::Mini(0), 169, 2, 8, 10),
    (Ctrl::Mini(1), 177, 2, 10, 10),
    (Ctrl::Mini(2), 187, 2, 9, 10),
    (Ctrl::Mini(3), 196, 2, 9, 10),
    (Ctrl::Mini(4), 205, 2, 10, 10),
    (Ctrl::Mini(5), 215, 2, 9, 10),
    (Ctrl::MiniSeek, 226, 4, 17, 7),
    (Ctrl::TitleBar, 0, 0, 275, 14),
];

pub fn shade_hit(x: i32, y: i32) -> Option<Ctrl> {
    SHADE_RECTS
        .iter()
        .find(|&&(_, rx, ry, rw, rh)| x >= rx && y >= ry && x < rx + rw && y < ry + rh)
        .map(|r| r.0)
}

pub fn hit(x: i32, y: i32) -> Option<Ctrl> {
    RECTS
        .iter()
        .find(|&&(_, rx, ry, rw, rh)| x >= rx && y >= ry && x < rx + rw && y < ry + rh)
        .map(|r| r.0)
}

/// What a click asks the app to do beyond this window.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    Minimize,
    DragWindow,
    ToggleDouble,
    OpenFiles,
    ToggleEqWindow,
    TogglePlWindow,
    Menu,
    Shade,
    ToggleLibrary,
}

pub struct MainWindow {
    pub remaining: bool,
    pub focused: bool,
    pub double: bool,
    pressed: Option<Ctrl>,
    hover: Option<Ctrl>,
    seek_preview: Option<f64>,
    marquee_px: usize,
    marquee_at: Instant,
    started: Instant,
    pub shade: bool,
    pub vis: Vis,
    last_title_click: Instant,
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
            remaining: false,
            focused: true,
            double: false,
            pressed: None,
            hover: None,
            seek_preview: None,
            marquee_px: 0,
            marquee_at: now,
            started: now,
            shade: false,
            vis: Vis::default(),
            last_title_click: now - std::time::Duration::from_secs(5),
        }
    }

    fn song_title(core: &Core) -> String {
        if let Some((n, _)) = &core.notice {
            return n.clone();
        }
        let Some(e) = core.current() else { return "Inampway".to_string() };
        match core.duration() {
            Some(d) => {
                let s = d.round() as u32;
                format!("{}. {} ({}:{:02})", core.cur + 1, e.title, s / 60, s % 60)
            }
            None => format!("{}. {}", core.cur + 1, e.title),
        }
    }

    pub fn reset_marquee(&mut self) {
        self.marquee_px = 0;
    }

    /// Advances the scrolling title. Returns true if anything moved.
    /// Feeds the visualizer the latest sound.
    pub fn tick_vis(&mut self, core: &Core) {
        if self.vis.mode == crate::vis::Mode::Off || self.shade {
            return;
        }
        let playing = core.state == PlayState::Playing;
        let rate = core.info.as_ref().map(|i| i.rate).unwrap_or(44100);
        if let Ok(sc) = core.engine.shared.scope.try_lock() {
            self.vis.update(&sc, rate, playing);
        }
    }

    fn hit_any(&self, x: i32, y: i32) -> Option<Ctrl> {
        if self.shade {
            shade_hit(x, y)
        } else {
            hit(x, y)
        }
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        if now.duration_since(self.marquee_at).as_millis() >= 200 {
            self.marquee_at = now;
            self.marquee_px += 5;
            return true;
        }
        false
    }

    // ---- mouse
    fn slider(&mut self, core: &mut Core, c: Ctrl, x: i32) {
        match c {
            Ctrl::Volume => core.set_volume((x - 107 - 7) as f64 / 54.0 * 100.0),
            Ctrl::Balance => {
                let b = ((x - 177 - 7) as f64 / 24.0 * 200.0 - 100.0).clamp(-100.0, 100.0);
                core.set_balance(if b.abs() < 15.0 { 0.0 } else { b }); // snaps to the middle
            }
            Ctrl::Seek => {
                if let Some(d) = core.duration() {
                    self.seek_preview = Some(((x - 16 - 14) as f64 / 219.0).clamp(0.0, 1.0) * d)
                }
            }
            Ctrl::MiniSeek => {
                if let Some(d) = core.duration() {
                    self.seek_preview = Some(((x - 226 - 1) as f64 / 14.0).clamp(0.0, 1.0) * d)
                }
            }
            _ => {}
        }
    }

    pub fn mouse_down(&mut self, core: &mut Core, x: i32, y: i32) -> Action {
        let Some(c) = self.hit_any(x, y) else { return Action::None };
        if c == Ctrl::TitleBar {
            // double-click: windowshade
            let now = Instant::now();
            if now.duration_since(self.last_title_click).as_millis() < 400 {
                self.last_title_click = now - std::time::Duration::from_secs(5);
                return Action::Shade;
            }
            self.last_title_click = now;
            return Action::DragWindow;
        }
        if matches!(c, Ctrl::Seek | Ctrl::MiniSeek) && (core.state == PlayState::Stopped || core.duration().is_none()) {
            return Action::None;
        }
        self.pressed = Some(c);
        self.hover = Some(c);
        self.slider(core, c, x);
        Action::None
    }

    pub fn mouse_move(&mut self, core: &mut Core, x: i32, y: i32) -> bool {
        let Some(c) = self.pressed else { return false };
        self.hover = self.hit_any(x, y);
        self.slider(core, c, x);
        true
    }

    pub fn mouse_up(&mut self, core: &mut Core, x: i32, y: i32) -> Action {
        let Some(c) = self.pressed.take() else { return Action::None };
        if matches!(c, Ctrl::Seek | Ctrl::MiniSeek) {
            if let Some(p) = self.seek_preview.take() {
                core.seek(p);
            }
        }
        if self.hit_any(x, y) != Some(c) {
            return Action::None;
        }
        match c {
            Ctrl::Close => return Action::Close,
            Ctrl::Minimize => return Action::Minimize,
            Ctrl::Options => return Action::Menu,
            Ctrl::Shade => return Action::Shade,
            Ctrl::Eject => return Action::OpenFiles,
            Ctrl::Eq => return Action::ToggleEqWindow,
            Ctrl::Pl => return Action::TogglePlWindow,
            Ctrl::Logo => return Action::ToggleLibrary,
            Ctrl::Vis => self.vis.cycle(),
            Ctrl::Mini(i) => match i {
                0 => core.prev(),
                1 => core.play(),
                2 => core.pause(),
                3 => core.stop(),
                4 => core.next(),
                _ => return Action::OpenFiles,
            },
            Ctrl::Prev => core.prev(),
            Ctrl::Play => core.play(),
            Ctrl::Pause => core.pause(),
            Ctrl::Stop => core.stop(),
            Ctrl::Next => core.next(),
            Ctrl::Shuffle => core.shuffle = !core.shuffle,
            Ctrl::Repeat => core.repeat = !core.repeat,
            Ctrl::Time => self.remaining = !self.remaining,
            // the D of the clutter bar: double size
            Ctrl::Clutter if (47..55).contains(&y) => return Action::ToggleDouble,
            _ => {}
        }
        if matches!(c, Ctrl::Prev | Ctrl::Next | Ctrl::Play) {
            self.reset_marquee();
        }
        Action::None
    }

    fn is_pressed(&self, c: Ctrl) -> bool {
        self.pressed == Some(c) && self.hover == Some(c)
    }

    // ---- drawing
    fn draw_shade(&self, f: &mut Bitmap, skin: &Skin, core: &Core) {
        if f.h != 14 {
            *f = Bitmap::new(W, 14);
        }
        skin.draw(f, "titlebar", 27, if self.focused { 29 } else { 42 }, 275, 14, 0, 0);
        let tb: [(Ctrl, i32, i32, i32); 4] = [(Ctrl::Options, 0, 9, 6), (Ctrl::Minimize, 9, 9, 244), (Ctrl::Shade, 9, 27, 254), (Ctrl::Close, 18, 9, 264)];
        for (c, sx, sy, dx) in tb {
            if self.is_pressed(c) {
                skin.draw(f, "titlebar", sx, sy, 9, 9, dx, 3);
            }
        }
        if core.state != PlayState::Stopped {
            let p = self.seek_preview.unwrap_or(core.position()).max(0.0) as u32;
            draw_text(f, skin, &format!("{:>2}:{:02}", (p / 60).min(99), p % 60), 127, 4);
            if let Some(d) = core.duration() {
                let t = (self.seek_preview.unwrap_or(core.position()) / d).clamp(0.0, 1.0);
                let sx = if self.is_pressed(Ctrl::MiniSeek) { 23 } else { 20 };
                skin.draw(f, "titlebar", sx, 36, 3, 7, 226 + (t * 14.0).round() as i32, 4);
            }
        }
    }

    pub fn draw(&self, f: &mut Bitmap, skin: &Skin, core: &Core, eq_open: bool, pl_open: bool, now: Instant) {
        if self.shade {
            return self.draw_shade(f, skin, core);
        }
        if f.h != H {
            *f = Bitmap::new(W, H);
        }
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
        let ps = match core.state {
            PlayState::Playing => 0,
            PlayState::Paused => 9,
            PlayState::Stopped => 18,
        };
        skin.draw(f, "playpaus", ps, 0, 9, 9, 26, 28);
        if core.state == PlayState::Playing {
            skin.draw(f, "playpaus", 36, 0, 3, 9, 24, 28); // the green "in sync" sliver (39 is the red "busy" one)
        }

        self.draw_time(f, skin, core, now);
        self.draw_marquee(f, skin, core);
        self.vis.draw(f, &crate::vis::colors(&skin.vis_colors));

        // kbps / kHz / stereo
        let playing = core.state != PlayState::Stopped;
        let info = core.info.as_ref().filter(|_| playing);
        if let Some(i) = info {
            if let Some(k) = i.kbps {
                let k = k.min(999).to_string();
                draw_text(f, skin, &format!("{k:>3}"), 111, 43);
            }
            let khz = ((i.rate as f64) / 1000.0).round() as u32;
            draw_text(f, skin, &format!("{:>2}", khz.min(99)), 156, 43);
        }
        let stereo = info.map(|i| i.channels >= 2);
        skin.draw(f, "monoster", 29, if stereo == Some(false) { 0 } else { 12 }, 27, 12, 212, 41);
        skin.draw(f, "monoster", 0, if stereo == Some(true) { 0 } else { 12 }, 29, 12, 239, 41);

        // volume: the background follows the value (28 frames, 15 px apart)
        let vf = (core.volume / 100.0 * 27.0).round() as i32;
        skin.draw(f, "volume", 0, vf * 15, 68, 13, 107, 57);
        let vt = if self.is_pressed(Ctrl::Volume) { 0 } else { 15 };
        skin.draw(f, "volume", vt, 422, 14, 11, 107 + (core.volume / 100.0 * 54.0).round() as i32, 58);

        // balance (falls back to the volume sheet, as the original did)
        let bal_sheet = if skin.sheet("balance").is_some() { "balance" } else { "volume" };
        let bf = (core.balance.abs() / 100.0 * 27.0).round() as i32;
        skin.draw(f, bal_sheet, 9, bf * 15, 38, 13, 177, 57);
        let bt = if self.is_pressed(Ctrl::Balance) { 0 } else { 15 };
        skin.draw(f, bal_sheet, bt, 422, 14, 11, 177 + ((core.balance + 100.0) / 200.0 * 24.0).round() as i32, 58);

        // EQ / PL toggles
        for (c, on, sx) in [(Ctrl::Eq, eq_open, 0), (Ctrl::Pl, pl_open, 23)] {
            let sx = sx + if self.is_pressed(c) { 46 } else { 0 };
            let dx = if c == Ctrl::Eq { 219 } else { 242 };
            skin.draw(f, "shufrep", sx, if on { 73 } else { 61 }, 23, 12, dx, 58);
        }

        // position bar: its thumb only while a song is loaded
        skin.draw(f, "posbar", 0, 0, 248, 10, 16, 72);
        if let (true, Some(d)) = (playing, core.duration()) {
            let p = (self.seek_preview.unwrap_or(core.position()) / d).clamp(0.0, 1.0);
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
        for (c, on, sx, w, dx) in [(Ctrl::Shuffle, core.shuffle, 28, 47, 164), (Ctrl::Repeat, core.repeat, 0, 28, 210)] {
            let sy = if on { 30 } else { 0 } + if self.is_pressed(c) { 15 } else { 0 };
            skin.draw(f, "shufrep", sx, sy, w, 15, dx, 89);
        }
    }

    fn draw_time(&self, f: &mut Bitmap, skin: &Skin, core: &Core, now: Instant) {
        if core.state == PlayState::Stopped {
            return;
        }
        // paused: the time blinks
        if core.state == PlayState::Paused && (now.duration_since(self.started).as_millis() / 500) % 2 == 1 {
            return;
        }
        let pos = core.position();
        let remaining = self.remaining && core.duration().is_some();
        let shown = if remaining { core.duration().unwrap_or(0.0) - pos } else { pos }.max(0.0) as u32;
        let (m, s) = ((shown / 60).min(99), shown % 60);
        let ex = skin.sheet("nums_ex").is_some();
        let sheet = if ex { "nums_ex" } else { "numbers" };
        let digits = [m / 10, m % 10, s / 10, s % 10];
        for (d, x) in digits.iter().zip([48, 60, 78, 90]) {
            skin.draw(f, sheet, *d as i32 * 9, 0, 9, 13, x, 26);
        }
        if remaining {
            if ex {
                skin.draw(f, sheet, 99, 0, 9, 13, 36, 26);
            } else {
                skin.draw(f, sheet, 20, 6, 5, 1, 38, 32); // a slice of a digit's middle bar
            }
        }
    }

    fn draw_marquee(&self, f: &mut Bitmap, skin: &Skin, core: &Core) {
        const MX: i32 = 111;
        const MW: usize = 154;
        let text = match self.pressed {
            Some(Ctrl::Volume) => format!("Volume: {}%", core.volume.round()),
            Some(Ctrl::Balance) => match core.balance.round() as i32 {
                0 => "Balance: Center".to_string(),
                b if b < 0 => format!("Balance: {}% Left", -b),
                b => format!("Balance: {b}% Right"),
            },
            Some(Ctrl::Seek) => {
                let p = self.seek_preview.unwrap_or(core.position());
                let d = core.duration().unwrap_or(1.0).max(1.0);
                let (a, l) = (p as u32, d as u32);
                format!("Seek to: {}:{:02}/{}:{:02} ({}%)", a / 60, a % 60, l / 60, l % 60, (p / d * 100.0) as u32)
            }
            _ => String::new(),
        };
        let title = Self::song_title(core);
        let scrolling = text.is_empty() && title.chars().count() * 5 > MW;
        let text = if text.is_empty() { title } else { text };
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
    fn volume_drag_clamps() {
        let mut m = MainWindow::new();
        let mut c = Core::new();
        m.mouse_down(&mut c, 110, 60);
        assert_eq!(c.volume, 0.0);
        m.mouse_move(&mut c, 400, 60);
        assert_eq!(c.volume, 100.0);
        m.mouse_up(&mut c, 400, 60);
    }

    #[test]
    fn release_outside_cancels() {
        let mut m = MainWindow::new();
        let mut c = Core::new();
        m.mouse_down(&mut c, 166, 95);
        m.mouse_up(&mut c, 20, 30);
        assert!(!c.shuffle);
        m.mouse_down(&mut c, 166, 95);
        m.mouse_up(&mut c, 166, 95);
        assert!(c.shuffle);
    }

    #[test]
    fn close_button() {
        let mut m = MainWindow::new();
        let mut c = Core::new();
        m.mouse_down(&mut c, 267, 6);
        assert_eq!(m.mouse_up(&mut c, 267, 6), Action::Close);
    }
}
