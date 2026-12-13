//! Inampway: a native Linux player in the classic 2.x style.
//!
//! Usage:
//!   inampway [SKIN.wsz] [FILES/FOLDERS...] [--scale N]   open the player (default scale 2)
//!   inampway [SKIN.wsz] [FILES...] --screenshot OUT.png   render the windows without a display
//!
//! Keys: z prev, x play, c pause, v stop, b next, l open files, Shift+L open folder,
//! ←/→ seek 5 s, ↑/↓ volume, s shuffle, r repeat, Ctrl+D double size, Alt+G equalizer,
//! Alt+E playlist, Alt+L Plex library (or click the logo). In the playlist: ↑/↓ select, Enter play, Delete remove, Ctrl+A select all.
//! Drop a .wsz on a window to wear it, or music to play it.

mod audio;
mod core;
mod dialogs;
mod eq;
mod eq_window;
mod font;
mod gfx;
mod http_source;
mod lib_window;
mod main_window;
mod media;
mod pl_window;
mod plex;
mod skin;
mod state;
mod vis;

use crate::core::{expand_paths, Core, Entry, PlayState};
use anyhow::{anyhow, Result};
use dialogs::{Kind as DlgKind, Pick};
use eq_window::EqWindow;
use gfx::Bitmap;
use lib_window::LibWindow;
use main_window::{Action, MainWindow};
use pl_window::PlWindow;
use skin::Skin;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Kind {
    Main,
    Eq,
    Pl,
    Lib,
}

struct Win {
    kind: Kind,
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    _context: softbuffer::Context<Rc<Window>>,
    frame: Bitmap,
    /// where the X server says the window is (physical pixels)
    pos: (i32, i32),
    visible: bool,
    focused: bool,
    /// cursor in the window, physical pixels
    cursor: (i32, i32),
}

struct Drag {
    leader: Kind,
    grab: (i32, i32),
    /// windows moving along, with their offset from the leader
    group: Vec<(Kind, (i32, i32))>,
}

struct App {
    base_scale: u32,
    skin: Skin,
    core: Core,
    main_ui: MainWindow,
    eq_ui: EqWindow,
    pl_ui: PlWindow,
    lib_ui: LibWindow,
    wins: Vec<Win>,
    drag: Option<Drag>,
    dialog: Option<std::sync::mpsc::Receiver<Pick>>,
    mods: ModifiersState,
    last_tick: Instant,
    last_drop: Instant,
    screen: (i32, i32),
    eq_open: bool,
    pl_open: bool,
    lib_open: bool,
    last_cur: usize,
    last_sec: u64,
    skin_path: Option<PathBuf>,
    saved: state::State,
    media: Option<media::Media>,
}

const SNAP: i32 = 10;

impl App {
    fn scale(&self) -> u32 {
        self.base_scale * if self.main_ui.double { 2 } else { 1 }
    }

    fn unscaled(&self, k: Kind) -> (usize, usize) {
        match k {
            Kind::Main => (main_window::W, if self.main_ui.shade { 14 } else { main_window::H }),
            Kind::Eq => (eq_window::W, eq_window::H),
            Kind::Pl => self.pl_ui.size(),
            Kind::Lib => self.lib_ui.size(),
        }
    }

    fn phys_size(&self, k: Kind) -> (i32, i32) {
        let (w, h) = self.unscaled(k);
        let s = self.scale() as i32;
        (w as i32 * s, h as i32 * s)
    }

    fn win(&self, k: Kind) -> Option<&Win> {
        self.wins.iter().find(|w| w.kind == k)
    }
    fn win_mut(&mut self, k: Kind) -> Option<&mut Win> {
        self.wins.iter_mut().find(|w| w.kind == k)
    }
    fn kind_of(&self, id: WindowId) -> Option<Kind> {
        self.wins.iter().find(|w| w.window.id() == id).map(|w| w.kind)
    }

    fn redraw_all(&self) {
        for w in self.wins.iter().filter(|w| w.visible) {
            w.window.request_redraw();
        }
    }

    fn rect(&self, k: Kind) -> (i32, i32, i32, i32) {
        let p = self.win(k).map(|w| w.pos).unwrap_or((0, 0));
        let (w, h) = self.phys_size(k);
        (p.0, p.1, w, h)
    }

    // ---- window placement
    fn move_to(&mut self, k: Kind, x: i32, y: i32) {
        if let Some(w) = self.win_mut(k) {
            w.pos = (x, y);
            w.window.set_outer_position(PhysicalPosition::new(x, y));
        }
    }

