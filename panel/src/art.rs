//! Background artwork whose own tones follow the text colour.
//!
//! In the chroma plane (Cb, Cr) a colour and its negative are exactly opposite. The
//! artwork's gold is rotated onto the text colour, and its blue-grey, which already sits
//! almost opposite to the gold, lands on the negative.
use crate::{HEIGHT, WIDTH, config::Config, jpeg};
use std::{fs::File, io::BufReader, path::Path};

/// Hue angle of the artwork's gold in the (Cb, Cr) plane, measured on the source picture.
const GOLD: f32 = 2.525;
/// Fixed-point scale of the stored chroma.
const CHROMA: f32 = 8192.0;

/// Everything that does not depend on time is computed once per pixel.
#[derive(Clone, Copy)]
struct Texel {
    /// Chroma relative to luma.
    cb: i16,
    cr: i16,
    /// How much of the negative tint this pixel takes, relative to luma.
    tint: u8,
    /// How strongly it turns white during a white pass.
    white: u8,
    /// Tone in normal light, and during a white pass.
    tone: u8,
    tone_white: u8,
    /// Final brightness.
    gain: u8,
}

pub struct Art {
    texels: Vec<Texel>,
    width: usize,
    height: usize,
    face: f32,
}

fn smooth(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn byte(x: f32) -> u8 {
    (x * 255.0).round().clamp(0.0, 255.0) as u8
}

/// (Cb, Cr) and luma of an RGB colour in 0..1.
fn chroma(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let y = 0.299 * r + 0.587 * g + 0.114 * b;
    ((b - y) * 0.564, (r - y) * 0.713, y)
}

/// Tightly packed RGB. In the mask picture, red marks the figure and green the back of the throne.
struct Picture {
    data: Vec<u8>,
    width: usize,
    height: usize,
}

impl Picture {
    fn load_mask(path: &Path) -> Result<Self, String> {
        let mut decoder = png::Decoder::new(BufReader::new(File::open(path).map_err(|e| e.to_string())?));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
        let mut data = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut data).map_err(|e| e.to_string())?;
        if info.color_type != png::ColorType::Rgb {
            return Err("the mask must be an RGB PNG".into());
        }
        Ok(Self { data, width: info.width as usize, height: info.height as usize })
    }

    /// Bilinear sample at normalised coordinates.
    fn at(&self, u: f32, v: f32, channel: usize) -> f32 {
        let axis = |t: f32, n: usize| {
            let p = (t * n as f32 - 0.5).clamp(0.0, (n - 1) as f32);
            (p as usize, (p as usize + 1).min(n - 1), p.fract())
        };
        let ((x0, x1, fx), (y0, y1, fy)) = (axis(u, self.width), axis(v, self.height));
        let p = |x: usize, y: usize| self.data[(y * self.width + x) * 3 + channel] as f32 / 255.0;
        let row = |y| p(x0, y) * (1.0 - fx) + p(x1, y) * fx;
        row(y0) * (1.0 - fy) + row(y1) * fy
    }
}

impl Art {
    pub fn load(c: &Config) -> Result<Self, String> {
        let bytes = std::fs::read(&c.art).map_err(|e| format!("{}: {e}", c.art.display()))?;
        let (data, width, height) = jpeg::decode(&bytes).map_err(|e| format!("{}: {e}", c.art.display()))?;
        let mask = Picture::load_mask(&c.mask).map_err(|e| format!("{}: {e}", c.mask.display()))?;
        Ok(Self::build(&Picture { data, width, height }, &mask, c))
    }

