//! pmAniW-rs: a native Linux player in the classic 2.x style.
//!
//! Usage:
//!   pmaniw [SKIN.wsz] [FILES/FOLDERS...] [--scale N]   open the player (default scale 2)
//!   pmaniw [SKIN.wsz] --screenshot OUT.png render one frame without a display and exit
//!
//! Keys: z prev, x play, c pause, v stop, b next, l open files, Shift+L open folder,
//! ←/→ seek 5 s, ↑/↓ volume, s shuffle, r repeat, Ctrl+D double size.
//! Drop a .wsz on the window to wear it, or music to play it.

mod audio;
mod core;
mod dialogs;
mod eq;
mod gfx;
mod http_source;
mod main_window;
mod skin;

use anyhow::{anyhow, Result};
use crate::core::{expand_paths, Core, Entry};
use dialogs::{Kind, Pick};
use gfx::Bitmap;
use main_window::{Action, MainWindow, H, W};
use skin::Skin;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

struct Gfx {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    _context: softbuffer::Context<Rc<Window>>,
}

struct App {
    base_scale: u32,
    skin: Skin,
    core: Core,
    ui: MainWindow,
    dialog: Option<std::sync::mpsc::Receiver<Pick>>,
    frame: Bitmap,
    gfx: Option<Gfx>,
    cursor: (i32, i32),
    mods: ModifiersState,
    last_tick: Instant,
    last_drop: Instant,
}

impl App {
    fn scale(&self) -> u32 {
        self.base_scale * if self.ui.double { 2 } else { 1 }
    }

    fn size(&self) -> PhysicalSize<u32> {
        PhysicalSize::new(W as u32 * self.scale(), H as u32 * self.scale())
    }

    fn redraw(&self) {
        if let Some(g) = &self.gfx {
            g.window.request_redraw();
        }
    }

    fn apply_scale(&mut self) {
        let size = self.size();
        if let Some(g) = &self.gfx {
            let _ = g.window.request_inner_size(size);
        }
        self.redraw();
    }

    fn present(&mut self) -> Result<()> {
        let now = Instant::now();
        self.ui.draw(&mut self.frame, &self.skin, &self.core, false, false, now);
        let s = self.scale() as usize;
        let Some(g) = &mut self.gfx else { return Ok(()) };
        let size = g.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return Ok(()) };
        g.surface.resize(w, h).map_err(|e| anyhow!("{e}"))?;
        let mut buf = g.surface.buffer_mut().map_err(|e| anyhow!("{e}"))?;
        let (bw, bh) = (size.width as usize, size.height as usize);
        // nearest-neighbour scale: every skin pixel becomes an s×s block, crisp at any size
        for y in 0..bh {
            let row = &mut buf[y * bw..(y + 1) * bw];
            let sy = y / s;
            if sy >= self.frame.h {
                row.fill(0);
                continue;
            }
            let src = &self.frame.px[sy * self.frame.w..(sy + 1) * self.frame.w];
            for (x, p) in row.iter_mut().enumerate() {
                *p = src.get(x / s).copied().unwrap_or(0);
            }
        }
        buf.present().map_err(|e| anyhow!("{e}"))?;
        Ok(())
    }

    fn handle_action(&mut self, a: Action, el: &ActiveEventLoop) {
        match a {
            Action::None => {}
            Action::Close => el.exit(),
            Action::Minimize => {
                if let Some(g) = &self.gfx {
                    g.window.set_minimized(true);
                }
            }
            Action::DragWindow => {
                if let Some(g) = &self.gfx {
                    let _ = g.window.drag_window();
                }
            }
            Action::ToggleDouble => {
                self.ui.double = !self.ui.double;
                self.apply_scale();
            }
            Action::OpenFiles => self.open_dialog(Kind::PlayFiles),
            Action::ToggleEqWindow | Action::TogglePlWindow | Action::Menu | Action::Shade => {}
        }
    }

    fn open_dialog(&mut self, k: Kind) {
        if self.dialog.is_none() {
            self.dialog = Some(dialogs::open(k));
        }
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
        self.ui.reset_marquee();
        self.redraw();
    }

    fn handle_pick(&mut self, p: Pick) {
        match p {
            Pick::Play(paths) => self.play_paths(&paths, true),
            Pick::Add(paths) => self.play_paths(&paths, false),
            Pick::Skin(path) => self.load_skin(&path),
        }
    }

    fn load_skin(&mut self, path: &std::path::Path) {
        match Skin::load(path) {
            Ok(sk) => {
                self.skin = sk;
                self.redraw();
            }
            Err(e) => eprintln!("skin {}: {e:#}", path.display()),
        }
    }

    fn key(&mut self, key: &Key) {
        let ctrl = self.mods.control_key();
        let shift = self.mods.shift_key();
        match key {
            Key::Character(c) => match c.to_lowercase().as_str() {
                "d" if ctrl => {
                    self.ui.double = !self.ui.double;
                    self.apply_scale();
                }
                "z" => self.core.prev(),
                "x" => self.core.play(),
                "c" => self.core.pause(),
                "v" => self.core.stop(),
                "b" => self.core.next(),
                "l" if shift => self.open_dialog(Kind::PlayFolder),
                "l" => self.open_dialog(Kind::PlayFiles),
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
        self.ui.reset_marquee();
        self.redraw();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("pmAniW-rs")
            .with_decorations(false)
            .with_resizable(false)
            .with_inner_size(self.size());
        let window = Rc::new(el.create_window(attrs).expect("could not open a window"));
        let context = softbuffer::Context::new(window.clone()).expect("no graphics context");
        let surface = softbuffer::Surface::new(&context, window.clone()).expect("no drawing surface");
        self.gfx = Some(Gfx { window, surface, _context: context });
        self.redraw();
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let s = self.scale() as i32;
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.present() {
                    eprintln!("draw: {e}");
                }
            }
            WindowEvent::Resized(_) => self.redraw(),
            WindowEvent::Focused(f) => {
                self.ui.focused = f;
                self.redraw();
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as i32 / s, position.y as i32 / s);
                if self.ui.mouse_move(&mut self.core, self.cursor.0, self.cursor.1) {
                    self.redraw();
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let (x, y) = self.cursor;
                let a = match state {
                    ElementState::Pressed => self.ui.mouse_down(&mut self.core, x, y),
                    ElementState::Released => self.ui.mouse_up(&mut self.core, x, y),
                };
                self.handle_action(a, el);
                self.redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y as f64,
                    winit::event::MouseScrollDelta::PixelDelta(p) => p.y.signum(),
                };
                self.core.set_volume(self.core.volume + d * 2.0);
                self.redraw();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(&event.logical_key);
            }
            // a skin is worn; music replaces the playlist (several files dropped at once arrive
            // one by one: the first replaces, the rest are added)
            WindowEvent::DroppedFile(path) => {
                if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wsz") || e.eq_ignore_ascii_case("zip")) {
                    self.load_skin(&path);
                } else {
                    let now = Instant::now();
                    let replace = now.duration_since(self.last_drop).as_millis() > 500;
                    self.last_drop = now;
                    self.play_paths(&[path], replace);
                }
            }
            _ => {}
        }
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
            let moved = self.ui.tick(now);
            let changed = self.core.poll();
            if moved || changed || self.core.state != core::PlayState::Stopped {
                self.redraw();
            }
        }
        el.set_control_flow(ControlFlow::WaitUntil(self.last_tick + Duration::from_millis(50)));
    }
}

