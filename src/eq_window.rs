//! The equalizer window (eqmain.bmp): on / auto, presets, the curve graph, preamp and 10 bands.

use crate::core::Core;
use crate::gfx::Bitmap;
use crate::skin::Skin;

pub const W: usize = 275;
pub const H: usize = 116;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Ctrl {
    Close,
    On,
    Auto,
    Presets,
    Slider(usize), // 0 = preamp, 1..=10 = bands
    TitleBar,
}

fn slider_x(i: usize) -> i32 {
    if i == 0 {
        21
    } else {
        78 + 18 * (i as i32 - 1)
    }
}

fn hit(x: i32, y: i32) -> Option<Ctrl> {
    let r = |rx: i32, ry: i32, w: i32, h: i32| x >= rx && y >= ry && x < rx + w && y < ry + h;
    if r(264, 3, 9, 9) {
        return Some(Ctrl::Close);
    }
    if r(14, 18, 26, 12) {
        return Some(Ctrl::On);
    }
    if r(40, 18, 32, 12) {
        return Some(Ctrl::Auto);
    }
    if r(217, 18, 44, 12) {
        return Some(Ctrl::Presets);
    }
    for i in 0..11 {
        if r(slider_x(i), 38, 14, 63) {
            return Some(Ctrl::Slider(i));
        }
    }
    if r(0, 0, 275, 14) {
        return Some(Ctrl::TitleBar);
    }
    None
}

pub const PRESETS: &[(&str, f64, [f64; 10])] = &[
    ("Flat", 0.0, [0.0; 10]),
    ("Rock", -1.0, [5.0, 3.0, -3.0, -5.0, -2.0, 2.5, 5.5, 7.0, 7.0, 7.0]),
    ("Pop", -1.0, [-1.0, 3.0, 5.0, 5.5, 3.5, -1.0, -2.0, -2.0, -1.0, -1.0]),
    ("Classical", 0.0, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -4.5, -4.5, -4.5, -6.0]),
    ("Dance", -1.0, [6.0, 4.5, 1.5, 0.0, 0.0, -3.5, -4.5, -4.5, 0.0, 0.0]),
    ("Full Bass", -3.0, [6.0, 6.0, 6.0, 3.5, 1.0, -2.5, -5.0, -6.0, -6.5, -6.5]),
    ("Full Treble", -3.0, [-6.0, -6.0, -6.0, -2.5, 1.5, 7.0, 10.0, 10.0, 10.0, 10.5]),
    ("Live", 0.0, [-3.0, 0.0, 2.5, 3.5, 3.5, 3.5, 2.5, 1.5, 1.5, 1.5]),
    ("Headphones", -1.0, [3.0, 7.0, 3.5, -2.5, -1.5, 1.0, 3.0, 6.0, 8.0, 9.0]),
    ("Soft", 0.0, [3.0, 1.0, -1.0, -1.5, -1.0, 1.0, 3.5, 6.0, 7.0, 8.0]),
];

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    DragWindow,
    Notice(String),
}

#[derive(Default)]
pub struct EqWindow {
    pub focused: bool,
    pressed: Option<Ctrl>,
    hover: Option<Ctrl>,
    preset: usize,
}

impl EqWindow {
    pub fn new() -> Self {
        EqWindow::default()
    }

    fn slide(&self, core: &mut Core, i: usize, y: i32) {
        let v = (12.0 - (y - 38 - 5) as f64 / 51.0 * 24.0).clamp(-12.0, 12.0);
        let v = if v.abs() < 0.75 { 0.0 } else { (v * 2.0).round() / 2.0 };
        if i == 0 {
            core.eq_pre = v;
        } else {
            core.eq_bands[i - 1] = v;
        }
        core.apply_eq();
    }

    pub fn mouse_down(&mut self, core: &mut Core, x: i32, y: i32) -> Action {
        let Some(c) = hit(x, y) else { return Action::None };
        if c == Ctrl::TitleBar {
            return Action::DragWindow;
        }
        self.pressed = Some(c);
        self.hover = Some(c);
        if let Ctrl::Slider(i) = c {
            self.slide(core, i, y);
        }
        Action::None
    }

    pub fn mouse_move(&mut self, core: &mut Core, x: i32, y: i32) -> bool {
        let Some(c) = self.pressed else { return false };
        self.hover = hit(x, y);
        if let Ctrl::Slider(i) = c {
            self.slide(core, i, y);
        }
        true
    }

