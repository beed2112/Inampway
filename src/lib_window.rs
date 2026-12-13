//! The Plex library window, in the skin's general window frame (gen.bmp, colours from genex.bmp):
//! Artists → Albums → Tracks, Albums, Playlists and Recently added, with type-to-filter.
//!
//! Mouse: double-click opens a folder or plays a song (the list it's in becomes the playlist);
//! right-click adds to the playlist. Keys: Enter open/play, Shift+Enter play all of it,
//! Insert add, Backspace back, type to filter, Esc clear the filter.

use crate::core::{Core, Entry};
use crate::font::{parse_color, Font};
use crate::gfx::Bitmap;
use crate::plex::{self, Item, Node, Purpose, Reply, Req};
use crate::skin::Skin;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

const ROW_H: i32 = 13;

struct View {
    title: String,
    items: Vec<Item>,
    filter: String,
    sel: usize,
    scroll: usize,
    loading: bool,
    id: u64,
    error: Option<String>,
}

impl View {
    fn new(title: &str, items: Vec<Item>) -> View {
        View { title: title.into(), items, filter: String::new(), sel: 0, scroll: 0, loading: false, id: 0, error: None }
    }
    fn visible(&self) -> Vec<usize> {
        let f = self.filter.to_lowercase();
        (0..self.items.len()).filter(|&i| f.is_empty() || self.items[i].label.to_lowercase().contains(&f)).collect()
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Ctrl {
    Close,
    TitleBar,
    List,
    Resize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    DragWindow,
    Resize,
    Notice(String),
}

pub struct LibWindow {
    pub focused: bool,
    pub units: (usize, usize),
    views: Vec<View>,
    tx: Option<Sender<Req>>,
    rx: Option<Receiver<Reply>>,
    next_id: u64,
    pressed: Option<Ctrl>,
    resize_from: (i32, i32, usize, usize),
    last_click: (Instant, usize),
    font: Option<Font>,
    letters: Option<Vec<(i32, i32)>>,
    letters_skin: String,
}

fn root_items() -> Vec<Item> {
    let i = |l: &str, n: Node| Item { label: l.into(), right: String::new(), node: n };
    vec![i("Artists", Node::Artists), i("Albums", Node::Albums), i("Playlists", Node::Playlists), i("Recently added", Node::Recent)]
}

impl LibWindow {
    pub fn new() -> Self {
        let (tx, rx) = match plex::start() {
            Some((t, r)) => (Some(t), Some(r)),
            None => (None, None),
        };
        let mut root = View::new("Plex", root_items());
        if tx.is_none() {
            root.items.clear();
            root.error = Some(format!("Plex isn't set up: put PLEX_URL and PLEX_TOKEN in {}", plex::config_path().display()));
        }
        LibWindow {
            focused: false,
            units: (1, 4),
            views: vec![root],
            tx,
            rx,
            next_id: 1,
            pressed: None,
            resize_from: (0, 0, 0, 0),
            last_click: (Instant::now(), usize::MAX),
            font: None,
            letters: None,
            letters_skin: String::new(),
        }
    }

    pub fn size(&self) -> (usize, usize) {
        (275 + 25 * self.units.0, 116 + 29 * self.units.1)
    }

    fn rows_visible(&self) -> usize {
        let (_, h) = self.size();
        ((h as i32 - 20 - 14 - ROW_H) / ROW_H).max(1) as usize
    }

    fn view(&mut self) -> &mut View {
        self.views.last_mut().unwrap()
    }

    // ---- requests
    fn open(&mut self, item: &Item) {
        let Some(tx) = &self.tx else { return };
        let id = self.next_id;
        self.next_id += 1;
        let mut v = View::new(&item.label, Vec::new());
        v.loading = true;
        v.id = id;
        self.views.push(v);
        let _ = tx.send(Req::List(id, item.node.clone()));
    }

    fn fetch_tracks(&self, purpose: Purpose, node: &Node) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Req::Tracks(purpose, node.clone()));
        }
    }

    /// Picks up the server's answers. Returns true if something changed.
    pub fn poll(&mut self, core: &mut Core) -> (bool, Option<String>) {
        let Some(rx) = &self.rx else { return (false, None) };
        let mut changed = false;
        let mut notice = None;
        while let Ok(r) = rx.try_recv() {
            changed = true;
            match r {
                Reply::List { id, items } => {
                    if let Some(v) = self.views.iter_mut().find(|v| v.id == id) {
                        v.items = items;
                        v.loading = false;
                    }
                }
                Reply::Error { id, msg } => {
                    if let Some(v) = self.views.iter_mut().find(|v| v.id == id && id != 0) {
                        v.loading = false;
                        v.error = Some(msg.clone());
                    }
                    notice = Some(format!("Plex: {msg}"));
                }
                Reply::Tracks { purpose, entries } => {
                    let n = entries.len();
                    match purpose {
                        Purpose::Add => {
                            core.add(entries);
                            notice = Some(format!("Added {n} songs"));
                        }
                        Purpose::Play => core.set_playlist(entries, true),
                    }
                }
            }
        }
        (changed, notice)
    }

    /// Double-click or Enter on the selected row.
    fn activate(&mut self, core: &mut Core, all: bool) {
        let vis = self.view().visible();
        let sel = self.view().sel;
        let Some(&i) = vis.get(sel) else { return };
        let item = self.view().items[i].clone();
        match &item.node {
            Node::Track(_) => {
                // the songs of this list become the playlist, starting here
                let entries: Vec<Entry> = vis
                    .iter()
                    .filter_map(|&k| match &self.views.last().unwrap().items[k].node {
                        Node::Track(e) => Some(e.clone()),
                        _ => None,
                    })
                    .collect();
                let start = vis[..sel].iter().filter(|&&k| matches!(self.views.last().unwrap().items[k].node, Node::Track(_))).count();
                core.set_playlist(entries, false);
                core.play_index(start);
            }
            n @ (Node::Artist(_) | Node::Album(_) | Node::Playlist(_)) if all => self.fetch_tracks(Purpose::Play, n),
            _ => self.open(&item),
        }
    }

    fn add_selected(&mut self) -> Option<String> {
        let vis = self.view().visible();
        let sel = self.view().sel;
        let &i = vis.get(sel)?;
        let item = self.view().items[i].clone();
        match &item.node {
            Node::Track(_) | Node::Artist(_) | Node::Album(_) | Node::Playlist(_) => {
                self.fetch_tracks(Purpose::Add, &item.node);
                Some(format!("Adding: {}", item.label))
            }
            _ => None,
        }
    }

    fn back(&mut self) {
        if self.views.len() > 1 {
            self.views.pop();
        }
    }

    // ---- mouse and keys
    fn hit(&self, x: i32, y: i32) -> Option<Ctrl> {
        let (w, h) = self.size();
        let (w, h) = (w as i32, h as i32);
        let r = |rx: i32, ry: i32, rw: i32, rh: i32| x >= rx && y >= ry && x < rx + rw && y < ry + rh;
        if r(w - 11, 3, 9, 9) {
            Some(Ctrl::Close)
        } else if r(0, 0, w, 20) {
            Some(Ctrl::TitleBar)
        } else if r(w - 14, h - 14, 14, 14) {
            Some(Ctrl::Resize)
        } else if r(11, 20 + ROW_H, w - 19, h - 34 - ROW_H) {
            Some(Ctrl::List)
        } else if r(11, 20, w - 19, ROW_H) && self.views.len() > 1 {
            // the header: back
            Some(Ctrl::List)
        } else {
            None
        }
    }

    pub fn mouse_down(&mut self, core: &mut Core, x: i32, y: i32, right: bool) -> Action {
        let Some(c) = self.hit(x, y) else { return Action::None };
        match c {
            Ctrl::TitleBar if !right => return Action::DragWindow,
            Ctrl::List => {
                if y < 20 + ROW_H {
                    self.back();
                    return Action::None;
                }
                let row = self.view().scroll + ((y - 20 - ROW_H) / ROW_H) as usize;
                if row >= self.view().visible().len() {
                    return Action::None;
                }
                self.view().sel = row;
                if right {
                    return self.add_selected().map(Action::Notice).unwrap_or(Action::None);
                }
                let now = Instant::now();
                let double = self.last_click.1 == row && now.duration_since(self.last_click.0).as_millis() < 400;
                self.last_click = (now, row);
                if double {
                    self.last_click.1 = usize::MAX;
                    self.activate(core, false);
                }
                return Action::None;
            }
            Ctrl::Resize => self.resize_from = (x, y, self.units.0, self.units.1),
            _ => {}
        }
        self.pressed = Some(c);
        Action::None
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) -> Action {
        if self.pressed == Some(Ctrl::Resize) {
            let (x0, y0, u0, v0) = self.resize_from;
            let wu = (u0 as i32 + ((x - x0) as f64 / 25.0).round() as i32).max(0) as usize;
            let hu = (v0 as i32 + ((y - y0) as f64 / 29.0).round() as i32).max(1) as usize;
            if (wu, hu) != self.units {
                self.units = (wu, hu);
                return Action::Resize;
            }
        }
        Action::None
    }

    pub fn mouse_up(&mut self, x: i32, y: i32) -> Action {
        let p = self.pressed.take();
        if p == Some(Ctrl::Close) && self.hit(x, y) == Some(Ctrl::Close) {
            return Action::Close;
        }
        Action::None
    }

    pub fn wheel(&mut self, lines: f64) {
        let rows = self.rows_visible();
        let v = self.view();
        let max = v.visible().len().saturating_sub(rows);
        v.scroll = (v.scroll as i64 - (lines * 3.0).round() as i64).clamp(0, max as i64) as usize;
    }

    fn select(&mut self, i: usize) {
        let rows = self.rows_visible();
        let v = self.view();
        let n = v.visible().len();
        if n == 0 {
            return;
        }
        v.sel = i.min(n - 1);
        if v.sel < v.scroll {
            v.scroll = v.sel;
        } else if v.sel >= v.scroll + rows {
            v.scroll = v.sel + 1 - rows;
        }
    }

    /// Returns (handled, a message for the player).
    pub fn key(&mut self, core: &mut Core, key: &winit::keyboard::Key, shift: bool, ctrl: bool) -> (bool, Option<String>) {
        use winit::keyboard::{Key, NamedKey};
        let rows = self.rows_visible();
        let sel = self.view().sel;
        match key {
            Key::Named(NamedKey::ArrowUp) => self.select(sel.saturating_sub(1)),
            Key::Named(NamedKey::ArrowDown) => self.select(sel + 1),
            Key::Named(NamedKey::PageUp) => self.select(sel.saturating_sub(rows)),
            Key::Named(NamedKey::PageDown) => self.select(sel + rows),
            Key::Named(NamedKey::Home) => self.select(0),
            Key::Named(NamedKey::End) => self.select(usize::MAX),
            Key::Named(NamedKey::Enter) => self.activate(core, shift),
            Key::Named(NamedKey::Insert) => return (true, self.add_selected()),
            Key::Named(NamedKey::Escape) => {
                self.view().filter.clear();
                self.select(0);
            }
            Key::Named(NamedKey::Backspace) => {
                if self.view().filter.pop().is_none() {
                    self.back();
                } else {
                    self.select(0);
                }
            }
            Key::Named(NamedKey::Space) if !self.view().filter.is_empty() => {
                self.view().filter.push(' ');
                self.select(0);
            }
            Key::Character(c) if !ctrl => {
                self.view().filter.push_str(c);
                self.view().scroll = 0;
                self.select(0);
            }
            _ => return (false, None),
        }
        (true, None)
    }

    // ---- drawing
    /// Letter spans in gen.bmp (A–Z), separated by columns of the sheet's background colour.
    fn measure_letters(skin: &Skin) -> Option<Vec<(i32, i32)>> {
        let g = skin.sheet("gen")?;
        let sep = g.get(0, 88)?;
        let mut spans = Vec::new();
        let mut start = None;
        for x in 0..g.w {
            // a separator column; one stray pixel is forgiven (some skins bleed one between letters)
            let ink = (88..95).filter(|&y| g.get(x, y).is_some_and(|p| p != sep)).count();
            let blank = ink <= 1;
            match (blank, start) {
                (false, None) => start = Some(x as i32),
                (true, Some(s)) => {
                    spans.push((s, x as i32 - s));
                    start = None;
                }
                _ => {}
            }
        }
        // some skins run two letters together: split the widest until there are 26
        while spans.len() < 26 && !spans.is_empty() {
            let (i, &(s, w)) = spans.iter().enumerate().max_by_key(|(_, s)| s.1)?;
            if w < 6 {
                return None;
            }
            spans[i] = (s, w / 2);
            spans.insert(i + 1, (s + w / 2, w - w / 2));
        }
        (spans.len() == 26).then_some(spans)
    }

    fn draw_title(&self, f: &mut Bitmap, skin: &Skin, text: &str, cx: i32, cw: i32) {
        let Some(letters) = &self.letters else { return };
        let sy = if self.focused { 88 } else { 96 };
        let width: i32 = text.chars().map(|c| if c == ' ' { 5 } else { letters.get((c as u8).wrapping_sub(b'A') as usize).map(|l| l.1).unwrap_or(5) }).sum();
        let mut x = cx + (cw - width) / 2;
        for c in text.chars() {
            if let Some(&(sx, w)) = letters.get((c as u8).wrapping_sub(b'A') as usize) {
                skin.draw(f, "gen", sx, sy, w, 7, x, 4);
                x += w;
            } else {
                x += 5;
            }
        }
    }

    pub fn draw(&mut self, f: &mut Bitmap, skin: &Skin) {
        let (w, h) = self.size();
        if f.w != w || f.h != h {
            *f = Bitmap::new(w, h);
        }
        if self.letters_skin != skin.name {
            self.letters = Self::measure_letters(skin);
            self.letters_skin = skin.name.clone();
        }
        let (w, h) = (w as i32, h as i32);
        let gx = skin.sheet("genex");
        let pick = |x: usize, d: &str| gx.and_then(|g| g.get(x, 0)).or_else(|| skin.pledit.get(d).and_then(|v| parse_color(v)));
        let item_bg = pick(48, "normalbg").unwrap_or(0);
        let item_fg = pick(50, "normal").unwrap_or(0x00ff00);
        let sel_bg = pick(60, "selectedbg").unwrap_or(0x0000c6);
        let head_bg = pick(62, "normalbg").unwrap_or(0x484878);
        let head_fg = pick(64, "current").unwrap_or(0xffffff);
        f.fill(0, 0, w, h, item_bg);

        // frame: top with the title in the middle
        let ty = if self.focused { 0 } else { 21 };
        let title = "PLEX LIBRARY";
        let tw: i32 = title.len() as i32 * 6;
        let cw = ((tw + 10 + 24) / 25) * 25;
        let cx = ((w - cw) / 2).max(50);
        let mut x = 25;
        while x < w - 25 {
            skin.draw(f, "gen", 104, ty, 25, 20, x, 0);
            x += 25;
        }
        let mut x = cx;
        while x < cx + cw {
            skin.draw(f, "gen", 52, ty, 25, 20, x, 0);
            x += 25;
        }
        skin.draw(f, "gen", 26, ty, 25, 20, cx - 25, 0);
        skin.draw(f, "gen", 78, ty, 25, 20, cx + cw, 0);
        skin.draw(f, "gen", 0, ty, 25, 20, 0, 0);
        skin.draw(f, "gen", 130, ty, 25, 20, w - 25, 0);
        if self.pressed == Some(Ctrl::Close) {
            skin.draw(f, "gen", 148, 42, 9, 9, w - 11, 3);
        }
        self.draw_title(f, skin, title, cx, cw);
        // sides and bottom
        let mut y = 20;
        while y < h - 14 {
            skin.draw(f, "gen", 127, 42, 11, 29.min(h - 14 - y), 0, y);
            skin.draw(f, "gen", 139, 42, 8, 29.min(h - 14 - y), w - 8, y);
            y += 29;
        }
        let mut x = 125;
        while x < w - 125 {
            skin.draw(f, "gen", 127, 72, 25, 14, x, h - 14);
            x += 25;
        }
        skin.draw(f, "gen", 0, 42, 125, 14, 0, h - 14);
        skin.draw(f, "gen", 0, 57, 125, 14, w - 125, h - 14);

        // header: where we are, and the filter
        if self.font.is_none() {
            self.font = Font::load(skin.pledit.get("font").map(String::as_str).unwrap_or("Arial"), 9.5);
        }
        let (lx, lw) = (11, w - 19);
        let rows = self.rows_visible();
        f.fill(lx, 20, lw, ROW_H, head_bg);
        let path: Vec<&str> = self.views.iter().map(|v| v.title.as_str()).collect();
        let v = self.views.last().unwrap();
        let mut head = path.join(" › ");
        if self.views.len() > 1 {
            head = format!("‹ {head}");
        }
        if !v.filter.is_empty() {
            head = format!("{head}   filter: {}_", v.filter);
        }
        let vis = v.visible();
        let Some(font) = self.font.as_mut() else { return };
        font.draw(f, &head, lx + 2, 21, lw - 4, head_fg);

        let msg = if v.loading {
            Some("Loading…".to_string())
        } else if let Some(e) = &v.error {
            Some(e.clone())
        } else if vis.is_empty() {
            Some(if v.filter.is_empty() { "(empty)".into() } else { "(no match)".into() })
        } else {
            None
        };
        if let Some(m) = msg {
            font.draw(f, &m, lx + 4, 20 + ROW_H + 2, lw - 8, item_fg);
            return;
        }
        for r in 0..rows {
            let Some(&i) = vis.get(v.scroll + r) else { break };
            let it = &v.items[i];
            let ry = 20 + ROW_H + r as i32 * ROW_H;
            if v.scroll + r == v.sel {
                f.fill(lx, ry, lw, ROW_H, sel_bg);
            }
            let rw = if it.right.is_empty() { 0 } else { font.width(&it.right) };
            let folder = !matches!(it.node, Node::Track(_));
            let label = if folder { format!("{} ›", it.label) } else { it.label.clone() };
            font.draw(f, &label, lx + 3, ry + 1, lw - rw - 10, item_fg);
            if rw > 0 {
                font.draw(f, &it.right, lx + lw - rw - 3, ry + 1, rw + 2, item_fg);
            }
        }
    }
}

impl Default for LibWindow {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_the_bundled_alphabet() {
        let s = Skin::default_skin().unwrap();
        let l = LibWindow::measure_letters(&s).unwrap();
        assert_eq!(l.len(), 26);
        assert_eq!(l[0], (1, 6)); // A, after the first separator
        assert_eq!((l[23].1, l[24].1), (7, 6)); // X and Y, told apart
    }

    #[test]
    fn filter_matches_any_case() {
        let mut v = View::new("x", Vec::new());
        for l in ["Skid Row", "Rush", "Queensryche"] {
            v.items.push(Item { label: l.into(), right: String::new(), node: Node::Artists });
        }
        v.filter = "RU".into();
        assert_eq!(v.visible(), vec![1]);
    }
}