    fn resize_window(&mut self, k: Kind) {
        let (w, h) = self.phys_size(k);
        if let Some(win) = self.win(k) {
            let _ = win.window.request_inner_size(PhysicalSize::new(w as u32, h as u32));
            win.window.request_redraw();
        }
    }

    /// Windows touching `k`, and the ones touching those (a docked stack).
    fn docked_to(&self, k: Kind) -> Vec<Kind> {
        let touch = |a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)| {
            let near = |p: i32, q: i32| (p - q).abs() <= 2;
            let hov = a.0 < b.0 + b.2 && b.0 < a.0 + a.2;
            let vov = a.1 < b.1 + b.3 && b.1 < a.1 + a.3;
            (hov && (near(a.1 + a.3, b.1) || near(b.1 + b.3, a.1))) || (vov && (near(a.0 + a.2, b.0) || near(b.0 + b.2, a.0)))
        };
        let mut group = vec![k];
        let mut i = 0;
        while i < group.len() {
            let g = group[i];
            let found: Vec<Kind> = self
                .wins
                .iter()
                .filter(|w| w.visible && !group.contains(&w.kind) && touch(self.rect(g), self.rect(w.kind)))
                .map(|w| w.kind)
                .collect();
            group.extend(found);
            i += 1;
        }
        group.remove(0);
        group
    }

    fn start_drag(&mut self, k: Kind) {
        let Some(w) = self.win(k) else { return };
        let grab = w.cursor;
        let lead = w.pos;
        // the main window pulls its docked windows along; the others move alone
        let group = if k == Kind::Main {
            self.docked_to(k).into_iter().filter_map(|g| self.win(g).map(|gw| (g, (gw.pos.0 - lead.0, gw.pos.1 - lead.1)))).collect()
        } else {
            Vec::new()
        };
        self.drag = Some(Drag { leader: k, grab, group });
    }

    fn drag_to(&mut self, k: Kind) {
        let Some(d) = &self.drag else { return };
        if d.leader != k {
            return;
        }
        let Some(w) = self.win(k) else { return };
        let (mut x, mut y) = (w.pos.0 + w.cursor.0 - d.grab.0, w.pos.1 + w.cursor.1 - d.grab.1);
        // snap to the screen's edges and to the other windows
        let (ww, wh) = self.phys_size(k);
        let others: Vec<(i32, i32, i32, i32)> = self
            .wins
            .iter()
            .filter(|o| o.visible && o.kind != k && !d.group.iter().any(|g| g.0 == o.kind))
            .map(|o| self.rect(o.kind))
            .collect();
        // (distance, correction) for x and y
        let mut bx = (SNAP + 1, 0);
        let mut by = (SNAP + 1, 0);
        let consider = |best: &mut (i32, i32), target: i32, edge: i32| {
            if (target - edge).abs() < best.0 {
                *best = ((target - edge).abs(), target - edge);
            }
        };
        consider(&mut bx, 0, x);
        consider(&mut bx, self.screen.0, x + ww);
        consider(&mut by, 0, y);
        consider(&mut by, self.screen.1, y + wh);
        for o in &others {
            if y < o.1 + o.3 + SNAP && o.1 < y + wh + SNAP {
                for (t, e) in [(o.0 + o.2, x), (o.0, x + ww), (o.0, x), (o.0 + o.2, x + ww)] {
                    consider(&mut bx, t, e);
                }
            }
            if x < o.0 + o.2 + SNAP && o.0 < x + ww + SNAP {
                for (t, e) in [(o.1 + o.3, y), (o.1, y + wh), (o.1, y), (o.1 + o.3, y + wh)] {
                    consider(&mut by, t, e);
                }
            }
        }
        if bx.0 <= SNAP {
            x += bx.1;
        }
        if by.0 <= SNAP {
            y += by.1;
        }
        let group = d.group.clone();
        if (x, y) != w.pos {
            self.move_to(k, x, y);
            for (g, off) in group {
                self.move_to(g, x + off.0, y + off.1);
            }
        }
    }

    fn set_visible(&mut self, k: Kind, v: bool) {
        match k {
            Kind::Eq => self.eq_open = v,
            Kind::Pl => self.pl_open = v,
            Kind::Lib => self.lib_open = v,
            Kind::Main => {}
        }
        if let Some(w) = self.win_mut(k) {
            w.visible = v;
            w.window.set_visible(v);
            if v {
                let p = w.pos;
                w.window.set_outer_position(PhysicalPosition::new(p.0, p.1));
            }
        }
        self.redraw_all();
    }

    fn toggle_double(&mut self) {
        // keep the stack together: the other windows keep their place relative to the main one
        let old = self.scale() as i32;
        let main = self.win(Kind::Main).map(|w| w.pos).unwrap_or((0, 0));
        let offs: Vec<(Kind, (i32, i32))> = self.wins.iter().filter(|w| w.kind != Kind::Main).map(|w| (w.kind, (w.pos.0 - main.0, w.pos.1 - main.1))).collect();
        self.main_ui.double = !self.main_ui.double;
        let new = self.scale() as i32;
        for k in [Kind::Main, Kind::Eq, Kind::Pl, Kind::Lib] {
            self.resize_window(k);
        }
        for (k, (dx, dy)) in offs {
            self.move_to(k, main.0 + dx * new / old, main.1 + dy * new / old);
        }
    }

    // ---- drawing
    fn present(&mut self, k: Kind) -> Result<()> {
        let now = Instant::now();
        let s = self.scale() as usize;
        let f = [Kind::Main, Kind::Eq, Kind::Pl, Kind::Lib].map(|k| self.win(k).is_some_and(|w| w.focused));
        self.main_ui.focused = f[0];
        self.eq_ui.focused = f[1];
        self.pl_ui.focused = f[2];
        self.lib_ui.focused = f[3];
        let (eq_open, pl_open) = (self.eq_open, self.pl_open);
        let Some(i) = self.wins.iter().position(|w| w.kind == k) else { return Ok(()) };
        {
            let (skin, core) = (&self.skin, &self.core);
            let frame = &mut self.wins[i].frame;
            match k {
                Kind::Main => self.main_ui.draw(frame, skin, core, eq_open, pl_open, now),
                Kind::Eq => self.eq_ui.draw(frame, skin, core),
                Kind::Pl => self.pl_ui.draw(frame, skin, core),
                Kind::Lib => self.lib_ui.draw(frame, skin),
            }
        }
        let w = &mut self.wins[i];
        let size = w.window.inner_size();
        let (Some(bw), Some(bh)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return Ok(()) };
        w.surface.resize(bw, bh).map_err(|e| anyhow!("{e}"))?;
        let mut buf = w.surface.buffer_mut().map_err(|e| anyhow!("{e}"))?;
        let (bw, bh) = (size.width as usize, size.height as usize);
        let frame = &w.frame;
        // nearest-neighbour scale: every skin pixel becomes an s×s block, crisp at any size
        for y in 0..bh {
            let row = &mut buf[y * bw..(y + 1) * bw];
            let sy = y / s;
            if sy >= frame.h {
                row.fill(0);
                continue;
            }
            let src = &frame.px[sy * frame.w..(sy + 1) * frame.w];
            for (x, p) in row.iter_mut().enumerate() {
                *p = src.get(x / s).copied().unwrap_or(0) & 0xff_ffff;
            }
        }
        buf.present().map_err(|e| anyhow!("{e}"))?;
        Ok(())
    }

    // ---- actions
    fn open_dialog(&mut self, k: DlgKind) {
        if self.dialog.is_none() {
            self.dialog = Some(dialogs::open(k));
        }
    }

    fn notice(&mut self, msg: impl Into<String>) {
        self.core.notice = Some((msg.into(), Instant::now() + Duration::from_secs(3)));
        self.main_ui.reset_marquee();
    }

    fn play_paths(&mut self, paths: &[PathBuf], replace: bool) {
        let files: Vec<Entry> = expand_paths(paths).into_iter().map(Entry::file).collect();
        if files.is_empty() {
            return;
        }
        if replace {
            self.core.set_playlist(files, true);
        } else {
            self.core.add(files);
        }
        self.main_ui.reset_marquee();
        self.redraw_all();
    }

    fn handle_pick(&mut self, p: Pick) {
        match p {
            Pick::Play(paths) => self.play_paths(&paths, true),
            Pick::Add(paths) => self.play_paths(&paths, false),
            Pick::Skin(path) => self.load_skin(&path),
            Pick::Save(path) => {
                let mut out = String::from("#EXTM3U\n");
                for e in &self.core.playlist {
                    if let audio::Source::File(f) = &e.source {
                        out.push_str(&format!("#EXTINF:{},{}\n{}\n", e.duration.map(|d| d.round() as i64).unwrap_or(-1), e.title, f.display()));
                    }
                }
                let msg = match std::fs::write(&path, out) {
                    Ok(()) => "Playlist saved".to_string(),
                    Err(e) => format!("Could not save: {e}"),
                };
                self.notice(msg);
            }
        }
    }

    fn load_skin(&mut self, path: &std::path::Path) {
        match Skin::load(path) {
            Ok(sk) => {
                self.skin = sk;
                self.skin_path = Some(path.to_path_buf());
                self.redraw_all();
            }
            Err(e) => self.notice(format!("Skin error: {e:#}")),
        }
    }

    fn main_action(&mut self, a: Action, el: &ActiveEventLoop) {
        match a {
            Action::None => {}
            Action::Close => el.exit(),
            Action::Minimize => {
                for w in &self.wins {
                    if w.visible {
                        w.window.set_minimized(true);
                    }
                }
            }
            Action::DragWindow => self.start_drag(Kind::Main),
            Action::ToggleDouble => self.toggle_double(),
            Action::OpenFiles => self.open_dialog(DlgKind::PlayFiles),
            Action::ToggleEqWindow => self.set_visible(Kind::Eq, !self.eq_open),
            Action::TogglePlWindow => self.set_visible(Kind::Pl, !self.pl_open),
            Action::Menu => self.open_dialog(DlgKind::Skin),
            Action::Shade => {
                self.main_ui.shade = !self.main_ui.shade;
                self.resize_window(Kind::Main);
            }
            Action::ToggleLibrary => self.set_visible(Kind::Lib, !self.lib_open),
        }
    }

    fn pl_action(&mut self, a: pl_window::Action) {
        use pl_window::{Action as A, MenuItem as M};
        match a {
            A::None => {}
            A::Close => self.set_visible(Kind::Pl, false),
            A::DragWindow => self.start_drag(Kind::Pl),
            A::Resize(..) => self.resize_window(Kind::Pl),
            A::OpenFiles => self.open_dialog(DlgKind::PlayFiles),
            A::Menu(M::AddFile) => self.open_dialog(DlgKind::AddFiles),
            A::Menu(M::AddDir) => self.open_dialog(DlgKind::AddFolder),
            A::Menu(M::LoadList) => self.open_dialog(DlgKind::LoadList),
            A::Menu(M::SaveList) => self.open_dialog(DlgKind::SaveList),
            A::Menu(M::AddUrl) => self.notice("Add URL: use the Plex library"),
            A::Menu(_) => {}
        }
    }

    fn lib_action(&mut self, a: lib_window::Action) {
        use lib_window::Action as A;
        match a {
            A::None => {}
            A::Close => self.set_visible(Kind::Lib, false),
            A::DragWindow => self.start_drag(Kind::Lib),
            A::Resize => self.resize_window(Kind::Lib),
            A::Notice(m) => self.notice(m),
        }
    }

    fn key(&mut self, focus: Kind, key: &Key) {
        let ctrl = self.mods.control_key();
        let shift = self.mods.shift_key();
        let alt = self.mods.alt_key();
        if focus == Kind::Pl && self.pl_ui.key(&mut self.core, key, ctrl) {
            self.redraw_all();
            return;
        }
        if focus == Kind::Lib && !alt {
            let (handled, msg) = self.lib_ui.key(&mut self.core, key, shift, ctrl);
            if let Some(m) = msg {
                self.notice(m);
            }
            if handled {
                self.redraw_all();
                return;
            }
        }
        match key {
            Key::Character(c) => match c.to_lowercase().as_str() {
                "d" if ctrl => self.toggle_double(),
                "g" if alt => self.set_visible(Kind::Eq, !self.eq_open),
                "e" if alt => self.set_visible(Kind::Pl, !self.pl_open),
                "l" if alt => self.set_visible(Kind::Lib, !self.lib_open),
                "z" => self.core.prev(),
                "x" => self.core.play(),
                "c" => self.core.pause(),
                "v" => self.core.stop(),
                "b" => self.core.next(),
                "l" if shift => self.open_dialog(DlgKind::PlayFolder),
                "l" => self.open_dialog(DlgKind::PlayFiles),
                "s" => self.core.shuffle = !self.core.shuffle,
                "r" => self.core.repeat = !self.core.repeat,
                _ => return,
            },
            Key::Named(NamedKey::ArrowLeft) => self.core.seek_by(-5.0),
            Key::Named(NamedKey::ArrowRight) => self.core.seek_by(5.0),
            Key::Named(NamedKey::ArrowUp) => self.core.set_volume(self.core.volume + 2.0),
            Key::Named(NamedKey::ArrowDown) => self.core.set_volume(self.core.volume - 2.0),
            Key::Named(NamedKey::Space) => self.core.pause(),
            _ => return,
        }
        self.main_ui.reset_marquee();
        self.redraw_all();
    }

    fn save_state(&self) {
        let mut st = state::State::default();
        let c = &self.core;
        st.set("volume", c.volume);
        st.set("balance", c.balance);
        st.set("shuffle", c.shuffle);
        st.set("repeat", c.repeat);
        st.set("eq_on", c.eq_on);
        st.set("eq_auto", c.eq_auto);
        st.set("eq_pre", c.eq_pre);
        st.set("eq_bands", c.eq_bands.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(","));
        st.set("cur", c.cur);
        st.set("double", self.main_ui.double);
        st.set("shade", self.main_ui.shade);
        st.set("remaining", self.main_ui.remaining);
        st.set("vis", format!("{:?}", self.main_ui.vis.mode));
        st.set("eq_open", self.eq_open);
        st.set("pl_open", self.pl_open);
        st.set("lib_open", self.lib_open);
        st.set("pl_units", format!("{},{}", self.pl_ui.units.0, self.pl_ui.units.1));
        st.set("lib_units", format!("{},{}", self.lib_ui.units.0, self.lib_ui.units.1));
        for w in &self.wins {
            st.set(&format!("pos_{:?}", w.kind).to_lowercase(), format!("{},{}", w.pos.0, w.pos.1));
        }
        if let Some(p) = &self.skin_path {
            st.set("skin", p.display());
        }
        if let Err(e) = st.save().and_then(|_| state::save_playlist(&c.playlist)) {
            eprintln!("could not save settings: {e}");
        }
    }

    /// The settings saved last time (the command line wins over them).
    fn restore(&mut self, music_given: bool, skin_given: bool) {
        let st = std::mem::take(&mut self.saved);
        let c = &mut self.core;
        if let Some(v) = st.get("volume") {
            c.volume = v;
        }
        if let Some(v) = st.get("balance") {
            c.balance = v;
        }
        c.shuffle = st.get("shuffle").unwrap_or(false);
        c.repeat = st.get("repeat").unwrap_or(false);
        c.eq_on = st.get("eq_on").unwrap_or(false);
        c.eq_auto = st.get("eq_auto").unwrap_or(false);
        c.eq_pre = st.get("eq_pre").unwrap_or(0.0);
        if let Some(b) = st.list("eq_bands").filter(|b| b.len() == 10) {
            c.eq_bands.copy_from_slice(&b);
        }
        c.apply_volume();
        c.apply_eq();
        if !music_given {
            let list = state::load_playlist();
            if !list.is_empty() {
                let cur = st.get::<usize>("cur").unwrap_or(0).min(list.len() - 1);
                c.set_playlist(list, false);
                c.cur = cur;
            }
        }
        self.main_ui.double = st.get("double").unwrap_or(false);
        self.main_ui.shade = st.get("shade").unwrap_or(false);
        self.main_ui.remaining = st.get("remaining").unwrap_or(false);
        self.main_ui.vis.mode = match st.0.get("vis").map(String::as_str) {
            Some("Scope") => vis::Mode::Scope,
            Some("Off") => vis::Mode::Off,
            _ => vis::Mode::Spectrum,
        };
        self.eq_open = st.get("eq_open").unwrap_or(true);
        self.pl_open = st.get("pl_open").unwrap_or(true);
        self.lib_open = self.lib_open || st.get("lib_open").unwrap_or(false);
        if let Some((w, h)) = st.pair("pl_units") {
            self.pl_ui.units = (w.max(0) as usize, h.max(0) as usize);
        }
        if let Some((w, h)) = st.pair("lib_units") {
            self.lib_ui.units = (w.max(0) as usize, h.max(1) as usize);
        }
        if !skin_given {
            if let Some(p) = st.0.get("skin").map(PathBuf::from).filter(|p| p.exists()) {
                if let Ok(sk) = Skin::load(&p) {
                    self.skin = sk;
                    self.skin_path = Some(p);
                }
            }
        }
        self.saved = st;
    }

    fn create_window(&self, el: &ActiveEventLoop, k: Kind, pos: (i32, i32), visible: bool) -> Win {
        use winit::platform::x11::{WindowAttributesExtX11, WindowType};
        let (w, h) = self.phys_size(k);
        let title = match k {
            Kind::Main => "Inampway",
            Kind::Eq => "Inampway Equalizer",
            Kind::Pl => "Inampway Playlist",
            Kind::Lib => "Inampway Plex Library",
        };
        let mut attrs = Window::default_attributes()
            .with_title(title)
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(visible)
            .with_position(PhysicalPosition::new(pos.0, pos.1))
            .with_inner_size(PhysicalSize::new(w as u32, h as u32));
        if let Ok(img) = image::load_from_memory(include_bytes!("../packaging/inampway-48.png")) {
            let img = img.to_rgba8();
            let (iw, ih) = img.dimensions();
            attrs = attrs.with_window_icon(winit::window::Icon::from_rgba(img.into_raw(), iw, ih).ok());
        }
        if k != Kind::Main {
            // one taskbar button for the player, as the original had
            attrs = attrs.with_x11_window_type(vec![WindowType::Utility]);
        }
        let window = Rc::new(el.create_window(attrs).expect("could not open a window"));
        let context = softbuffer::Context::new(window.clone()).expect("no graphics context");
        let surface = softbuffer::Surface::new(&context, window.clone()).expect("no drawing surface");
        let (uw, uh) = self.unscaled(k);
        Win { kind: k, window, surface, _context: context, frame: Bitmap::new(uw, uh), pos, visible, focused: false, cursor: (0, 0) }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if !self.wins.is_empty() {
            return;
        }
        if let Some(m) = el.primary_monitor().or_else(|| el.available_monitors().next()) {
            let s = m.size();
            self.screen = (s.width as i32, s.height as i32);
        }
        let (mw, _) = self.phys_size(Kind::Main);
        let s = self.scale() as i32;
        let (mh, eh) = (116 * s, 116 * s);
        let x = (self.screen.0 - mw) / 2;
        let y = ((self.screen.1 - mh * 3) / 2).max(0);
        // last time's places, if they're still on this screen
        let screen = self.screen;
        let place = |k: &str, d: (i32, i32)| {
            self.saved.pair(&format!("pos_{k}")).filter(|p| p.0 > -mw / 2 && p.1 >= 0 && p.0 < screen.0 - 20 && p.1 < screen.1 - 20).unwrap_or(d)
        };
        let main = self.create_window(el, Kind::Main, place("main", (x, y)), true);
        let eq = self.create_window(el, Kind::Eq, place("eq", (x, y + mh)), self.eq_open);
        let pl = self.create_window(el, Kind::Pl, place("pl", (x, y + mh + eh)), self.pl_open);
        let lib = self.create_window(el, Kind::Lib, place("lib", (x + mw, y)), self.lib_open);
        self.wins = vec![main, eq, pl, lib];
        self.redraw_all();
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(k) = self.kind_of(id) else { return };
        let s = self.scale() as i32;
        match event {
            WindowEvent::CloseRequested => {
                if k == Kind::Main {
                    el.exit()
                } else {
                    self.set_visible(k, false)
                }
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.present(k) {
                    eprintln!("draw: {e}");
                }
            }
            WindowEvent::Resized(_) => {
                if let Some(w) = self.win(k) {
                    w.window.request_redraw();
                }
            }
            WindowEvent::Moved(p) => {
                if let Some(w) = self.win_mut(k) {
                    w.pos = (p.x, p.y);
                }
            }
            WindowEvent::Focused(f) => {
                if let Some(w) = self.win_mut(k) {
                    w.focused = f;
                }
                self.redraw_all();
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(w) = self.win_mut(k) {
                    w.cursor = (position.x as i32, position.y as i32);
                }
                if self.drag.is_some() {
                    self.drag_to(k);
                    return;
                }
                let (x, y) = (position.x as i32 / s, position.y as i32 / s);
                let changed = match k {
                    Kind::Main => self.main_ui.mouse_move(&mut self.core, x, y),
                    Kind::Eq => self.eq_ui.mouse_move(&mut self.core, x, y),
                    Kind::Pl => match self.pl_ui.mouse_move(&mut self.core, x, y) {
                        Some(a) => {
                            self.pl_action(a);
                            true
                        }
                        None => false,
                    },
                    Kind::Lib => {
                        let a = self.lib_ui.mouse_move(x, y);
                        self.lib_action(a);
                        false
                    }
                };
                if changed {
                    self.redraw_all();
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } if k == Kind::Lib => {
                let c = self.win(k).map(|w| w.cursor).unwrap_or((0, 0));
                let a = self.lib_ui.mouse_down(&mut self.core, c.0 / s, c.1 / s, true);
                self.lib_action(a);
                self.redraw_all();
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let c = self.win(k).map(|w| w.cursor).unwrap_or((0, 0));
                let (x, y) = (c.0 / s, c.1 / s);
                if state == ElementState::Released && self.drag.take().is_some() {
                    return;
                }
                let (ctrl, shift) = (self.mods.control_key(), self.mods.shift_key());
                match (k, state) {
                    (Kind::Main, ElementState::Pressed) => {
                        let a = self.main_ui.mouse_down(&mut self.core, x, y);
                        self.main_action(a, el)
                    }
                    (Kind::Main, ElementState::Released) => {
                        let a = self.main_ui.mouse_up(&mut self.core, x, y);
                        self.main_action(a, el)
                    }
                    (Kind::Eq, st) => {
                        let a = if st == ElementState::Pressed {
                            self.eq_ui.mouse_down(&mut self.core, x, y)
                        } else {
                            self.eq_ui.mouse_up(&mut self.core, x, y)
                        };
                        match a {
                            eq_window::Action::Close => self.set_visible(Kind::Eq, false),
                            eq_window::Action::DragWindow => self.start_drag(Kind::Eq),
                            eq_window::Action::Notice(m) => self.notice(m),
                            eq_window::Action::None => {}
                        }
                    }
                    (Kind::Pl, ElementState::Pressed) => {
                        let a = self.pl_ui.mouse_down(&mut self.core, x, y, ctrl, shift);
                        self.pl_action(a)
                    }
                    (Kind::Pl, ElementState::Released) => {
                        let a = self.pl_ui.mouse_up(&mut self.core, x, y);
                        self.pl_action(a)
                    }
                    (Kind::Lib, ElementState::Pressed) => {
                        let a = self.lib_ui.mouse_down(&mut self.core, x, y, false);
                        self.lib_action(a)
                    }
                    (Kind::Lib, ElementState::Released) => {
                        let a = self.lib_ui.mouse_up(x, y);
                        self.lib_action(a)
                    }
                }
                self.redraw_all();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y as f64,
                    MouseScrollDelta::PixelDelta(p) => p.y.signum(),
                };
                if k == Kind::Pl {
                    self.pl_ui.wheel(&self.core, d);
                } else if k == Kind::Lib {
                    self.lib_ui.wheel(d);
                } else {
                    self.core.set_volume(self.core.volume + d * 2.0);
                }
                self.redraw_all();
            }
            // (keys already held when a window gains focus arrive as synthetic presses: not typed)
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } if event.state == ElementState::Pressed => {
                if std::env::var_os("INAMPWAY_DEBUG").is_some() {
                    eprintln!("key {k:?}: {:?} text={:?} mods={:?}", event.logical_key, event.text, self.mods);
                }
                self.key(k, &event.logical_key);
            }
            // a skin is worn; music replaces the playlist (several files dropped at once arrive
            // one by one: the first replaces, the rest are added); on the playlist it's added
            WindowEvent::DroppedFile(path) => {
                if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wsz") || e.eq_ignore_ascii_case("zip")) {
                    self.load_skin(&path);
                } else {
                    let now = Instant::now();
                    let first = now.duration_since(self.last_drop).as_millis() > 500;
                    self.last_drop = now;
                    self.play_paths(&[path], first && k != Kind::Pl);
                }
            }
            _ => {}
        }
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        self.save_state();
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        if let Some(rx) = &self.dialog {
            match rx.try_recv() {
                Ok(p) => {
                    self.dialog = None;
                    self.handle_pick(p);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.dialog = None,
                Err(_) => {}
            }
        }
        if now.duration_since(self.last_tick).as_millis() >= 50 {
            self.last_tick = now;
            let moved = self.main_ui.tick(now);
            self.main_ui.tick_vis(&self.core);
            let (lib_changed, lib_msg) = self.lib_ui.poll(&mut self.core);
            if let Some(m) = lib_msg {
                self.notice(m);
            }
            let mut changed = self.core.poll() || lib_changed;
            if let Some(mut m) = self.media.take() {
                let (c, req) = m.poll(&mut self.core);
                changed |= c;
                match req {
                    media::Request::Quit => el.exit(),
                    media::Request::Raise => {
                        if let Some(w) = self.win(Kind::Main) {
                            w.window.set_minimized(false);
                            w.window.focus_window();
                        }
                    }
                    media::Request::None => {}
                }
                m.update(&self.core);
                self.media = Some(m);
            }
            if self.core.cur != self.last_cur {
                self.last_cur = self.core.cur;
                self.pl_ui.show_current(&self.core);
                self.main_ui.reset_marquee();
            }
            let sec = self.core.position() as u64;
            if changed {
                self.redraw_all();
            } else {
                // the main window moves 20 times a second (time, title); the playlist only shows
                // the time, once a second; the equalizer only changes when touched
                if moved || self.core.state != PlayState::Stopped {
                    if let Some(w) = self.win(Kind::Main) {
                        w.window.request_redraw();
                    }
                }
                if sec != self.last_sec {
                    if let Some(w) = self.win(Kind::Pl).filter(|w| w.visible) {
                        w.window.request_redraw();
                    }
                }
            }
            self.last_sec = sec;
        }
        el.set_control_flow(ControlFlow::WaitUntil(self.last_tick + Duration::from_millis(50)));
    }
}

