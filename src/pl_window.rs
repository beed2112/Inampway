//! The playlist editor (pledit.bmp): a resizable frame built from tiles, the song list in the
//! skin's font and colours, a scrollbar, the ADD / REM / SEL / MISC / LIST pop-up menus, mini
//! transport buttons and the running time.

use crate::core::Core;
use crate::font::{parse_color, Font};
use crate::gfx::Bitmap;
use crate::skin::{draw_text, Skin};
use std::time::Instant;

pub const BASE_W: usize = 275;
pub const BASE_H: usize = 116;
const ROW_H: i32 = 13;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum MenuItem {
    AddUrl,
    AddDir,
    AddFile,
    RemAll,
    Crop,
    RemSel,
    InvSel,
    SelZero,
    SelAll,
    SortList,
    FileInfo,
    MiscOpts,
    NewList,
    SaveList,
    LoadList,
}

/// A bottom button and its menu, items top to bottom: (item, sprite x, sprite y); pressed is x+23.
struct Menu {
    button_x: fn(i32) -> i32,
    items: &'static [(MenuItem, i32, i32)],
}

const MENUS: [Menu; 5] = [
    Menu { button_x: |_| 14, items: &[(MenuItem::AddUrl, 0, 111), (MenuItem::AddDir, 0, 130), (MenuItem::AddFile, 0, 149)] },
    Menu { button_x: |_| 43, items: &[(MenuItem::RemAll, 54, 111), (MenuItem::Crop, 54, 130), (MenuItem::RemSel, 54, 149)] },
    Menu { button_x: |_| 72, items: &[(MenuItem::InvSel, 104, 111), (MenuItem::SelZero, 104, 130), (MenuItem::SelAll, 104, 149)] },
    Menu { button_x: |_| 101, items: &[(MenuItem::SortList, 154, 111), (MenuItem::FileInfo, 154, 130), (MenuItem::MiscOpts, 154, 149)] },
    Menu { button_x: |w| w - 44, items: &[(MenuItem::NewList, 204, 111), (MenuItem::SaveList, 204, 130), (MenuItem::LoadList, 204, 149)] },
];

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Ctrl {
    Close,
    TitleBar,
    List,
    Scroll,
    Resize,
    MenuButton(usize),
    Mini(usize), // prev play pause stop next eject
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    DragWindow,
    Resize(usize, usize),
    Menu(MenuItem),
    OpenFiles,
}

pub struct PlWindow {
    pub focused: bool,
    /// extra size in steps: width 275 + 25·w, height 116 + 29·h
    pub units: (usize, usize),
    pub selected: Vec<bool>,
    anchor: usize,
    scroll: usize,
    pressed: Option<Ctrl>,
    hover: Option<Ctrl>,
    menu: Option<usize>,
    menu_hover: Option<usize>,
    resize_from: (i32, i32, usize, usize),
    last_click: (Instant, usize),
    font: Option<Font>,
    font_name: String,
}

impl PlWindow {
    pub fn new() -> Self {
        PlWindow {
            focused: false,
            units: (0, 2),
            selected: Vec::new(),
            anchor: 0,
            scroll: 0,
            pressed: None,
            hover: None,
            menu: None,
            menu_hover: None,
            resize_from: (0, 0, 0, 0),
            last_click: (Instant::now(), usize::MAX),
            font: None,
            font_name: String::new(),
        }
    }

    pub fn size(&self) -> (usize, usize) {
        (BASE_W + 25 * self.units.0, BASE_H + 29 * self.units.1)
    }

    fn rows_visible(&self) -> usize {
        let (_, h) = self.size();
        ((h as i32 - 20 - 38) / ROW_H).max(1) as usize
    }

    fn sync_len(&mut self, n: usize) {
        self.selected.resize(n, false);
        let max = n.saturating_sub(self.rows_visible());
        self.scroll = self.scroll.min(max);
    }