    fn build(picture: &Picture, mask: &Picture, c: &Config) -> Self {
        let (sat, light, wall) = (c.saturation / 100.0, c.brightness / 100.0, c.wall / 100.0);
        // Resized once here, so painting copies pixels one to one.
        let zoom = c.zoom / 100.0;
        let size = |n: usize| ((n as f32 * zoom).round() as usize).max(1);
        let (width, height) = (size(picture.width), size(picture.height));
        let rows = height.min(HEIGHT);
        let mut texels = Vec::with_capacity(width * rows);
        for y in 0..rows {
            for column in 0..width {
                let x = if c.mirror { width - 1 - column } else { column };
                let (u, v) = ((x as f32 + 0.5) / width as f32, (y as f32 + 0.5) / height as f32);
                let [r, g, b] = [0, 1, 2].map(|channel| picture.at(u, v, channel));
                let (cb, cr, luma) = chroma(r, g, b);
                let figure = mask.at(u, v, 0);
                let throne = mask.at(u, v, 1) * (1.0 - figure);
                // Deepen the shadows but keep the detail in the light tones.
                let t = ((luma - 0.13) / 0.80).clamp(0.0, 1.0);
                let tone = t.powf(1.55) * 0.65 + t * t * (3.0 - 2.0 * t) * 0.35;
                let gold = smooth(0.07, 0.16, cb.hypot(cr));
                let scale = (1.0 + sat * 1.9) * (1.0 - 0.45 * gold * sat) / luma.max(0.12);
                let area = figure.max(throne * 0.8).max(wall);
                let fixed = |k: f32| (k * scale * CHROMA).clamp(-32767.0, 32767.0) as i16;
                texels.push(Texel {
                    cb: fixed(cb),
                    cr: fixed(cr),
                    tint: byte(sat * 0.17 * (1.0 - gold) * (t + 0.02).sqrt() / luma.max(0.12)),
                    white: byte(1.0 - gold * throne),
                    tone: byte(tone),
                    tone_white: byte(t.powf(1.15)),
                    gain: byte(light * area * smooth(0.0, 0.05, u) * smooth(0.0, 0.05, 1.0 - u)),
                });
            }
        }
        let face = c.face * zoom;
        let face = if c.mirror { width as f32 - face } else { face };
        Self { texels, width, height: rows, face }
    }