fn screenshot(skin: &Skin, music: &[PathBuf], out: &std::path::Path, scale: u32) -> Result<()> {
    let main_ui = MainWindow::new();
    let mut eq_ui = EqWindow::new();
    let mut pl_ui = PlWindow::new();
    let mut core = Core::new();
    let files: Vec<Entry> = expand_paths(music).into_iter().map(Entry::file).collect();
    if !files.is_empty() {
        core.set_playlist(files, true);
        core.engine.set_paused(true);
        let t = Instant::now();
        while (core.info.is_none() || core.playlist.iter().any(|e| !e.known)) && t.elapsed() < Duration::from_secs(10) {
            core.poll();
            std::thread::sleep(Duration::from_millis(20));
        }
        core.state = PlayState::Playing;
    }
    core.eq_on = true;
    core.eq_bands = eq_window::PRESETS[1].2;
    eq_ui.focused = false;
    pl_ui.focused = false;
    let mut a = Bitmap::new(main_window::W, main_window::H);
    main_ui.draw(&mut a, skin, &core, true, true, Instant::now());
    let mut b = Bitmap::new(eq_window::W, eq_window::H);
    eq_ui.draw(&mut b, skin, &core);
    let mut c = Bitmap::new(1, 1);
    pl_ui.draw(&mut c, skin, &core);
    let mut all = Bitmap::new(c.w.max(a.w), a.h + b.h + c.h);
    all.blit(&a, 0, 0, a.w as i32, a.h as i32, 0, 0);
    all.blit(&b, 0, 0, b.w as i32, b.h as i32, 0, a.h as i32);
    all.blit(&c, 0, 0, c.w as i32, c.h as i32, 0, (a.h + b.h) as i32);
    let img = image::imageops::resize(&all.to_rgba(), all.w as u32 * scale, all.h as u32 * scale, image::imageops::FilterType::Nearest);
    img.save(out)?;
    println!("wrote {}", out.display());
    Ok(())
}

