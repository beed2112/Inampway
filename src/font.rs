//! Playlist text: the skin's font (pledit.txt Font=, usually Arial), found through fontconfig and
//! drawn with fontdue at the original pixel size, so it scales up crisp with the rest.

use crate::gfx::Bitmap;
use std::collections::HashMap;
use std::process::Command;

pub struct Font {
    font: fontdue::Font,
    px: f32,
    cache: HashMap<char, (fontdue::Metrics, Vec<u8>)>,
    ascent: f32,
}

fn find_font_file(name: &str) -> Option<String> {
    for q in [name, "sans-serif"] {
        let out = Command::new("fc-match").args(["-f", "%{file}", q]).output().ok()?;
        let f = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !f.is_empty() && std::path::Path::new(&f).exists() {
            return Some(f);
        }
    }
    None
}

impl Font {
    pub fn load(name: &str, px: f32) -> Option<Font> {
        let file = find_font_file(name)?;
        let data = std::fs::read(file).ok()?;
        let font = fontdue::Font::from_bytes(data, fontdue::FontSettings::default()).ok()?;
        let ascent = font.horizontal_line_metrics(px).map(|m| m.ascent).unwrap_or(px * 0.8);
        Some(Font { font, px, cache: HashMap::new(), ascent })
    }

    fn glyph(&mut self, c: char) -> &(fontdue::Metrics, Vec<u8>) {
        let (font, px) = (&self.font, self.px);
        self.cache.entry(c).or_insert_with(|| {
            // a character the font lacks (emoji...) is left out rather than drawn as a box
            if c != ' ' && font.lookup_glyph_index(c) == 0 {
                (fontdue::Metrics::default(), Vec::new())
            } else {
                font.rasterize(c, px)
            }
        })
    }

    pub fn width(&mut self, s: &str) -> i32 {
        s.chars().map(|c| self.glyph(c).0.advance_width).sum::<f32>().round() as i32
    }

    /// Draws `s` with its top at `y`, clipped to `x..x+max_w`.
    pub fn draw(&mut self, dst: &mut Bitmap, s: &str, x: i32, y: i32, max_w: i32, color: u32) {
        let mut pen = x as f32;
        let base = y as f32 + self.ascent;
        let clip = x + max_w;
        for c in s.chars() {
            let ascent = base;
            let (m, cov) = self.glyph(c).clone();
            let gx = pen.round() as i32 + m.xmin;
            let gy = (ascent - m.height as f32 - m.ymin as f32).round() as i32;
            for j in 0..m.height as i32 {
                for i in 0..m.width as i32 {
                    let a = cov[(j * m.width as i32 + i) as usize] as u32;
                    let (px, py) = (gx + i, gy + j);
                    if a < 40 || px < x || px >= clip || px < 0 || py < 0 || px >= dst.w as i32 || py >= dst.h as i32 {
                        continue;
                    }
                    let d = &mut dst.px[py as usize * dst.w + px as usize];
                    *d = blend(*d, color, if a > 200 { 255 } else { a });
                }
            }
            pen += m.advance_width;
            if pen as i32 > clip {
                break;
            }
        }
    }
}

fn blend(bg: u32, fg: u32, a: u32) -> u32 {
    let ch = |s: u32| {
        let (b, f) = ((bg >> s) & 255, (fg >> s) & 255);
        ((f * a + b * (255 - a)) / 255) << s
    };
    ch(16) | ch(8) | ch(0)
}

/// "#RRGGBB" → 0xRRGGBB
pub fn parse_color(s: &str) -> Option<u32> {
    let h = s.trim().trim_start_matches('#');
    (h.len() >= 6).then(|| u32::from_str_radix(&h[..6], 16).ok()).flatten()
}

#[cfg(test)]
mod tests {
    #[test]
    fn colors() {
        assert_eq!(super::parse_color("#00FF00"), Some(0x00ff00));
        assert_eq!(super::parse_color("0000C6"), Some(0x0000c6));
        assert_eq!(super::parse_color("zz"), None);
    }
}