    /// Paints the artwork over an RGBA frame. `white` is the strength of the white pass, 0..1.
    pub fn paint(&self, frame: &mut [u8], colour: [u8; 3], white: f32, focus_x: f32) {
        let [r, g, b] = colour.map(|n| n as f32 / 255.0);
        let (cb, cr, _) = chroma(r, g, b);
        let length = cb.hypot(cr).max(1e-6);
        let (sin, cos) = (cr.atan2(cb) - GOLD).sin_cos();
        let (nb, nr) = (-cb / length / 255.0, -cr / length / 255.0);
        let (sin, cos) = (sin / CHROMA, cos / CHROMA);
        let (fade, blend) = (white / 255.0, white * 0.6);

        let offset = (focus_x - self.face).round() as i64;
        let from = offset.clamp(0, WIDTH as i64) as usize;
        let to = (offset + self.width as i64).clamp(0, WIDTH as i64) as usize;
        if from >= to {
            return;
        }
        let skip = (from as i64 - offset) as usize;
        for y in 0..self.height {
            let source = &self.texels[y * self.width + skip..][..to - from];
            let target = &mut frame[(y * WIDTH + from) * 4..][..(to - from) * 4];
            for (t, out) in source.iter().zip(target.as_chunks_mut::<4>().0) {
                let (kb, kr) = (t.cb as f32, t.cr as f32);
                let keep = 1.0 - fade * t.white as f32;
                let tint = t.tint as f32;
                let b = (kb * cos - kr * sin + nb * tint) * keep;
                let r = (kb * sin + kr * cos + nr * tint) * keep;
                let tone = t.tone as f32 + (t.tone_white as f32 - t.tone as f32) * blend;
                let gain = t.gain as f32 / 255.0;
                let channel = |k: f32| ((tone * (1.0 + k)).clamp(0.0, 255.0) * gain) as u8;
                out[0] = channel(1.402 * r);
                out[1] = channel(-0.344 * b - 0.714 * r);
                out[2] = channel(1.773 * b);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Left half gold throne, right half blue-grey figure.
    fn sample(mirror: bool) -> Art {
        sample_at(mirror, 100.0)
    }

    fn sample_at(mirror: bool, zoom: f32) -> Art {
        let (w, h) = (1200, 720);
        let mut rgb = Vec::new();
        let mut data = Vec::new();
        for _ in 0..h {
            for x in 0..w {
                rgb.extend(if x < w / 2 { [200u8, 140, 40] } else { [130, 150, 170] });
                data.extend(if x < w / 2 { [0u8, 255, 0] } else { [255, 0, 0] });
            }
        }
        let c = Config { mirror, zoom, face: 653.0, ..Config::default() };
        Art::build(&Picture { data: rgb, width: w, height: h }, &Picture { data, width: w, height: h }, &c)
    }

    fn pixel(art: &Art, colour: [u8; 3], white: f32, x: usize) -> [f32; 3] {
        let mut frame = vec![0; WIDTH * HEIGHT * 4];
        art.paint(&mut frame, colour, white, art.face);
        let p = &frame[(300 * WIDTH + x) * 4..][..3];
        [p[0] as f32, p[1] as f32, p[2] as f32]
    }

    fn hue(p: [f32; 3]) -> f32 {
        let (cb, cr, _) = chroma(p[0], p[1], p[2]);
        cr.atan2(cb)
    }

    fn distance(a: f32, b: f32) -> f32 {
        let d = (a - b).rem_euclid(std::f32::consts::TAU);
        d.min(std::f32::consts::TAU - d)
    }

    #[test]
    fn gold_follows_the_text_and_the_figure_takes_the_negative() {
        let art = sample(false);
        for colour in [[255, 138, 31], [80, 220, 90], [70, 130, 255]] {
            let text = hue(colour.map(|n| n as f32));
            assert!(distance(hue(pixel(&art, colour, 0.0, 300)), text) < 0.35, "{colour:?}");
            let opposite = distance(hue(pixel(&art, colour, 0.0, 900)), text);
            assert!(opposite > 2.6, "{colour:?} {opposite}");
        }
    }

    #[test]
    fn white_pass_removes_the_figure_colour_but_not_the_throne_colour() {
        let art = sample(false);
        let spread = |p: [f32; 3]| p.iter().cloned().fold(0.0, f32::max) - p.iter().cloned().fold(255.0, f32::min);
        assert!(spread(pixel(&art, [255, 138, 31], 1.0, 900)) <= 2.0);
        assert!(spread(pixel(&art, [255, 138, 31], 1.0, 300)) > 30.0);
    }

    #[test]
    fn mirror_swaps_the_sides() {
        let (plain, mirrored) = (sample(false), sample(true));
        assert_eq!(pixel(&plain, [255, 138, 31], 0.0, 300), pixel(&mirrored, [255, 138, 31], 0.0, 899));
    }

    #[test]
    fn zoom_scales_the_picture_and_keeps_the_face_in_place() {
        let art = sample_at(false, 50.0);
        assert_eq!((art.width, art.height, art.face), (600, 360, 326.5));
        let mut frame = vec![0; WIDTH * HEIGHT * 4];
        art.paint(&mut frame, [255, 138, 31], 0.0, 800.0);
        let lit = |x: usize, y: usize| frame[(y * WIDTH + x) * 4..][..3].iter().any(|p| *p > 0);
        // The picture now spans columns 474 to 1073 and ends at row 359.
        assert!(lit(600, 100) && lit(950, 100) && lit(600, 359));
        assert!(!lit(470, 100) && !lit(1080, 100) && !lit(600, 360));
    }

    #[test]
    fn paints_nothing_outside_the_panel() {
        let art = sample(false);
        let mut frame = vec![0; WIDTH * HEIGHT * 4];
        art.paint(&mut frame, [255, 0, 0], 0.0, -5000.0);
        art.paint(&mut frame, [255, 0, 0], 0.0, 9000.0);
        assert!(frame.iter().all(|b| *b == 0));
    }
}