    fn hit(&self, x: i32, y: i32) -> Option<Ctrl> {
        let (w, h) = self.size();
        let (w, h) = (w as i32, h as i32);
        let r = |rx: i32, ry: i32, rw: i32, rh: i32| x >= rx && y >= ry && x < rx + rw && y < ry + rh;
        if r(w - 11, 3, 9, 9) {
            return Some(Ctrl::Close);
        }
        if r(0, 0, w, 20) {
            return Some(Ctrl::TitleBar);
        }
        if r(12, 20, w - 32, h - 58) {
            return Some(Ctrl::List);
        }
        if r(w - 15, 20, 8, h - 58) {
            return Some(Ctrl::Scroll);
        }
        if r(w - 20, h - 20, 20, 20) {
            return Some(Ctrl::Resize);
        }
        for (i, m) in MENUS.iter().enumerate() {
            if r((m.button_x)(w), h - 30, 22, 18) {
                return Some(Ctrl::MenuButton(i));
            }
        }
        let mini = [(6, 7), (14, 8), (23, 10), (33, 9), (42, 8), (50, 9)];
        for (i, (ox, mw)) in mini.iter().enumerate() {
            if r(w - 150 + ox, h - 16, *mw, 8) {
                return Some(Ctrl::Mini(i));
            }
        }
        None
    }

    /// The menu item under (x, y) while a menu is open.
    fn menu_item_at(&self, x: i32, y: i32) -> Option<usize> {
        let m = &MENUS[self.menu?];
        let (w, h) = self.size();
        let bx = (m.button_x)(w as i32);
        let n = m.items.len() as i32;
        if x < bx || x >= bx + 22 {
            return None;
        }
        let top = h as i32 - 30 - 18 * (n - 1);
        if y < top || y >= h as i32 - 12 {
            return None;
        }
        Some(((y - top) / 18) as usize)
    }

    fn row_at(&self, y: i32) -> usize {
        self.scroll + ((y - 20).max(0) / ROW_H) as usize
    }

    fn set_scroll_from(&mut self, y: i32, n: usize) {
        let (_, h) = self.size();
        let track = h as i32 - 58 - 18;
        let max = n.saturating_sub(self.rows_visible());
        let t = ((y - 20 - 9) as f64 / track.max(1) as f64).clamp(0.0, 1.0);
        self.scroll = (t * max as f64).round() as usize;
    }

    pub fn wheel(&mut self, core: &Core, lines: f64) {
        let max = core.playlist.len().saturating_sub(self.rows_visible());
        let s = self.scroll as i64 - (lines * 3.0).round() as i64;
        self.scroll = s.clamp(0, max as i64) as usize;
    }

    pub fn mouse_down(&mut self, core: &mut Core, x: i32, y: i32, ctrl: bool, shift: bool) -> Action {
        self.sync_len(core.playlist.len());
        if self.menu.is_some() {
            if let Some(i) = self.menu_item_at(x, y) {
                self.menu_hover = Some(i);
                return Action::None;
            }
            self.menu = None;
        }
        let Some(c) = self.hit(x, y) else { return Action::None };
        match c {
            Ctrl::TitleBar => return Action::DragWindow,
            Ctrl::List => {
                let row = self.row_at(y);
                let n = core.playlist.len();
                if row >= n {
                    if !ctrl {
                        self.selected.iter_mut().for_each(|s| *s = false);
                    }
                    return Action::None;
                }
                let now = Instant::now();
                let double = self.last_click.1 == row && now.duration_since(self.last_click.0).as_millis() < 400;
                self.last_click = (now, row);
                if double {
                    core.play_index(row);
                    return Action::None;
                }
                if shift {
                    let (a, b) = (self.anchor.min(row), self.anchor.max(row));
                    for (i, s) in self.selected.iter_mut().enumerate() {
                        *s = (a..=b).contains(&i) || (ctrl && *s);
                    }
                } else if ctrl {
                    self.selected[row] = !self.selected[row];
                    self.anchor = row;
                } else {
                    self.selected.iter_mut().for_each(|s| *s = false);
                    self.selected[row] = true;
                    self.anchor = row;
                }
                return Action::None;
            }
            Ctrl::Scroll => self.set_scroll_from(y, core.playlist.len()),
            Ctrl::Resize => self.resize_from = (x, y, self.units.0, self.units.1),
            Ctrl::MenuButton(i) => {
                self.menu = Some(i);
                self.menu_hover = self.menu_item_at(x, y);
            }
            _ => {}
        }
        self.pressed = Some(c);
        self.hover = Some(c);
        Action::None
    }

