//! pmAniW-rs: a native Linux player in the classic 2.x style.
//!
//! Usage:
//!   pmaniw [SKIN.wsz] [--scale N]          open the main window (default scale 2)
//!   pmaniw [SKIN.wsz] --screenshot OUT.png render one frame without a display and exit
//!
//! Keys: z prev, x play, c pause, v stop, b next, ←/→ seek 5 s, ↑/↓ volume, Ctrl+D double size.
//! Drop a .wsz on the window to wear it.

mod gfx;
mod main_window;
mod skin;

use anyhow::{anyhow, Result};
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
    ui: MainWindow,
    frame: Bitmap,
    gfx: Option<Gfx>,
    cursor: (i32, i32),
    mods: ModifiersState,
    last_tick: Instant,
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
        self.ui.draw(&mut self.frame, &self.skin, now);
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
        }
    }

    fn key(&mut self, key: &Key) {
        let ctrl = self.mods.control_key();
        match key {
            Key::Character(c) => match c.as_str() {
                "d" | "D" if ctrl => {
                    self.ui.double = !self.ui.double;
                    self.apply_scale();
                }
                "z" | "Z" => self.ui.prev(),
                "x" | "X" => self.ui.play(),
                "c" | "C" => self.ui.pause(),
                "v" | "V" => self.ui.stop(),
                "b" | "B" => self.ui.next(),
                _ => return,
            },
            Key::Named(NamedKey::ArrowLeft) => self.ui.seek_by(-5.0),
            Key::Named(NamedKey::ArrowRight) => self.ui.seek_by(5.0),
            Key::Named(NamedKey::ArrowUp) => self.ui.volume_by(2.0),
            Key::Named(NamedKey::ArrowDown) => self.ui.volume_by(-2.0),
            _ => return,
        }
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
                if self.ui.mouse_move(self.cursor.0, self.cursor.1) {
                    self.redraw();
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let (x, y) = self.cursor;
                let a = match state {
                    ElementState::Pressed => self.ui.mouse_down(x, y),
                    ElementState::Released => self.ui.mouse_up(x, y),
                };
                self.handle_action(a, el);
                self.redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y as f64,
                    winit::event::MouseScrollDelta::PixelDelta(p) => p.y.signum(),
                };
                self.ui.volume_by(d * 2.0);
                self.redraw();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(&event.logical_key);
            }
            WindowEvent::DroppedFile(path) => match Skin::load(&path) {
                Ok(sk) => {
                    eprintln!("skin: {}", sk.name);
                    self.skin = sk;
                    self.redraw();
                }
                Err(e) => eprintln!("skin {}: {e:#}", path.display()),
            },
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64();
        if dt >= 0.05 {
            self.last_tick = now;
            if self.ui.tick(dt, now) {
                self.redraw();
            }
        }
        el.set_control_flow(ControlFlow::WaitUntil(self.last_tick + Duration::from_millis(50)));
    }
}

fn main() -> Result<()> {
    let mut skin_path: Option<PathBuf> = None;
    let mut screenshot: Option<PathBuf> = None;
    let mut scale = 2u32;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--scale" => scale = args.next().and_then(|v| v.parse().ok()).filter(|&v| (1..=8).contains(&v)).unwrap_or(2),
            "--screenshot" => screenshot = args.next().map(PathBuf::from),
            "-h" | "--help" => {
                println!("usage: pmaniw [SKIN.wsz] [--scale N] [--screenshot OUT.png]");
                return Ok(());
            }
            _ => skin_path = Some(PathBuf::from(a)),
        }
    }
    let skin = match &skin_path {
        Some(p) => Skin::load(p)?,
        None => Skin::default_skin()?,
    };

    if let Some(out) = screenshot {
        // headless: a "playing" frame, scaled, for checking the renderer against references
        let mut ui = MainWindow::new();
        ui.play();
        ui.pos = 83.0;
        let mut frame = Bitmap::new(W, H);
        ui.draw(&mut frame, &skin, Instant::now());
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

    let mut app = App {
        base_scale: scale,
        skin,
        ui: MainWindow::new(),
        frame: Bitmap::new(W, H),
        gfx: None,
        cursor: (0, 0),
        mods: ModifiersState::empty(),
        last_tick: Instant::now(),
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
