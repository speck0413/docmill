//! Small, self-contained PDF writer. No system fonts or source PDF required.
use super::*;
use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use std::fmt::Write;

const W: f32 = 612.;
const H: f32 = 792.;
const SPECIAL: &str = "µ±Ω°−ﬁﬂ²•";
const MAP_HEAD: &str = "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Custom-UCS def /CMapType 2 def\n";
const MAP_END: &str = "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n";
pub(super) const HAN: &[(&str, &str)] = &[
    ("4E2D", "中"),
    ("6587", "文"),
    ("8F93", "输"),
    ("5165", "入"),
    ("7535", "电"),
    ("538B", "压"),
    ("6E29", "温"),
    ("5EA6", "度"),
    ("8303", "范"),
    ("56F4", "围"),
    ("6570", "数"),
    ("636E", "据"),
    ("03A9", "Ω"),
    ("00B5", "µ"),
    ("2212", "−"),
    ("00B1", "±"),
    ("00B0", "°"),
    ("004900320043", "I2C"),
    ("D840DC00", "𠀀"),
    ("AC00", "가"),
    ("03BB", "λ"),
    ("00E9", "é"),
    ("304B", "か"),
    ("306A", "な"),
];

fn fonts(d: &mut Document, variant: u64) -> Dictionary {
    let mut special = format!(
        "{MAP_HEAD}1 begincodespacerange <00> <FF> endcodespacerange\n1 beginbfrange <20> <7e> <0020> endbfrange\n{} beginbfchar\n",
        SPECIAL.chars().count()
    );
    for (i, c) in SPECIAL.chars().enumerate() {
        writeln!(special, "<{:02x}> <{:04x}>", 128 + i, c as u32).unwrap()
    }
    let map = d.add_object(Stream::new(
        dictionary! {},
        format!("{special}endbfchar\n{MAP_END}").into_bytes(),
    ));
    let diff: Vec<Object> = vec![
        128.into(),
        "mu".into(),
        "plusminus".into(),
        "Omega".into(),
        "degree".into(),
        "minus".into(),
        "fi".into(),
        "fl".into(),
        "twosuperior".into(),
        "bullet".into(),
    ];
    let enc = d.add_object(
        dictionary! {"Type"=>"Encoding","BaseEncoding"=>"WinAnsiEncoding","Differences"=>diff},
    );
    let mut fonts = Dictionary::new();
    for (key, name) in [
        ("H", "Helvetica"),
        ("B", "Helvetica-Bold"),
        ("T", "Times-Roman"),
        ("M", "Courier"),
    ] {
        fonts.set(key,d.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>name,"Encoding"=>enc,"ToUnicode"=>map}));
    }
    fonts.set(
        "S",
        d.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Symbol"}),
    );
    // Some producers use a parent CMap and local overrides. Others declare
    // a restricted codespace despite addressing the entire Identity-H range.
    let mut m = String::from(MAP_HEAD);
    if variant % 4 == 1 {
        m += "/Adobe-Identity-UCS usecmap\n";
    }
    let lo = "0000";
    let hi = if variant % 4 == 2 { "00FF" } else { "FFFF" };
    writeln!(m, "1 begincodespacerange <{lo}> <{hi}> endcodespacerange").unwrap();
    m += "1 beginbfrange <0100> <0109> <0030> endbfrange\n";
    m += "1 beginbfrange <0200> <020b> [";
    for (s, _) in &HAN[..12] {
        write!(m, "<{s}>").unwrap()
    }
    m += "] endbfrange\n12 beginbfchar\n";
    for (i, (s, _)) in HAN.iter().enumerate().skip(12) {
        writeln!(m, "<{:04X}> <{s}>", i + 512).unwrap()
    }
    m += "endbfchar\n";
    m += MAP_END;
    let cmap = d.add_object(Stream::new(dictionary! {}, m.into_bytes()));
    let ttf = super::typeface::font();
    let file = d.add_object(Stream::new(dictionary! {"Length1"=>ttf.len() as i64}, ttf));
    let fd=d.add_object(dictionary!{"Type"=>"FontDescriptor","FontName"=>"StrokeFixture","Flags"=>4,"FontBBox"=>vec![0.into(),(-150).into(),1000.into(),850.into()],"ItalicAngle"=>0,"Ascent"=>850,"Descent"=>-150,"CapHeight"=>800,"StemV"=>52,"FontFile2"=>file});
    let descendant=d.add_object(dictionary!{"Type"=>"Font","Subtype"=>"CIDFontType2","BaseFont"=>"StrokeFixture",
        "CIDSystemInfo"=>dictionary!{"Registry"=>Object::string_literal("Adobe"),"Ordering"=>Object::string_literal("Identity"),"Supplement"=>0},
        "FontDescriptor"=>fd,"DW"=>1000,"CIDToGIDMap"=>"Identity"});
    let mut font = dictionary! {"Type"=>"Font","Subtype"=>"Type0","BaseFont"=>"StrokeFixture","Encoding"=>"Identity-H","DescendantFonts"=>vec![descendant.into()]};
    fonts.set("Broken", d.add_object(font.clone()));
    font.set("ToUnicode", cmap);
    fonts.set("C", d.add_object(font));
    fonts
}

