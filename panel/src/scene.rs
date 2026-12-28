//! The panel layout: figure in the centre, CPU on the left, GPU on the right.
use crate::{
    HEIGHT, WIDTH,
    art::Art,
    config::Config,
    sensors::{HISTORY, Readings, Unit},
};
use ab_glyph::{Font, FontVec, OutlineCurve};
use std::{collections::VecDeque, f64::consts::TAU};
use tiny_skia::{
    Color, FillRule, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

const LEFT: f32 = 70.0;
const RIGHT: f32 = 1130.0;
const COLUMN: f32 = 400.0;

pub struct Scene {
    config: Config,
    art: Option<Art>,
    regular: FontVec,
    bold: FontVec,
    frame: Pixmap,
    #[cfg(test)]
    boxes: Vec<(u32, tiny_skia::Rect)>,
}

#[derive(Clone, Copy)]
enum Align {
    Left,
    Right,
}

/// RGB wheel. Blue is lifted a little so that text stays readable on black.
pub fn wheel(degrees: f64) -> [u8; 3] {
    let h = degrees.rem_euclid(360.0);
    let s = 0.86 - 0.26 * (1.0 - (h - 240.0).abs() / 50.0).max(0.0);
    [5.0, 3.0, 1.0].map(|n| {
        let k = (n + h / 60.0) % 6.0;
        (255.0 * (1.0 - s * k.min(4.0 - k).clamp(0.0, 1.0))).round() as u8
    })
}

/// Slow triangle wave in -1..1. Unlike a sine it does not linger at the ends.
fn sweep(time: f64, period: f64, phase: f64) -> f64 {
    (TAU * time / period + phase).sin().asin() / (TAU / 4.0)
}

/// Graph limits: whole fives around the data, at least ten degrees apart.
fn limits(history: &VecDeque<f32>) -> Option<(f32, f32)> {
    let low = history.iter().copied().reduce(f32::min)?;
    let high = history.iter().copied().reduce(f32::max)?;
    let low = (low / 5.0).floor() * 5.0;
    Some((low, ((high / 5.0).ceil() * 5.0).max(low + 10.0)))
}

fn whole(value: Option<f32>) -> String {
    value.map_or("–".into(), |v| format!("{v:.0}"))
}

fn font(path: &std::path::Path) -> Result<FontVec, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    FontVec::try_from_vec(bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// One frame being drawn.
struct Pen<'a> {
    frame: &'a mut Pixmap,
    regular: &'a FontVec,
    bold: &'a FontVec,
    colour: [u8; 3],
    time: f64,
    drift: f64,
    shift: Transform,
    /// Vertical position of the card being drawn; every block of the card shares it.
    lift: f64,
    #[cfg(test)]
    boxes: Vec<(u32, tiny_skia::Rect)>,
    #[cfg(test)]
    current: u32,
}

impl Pen<'_> {
    /// Every block follows its own slow path, so neighbours never move together.
    fn block(&mut self, n: u32) {
        #[cfg(test)]
        {
            self.current = n;
        }
        let n = n as f64;
        let (p, q) = (83.0 + n * 17.0, 131.0 + (n * 29.0) % 71.0);
        self.shift = Transform::from_translate(
            (self.drift * (TAU * self.time / p + n * 2.4).sin()) as f32,
            (self.lift + self.drift * 0.7 * (TAU * self.time / q + n * 1.7).sin()) as f32,
        );
    }

    fn paint(&self, alpha: f32) -> Paint<'static> {
        let [r, g, b] = self.colour;
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color_rgba8(r, g, b, (alpha * 255.0) as u8);
        paint
    }

    fn stroke(&mut self, path: &Path, width: f32, paint: &Paint) {
        let stroke = Stroke { width, line_join: LineJoin::Round, ..Stroke::default() };
        self.frame.stroke_path(path, paint, &stroke, self.shift, None);
    }

    /// Draws text with a thin black outline and returns its width.
    fn text(&mut self, text: &str, x: f32, y: f32, px: f32, bold: bool, align: Align) -> f32 {
        let font = if bold { self.bold } else { self.regular };
        let scale = px / font.units_per_em().unwrap_or(1000.0);
        let width: f32 = text.chars().map(|c| font.h_advance_unscaled(font.glyph_id(c)) * scale).sum();
        let mut pen = if let Align::Right = align { x - width } else { x };
        let mut path = PathBuilder::new();
        for c in text.chars() {
            let id = font.glyph_id(c);
            let at = |p: ab_glyph::Point| (pen + p.x * scale, y - p.y * scale);
            let mut last = None;
            for curve in font.outline(id).map(|o| o.curves).unwrap_or_default() {
                let (start, end) = match curve {
                    OutlineCurve::Line(a, b) => (a, b),
                    OutlineCurve::Quad(a, _, b) | OutlineCurve::Cubic(a, _, _, b) => (a, b),
                };
                if last != Some(start) {
                    if last.is_some() {
                        path.close();
                    }
                    let (x, y) = at(start);
                    path.move_to(x, y);
                }
                let (ex, ey) = at(end);
                match curve {
                    OutlineCurve::Line(..) => path.line_to(ex, ey),
                    OutlineCurve::Quad(_, m, _) => {
                        let (mx, my) = at(m);
                        path.quad_to(mx, my, ex, ey);
                    }
                    OutlineCurve::Cubic(_, m, n, _) => {
                        let ((mx, my), (nx, ny)) = (at(m), at(n));
                        path.cubic_to(mx, my, nx, ny, ex, ey);
                    }
                }
                last = Some(end);
            }
            if last.is_some() {
                path.close();
            }
            pen += font.h_advance_unscaled(id) * scale;
        }
        if let Some(path) = path.finish() {
            #[cfg(test)]
            self.boxes.push((self.current, path.bounds().transform(self.shift).unwrap()));
            self.stroke(&path, if px > 100.0 { 8.0 } else { 5.0 }, &black());
            self.frame.fill_path(&path, &self.paint(1.0), FillRule::Winding, self.shift, None);
        }
        width
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, paint: &Paint) {
        if let Some(rect) = Rect::from_xywh(x, y, w, h) {
            self.frame.fill_rect(rect, paint, self.shift, None);
        }
    }

    fn bar(&mut self, x: f32, y: f32, w: f32, percent: Option<f32>) {
        self.rect(x - 2.0, y - 2.0, w + 4.0, 10.0, &black());
        self.rect(x, y, w, 6.0, &self.paint(0.28));
        self.rect(x, y, w * percent.unwrap_or(0.0).clamp(0.0, 100.0) / 100.0, 6.0, &self.paint(1.0));
    }

    fn card(&mut self, n: u32, x: f32, name: &str, unit: &Unit) {
        use Align::*;
        self.lift = self.drift * 1.5 * sweep(self.time, 733.0, n as f64);
        self.block(n);
        self.text(name, x, 186.0, 29.0, true, Left);
        self.block(n + 1);
        // The strokes of the big digits are wider than the normal drift. They need a longer path,
        // or their centre would never rest.
        let wide = self.drift * 1.9 * sweep(self.time, 437.0, n as f64);
        self.shift = self.shift.post_translate(wide as f32, 0.0);
        let value = whole(unit.temperature);
        let size = if value.chars().count() > 2 { 160.0 } else { 210.0 };
        let w = self.text(&value, x - 8.0, 368.0, size, true, Left);
        self.text("°C", x + w + 2.0, 240.0, 44.0, false, Left);
        self.block(n + 2);
        let w = self.text(&format!("{} %", whole(unit.load)), x, 438.0, 46.0, true, Left);
        self.text("uso", x + w + 12.0, 438.0, 24.0, true, Left);
        // Same block: with high values there is no room for these two to move apart.
        self.text(&format!("{} W", whole(unit.watts)), x + COLUMN, 438.0, 46.0, true, Right);
        self.block(n + 4);
        self.bar(x, 470.0, COLUMN, unit.load);
        let Some((low, high)) = limits(&unit.history) else {
            self.lift = 0.0;
            return;
        };
        let mut path = PathBuilder::new();
        let empty = HISTORY - unit.history.len();
        for (i, t) in unit.history.iter().enumerate() {
            let px = x + (empty + i) as f32 / (HISTORY - 1) as f32 * COLUMN;
            let py = 575.0 - (t - low) / (high - low) * 64.0;
            if i == 0 { path.move_to(px, py) } else { path.line_to(px, py) }
        }
        if let Some(path) = path.finish() {
            self.stroke(&path, 8.0, &black());
            self.stroke(&path, 3.0, &self.paint(1.0));
        }
        self.text(&format!("5 min · {low:.0}–{high:.0} °C"), x, 606.0, 20.0, true, Left);
        self.lift = 0.0;
    }
}