fn main() -> Result<()> {
    let mut skin_path: Option<PathBuf> = None;
    let mut music: Vec<PathBuf> = Vec::new();
    let mut screenshot: Option<PathBuf> = None;
    let mut scale = 2u32;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--scale" => scale = args.next().and_then(|v| v.parse().ok()).filter(|&v| (1..=8).contains(&v)).unwrap_or(2),
            "--screenshot" => screenshot = args.next().map(PathBuf::from),
            "-h" | "--help" => {
                println!("usage: pmaniw [SKIN.wsz] [MUSIC FILES OR FOLDERS...] [--scale N] [--screenshot OUT.png]");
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

    if let Some(out) = screenshot {
        // headless: one frame, scaled, for checking the renderer against references
        let ui = MainWindow::new();
        let mut core = Core::new();
        let files: Vec<Entry> = expand_paths(&music).into_iter().map(Entry::file).collect();
        if !files.is_empty() {
            core.set_playlist(files, true);
            core.engine.set_paused(true);
            let t = Instant::now();
            while core.info.is_none() && t.elapsed() < Duration::from_secs(5) {
                core.poll();
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let mut frame = Bitmap::new(W, H);
        ui.draw(&mut frame, &skin, &core, false, false, Instant::now());
        let img = image::imageops::resize(&frame.to_rgba(), (W as u32) * scale, (H as u32) * scale, image::imageops::FilterType::Nearest);
        img.save(&out)?;
        println!("wrote {}", out.display());
        return Ok(());
    }

    // The classic windows place themselves (docking, snapping), which Wayland doesn't allow;
    // X11 (or XWayland) does.
    #[cfg(target_os = "linux")]
    let event_loop = {
        use winit::platform::x11::EventLoopBuilderExtX11;
        EventLoop::builder().with_x11().build()?
    };
    #[cfg(not(target_os = "linux"))]
    let event_loop = EventLoop::new()?;

    let mut core = Core::new();
    let files: Vec<Entry> = expand_paths(&music).into_iter().map(Entry::file).collect();
    if !files.is_empty() {
        core.set_playlist(files, true);
    }
    let mut app = App {
        base_scale: scale,
        skin,
        core,
        ui: MainWindow::new(),
        dialog: None,
        last_drop: Instant::now() - Duration::from_secs(10),
        frame: Bitmap::new(W, H),
        gfx: None,
        cursor: (0, 0),
        mods: ModifiersState::empty(),
        last_tick: Instant::now(),
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
