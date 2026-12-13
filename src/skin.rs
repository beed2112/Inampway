//! Classic 2.x skins (.wsz): a ZIP of BMP sprite sheets plus a few text files.
//! File names are matched without folders and without case, as the original player did.

use crate::gfx::Bitmap;
use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;

/// The skin bundled with the app (MIT licensed, see assets/skins/CREDITS.txt).
pub const DEFAULT_SKIN: &[u8] = include_bytes!("../assets/skins/Classic.wsz");

#[allow(dead_code)] // vis_colors and pledit are used from phase 3 on
pub struct Skin {
    pub name: String,
    sheets: HashMap<String, Bitmap>,
    /// viscolor.txt: 24 colours for the visualizer
    pub vis_colors: Vec<u32>,
    /// pledit.txt [Text] section: normal, current, normalbg, selectedbg, font...
    pub pledit: HashMap<String, String>,
}

impl Skin {
    pub fn default_skin() -> Result<Skin> {
        Skin::from_bytes("Classic", DEFAULT_SKIN)
    }

    pub fn load(path: &Path) -> Result<Skin> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        Skin::from_bytes(&name, &bytes)
    }

    pub fn from_bytes(name: &str, bytes: &[u8]) -> Result<Skin> {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).context("not a ZIP (.wsz) file")?;
        let mut files: HashMap<String, Vec<u8>> = HashMap::new();
        for i in 0..zip.len() {
            let mut f = zip.by_index(i)?;
            if f.is_dir() {
                continue;
            }
            let base = f.name().rsplit(['/', '\\']).next().unwrap_or("").to_ascii_lowercase();
            let mut data = Vec::with_capacity(f.size() as usize);
            f.read_to_end(&mut data)?;
            // the first file of a name wins (some skins carry stray copies in subfolders)
            files.entry(base).or_insert(data);
        }

        let mut sheets = HashMap::new();
        for (fname, data) in &files {
            let Some((stem, ext)) = fname.rsplit_once('.') else { continue };
            let fmt = match ext {
                "bmp" => image::ImageFormat::Bmp,
                "png" => image::ImageFormat::Png,
                _ => continue,
            };
            if fmt == image::ImageFormat::Bmp {
                if let Some(b) = decode_rle8(data) {
                    sheets.insert(stem.to_string(), b);
                    continue;
                }
            }
            match image::load_from_memory_with_format(data, fmt) {
                Ok(img) => {
                    sheets.insert(stem.to_string(), Bitmap::from_rgba(&img.to_rgba8()));
                }
                Err(e) => eprintln!("skin {name}: skipping {fname}: {e}"),
            }
        }
        if !sheets.contains_key("main") {
            bail!("not a classic skin (no main.bmp)");
        }

        let text = |n: &str| files.get(n).map(|b| b.iter().map(|&c| c as char).collect::<String>()).unwrap_or_default();
        Ok(Skin {
            name: name.to_string(),
            sheets,
            vis_colors: parse_viscolor(&text("viscolor.txt")),
            pledit: parse_ini(&text("pledit.txt")),
        })
    }

    pub fn sheet(&self, name: &str) -> Option<&Bitmap> {
        self.sheets.get(name)
    }

    /// Draws a piece of a sheet; a skin without that sheet just leaves the spot as it was.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, dst: &mut Bitmap, sheet: &str, sx: i32, sy: i32, w: i32, h: i32, dx: i32, dy: i32) {
        if let Some(src) = self.sheets.get(sheet) {
            dst.blit(src, sx, sy, w, h, dx, dy);
        }
    }
}

/// RLE8-compressed BMPs, decoded as Windows does: pixels the encoding skips keep palette colour 0.
/// (Skins rely on that; general decoders paint them black.) None for any other kind of BMP.
fn decode_rle8(d: &[u8]) -> Option<Bitmap> {
    let u16_at = |o: usize| Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?));
    let u32_at = |o: usize| Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?));
    if d.get(0..2)? != b"BM" || u16_at(28)? != 8 || u32_at(30)? != 1 {
        return None;
    }
    let off = u32_at(10)? as usize;
    let hsize = u32_at(14)? as usize;
    let w = u32_at(18)? as i32 as usize;
    let hraw = u32_at(22)? as i32;
    let (h, bottom_up) = (hraw.unsigned_abs() as usize, hraw > 0);
    let ncol = match u32_at(46)? {
        0 => 256,
        n => n as usize,
    };
    let pal: Vec<u32> = (0..ncol.min(256))
        .map(|i| {
            let o = 14 + hsize + i * 4;
            d.get(o..o + 3).map(|c| ((c[2] as u32) << 16) | ((c[1] as u32) << 8) | c[0] as u32).unwrap_or(0)
        })
        .collect();
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return None;
    }
    let mut idx = vec![0u8; w * h];
    let (mut x, mut y, mut i) = (0usize, 0usize, off);
    let mut put = |x: usize, y: usize, v: u8| {
        if x < w && y < h {
            idx[y * w + x] = v;
        }
    };
    while i + 1 < d.len() {
        let (n, v) = (d[i] as usize, d[i + 1]);
        i += 2;
        if n > 0 {
            for _ in 0..n {
                put(x, y, v);
                x += 1;
            }
            continue;
        }
        match v {
            0 => {
                x = 0;
                y += 1;
            }
            1 => break,
            2 => {
                x += *d.get(i)? as usize;
                y += *d.get(i + 1)? as usize;
                i += 2;
            }
            n => {
                let n = n as usize;
                for k in 0..n {
                    put(x, y, *d.get(i + k)?);
                    x += 1;
                }
                i += n + (n & 1);
            }
        }
    }
    let mut b = Bitmap::new(w, h);
    for row in 0..h {
        let src = if bottom_up { h - 1 - row } else { row };
        for col in 0..w {
            b.px[row * w + col] = *pal.get(idx[src * w + col] as usize).unwrap_or(&0);
        }
    }
    Some(b)
}

