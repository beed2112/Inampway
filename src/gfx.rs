//! A tiny software framebuffer: 0x00RRGGBB pixels and clipped rectangle copies.

/// A pixel the skin left undefined; shows as black.
pub const TRANSPARENT: u32 = 0xff00_0000;

#[derive(Clone)]
pub struct Bitmap {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

impl Bitmap {
    pub fn new(w: usize, h: usize) -> Self {
        Bitmap { w, h, px: vec![0; w * h] }
    }

    pub fn from_rgba(img: &image::RgbaImage) -> Self {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let px = img
            .pixels()
            // fully transparent (pixels an RLE bitmap skips) is marked in the top byte
            .map(|p| if p[3] == 0 { TRANSPARENT } else { ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | p[2] as u32 })
            .collect();
        Bitmap { w, h, px }
    }

    pub fn get(&self, x: usize, y: usize) -> Option<u32> {
        (x < self.w && y < self.h).then(|| self.px[y * self.w + x])
    }

    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        for yy in y.max(0)..(y + h).min(self.h as i32) {
            for xx in x.max(0)..(x + w).min(self.w as i32) {
                self.px[yy as usize * self.w + xx as usize] = color;
            }
        }
    }

    /// Copies the `w`×`h` rectangle at (`sx`,`sy`) of `src` to (`dx`,`dy`), clipped to both bitmaps.
    #[allow(clippy::too_many_arguments)]
    pub fn blit(&mut self, src: &Bitmap, sx: i32, sy: i32, w: i32, h: i32, dx: i32, dy: i32) {
        for j in 0..h {
            let (syy, dyy) = (sy + j, dy + j);
            if syy < 0 || dyy < 0 || syy >= src.h as i32 || dyy >= self.h as i32 {
                continue;
            }
            for i in 0..w {
                let (sxx, dxx) = (sx + i, dx + i);
                if sxx < 0 || dxx < 0 || sxx >= src.w as i32 || dxx >= self.w as i32 {
                    continue;
                }
                self.px[dyy as usize * self.w + dxx as usize] = src.px[syy as usize * src.w + sxx as usize];
            }
        }
    }

    pub fn to_rgba(&self) -> image::RgbaImage {
        image::RgbaImage::from_fn(self.w as u32, self.h as u32, |x, y| {
            let p = self.px[y as usize * self.w + x as usize] & 0xff_ffff;
            image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blit_clips_at_every_edge() {
        let mut src = Bitmap::new(4, 4);
        src.fill(0, 0, 4, 4, 0xff0000);
        let mut dst = Bitmap::new(3, 3);
        dst.blit(&src, -1, 2, 10, 10, -1, -1);
        // src rows 2..4 land on dst rows 1..3 shifted; nothing panics and only valid pixels change
        assert_eq!(dst.get(0, 0), Some(0xff0000));
        assert_eq!(dst.get(0, 2), Some(0));
    }
}