    pub fn mouse_up(&mut self, core: &mut Core, x: i32, y: i32) -> Action {
        let Some(c) = self.pressed.take() else { return Action::None };
        if hit(x, y) != Some(c) {
            return Action::None;
        }
        match c {
            Ctrl::Close => Action::Close,
            Ctrl::On => {
                core.eq_on = !core.eq_on;
                core.apply_eq();
                Action::None
            }
            Ctrl::Auto => {
                core.eq_auto = !core.eq_auto;
                Action::None
            }
            Ctrl::Presets => {
                self.preset = (self.preset + 1) % PRESETS.len();
                let (name, pre, bands) = PRESETS[self.preset];
                core.eq_pre = pre;
                core.eq_bands = bands;
                core.apply_eq();
                Action::Notice(format!("EQ preset: {name}"))
            }
            _ => Action::None,
        }
    }

    fn is_pressed(&self, c: Ctrl) -> bool {
        self.pressed == Some(c) && self.hover == Some(c)
    }

    pub fn draw(&self, f: &mut Bitmap, skin: &Skin, core: &Core) {
        f.fill(0, 0, W as i32, H as i32, 0);
        skin.draw(f, "eqmain", 0, 0, 275, 116, 0, 0);
        skin.draw(f, "eqmain", 0, if self.focused { 134 } else { 149 }, 275, 14, 0, 0);
        if self.is_pressed(Ctrl::Close) {
            skin.draw(f, "eqmain", 0, 125, 9, 9, 264, 3);
        }

        let p = |c| self.is_pressed(c);
        let on_sx = match (core.eq_on, p(Ctrl::On)) {
            (false, false) => 10,
            (false, true) => 128,
            (true, false) => 69,
            (true, true) => 187,
        };
        skin.draw(f, "eqmain", on_sx, 119, 26, 12, 14, 18);
        let auto_sx = match (core.eq_auto, p(Ctrl::Auto)) {
            (false, false) => 36,
            (false, true) => 154,
            (true, false) => 95,
            (true, true) => 213,
        };
        skin.draw(f, "eqmain", auto_sx, 119, 32, 12, 40, 18);
        skin.draw(f, "eqmain", 224, if p(Ctrl::Presets) { 176 } else { 164 }, 44, 12, 217, 18);

        self.draw_graph(f, skin, core);

        for i in 0..11 {
            let v = if i == 0 { core.eq_pre } else { core.eq_bands[i - 1] };
            let n = (((v + 12.0) / 24.0 * 27.0).round() as i32).clamp(0, 27);
            let (sx, sy) = (13 + (n % 14) * 15, 164 + (n / 14) * 65);
            let x = slider_x(i);
            skin.draw(f, "eqmain", sx, sy, 14, 63, x, 38);
            let ty = 38 + ((12.0 - v) / 24.0 * 51.0).round() as i32;
            skin.draw(f, "eqmain", 0, if p(Ctrl::Slider(i)) { 176 } else { 164 }, 11, 11, x + 1, ty);
        }
    }

    fn draw_graph(&self, f: &mut Bitmap, skin: &Skin, core: &Core) {
        const GX: i32 = 86;
        const GY: i32 = 17;
        const GW: i32 = 113;
        const GH: i32 = 19;
        skin.draw(f, "eqmain", 0, 294, GW, GH, GX, GY);
        let to_y = |v: f64| (((12.0 - v) / 24.0) * (GH - 1) as f64).round() as i32;
        skin.draw(f, "eqmain", 0, 314, GW, 1, GX, GY + to_y(core.eq_pre));
        // the curve: smooth steps between the 10 bands, each height in its own colour
        let pts: Vec<(f64, f64)> = core
            .eq_bands
            .iter()
            .enumerate()
            .map(|(i, v)| (i as f64 * (GW - 1) as f64 / 9.0, ((12.0 - v) / 24.0) * (GH - 1) as f64))
            .collect();
        for x in 0..GW {
            let xf = x as f64;
            let k = pts.iter().rposition(|p| p.0 <= xf).unwrap_or(0).min(8);
            let (a, b) = (pts[k], pts[k + 1]);
            let t = ((xf - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
            let s = t * t * (3.0 - 2.0 * t);
            let y = (a.1 + (b.1 - a.1) * s).round() as i32;
            let y = y.clamp(0, GH - 1);
            skin.draw(f, "eqmain", 115, 294 + y, 1, 1, GX + x, GY + y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_and_buttons() {
        let mut w = EqWindow::new();
        let mut c = Core::new();
        // drag the 1 kHz band (5th) to the top
        w.mouse_down(&mut c, slider_x(5) + 5, 40);
        w.mouse_up(&mut c, slider_x(5) + 5, 40);
        assert_eq!(c.eq_bands[4], 12.0);
        w.mouse_down(&mut c, 20, 22);
        w.mouse_up(&mut c, 20, 22);
        assert!(c.eq_on);
        assert_eq!(hit(266, 5), Some(Ctrl::Close));
    }
}