fn main() -> Result<()> {
    let mut skin_path: Option<PathBuf> = None;
    let mut music: Vec<PathBuf> = Vec::new();
    let mut shot: Option<PathBuf> = None;
    let mut scale = 2u32;
    let mut library = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--scale" => scale = args.next().and_then(|v| v.parse().ok()).filter(|&v| (1..=8).contains(&v)).unwrap_or(2),
            "--screenshot" => shot = args.next().map(PathBuf::from),
            "--library" => library = true,
            "-h" | "--help" => {
                println!("usage: inampway [SKIN.wsz] [MUSIC FILES OR FOLDERS...] [--scale N] [--library] [--screenshot OUT.png]");
                return Ok(());
            }
            _ => {
                let p = PathBuf::from(a);
                if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wsz")) {
                    skin_path = Some(p);
                } else {
                    music.push(p);
                }
            }
        }
    }
    let skin = match &skin_path {
        Some(p) => Skin::load(p)?,
        None => Skin::default_skin()?,
    };
    if let Some(out) = shot {
        return screenshot(&skin, &music, &out, scale);
    }

    // The classic windows place and dock themselves, which Wayland doesn't allow; X11 (or
    // XWayland) does.
    let event_loop = {
        use winit::platform::x11::EventLoopBuilderExtX11;
        EventLoop::builder().with_x11().build()?
    };

    let mut core = Core::new();
    let files: Vec<Entry> = expand_paths(&music).into_iter().map(Entry::file).collect();
    if !files.is_empty() {
        core.set_playlist(files, true);
    }
    let mut app = App {
        base_scale: scale,
        skin,
        core,
        main_ui: MainWindow::new(),
        eq_ui: EqWindow::new(),
        pl_ui: PlWindow::new(),
        lib_ui: LibWindow::new(),
        wins: Vec::new(),
        drag: None,
        dialog: None,
        mods: ModifiersState::empty(),
        last_tick: Instant::now(),
        last_drop: Instant::now() - Duration::from_secs(10),
        screen: (1920, 1080),
        eq_open: true,
        pl_open: true,
        lib_open: library,
        last_cur: usize::MAX,
        last_sec: 0,
        skin_path: skin_path.clone(),
        saved: state::State::load(),
        media: Some(media::Media::new()),
    };
    app.restore(!music.is_empty(), skin_path.is_some());
    event_loop.run_app(&mut app)?;
    Ok(())
}
