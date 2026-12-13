//! Original stick lettering for the CID tests. Embed actual outlines so the
//! fixture is renderable even on hosts without Asian fonts. No Unicode cmap:
//! the PDF ToUnicode stream really is necessary. Each pair is an (x,y) vertex.
use std::collections::BTreeMap;
const DIGITS: [&str; 10] = [
    "2181882821",
    "415158 3878",
    "218184242888",
    "21818828 4484",
    "212484 8188",
    "812124848828",
    "812128888424",
    "218148",
    "2181882821 2484",
    "88288881212484",
];
const GLYPHS: [&str; 24] = [
    "1282861612 5059",                                                       // 中
    "4051 1282 237889 73655719",                                             // 文
    "0333 211535 2429 1736 416090 4383 4549 45555949 4656 4757 7577 858979", // 输
    "31538699 534618",                                                       // 入
    "1272771712 1474 50588997",                                              // 电
    "9131332619 3575 6168 8898 2898 7687",                                   // 压
    "0112 0415 0826 3181853531 3383 2629868689 4649 6669 1999",              // 温
    "5051 9131332619 3393 42548782 368669 466899 6819",                      // 度
    "0292 3033 7073 0415 0827 44848666 44488997",                            // 范
    "0181881811 2363 254527 446467 3666 4148",                               // 围
    "0112 4105 032333 2025 062447 162639 7082 716495 847519 6558",           // 数
    "2029 0333 0736 419194444719 4595 6367 4797994947",                      // 据
    "183823122151819294788898",                                              // Ω
    "2229 2627476782 8288",
    "1585",
    "5257 2585 1888",
    "11315153431311",
    "1020 1550 2028 1232 435252545444484868 949482727898",
    "215173535574774919", // supplementary ideograph
    "12525518 7079 7494",
    "2142562875 425888",
    "4261 848243353785 3585",
    "0383 322618 344373665838 8285",
    "1292 415307 6686876764758598 7183",
];

fn put(out: &mut Vec<u8>, n: u16) {
    out.extend(n.to_be_bytes())
}
fn long(out: &mut Vec<u8>, n: u32) {
    out.extend(n.to_be_bytes())
}
fn glyph(s: &str) -> Vec<u8> {
    let mut contours = vec![];
    for path in s.split_whitespace() {
        let (xy, tail) = path.as_bytes().as_chunks::<2>();
        assert!(tail.is_empty());
        let points: Vec<_> = xy
            .iter()
            .map(|[x, y]| {
                (
                    70 + 90 * i16::from(x - b'0'),
                    800 - 86 * i16::from(y - b'0'),
                )
            })
            .collect();
        for w in points.windows(2) {
            let [(a, b), (c, d)] = [w[0], w[1]];
            if a == c && b == d {
                continue;
            }
            let (x, y) = if (c - a).abs() > (d - b).abs() {
                (0, 26 * (c - a).signum())
            } else {
                (-26 * (d - b).signum(), 0)
            };
            contours.push([
                (a + x, b + y),
                (c + x, d + y),
                (c - x, d - y),
                (a - x, b - y),
            ]);
        }
    }
    let mut buf = vec![];
    for n in [contours.len() as u16, 0, 0, 1000, 840] {
        put(&mut buf, n)
    }
    for i in 1..=contours.len() {
        put(&mut buf, (4 * i - 1) as u16)
    }
    put(&mut buf, 0);
    buf.resize(buf.len() + contours.len() * 4, 1);
    for axis in 0..2 {
        let mut prev = 0;
        for &(x, y) in contours.iter().flatten() {
            let value = if axis == 0 { x } else { y };
            put(&mut buf, (value - prev) as u16);
            prev = value;
        }
    }
    buf
}
fn checksum(bytes: &[u8]) -> u32 {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| u32::from_be_bytes(*v))
        .fold(0, u32::wrapping_add)
}
pub(super) fn font() -> Vec<u8> {
    let mut tables = BTreeMap::new();
    let mut glyf = vec![];
    let mut loca = vec![];
    let mut hmtx = vec![];
    let count = 512 + GLYPHS.len();
    for i in 0..count {
        long(&mut loca, glyf.len() as u32);
        put(&mut hmtx, 1000);
        put(&mut hmtx, 0);
        let path = match i {
            0 => "1181881811",
            256..266 => DIGITS[i - 256],
            420 => "1585",
            421 => "5257 2585 1888",
            422 => "5258 2585",
            423 => "2288 2882",
            424 => "822588",
            425 => "228528",
            426 => "812487 2989",
            427 => "218427 2989",
            512.. => GLYPHS[i - 512],
            _ => continue,
        };
        glyf.extend(glyph(path));
        glyf.resize(glyf.len().next_multiple_of(4), 0);
    }
    long(&mut loca, glyf.len() as u32);
    tables.insert(b"glyf", glyf);
    tables.insert(b"loca", loca);
    tables.insert(b"hmtx", hmtx);
    let mut head = vec![];
    for n in [
        65536,
        65536,
        0,
        0x5f0f3cf5,
        1000,
        0,
        0,
        0,
        0,
        0,
        (1000 << 16) + 840,
        8,
        0x20001,
    ] {
        long(&mut head, n)
    }
    put(&mut head, 0);
    tables.insert(b"head", head);
    let mut maxp = vec![];
    long(&mut maxp, 65536);
    for n in [count as u16, 200, 50, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0] {
        put(&mut maxp, n)
    }
    tables.insert(b"maxp", maxp);
    let mut hhea = vec![];
    long(&mut hhea, 65536);
    for n in [
        850,
        -150,
        0,
        1000,
        0,
        0,
        1000,
        1,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        count as i16,
    ] {
        put(&mut hhea, n as u16)
    }
    tables.insert(b"hhea", hhea);
    let mut post = vec![0; 32];
    post[1] = 3;
    tables.insert(b"post", post);
    let mut name = vec![];
    let id = "StrokeFixture";
    for n in [0, 1, 18, 3, 1, 0x409, 6, 2 * id.len() as u16, 0] {
        put(&mut name, n)
    }
    for n in id.encode_utf16() {
        put(&mut name, n)
    }
    tables.insert(b"name", name);
    let mut cmap = vec![];
    // Empty format 4 subtable with just the usual sentinel.
    for n in [
        0, 1, 3, 1, 0, 12, 4, 24, 0, 2, 2, 0, 0, 65535, 0, 65535, 1, 0,
    ] {
        put(&mut cmap, n)
    }
    tables.insert(b"cmap", cmap);
    let mut out = vec![];
    long(&mut out, 65536);
    let n = tables.len() as u16;
    let log = n.ilog2() as u16;
    let search = 16 << log;
    for v in [n, search, log, n * 16 - search] {
        put(&mut out, v)
    }
    let mut data = vec![];
    let mut adj = 0;
    for (tag, mut bytes) in tables {
        let at = 12 + 16 * n as usize + data.len();
        if tag == b"head" {
            adj = at + 8;
        }
        out.extend(tag);
        let len = bytes.len();
        bytes.resize(len.next_multiple_of(4), 0);
        for v in [checksum(&bytes), at as u32, len as u32] {
            long(&mut out, v)
        }
        data.extend(bytes);
    }
    out.extend(data);
    let adjustment = 0xb1b0afba_u32.wrapping_sub(checksum(&out));
    out[adj..adj + 4].copy_from_slice(&adjustment.to_be_bytes());
    out
}
