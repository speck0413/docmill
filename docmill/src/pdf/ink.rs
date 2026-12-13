//! Keep endpoint direction, colour and line pattern for the subset of
//! vector graphics that can carry a connection. Text, clipping-only
//! paths and rectangular fills do not establish connections.
use super::{Matrix, Obj, num};

type Point = [f32; 2];

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash)]
pub(super) struct Style {
    pub color: [u8; 3],
    pub pattern: u32,
    pub weight: u16,
}

#[derive(Clone, Copy)]
pub(super) struct Pen {
    stroke: [u8; 3],
    fill: [u8; 3],
    pattern: u32,
    width: f32,
}
impl Default for Pen {
    fn default() -> Self {
        Self {
            stroke: [0; 3],
            fill: [0; 3],
            pattern: 0,
            width: 1.,
        }
    }
}
impl Pen {
    pub fn set(&mut self, op: &str, operands: &[Obj]) {
        let n = |i| operands.get(i).map_or(0., num);
        let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
        match op {
            "w" => self.width = n(0),
            "d" => {
                self.pattern = operands
                    .first()
                    .and_then(|o| o.as_array().ok())
                    .into_iter()
                    .flatten()
                    .take(12)
                    .fold(0u32, |d, v| {
                        d.rotate_left(5).wrapping_add((num(v) * 16.).round() as u32)
                    });
            }
            _ => {
                let color = match operands.len() {
                    1 => [byte(n(0)); 3],
                    3 => [0, 1, 2].map(|i| byte(n(i))),
                    4 => [0, 1, 2].map(|i| byte((1. - n(i)) * (1. - n(3)))),
                    _ => return,
                };
                if op.starts_with(|c: char| c.is_ascii_uppercase()) {
                    self.stroke = color
                } else {
                    self.fill = color
                }
            }
        }
    }
    fn style(self, m: Matrix, fill: bool) -> Style {
        let [a, b, c, d, _, _] = m.0;
        let scale = (a * d - b * c).abs().sqrt();
        Style {
            color: if fill { self.fill } else { self.stroke },
            pattern: if fill { 0 } else { self.pattern },
            weight: if fill {
                0
            } else {
                (self.width * scale * 16.).round() as u16
            },
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Segment {
    pub from: Point,
    pub to: Point,
    pub style: Style,
}

/// In particular, a cubic's control polygon is not the painted curve.
/// Keep short chords for legend matching. Bound this auxiliary data even
/// on pages that stroke every glyph as a separate path.
#[derive(Default)]
pub(super) struct Path {
    first: Option<Point>,
    pending: Vec<(Point, Point)>,
}
const LIMIT: usize = 65_536;
impl Path {
    pub fn start(&mut self, p: Point) {
        self.first = Some(p)
    }
    pub fn line(&mut self, from: Point, to: Point) {
        if self.pending.len() < LIMIT
            && from != to
            && from.iter().chain(to.iter()).all(|v| v.is_finite())
        {
            self.pending.push((from, to))
        }
    }
    pub fn cubic(&mut self, from: Point, m: Matrix, op: &str, v: &[Obj]) {
        let point = |i: usize| m.point(num(&v[i]), num(&v[i + 1]));
        let (a, b, to) = match (op, v.len()) {
            ("c", 6) => (point(0), point(2), point(4)),
            ("v", 4) => (from, point(0), point(2)),
            ("y", 4) => (point(0), point(2), point(2)),
            _ => return,
        };
        let length = |p: Point, q: Point| (p[0] - q[0]).hypot(p[1] - q[1]);
        let steps =
            (((length(from, a) + length(a, b) + length(b, to)) / 10.).ceil() as usize).clamp(2, 32);
        let mut prev = from;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let s = 1. - t;
            let next = [0, 1].map(|k| {
                s * s * s * from[k]
                    + 3. * s * s * t * a[k]
                    + 3. * s * t * t * b[k]
                    + t * t * t * to[k]
            });
            self.line(prev, next);
            prev = next;
        }
    }
    pub fn close(&mut self, last: Point) -> Point {
        let first = self.first.unwrap_or(last);
        self.line(last, first);
        first
    }
    pub fn clear(&mut self) {
        self.first = None;
        self.pending.clear();
    }
    pub fn paint(&mut self, out: &mut Vec<Segment>, pen: Pen, ctm: Matrix, fill: bool) {
        let style = pen.style(ctm, fill);
        out.extend(
            self.pending
                .drain(..)
                .take(LIMIT.saturating_sub(out.len()))
                .map(|(from, to)| Segment { from, to, style }),
        );
        self.first = None;
    }
}