fn parse_viscolor(t: &str) -> Vec<u32> {
    t.lines()
        .filter_map(|l| {
            let nums: Vec<u32> = l
                .split(|c: char| !c.is_ascii_digit())
                .filter(|s| !s.is_empty())
                .take(3)
                .filter_map(|s| s.parse().ok())
                .collect();
            (nums.len() == 3).then(|| (nums[0].min(255) << 16) | (nums[1].min(255) << 8) | nums[2].min(255))
        })
        .collect()
}

fn parse_ini(t: &str) -> HashMap<String, String> {
    t.lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect()
}

/// Where a character sits in text.bmp (5×6 glyphs, 31 per row).
pub fn glyph(c: char) -> (i32, i32) {
    let c = c.to_ascii_lowercase();
    let (col, row) = match c {
        'a'..='z' => (c as i32 - 'a' as i32, 0),
        '"' => (26, 0),
        '@' => (27, 0),
        '0'..='9' => (c as i32 - '0' as i32, 1),
        '…' => (10, 1),
        '.' => (11, 1),
        ':' => (12, 1),
        '(' | '<' | '{' => (13, 1),
        ')' | '>' | '}' => (14, 1),
        '-' | '~' => (15, 1),
        '\'' | '`' => (16, 1),
        '!' => (17, 1),
        '_' => (18, 1),
        '+' => (19, 1),
        '\\' => (20, 1),
        '/' => (21, 1),
        '[' => (22, 1),
        ']' => (23, 1),
        '^' => (24, 1),
        '&' => (25, 1),
        '%' => (26, 1),
        ',' => (27, 1),
        '=' => (28, 1),
        '$' => (29, 1),
        '#' => (30, 1),
        'å' | 'Å' => (0, 2),
        'ö' | 'Ö' => (1, 2),
        'ä' | 'Ä' => (2, 2),
        '?' => (3, 2),
        '*' => (4, 2),
        _ => (30, 0), // space
    };
    (col * 5, row * 6)
}

/// Draws text in the skin's own LCD font (text.bmp).
pub fn draw_text(dst: &mut Bitmap, skin: &Skin, s: &str, x: i32, y: i32) {
    for (i, c) in s.chars().enumerate() {
        let (gx, gy) = glyph(c);
        skin.draw(dst, "text", gx, gy, 5, 6, x + i as i32 * 5, y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_skin_loads() {
        let s = Skin::default_skin().unwrap();
        let main = s.sheet("main").unwrap();
        assert_eq!((main.w, main.h), (275, 116));
        for n in ["cbuttons", "titlebar", "text", "numbers", "posbar", "volume", "balance", "shufrep", "monoster", "playpaus"] {
            assert!(s.sheet(n).is_some(), "missing {n}");
        }
        assert_eq!(s.vis_colors.len(), 24);
    }

    #[test]
    fn glyphs() {
        assert_eq!(glyph('a'), (0, 0));
        assert_eq!(glyph('Z'), (125, 0));
        assert_eq!(glyph('7'), (35, 6));
        assert_eq!(glyph('*'), (20, 12));
        assert_eq!(glyph(' '), (150, 0));
    }
}

#[cfg(test)]
mod dump {
    /// INAMPWAY_DUMP=dir cargo test dump_sheets -- --ignored : writes every sheet of the bundled skin as PNG
    #[test]
    #[ignore]
    fn dump_sheets() {
        let dir = std::env::var("INAMPWAY_DUMP").unwrap();
        let s = super::Skin::default_skin().unwrap();
        for (n, b) in &s.sheets {
            b.to_rgba().save(format!("{dir}/{n}.png")).unwrap();
        }
    }
}