pub(super) fn write(pages: &[Plate], variant: u64) -> Vec<u8> {
    let mut d = Document::with_version("1.6");
    let parent = d.new_object_id();
    let fonts = fonts(&mut d, variant);
    let mut img = vec![];
    for y in 0..40 {
        for x in 0..60 {
            img.extend(if (x / 6 + y / 6) % 2 == 0 {
                [38u8, 72, 92]
            } else {
                [178, 209, 210]
            });
        }
    }
    let tile=d.add_object(Stream::new(dictionary!{"Type"=>"XObject","Subtype"=>"Image","Width"=>60,"Height"=>40,"ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8},img));
    let res = d.add_object(dictionary! {"Font"=>fonts,"XObject"=>dictionary!{"Tile"=>tile}});
    let mut kids = Vec::new();
    for page in pages {
        let (w, h) = if page.landscape { (H, W) } else { (W, H) };
        let (width, height, rotate, ctm) = if page.turn {
            (h, w, 90, "0 1 1 0 0 0".to_string())
        } else {
            (w, h, 0, format!("1 0 0 -1 0 {h}"))
        };
        let code = format!(
            "q {ctm} cm 1 0 0 1 {} {} cm 0.6 w\n{}Q\n",
            page.dx, page.dy, page.ops
        );
        let content = d.add_object(Stream::new(dictionary! {}, code.into_bytes()));
        let mut item = dictionary! {"Type"=>"Page","Parent"=>parent,"MediaBox"=>vec![0.into(),0.into(),width.into(),height.into()],"Rotate"=>rotate,"Contents"=>content};
        let mut links = vec![];
        for &[l, t, r, b] in &page.links {
            let [l, t, r, b] = [l + page.dx, t + page.dy, r + page.dx, b + page.dy];
            let pos = if page.turn {
                [t, l, b, r]
            } else {
                [l, h - b, r, h - t]
            };
            let id=d.add_object(dictionary!{"Type"=>"Annot","Subtype"=>"Link","Rect"=>pos.into_iter().map(Object::from).collect::<Vec<_>>(),"A"=>dictionary!{"S"=>"URI","URI"=>Object::string_literal("https://example.org/help")}});
            links.push(id.into());
        }
        if !links.is_empty() {
            item.set("Annots", links);
        }
        let id = d.add_object(item);
        kids.push(id.into());
    }
    d.objects.insert(
        parent,
        dictionary! {"Type"=>"Pages","Count"=>kids.len() as i64,"Kids"=>kids,"Resources"=>res}
            .into(),
    );
    let root = d.add_object(dictionary! {"Type"=>"Catalog","Pages"=>parent});
    d.trailer.set("Root", root);
    let mut bytes = Vec::new();
    d.save_to(&mut bytes).unwrap();
    bytes
}

pub(super) struct Plate {
    pub case: Case,
    pub size: f32,
    pub font: &'static str,
    dx: f32,
    dy: f32,
    turn: bool,
    landscape: bool,
    ops: String,
    links: Vec<[f32; 4]>,
    vocab: String,
}
impl Plate {
    pub fn new(n: usize, r: &mut Rng) -> Self {
        let dx = r.range(-12., 12.)
            * if n <= 3 || (23..=25).contains(&n) {
                0.14
            } else {
                1.
            };
        let dy = r.range(-9., 9.);
        let font = ["H", "T", "M"][r.int(3)];
        let mut p = Self {
            case: Case {
                page: n,
                ..Case::default()
            },
            dx,
            dy,
            turn: r.int(5) == 0,
            landscape: false,
            size: r.range(8., 11.),
            font,
            ops: String::new(),
            links: vec![],
            vocab: String::new(),
        };
        p.text("B", 9., 42. - dx, 30. - dy, "Engineering samples");
        p.text("H", 8., 42. - dx, 768. - dy, "Review copy");
        p.text("H", 8., 540. - dx, 768. - dy, &n.to_string());
        p.case.forbid = vec!["Engineering samples".into(), "Review copy".into()];
        for _ in 0..r.int(12) {
            let x = r.range(42., 565.);
            let y = r.range(45., 710.);
            p.raw(&format!("0.7 G {x} {y} m {} {} l S 0 G", x + 1.5, y + 0.7));
        }
        p
    }
    pub fn blank(&mut self, landscape: bool) {
        self.landscape = landscape;
        self.ops.clear();
        self.case.forbid.clear();
        self.vocab.clear();
    }
    pub fn raw(&mut self, s: &str) {
        self.ops.push_str(s);
        self.ops.push('\n');
    }
    pub fn word(&mut self, t: &str) {
        self.vocab.push(' ');
        self.vocab.push_str(t);
    }
    pub fn line(&mut self, x: f32, y: f32, u: f32, v: f32) {
        self.raw(&format!("{x} {y} m {u} {v} l S"))
    }
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.raw(&format!("{x} {y} {w} {h} re S"))
    }
    pub fn rule(&mut self, filled: bool, x: f32, y: f32, u: f32, v: f32) {
        if !filled {
            self.line(x, y, u, v)
        } else {
            self.raw(&format!(
                "{x} {y} {} {} re f",
                (u - x).max(0.65),
                (v - y).max(0.65)
            ))
        }
    }
    pub fn text(&mut self, f: &str, size: f32, x: f32, y: f32, t: &str) {
        self.print(f, size, x, y, t, false)
    }
    pub fn label(&mut self, x: f32, y: f32, t: &str) {
        self.text(self.font, self.size, x, y, t)
    }
    pub fn print(&mut self, f: &str, size: f32, x: f32, y: f32, t: &str, vertical: bool) {
        if t.is_empty() {
            return;
        }
        let transform = if vertical { "0 -1 -1 0" } else { "1 0 0 -1" };
        let mut bytes = String::new();
        for c in t.chars() {
            if c == 'Ω' {
                write!(bytes, "> Tj /S {size} Tf <57> Tj /{f} {size} Tf <").unwrap();
                continue;
            }
            let n = if c.is_ascii() {
                c as u8
            } else {
                128 + SPECIAL.chars().position(|v| v == c).unwrap() as u8
            };
            write!(bytes, "{n:02x}").unwrap();
        }
        self.raw(&format!(
            "BT /{f} {size} Tf {transform} {x} {y} Tm <{bytes}> Tj ET"
        ));
        self.word(t);
    }
    pub fn figure(&mut self, mut f: Figure) {
        let [l, t, r, b] = f.rect;
        f.rect = [l + self.dx, t + self.dy, r + self.dx, b + self.dy];
        for (_, a, b) in &mut f.spans {
            *a += self.dx;
            *b += self.dx;
        }
        for (_, points) in &mut f.traces {
            for [x, y] in points {
                *x += self.dx;
                *y += self.dy;
            }
        }
        self.case.figures.push(f);
    }
    pub fn finish(&mut self, name: &str, cat: &str) {
        self.case.category = cat.into();
        self.case.file = name.into();
        self.case.vocabulary = Some(std::mem::take(&mut self.vocab));
        self.case.validate();
    }
}

impl Plate {
    pub fn linked_footer(&mut self, r: &mut Rng) {
        self.text("B", 16., 53., 119., "Electrical measurements");
        self.text(
            "H",
            11.,
            53.,
            147.,
            "Check the specification for the applied voltage.",
        );
        self.text("H", 9., 53., 645., "Calibration information");
        self.links.push([51., 635., 171., 648.]);
        self.case.must.push("Calibration information".into());
        self.line(
            44. - self.dx,
            730. - self.dy,
            568. - self.dx,
            730. - self.dy,
        );
        let x = r.range(81., 137.);
        self.text("H", 8., x, 749. - self.dy, "Contact the editor");
        self.links
            .push([x - 1., 738. - self.dy, x + 87., 752. - self.dy]);
        self.case.forbid.push("Contact the editor".into());
        self.case.no_figures = true;
    }
}