    pub fn mouse_move(&mut self, core: &mut Core, x: i32, y: i32) -> Option<Action> {
        if self.menu.is_some() {
            let h = self.menu_item_at(x, y);
            let changed = h != self.menu_hover;
            self.menu_hover = h;
            if changed {
                return Some(Action::None);
            }
        }
        let c = self.pressed?;
        self.hover = self.hit(x, y);
        match c {
            Ctrl::Scroll => self.set_scroll_from(y, core.playlist.len()),
            Ctrl::Resize => {
                let (x0, y0, u0, v0) = self.resize_from;
                let wu = (u0 as i32 + ((x - x0) as f64 / 25.0).round() as i32).max(0) as usize;
                let hu = (v0 as i32 + ((y - y0) as f64 / 29.0).round() as i32).max(0) as usize;
                if (wu, hu) != self.units {
                    self.units = (wu, hu);
                    self.sync_len(core.playlist.len());
                    return Some(Action::Resize(wu, hu));
                }
            }
            _ => {}
        }
        Some(Action::None)
    }

    pub fn mouse_up(&mut self, core: &mut Core, x: i32, y: i32) -> Action {
        if let Some(mi) = self.menu {
            if let Some(i) = self.menu_item_at(x, y) {
                self.menu = None;
                self.menu_hover = None;
                self.pressed = None;
                return self.run_menu(core, MENUS[mi].items[i].0);
            }
            // released on the button that opened it: the menu stays open for a click
            if self.pressed != Some(Ctrl::MenuButton(mi)) || self.hit(x, y) != Some(Ctrl::MenuButton(mi)) {
                self.menu = None;
            }
            self.menu_hover = None;
            self.pressed = None;
            return Action::None;
        }
        let Some(c) = self.pressed.take() else { return Action::None };
        if self.hit(x, y) != Some(c) {
            return Action::None;
        }
        match c {
            Ctrl::Close => Action::Close,
            Ctrl::Mini(i) => {
                match i {
                    0 => core.prev(),
                    1 => core.play(),
                    2 => core.pause(),
                    3 => core.stop(),
                    4 => core.next(),
                    _ => return Action::OpenFiles,
                }
                Action::None
            }
            _ => Action::None,
        }
    }

    fn selected_indices(&self) -> Vec<usize> {
        self.selected.iter().enumerate().filter(|(_, s)| **s).map(|(i, _)| i).collect()
    }

    fn run_menu(&mut self, core: &mut Core, item: MenuItem) -> Action {
        self.sync_len(core.playlist.len());
        match item {
            MenuItem::RemSel => self.remove_selected(core),
            MenuItem::Crop => {
                let keep: Vec<usize> = (0..core.playlist.len()).filter(|i| !self.selected[*i]).collect();
                core.remove(&keep);
                self.selected = vec![true; core.playlist.len()];
            }
            MenuItem::RemAll | MenuItem::NewList => {
                core.clear();
                self.selected.clear();
                self.scroll = 0;
            }
            MenuItem::InvSel => self.selected.iter_mut().for_each(|s| *s = !*s),
            MenuItem::SelZero => self.selected.iter_mut().for_each(|s| *s = false),
            MenuItem::SelAll => self.selected.iter_mut().for_each(|s| *s = true),
            MenuItem::SortList => {
                let cur = core.current().map(|e| e.source.clone());
                core.playlist.sort_by_key(|e| e.title.to_lowercase());
                if let Some(c) = cur {
                    core.cur = core.playlist.iter().position(|e| e.source == c).unwrap_or(0);
                }
                self.selected.iter_mut().for_each(|s| *s = false);
            }
            other => return Action::Menu(other),
        }
        Action::None
    }

    pub fn remove_selected(&mut self, core: &mut Core) {
        self.sync_len(core.playlist.len());
        let sel = self.selected_indices();
        core.remove(&sel);
        self.selected = vec![false; core.playlist.len()];
        self.sync_len(core.playlist.len());
    }

