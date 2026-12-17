//! docling_core's BoundingBox and BoundingRectangle, with the same float
//! arithmetic (f64, same operation order), since thresholds downstream compare
//! these values exactly.

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Origin {
    #[serde(rename = "TOPLEFT")]
    TopLeft,
    #[serde(rename = "BOTTOMLEFT")]
    BottomLeft,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BBox {
    pub l: f64,
    pub t: f64,
    pub r: f64,
    pub b: f64,
    pub coord_origin: Origin,
}

impl BBox {
    pub fn tl(l: f64, t: f64, r: f64, b: f64) -> Self {
        BBox { l, t, r, b, coord_origin: Origin::TopLeft }
    }
    pub fn bl(l: f64, b: f64, r: f64, t: f64) -> Self {
        BBox { l, t, r, b, coord_origin: Origin::BottomLeft }
    }
    pub fn width(&self) -> f64 {
        self.r - self.l
    }
    pub fn height(&self) -> f64 {
        (self.t - self.b).abs()
    }
    pub fn area(&self) -> f64 {
        (self.r - self.l).abs() * (self.b - self.t).abs()
    }
    pub fn scaled(&self, s: f64) -> Self {
        BBox { l: self.l * s, r: self.r * s, t: self.t * s, b: self.b * s, coord_origin: self.coord_origin }
    }
    pub fn as_tuple(&self) -> [f64; 4] {
        match self.coord_origin {
            Origin::TopLeft => [self.l, self.t, self.r, self.b],
            Origin::BottomLeft => [self.l, self.b, self.r, self.t],
        }
    }
    pub fn intersection_area_with(&self, o: &BBox) -> f64 {
        assert_eq!(self.coord_origin, o.coord_origin, "BoundingBoxes have different CoordOrigin");
        let left = self.l.max(o.l);
        let right = self.r.min(o.r);
        let (bottom, top) = match self.coord_origin {
            Origin::TopLeft => (self.t.max(o.t), self.b.min(o.b)),
            Origin::BottomLeft => (self.b.max(o.b), self.t.min(o.t)),
        };
        let width = right - left;
        let height = top - bottom;
        if width <= 0.0 || height <= 0.0 {
            return 0.0;
        }
        width * height
    }
    pub fn intersection_over_union(&self, o: &BBox) -> f64 {
        let inter = self.intersection_area_with(o);
        let union = (self.l - self.r).abs() * (self.t - self.b).abs()
            + (o.l - o.r).abs() * (o.t - o.b).abs()
            - inter;
        inter / (union + 1.0e-6)
    }
    pub fn intersection_over_self(&self, o: &BBox) -> f64 {
        let inter = self.intersection_area_with(o);
        let a = self.area();
        if a > 0.0 { inter / a } else { 0.0 }
    }
    pub fn to_top_left_origin(&self, page_height: f64) -> BBox {
        match self.coord_origin {
            Origin::TopLeft => *self,
            Origin::BottomLeft => BBox {
                l: self.l,
                r: self.r,
                t: page_height - self.t,
                b: page_height - self.b,
                coord_origin: Origin::TopLeft,
            },
        }
    }
    pub fn to_bottom_left_origin(&self, page_height: f64) -> BBox {
        match self.coord_origin {
            Origin::BottomLeft => *self,
            Origin::TopLeft => BBox {
                l: self.l,
                r: self.r,
                t: page_height - self.t,
                b: page_height - self.b,
                coord_origin: Origin::BottomLeft,
            },
        }
    }
    pub fn overlaps_horizontally(&self, o: &BBox) -> bool {
        !(self.r <= o.l || o.r <= self.l)
    }
    pub fn overlaps_vertically(&self, o: &BBox) -> bool {
        assert_eq!(self.coord_origin, o.coord_origin, "BoundingBoxes have different CoordOrigin");
        match self.coord_origin {
            Origin::BottomLeft => !(self.t <= o.b || o.t <= self.b),
            Origin::TopLeft => !(self.b <= o.t || o.b <= self.t),
        }
    }
    pub fn overlaps(&self, o: &BBox) -> bool {
        self.overlaps_horizontally(o) && self.overlaps_vertically(o)
    }
}

/// A text cell's quadrilateral (BoundingRectangle).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Rect {
    pub r_x0: f64,
    pub r_y0: f64,
    pub r_x1: f64,
    pub r_y1: f64,
    pub r_x2: f64,
    pub r_y2: f64,
    pub r_x3: f64,
    pub r_y3: f64,
    pub coord_origin: Origin,
}

fn min4(a: f64, b: f64, c: f64, d: f64) -> f64 {
    // Python's min([...]) keeps the first of equal values; for floats the value is the same.
    let mut m = a;
    for v in [b, c, d] {
        if v < m {
            m = v;
        }
    }
    m
}
fn max4(a: f64, b: f64, c: f64, d: f64) -> f64 {
    let mut m = a;
    for v in [b, c, d] {
        if v > m {
            m = v;
        }
    }
    m
}

impl Rect {
    pub fn to_bounding_box(&self) -> BBox {
        let (top, bottom) = match self.coord_origin {
            Origin::BottomLeft => (
                max4(self.r_y0, self.r_y1, self.r_y2, self.r_y3),
                min4(self.r_y0, self.r_y1, self.r_y2, self.r_y3),
            ),
            Origin::TopLeft => (
                min4(self.r_y0, self.r_y1, self.r_y2, self.r_y3),
                max4(self.r_y0, self.r_y1, self.r_y2, self.r_y3),
            ),
        };
        let left = min4(self.r_x0, self.r_x1, self.r_x2, self.r_x3);
        let right = max4(self.r_x0, self.r_x1, self.r_x2, self.r_x3);
        BBox { l: left, b: bottom, r: right, t: top, coord_origin: self.coord_origin }
    }
    pub fn to_top_left_origin(&self, h: f64) -> Rect {
        match self.coord_origin {
            Origin::TopLeft => *self,
            Origin::BottomLeft => Rect {
                r_y0: h - self.r_y0,
                r_y1: h - self.r_y1,
                r_y2: h - self.r_y2,
                r_y3: h - self.r_y3,
                coord_origin: Origin::TopLeft,
                ..*self
            },
        }
    }
    pub fn from_bounding_box(b: &BBox) -> Rect {
        Rect {
            r_x0: b.l,
            r_y0: b.b,
            r_x1: b.r,
            r_y1: b.b,
            r_x2: b.r,
            r_y2: b.t,
            r_x3: b.l,
            r_y3: b.t,
            coord_origin: b.coord_origin,
        }
    }
}

/// A text line cell, as Docling's page.cells holds it (top-left origin).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct TextCell {
    #[serde(default)]
    pub index: usize,
    pub rect: Rect,
    pub text: String,
    #[serde(default)]
    pub orig: String,
    #[serde(default)]
    pub from_ocr: bool,
    #[serde(default = "one")]
    pub confidence: f64,
    #[serde(default)]
    pub font_name: String,
    #[serde(default)]
    pub font_key: String,
    #[serde(default = "yes")]
    pub left_to_right: bool,
    #[serde(default)]
    pub rendering_mode: i32,
    #[serde(default)]
    pub visibility: String,
}

fn one() -> f64 {
    1.0
}
fn yes() -> bool {
    true
}
