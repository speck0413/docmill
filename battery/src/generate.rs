//! A seed is the unit of splitting. Adjacent continuation pages never leak
//! across the split. Rebuild the input bytes and the assertions together.
mod diagrams;
mod pdf;
mod tables;
mod typeface;
use super::truth::{Case, Figure, Table};
use pdf::Plate;
use std::fmt::Write;

pub const BOOKS: usize = 32;
pub const PAGES: usize = 19;
pub const TRAIN: usize = 24;
pub const SEED: u64 = 0x6b71_5ca2_a311_94e8;

pub struct Rng(pub u64);
impl Rng {
    // SplitMix64. Use high bits to create reproducible f32s in [0,1).
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut v = self.0;
        v = (v ^ (v >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        v = (v ^ (v >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        v ^ (v >> 31)
    }
    pub fn int(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * (self.next() >> 40) as f32 / 16777216.
    }
}
fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn order(p: &mut Plate, r: &mut Rng) {
    p.text("B", 18., 114., 122., "Dual channel operation");
    let heads = [
        "1 Features",
        "3 Description",
        "2 Applications",
        "4 Configuration",
    ];
    let mut markers = Vec::new();
    for (i, head) in heads.iter().enumerate() {
        let x = 48. + (i % 2) as f32 * 276.;
        let y = 177. + (i / 2) as f32 * 211. + r.range(-2., 2.);
        p.text("B", 12., x, y, head);
        let first = if i == 0 { 1 } else { (i + 1) * 10 };
        for k in 0..7 {
            let id = first + k;
            let line = format!("Path {id:02} uses channel {}.", r.int(8));
            let y = y + 22. + k as f32 * 19.;
            if i != 1 {
                p.text("H", p.size, x, y, "•");
            }
            p.label(x + 13., y, &line);
            if k == 0 || k == 6 {
                markers.push(line)
            }
        }
    }
    for i in [0, 2, 1, 3] {
        p.case.order.push(heads[i].into());
        p.case.order.extend_from_slice(&markers[i * 2..i * 2 + 2]);
    }
    p.text(
        "B",
        15.,
        48.,
        593.,
        "5 Electrical limits for both input and output channels",
    );
    p.case.order.push("5 Electrical limits".into());
    p.case.no_figures = true;
    p.case.no_tables = true;
}
fn typography(p: &mut Plate, r: &mut Rng) {
    p.text("B", 13., 52., 112., "Contents");
    for (i, stem) in ["Architecture", "Equipment", "General conditions"]
        .iter()
        .enumerate()
    {
        let y = 144. + i as f32 * 21.;
        let a = stem.split_at(1);
        p.text("H", 10., 53., y, a.0);
        p.text(
            "H",
            10.,
            59.8,
            y,
            &format!("{} .................. {}", a.1, i + 4),
        );
        p.word(stem);
        p.case.must.push(stem.to_string());
    }
    p.text("H", 11., 52., 237., "I²C clock, offset and ﬁlter");
    p.text("H", 11., 52., 260., "µ ± Ω ° −");
    p.text("M", 11., 52., 286., "V");
    p.text("M", 7., 58.6, 289., "IN");
    p.text("M", 11., 91., 286., "2");
    p.text("M", 7., 97.6, 282., "5");
    p.text("H", 11., 52., 309., "Current");
    p.text("H", 7., 88., 305., "(1)");
    p.text("H", 8., 52., 333., "(1) At ambient temperature.");
    let gap = r.range(0.6, 2.2);
    for (i, c) in "ENABLE".chars().enumerate() {
        p.text("M", 11., 52. + i as f32 * (6.6 + gap), 353., &c.to_string());
    }
    p.word("I2C VIN ENABLE");
    p.case.must.extend(strings(&[
        "I2C",
        "offset and filter",
        "µ ± Ω ° −",
        "VIN",
        "2^5",
        "Current(1)",
        "ENABLE",
    ]));
    for i in 0..4 {
        let mut hex = String::new();
        let mut s = String::new();
        for j in 0..6 {
            let k = i * 6 + j;
            write!(hex, "{:04X}", 512 + k).unwrap();
            s += pdf::HAN[k].1;
        }
        let n = r.int(10);
        write!(hex, "{:04X}", 256 + n).unwrap();
        write!(s, "{n}").unwrap();
        p.raw(&format!(
            "BT /C 12 Tf 1 0 0 -1 52 {} Tm <{hex}> Tj ET",
            410 + i * 27
        ));
        p.word(&s);
        p.case.must.push(s);
    }
    p.case.no_figures = true;
}
fn prose(p: &mut Plate, r: &mut Rng) {
    p.text("B", 15., 48., 120., "Programming interface");
    p.raw("q 0.95 g 45 145 510 75 re f 45 250 510 118 re f Q");
    p.line(48., 145., 48., 220.);
    p.text("B", 11., 62., 167., "Note");
    p.text(
        "H",
        10.,
        62.,
        187.,
        "The controller samples the input on the first edge.",
    );
    for (i, t) in [
        "fn sample(input: u8) {",
        "    let count = input + 1;",
        "    write(count);",
        "}",
    ]
    .iter()
    .enumerate()
    {
        p.text("M", 10., 60., 276. + 18. * i as f32, t);
    }
    p.text(
        "H",
        11.,
        51.,
        413.,
        "To initialise the circuit, follow these steps.",
    );
    for i in 1..=6 {
        let y = 432. + i as f32 * r.range(20., 21.);
        p.text("H", 10., 52., y, &format!("{i}."));
        let t = format!("Set channel {i} to mode {}.", r.int(4));
        p.text("H", 10., 70., y, &t);
        p.case.separate.push(t);
    }
    p.case.no_tables = true;
    p.case.no_figures = true;
    p.case.must = strings(&["Note", "fn sample", "write(count)"]);
}

pub fn book(index: usize) -> (Vec<u8>, Vec<Case>) {
    let mut r = Rng(SEED.wrapping_add(index as u64));
    let file = format!("seed-{index:03}.pdf");
    let mut pages = vec![];
    for i in 0..PAGES {
        let mut p = Plate::new(i + 1, &mut r);
        let cat = match i {
            0..=2 => {
                tables::continuation(&mut p, index as u64, i);
                ["continued-first", "continued-repeat", "continued-bare"][i]
            }
            3..=4 => {
                tables::limits(&mut p, &mut r, i == 3);
                if i == 3 { "spans" } else { "limits" }
            }
            5 => {
                tables::open(&mut p, &mut r);
                "operands"
            }
            6 => {
                tables::register(&mut p, &mut r);
                "register"
            }
            7..=8 => {
                diagrams::pins(&mut p, &mut r, i == 7);
                if i == 7 { "qfn" } else { "soic" }
            }
            9 => {
                diagrams::blocks(&mut p, &mut r);
                "block"
            }
            10 => {
                diagrams::timing(&mut p, &mut r);
                "timing"
            }
            11 => {
                diagrams::plot(&mut p, &mut r);
                "plot"
            }
            12 => {
                diagrams::schematic(&mut p, &mut r);
                "schematic"
            }
            13 => {
                diagrams::montage(&mut p, &mut r);
                "panels"
            }
            14 => {
                diagrams::composite(&mut p, &mut r);
                "composite"
            }
            15 => {
                order(&mut p, &mut r);
                "columns"
            }
            16 => {
                typography(&mut p, &mut r);
                "unicode"
            }
            17 => {
                prose(&mut p, &mut r);
                "prose"
            }
            18 => {
                signs(&mut p, &mut r);
                "subset-signs"
            }
            _ => unreachable!(),
        };
        p.finish(&file, cat);
        pages.push(p);
    }
    (
        pdf::write(&pages, index as u64),
        pages.into_iter().map(|p| p.case).collect(),
    )
}

#[cfg(test)]
pub fn undecodable() -> Vec<u8> {
    let mut p = Plate::new(1, &mut Rng(123));
    for i in 0..25 {
        p.raw(&format!(
            "BT /Broken 12 Tf 1 0 0 -1 52 {} Tm <01230145018901560128018101230111> Tj ET",
            117 + 20 * i
        ))
    }
    pdf::write(&[p], 0)
}

// The embedded subset has neither ToUnicode nor a font cmap for these
// mathematical operators. A replacement glyph would change the quantities.
fn signs(p: &mut Plate, r: &mut Rng) {
    p.text("B", 13., 52., 112., "Operating range");
    for (i, sign) in ["−", "±", "+", "×", "<", ">", "≤", "≥"].iter().enumerate() {
        let x = r.range(110., 200.);
        let y = 174. + 32. * i as f32;
        let t = format!("{} V", 1 + r.int(96));
        p.raw(&format!(
            "BT /Broken 12 Tf 1 0 0 -1 {x:.2} {y} Tm <{:04X}> Tj ET",
            420 + i
        ));
        p.text("H", 12., x + 12., y, &t);
        p.case.must.push(format!("{sign}{t}"));
    }
    p.case.no_figures = true;
}