    /// Keyboard in the playlist. Returns true if handled.
    pub fn key(&mut self, core: &mut Core, key: &winit::keyboard::Key, ctrl: bool) -> bool {
        use winit::keyboard::{Key, NamedKey};
        let n = core.playlist.len();
        self.sync_len(n);
        if n == 0 {
            return false;
        }
        let cur = self.selected.iter().position(|s| *s).unwrap_or(self.anchor.min(n - 1));
        let go = |s: &mut Self, i: usize| {
            s.selected.iter_mut().for_each(|x| *x = false);
            s.selected[i] = true;
            s.anchor = i;
            let rows = s.rows_visible();
            if i < s.scroll {
                s.scroll = i;
            } else if i >= s.scroll + rows {
                s.scroll = i + 1 - rows;
            }
        };
        match key {
            Key::Named(NamedKey::ArrowUp) => go(self, cur.saturating_sub(1)),
            Key::Named(NamedKey::ArrowDown) => go(self, (cur + 1).min(n - 1)),
            Key::Named(NamedKey::PageUp) => go(self, cur.saturating_sub(self.rows_visible())),
            Key::Named(NamedKey::PageDown) => go(self, (cur + self.rows_visible()).min(n - 1)),
            Key::Named(NamedKey::Home) => go(self, 0),
            Key::Named(NamedKey::End) => go(self, n - 1),
            Key::Named(NamedKey::Enter) => core.play_index(cur),
            Key::Named(NamedKey::Delete) => self.remove_selected(core),
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("a") => self.selected.iter_mut().for_each(|s| *s = true),
            _ => return false,
        }
        true
    }

    /// Scrolls so the playing song is in view.
    pub fn show_current(&mut self, core: &Core) {
        let rows = self.rows_visible();
        if core.cur < self.scroll || core.cur >= self.scroll + rows {
            self.scroll = core.cur.saturating_sub(rows / 2);
        }
        self.sync_len(core.playlist.len());
    }

    fn is_pressed(&self, c: Ctrl) -> bool {
        self.pressed == Some(c) && self.hover == Some(c)
    }

    pub fn draw(&mut self, f: &mut Bitmap, skin: &Skin, core: &Core) {
        self.sync_len(core.playlist.len());
        let (w, h) = self.size();
        if f.w != w || f.h != h {
            *f = Bitmap::new(w, h);
        }
        let (w, h) = (w as i32, h as i32);
        let col = |k: &str, d: u32| skin.pledit.get(k).and_then(|v| parse_color(v)).unwrap_or(d);
        let (normal, current, bg, selbg) = (col("normal", 0x00ff00), col("current", 0xffffff), col("normalbg", 0), col("selectedbg", 0x0000c6));

        f.fill(0, 0, w, h, bg);
        // top: corners, centred title, fillers
        let ty = if self.focused { 0 } else { 21 };
        let mut x = 25;
        while x < w - 25 {
            skin.draw(f, "pledit", 127, ty, 25, 20, x, 0);
            x += 25;
        }
        skin.draw(f, "pledit", 26, ty, 100, 20, (w - 100) / 2, 0);
        skin.draw(f, "pledit", 0, ty, 25, 20, 0, 0);
        skin.draw(f, "pledit", 153, ty, 25, 20, w - 25, 0);
        if self.is_pressed(Ctrl::Close) {
            skin.draw(f, "pledit", 52, 42, 9, 9, w - 11, 3);
        }
        // sides
        let mut y = 20;
        while y < h - 38 {
            skin.draw(f, "pledit", 0, 42, 12, 29.min(h - 38 - y), 0, y);
            skin.draw(f, "pledit", 31, 42, 20, 29.min(h - 38 - y), w - 20, y);
            y += 29;
        }
        // bottom
        let mut x = 125;
        while x < w - 150 {
            skin.draw(f, "pledit", 179, 0, 25, 38, x, h - 38);
            x += 25;
        }
        skin.draw(f, "pledit", 0, 72, 125, 38, 0, h - 38);
        skin.draw(f, "pledit", 126, 72, 150, 38, w - 150, h - 38);

        // the list
        let name = skin.pledit.get("font").cloned().unwrap_or_else(|| "Arial".into());
        if self.font.is_none() || self.font_name != name {
            self.font = Font::load(&name, 9.5);
            self.font_name = name;
        }
        let (lx, lw) = (12, w - 32);
        let rows = self.rows_visible();
        for r in 0..rows {
            let i = self.scroll + r;
            let Some(e) = core.playlist.get(i) else { break };
            let ry = 20 + r as i32 * ROW_H;
            if self.selected.get(i) == Some(&true) {
                f.fill(lx, ry, lw, ROW_H, selbg);
            }
            let c = if i == core.cur { current } else { normal };
            let dur = e.duration.map(|d| {
                let s = d.round() as u32;
                format!("{}:{:02}", s / 60, s % 60)
            });
            let label = format!("{}. {}", i + 1, e.title);
            match self.font.as_mut() {
                Some(font) => {
                    let dw = dur.as_ref().map(|d| font.width(d)).unwrap_or(0);
                    font.draw(f, &label, lx + 2, ry + 1, lw - dw - 8, c);
                    if let Some(d) = &dur {
                        font.draw(f, d, lx + lw - dw - 2, ry + 1, dw + 2, c);
                    }
                }
                None => draw_text(f, skin, &label, lx + 2, ry + 3),
            }
        }

        // scrollbar thumb
        let n = core.playlist.len();
        let max = n.saturating_sub(rows);
        let track = h - 58 - 18;
        let t = if max == 0 { 0.0 } else { self.scroll as f64 / max as f64 };
        let sx = if self.is_pressed(Ctrl::Scroll) { 61 } else { 52 };
        skin.draw(f, "pledit", sx, 53, 8, 18, w - 15, 20 + (t * track as f64).round() as i32);

        // running time: selected / total
        let total: f64 = core.playlist.iter().filter_map(|e| e.duration).sum();
        let sel: f64 = core.playlist.iter().zip(&self.selected).filter(|(_, s)| **s).filter_map(|(e, _)| e.duration).sum();
        let unknown = core.playlist.iter().any(|e| e.duration.is_none());
        let rt = format!("{}/{}{}", hms(sel), hms(total), if unknown { "+" } else { "" });
        draw_text(f, skin, &rt, w - 143, h - 28);
        // the playing time, small
        if core.state != crate::core::PlayState::Stopped {
            let p = core.position() as u32;
            draw_text(f, skin, &format!("{:>2}:{:02}", (p / 60).min(99), p % 60), w - 84 + 2, h - 15);
        }

        // an open menu, over everything
        if let Some(mi) = self.menu {
            let m = &MENUS[mi];
            let bx = (m.button_x)(w);
            let n = m.items.len() as i32;
            for (k, (_, sx, sy)) in m.items.iter().enumerate() {
                let hi = self.menu_hover == Some(k);
                skin.draw(f, "pledit", sx + if hi { 23 } else { 0 }, *sy, 22, 18, bx, h - 30 - 18 * (n - 1 - k as i32));
            }
        }
    }
}