fn black() -> Paint<'static> {
    let mut paint = Paint { anti_alias: true, ..Paint::default() };
    paint.set_color(Color::BLACK);
    paint
}

impl Scene {
    pub fn new(config: Config, art: Option<Art>) -> Result<Self, String> {
        Ok(Self {
            regular: font(&config.font)?,
            bold: font(&config.font_bold)?,
            frame: Pixmap::new(WIDTH as u32, HEIGHT as u32).ok_or("no memory for the frame")?,
            #[cfg(test)]
            boxes: Vec::new(),
            config,
            art,
        })
    }

    /// Draws one RGBA frame. `time` is in seconds; colour and position depend only on it.
    pub fn draw(&mut self, time: f64, clock: &str, r: &Readings) -> &mut [u8] {
        use Align::*;
        let c = &self.config;
        let turn = time / c.wheel_seconds;
        let colour = wheel(28.0 + turn * 360.0);
        self.frame.fill(Color::BLACK);
        if let Some(art) = &self.art {
            // White comes three times per turn of the wheel.
            let white = c.white / 100.0 * (0.5 - 0.5 * (TAU * turn * 3.0).cos()).powi(3) as f32;
            let drift = c.image_drift * (TAU * time / 240.0).sin() as f32;
            art.paint(self.frame.data_mut(), colour, white, WIDTH as f32 * c.focus / 100.0 + drift);
        }
        let mut pen = Pen {
            frame: &mut self.frame,
            regular: &self.regular,
            bold: &self.bold,
            colour,
            time,
            drift: c.text_drift as f64,
            shift: Transform::identity(),
            lift: 0.0,
            #[cfg(test)]
            boxes: Vec::new(),
            #[cfg(test)]
            current: 0,
        };
        pen.block(0);
        pen.text(&c.title, LEFT, 100.0, 52.0, true, Left);
        pen.block(1);
        pen.text(clock, RIGHT + COLUMN, 98.0, 38.0, false, Right);
        pen.card(2, LEFT, "CPU", &r.cpu);
        pen.card(7, RIGHT, "GPU", &r.gpu);

        let percent = r.ram.map(|(used, total)| used * 100.0 / total);
        pen.block(12);
        pen.text("RAM", LEFT, 672.0, 26.0, true, Left);
        pen.bar(LEFT + 88.0, 658.0, COLUMN - 88.0, percent);
        pen.block(13);
        let amount = r.ram.map_or("–".into(), |(u, t)| format!("{u:.1} / {t:.0} GB").replace('.', ","));
        pen.text(&amount, RIGHT, 672.0, 26.0, false, Left);
        pen.text(&format!("{} %", whole(percent)), RIGHT + COLUMN, 672.0, 26.0, true, Right);
        #[cfg(test)]
        {
            self.boxes = pen.boxes;
        }
        self.frame.data_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(t: f32) -> Unit {
        Unit { temperature: Some(t), load: Some(100.0), watts: Some(1000.0), history: vec![t; HISTORY].into() }
    }

    fn scene() -> Scene {
        Scene::new(Config { text_drift: 16.0, ..Config::default() }, None).unwrap()
    }

    #[test]
    fn text_never_leaves_the_frame_and_always_moves() {
        let mut s = scene();
        let r = Readings { cpu: unit(100.0), gpu: unit(100.0), ram: Some((128.0, 128.0)) };
        let mut last = Vec::new();
        for i in 0..60 {
            let data = s.draw(i as f64 * 37.0, "23:59", &r).to_vec();
            for (p, px) in data.chunks_exact(4).enumerate() {
                let (x, y) = (p % WIDTH, p / WIDTH);
                if x < 8 || x >= WIDTH - 8 || y < 8 || y >= HEIGHT - 8 {
                    assert_eq!(&px[..3], [0, 0, 0], "frame {i} at {x},{y}");
                }
            }
            assert!(data != last);
            last = data;
        }
    }

    /// Largest texts at many moments of the slow paths.
    fn check_gaps(temperature: f32, drift: f32) {
        let mut s = Scene::new(Config { text_drift: drift, ..Config::default() }, None).unwrap();
        let u = Unit { watts: Some(288.0), ..unit(temperature) };
        let r = Readings { cpu: u.clone(), gpu: u, ram: Some((88.8, 128.0)) };
        for i in 0..200 {
            s.draw(i as f64 * 61.0, "08:08", &r);
            for (i, a) in s.boxes.iter().enumerate() {
                for b in &s.boxes[i + 1..] {
                    assert!(a.0 == b.0 || a.1.intersect(&b.1).is_none(), "{a:?} touches {b:?}");
                }
            }
        }
    }

    #[test]
    fn blocks_never_touch() {
        check_gaps(88.0, 12.0);
    }

    #[test]
    fn blocks_never_touch_with_three_digits() {
        check_gaps(100.0, 12.0);
    }

    #[test]
    fn blocks_never_touch_at_the_largest_drift() {
        check_gaps(88.0, 16.0);
    }

    #[test]
    fn missing_readings_still_draw() {
        let mut s = scene();
        assert!(s.draw(0.0, "00:00", &Readings::default()).chunks_exact(4).any(|p| p[0] > 0));
    }

    #[test]
    fn wheel_visits_red_green_and_blue() {
        for (degrees, top) in [(0.0, 0), (120.0, 1), (240.0, 2), (600.0, 2)] {
            let c = wheel(degrees);
            assert!((0..3).all(|i| i == top || c[i] < c[top]), "{degrees} {c:?}");
        }
    }

    #[test]
    fn graph_limits_surround_the_data() {
        assert_eq!(limits(&[52.0, 63.0].into()), Some((50.0, 65.0)));
        assert_eq!(limits(&[50.0].into()), Some((50.0, 60.0)));
        assert_eq!(limits(&VecDeque::new()), None);
    }
}