impl Default for PlWindow {
    fn default() -> Self {
        Self::new()
    }
}

fn hms(secs: f64) -> String {
    let s = secs.round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Entry;
    use std::path::PathBuf;

    fn core_with(n: usize) -> Core {
        let mut c = Core::new();
        c.set_playlist((0..n).map(|i| Entry::file(PathBuf::from(format!("/x/{i}.mp3")))).collect(), false);
        c
    }

    #[test]
    fn select_and_remove() {
        let mut c = core_with(6);
        let mut p = PlWindow::new();
        p.mouse_down(&mut c, 50, 22, false, false); // row 0
        p.mouse_up(&mut c, 50, 22);
        p.mouse_down(&mut c, 50, 22 + 2 * ROW_H, false, true); // shift: rows 0..=2
        p.mouse_up(&mut c, 50, 22 + 2 * ROW_H);
        assert_eq!(p.selected_indices(), vec![0, 1, 2]);
        p.remove_selected(&mut c);
        assert_eq!(c.playlist.len(), 3);
    }

    #[test]
    fn menu_select_all_by_drag() {
        let mut c = core_with(3);
        let mut p = PlWindow::new();
        let (_, h) = p.size();
        let h = h as i32;
        // press SEL, drag up to the first item (INV SEL is top, SEL ALL is at the button)
        p.mouse_down(&mut c, 75, h - 25, false, false);
        assert!(p.menu.is_some());
        p.mouse_move(&mut c, 75, h - 25);
        p.mouse_up(&mut c, 75, h - 25);
        assert_eq!(p.selected_indices(), vec![0, 1, 2]);
    }

    #[test]
    fn resize_snaps_to_steps() {
        let mut c = core_with(1);
        let mut p = PlWindow::new();
        let (w, h) = p.size();
        p.mouse_down(&mut c, w as i32 - 5, h as i32 - 5, false, false);
        let a = p.mouse_move(&mut c, w as i32 - 5 + 52, h as i32 - 5 + 30);
        assert_eq!(a, Some(Action::Resize(2, 3)));
    }

    #[test]
    fn times() {
        assert_eq!(hms(59.6), "1:00");
        assert_eq!(hms(3725.0), "1:02:05");
    }
}
