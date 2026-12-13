use super::*;
use std::array;

pub(super) fn limits(p: &mut Plate, r: &mut Rng, group: bool) {
    let top = r.range(145., 315.);
    let fill = r.int(2) == 0;
    let vertical = r.int(2) == 0;
    let second = top + if group { 27. } else { 0. };
    let body = second + if vertical { 40. } else { 24. };
    let h = r.range(32., 41.);
    let end = body + 6. * h;
    let xx = [42., 133., 300., 369., 437., 509., 568.];
    let limits = ["MIN", "TYP", "MAX"];
    let hdr = ["Symbol", "Conditions", "MIN", "TYP", "MAX", "Unit"];
    let mut grid = vec![
        hdr.iter()
            .map(|s| {
                if group && limits.contains(s) {
                    format!("Range - {s}")
                } else {
                    s.to_string()
                }
            })
            .collect(),
    ];
    p.text("B", 13., 42., top - 18., "Electrical characteristics");
    p.rule(fill, xx[0], top, xx[6], top);
    if group {
        p.rule(fill, xx[2], second, xx[5], second);
        p.text("B", p.size, 391., top + 17., "Range");
    }
    for (j, &x) in xx.iter().enumerate() {
        let sub = (3..=4).contains(&j);
        // Some tables only rule the subheaders. The body is intentionally sparse.
        p.rule(
            fill,
            x,
            if sub { second } else { top },
            x,
            if sub && !group { body } else { end },
        );
        if j == 6 {
            break;
        }
        if vertical && (2..=4).contains(&j) {
            p.print("B", p.size, x + 36., body - 6., hdr[j], true);
        } else {
            p.text("B", p.size, x + 6., body - 9., hdr[j]);
        }
    }
    for k in 0..=6 {
        let y = body + k as f32 * h;
        let start = if group && k == 1 { xx[1] } else { xx[0] };
        p.rule(fill, start, y, xx[6], y);
        if k == 6 {
            break;
        }
        let symbol = if group && k < 2 {
            "Input".into()
        } else {
            format!("X{}", r.int(99))
        };
        let unit = ["mV", "µA", "°C", "pF", "Ω", "ms"][k];
        let condition = format!("Load = {} mA", r.int(91) + 9);
        let mut values: [String; 3] = array::from_fn(|_| String::new());
        let j = (k + r.int(3)) % 3;
        values[j] = format!("{}.{}", 10 + r.int(88), r.int(10));
        if k == 2 {
            values = ["−12".into(), "".into(), "±15".into()];
        }
        if k == 4 {
            values = ["".into(), "6".into(), "".into()];
        }
        let row = vec![
            symbol,
            format!("{condition} at {k} V"),
            values[0].clone(),
            values[1].clone(),
            values[2].clone(),
            unit.into(),
        ];
        for (j, value) in row.iter().enumerate() {
            let x = xx[j]
                + if (2..=4).contains(&j) {
                    r.range(3., 32.)
                } else {
                    6.
                };
            if j == 0 && group && k < 2 {
                if k == 0 {
                    p.label(x, y + h + 1., value)
                }
            } else if j == 1 {
                p.label(x, y + 13., &condition);
                p.label(x, y + 26., &format!("at {k} V"));
            } else {
                p.label(x, y + 20., value)
            }
        }
        grid.push(row);
    }
    p.text(
        "H",
        8.,
        44.,
        end + 20.,
        "(1) Values are measured after settling.",
    );
    p.case.must.push("after settling".into());
    p.case.tables.push(Table::grid(&grid));
}

pub(super) fn continuation(p: &mut Plate, variant: u64, part: usize) {
    let head = part != 2;
    let headers = ["Pin", "Description", "Function", "Reset"];
    // A continuation page prints no header. Its table starts with the
    // first data row, as in Docling; the header is not repeated.
    let mut grid = vec![];
    if head {
        grid.push(headers.map(str::to_string).to_vec());
    }
    let xs = [45., 115., 329., 455., 566.];
    let start = [403., 84., 82.][part];
    let rows = [9usize, 17, 6][part];
    let first = [1, 10, 27][part];
    let h = if part == 1 { 34. } else { 29. };
    let fill = variant.is_multiple_of(2);
    let final_row = rows + usize::from(head);
    for &x in &xs {
        p.rule(fill, x, start, x, start + final_row as f32 * h)
    }
    for k in 0..=final_row {
        let y = start + k as f32 * h;
        p.rule(fill, 45., y, 566., y);
        if k == final_row {
            break;
        }
        let title = head && k == 0;
        if !title {
            let n = first + k - usize::from(head);
            let desc = if n.is_multiple_of(3) {
                format!("Port {n} alternate connection")
            } else {
                format!("Data path {n}")
            };
            grid.push(vec![
                format!("P{n}"),
                desc,
                format!("ALT{}", n % 7),
                if n.is_multiple_of(3) { "Z" } else { "LOW" }.into(),
            ]);
        }
        for (j, v) in grid.last().unwrap().iter().enumerate() {
            if let Some((a, b)) = v.split_once(" alternate") {
                p.label(xs[j] + 5., y + 11., a);
                p.label(xs[j] + 5., y + 23., &format!("alternate{b}"));
            } else {
                p.text(
                    if title { "B" } else { p.font },
                    p.size,
                    xs[j] + 5.,
                    y + 17.,
                    v,
                )
            }
        }
    }
    // The header words are source text on the first page only.
    for h in headers {
        p.word(h)
    }
    if part == 0 {
        p.text("B", 15., 45., 365., "Pin assignment")
    }
    if part == 2 {
        p.text("H", 10., 45., 295., "Unused inputs must be tied low.")
    }
    p.case.tables.push(Table::grid(&grid));
}

pub(super) fn open(p: &mut Plate, r: &mut Rng) {
    let start = r.range(110., 275.);
    let h = r.range(34., 42.);
    let x = [48., 188., 374., 565.];
    let mut g = vec![strings(&["Instruction", "Operands", "Flags modified"])];
    let filled = r.int(2) == 1;
    let line = r.int(2) == 0;
    for i in 0..=8 {
        let y = start + i as f32 * h;
        if i != 8 && i > 0 {
            let a = r.int(9);
            let b = r.int(9);
            g.push(vec![
                format!("OP{i}"),
                format!("R{a}, R{b}"),
                format!("STAT.FLAG_{i}"),
            ]);
        }
        // Open table with no vertical strokes, or individual shaded cells.
        if line {
            p.rule(filled, x[0], y, x[3], y)
        }
        if i == 8 {
            break;
        }
        for j in 0..3 {
            if !line {
                p.raw(&format!(
                    "q {} g {} {y} {} {} re f Q",
                    if i == 0 { 0.73 } else { 0.92 },
                    x[j],
                    x[j + 1] - x[j] - 1.4,
                    h - 1.4
                ))
            }
            let a = x[j] + 5.;
            if i == 0 {
                p.text("B", p.size, a, y + 17., &g[i][j])
            } else if j == 1 {
                let (first, second) = g[i][j].split_once(' ').unwrap();
                p.text("M", p.size, a, y + 17., first);
                p.text("M", p.size, a + r.range(22., 35.), y + 17., second);
            } else {
                p.text("M", p.size, a, y + 17., &g[i][j])
            }
        }
    }
    p.text("B", 13., x[0], start - 16., "Instruction summary");
    p.case.tables.push(Table::grid(&g));
}

pub(super) fn register(p: &mut Plate, r: &mut Rng) {
    let top = r.range(160., 405.);
    let n = if r.int(2) == 0 { 8 } else { 16 };
    let dx = 512. / n as f32;
    let x = |i: usize| 50. + dx * i as f32;
    let mut g = vec![
        (0..n).rev().map(|i| i.to_string()).collect::<Vec<_>>(),
        vec![String::new(); n],
    ];
    let mut fields = vec![];
    let h = r.range(19., 26.);
    let end = top + 2. * h;
    for y in [top, top + h, end] {
        p.line(50., y, 562., y)
    }
    p.text("B", 12., 50., top - 15., "Control register");
    for (j, item) in g[0].iter().enumerate() {
        p.line(x(j), top, x(j), top + h);
        p.label(
            x(j) + dx * 0.5 - p.size * 0.25 * item.len() as f32,
            top + h * 0.68,
            item,
        );
    }
    let mut i = 0;
    while i < n {
        let width = (1 + r.int(4)).min(n - i);
        p.line(x(i), top + h, x(i), end);
        let label = format!("F{}", fields.len());
        let pos = x(i) + dx * width as f32 * 0.5 - p.size * 0.55;
        p.label(pos, end - h * 0.3, &label);
        fields.push(((n - i - 1) as u16, (n - i - width) as u16, label.clone()));
        g[1][i..i + width].fill(label);
        i += width;
    }
    p.line(x(n), top, x(n), end);
    let mut table = Table::grid(&g);
    table.fields = fields;
    p.case.tables.push(table);
}

/// An inline code background is part of one cell, including when every
/// occurrence of the same token has the same left and right edge.
fn token(p: &mut Plate, x: f32, y: f32, value: &str) {
    let width = 0.6 * p.size * value.len() as f32;
    let top = y - p.size * 0.86;
    p.raw(&format!(
        "q 0.94 g {} {top} {} {} re f Q",
        x - 0.7,
        width + 1.4,
        p.size * 1.2
    ));
    p.text("M", p.size, x, y, value)
}

pub(super) fn decorated(p: &mut Plate, r: &mut Rng, wide: bool) {
    let cols = if wide { 4 } else { 2 };
    let width = 512. / cols as f32;
    let left = 48.;
    let top = r.range(140., 300.);
    let h = r.range(15., 20.);
    let row = |i: usize| top + h * i as f32;
    let x = |i: usize| left + width * i as f32;
    let n = 9;
    let filled = r.int(2) == 0;
    let mut grid = Vec::new();
    for i in 0..=n {
        p.rule(filled, left, row(i), x(cols), row(i));
    }
    for j in 0..=cols {
        let delay = usize::from(wide && j > 0 && j < cols);
        p.rule(filled, x(j), row(delay), x(j), row(n));
    }
    if wide {
        let t = "Supported instructions";
        p.text("B", p.size, left + 4., top + h * 0.72, t);
        grid.push(vec![t.into(); cols]);
    } else {
        p.text("B", p.size, left + 4., top + h * 0.72, "Channel");
        p.text("B", p.size, x(1) + 4., top + h * 0.72, "Source");
        grid.push(strings(&["Channel", "Source"]));
    }
    for i in 1..n {
        let y = row(i) + h * 0.72;
        let mut cells = vec![];
        for j in 0..cols {
            let val = if wide {
                format!("OP_{:02}", r.int(97))
            } else if j == 0 {
                i.to_string()
            } else {
                format!("EDGE_LINE_{}", r.int(8))
            };
            if !wide && j == 0 {
                p.text("H", p.size, x(j) + 4., y, &val)
            } else if !wide && i % 2 == 0 {
                let flag = format!(".FLAG_{i}");
                token(p, x(j) + 4., y, &val);
                let start = x(j) + 4. + 0.6 * p.size * val.len() as f32;
                token(p, start + 0.2 * p.size, y, &flag);
                p.word(&format!("{val}{flag}"));
                cells.push(format!("{val}{flag}"));
                continue;
            } else {
                token(p, x(j) + 4., y, &val)
            }
            cells.push(val);
        }
        grid.push(cells);
    }
    p.case.tables.push(Table::grid(&grid));
}

pub(super) fn divided(p: &mut Plate, r: &mut Rng) {
    let x = [43., 183., 271., 552.];
    let h = r.range(19., 28.);
    let top = r.range(115., 315.);
    let y = |i: usize| top + h * i as f32;
    let mut grid = vec![strings(&["Mode", "Code", "Details"])];
    let filled = r.int(2) == 0;
    for x in x {
        p.rule(filled, x, top, x, y(9));
    }
    for i in 0..=9 {
        p.rule(
            filled,
            if i == 0 || i % 2 == 1 { x[0] } else { x[1] },
            y(i),
            x[3],
            y(i),
        );
    }
    for (j, head) in grid[0].iter().enumerate() {
        p.text("B", p.size, x[j] + 4., top + h * 0.7, head)
    }
    for i in 0..4 {
        let mode = format!("Channel {}", r.int(96));
        p.label(x[0] + 4., y(2 * i + 2) + 3., &mode);
        for j in 0..2 {
            let code = format!("X{:02}", r.int(80));
            let desc = format!("Mode {i} selects input {}", r.int(80));
            let base = y(i * 2 + 1 + j) + h * 0.7;
            token(p, x[1] + 4., base, &code);
            p.label(x[2] + 4., base, &desc);
            grid.push(vec![mode.clone(), code, desc])
        }
    }
    p.case.tables.push(Table::grid(&grid))
}

/// Three pages of a continued table. The first continuation has no heading,
/// no serial keys, and identical rails. The last is a continuation of one
/// tall numbered cell, with no horizontal ruling between consecutive items.
pub(super) fn events(p: &mut Plate, r: &mut Rng, part: usize) {
    let x = [49., 115., 440., 504., 563.];
    let top = if part == 0 { 456. } else { 69. };
    let height = if part == 0 {
        278.
    } else if part == 1 {
        660.
    } else {
        335.
    };
    let bottom = top + height;
    let headers = strings(&["Field", "Description", "Access", "Initial"]);
    for t in &headers {
        p.word(t)
    }
    let mut grid = if part == 0 { vec![headers] } else { vec![] };
    for a in x {
        p.line(a, top, a, bottom)
    }
    p.line(x[0], top, x[4], top);
    p.line(x[0], bottom, x[4], bottom);
    if part < 2 {
        let n = if part == 0 { 9 } else { 16 };
        let h = height / n as f32;
        for i in 0..n {
            if i > 0 {
                p.line(x[0], top + h * i as f32, x[4], top + h * i as f32)
            }
            let head = i == 0 && part == 0;
            if !head {
                grid.push(vec![
                    format!("{}:{}", r.int(8) + 8, r.int(8)),
                    format!("Selected input for group {}", r.int(71)),
                    "RW".into(),
                    format!("{:02}", r.int(16)),
                ]);
            }
            for (j, t) in grid.last().unwrap().iter().enumerate() {
                p.text(
                    if head { "B" } else { "H" },
                    p.size,
                    x[j] + 4.,
                    top + i as f32 * h + 16.,
                    t,
                )
            }
        }
    } else {
        let start = r.int(12) + 1;
        for i in 0..18 {
            let k = start + i;
            let t = format!("path_{}_event_{}", r.int(8), r.int(12));
            let y = top + 15. + 18. * i as f32;
            p.text("B", p.size, x[1] + 5., y, &k.to_string());
            p.text(
                "H",
                p.size,
                x[1] + 6. + p.size * (0.6 * k.to_string().len() as f32 + 0.4),
                y,
                &t,
            );
            p.case.separate.push(format!("{k} {t}"));
            grid.push(vec![
                String::new(),
                format!("{k} {t}"),
                String::new(),
                String::new(),
            ]);
        }
    }
    p.case.tables.push(Table::grid(&grid));
}

/// The PDF paints a whole row through a single text command by stretching
/// the spaces. Geometry must be retained inside a text-show operation.
pub(super) fn tabs(p: &mut Plate, r: &mut Rng) {
    let x = [46., 204., 295., 366., 441., 511., 566.];
    let top = r.range(138., 225.);
    let h = r.range(22., 29.);
    let mut grid = vec![strings(&[
        "Parameter",
        "Condition",
        "Min",
        "Typ",
        "Max",
        "Unit",
    ])];
    for i in 0..=9 {
        let y = top + h * i as f32;
        p.rule(true, x[0], y, x[6], y);
        if i == 9 {
            break;
        }
        for (j, &a) in x.iter().enumerate() {
            if i == 0 && j < 6 {
                p.text("B", p.size, a + 3., y + 16., &grid[0][j])
            }
            p.rule(true, a, y + 0.5, a, y + h - 0.5)
        }
        if i == 0 {
            continue;
        }
        let name = format!("Gain {i}");
        let cond = format!("V={}", r.int(10));
        let val = (10 + r.int(90)).to_string();
        let unit = "mV";
        let col = 2 + (i % 3);
        let base = y + 16.;
        p.label(x[0] + 4., base, &name);
        let space = x[col] - x[1] - 24.;
        p.raw(&format!(
            "BT /M 10 Tf {space} Tw 1 0 0 -1 {} {base} Tm ({cond} {val} ) Tj 0 Tw ET",
            x[1] + 4.
        ));
        p.word(&cond);
        p.word(&val);
        // Large Tc on a leading space moves the unit into the next cell.
        p.raw(&format!("BT /M 10 Tf 0 Tw 11 Tc 1 0 0 -1 {} {base} Tm ( m) Tj 0 Tc 1 0 0 -1 {} {base} Tm (V) Tj ET", x[5]-10.,x[5]+13.));
        p.word(unit);
        let mut values = vec![
            name,
            cond,
            String::new(),
            String::new(),
            String::new(),
            unit.to_owned(),
        ];
        values[col] = val;
        grid.push(values);
    }
    p.case.tables.push(Table::grid(&grid));
}

/// Two tables with the same outer rails separated by body text and
/// a small decoration exactly in line with the outer border.
pub(super) fn interrupted(p: &mut Plate, r: &mut Rng) {
    let left = 53.;
    let right = 548.;
    let start = r.range(155., 220.);
    let h = 31.;
    for k in 0..2 {
        let x = [left, 165. + k as f32 * 15., 376., right];
        let top = start + 206. * k as f32;
        let head = if k == 0 {
            ["Name", "Expression", "Sample"]
        } else {
            ["Output", "Destination", "Level"]
        };
        let mut g = vec![strings(&head)];
        for a in x {
            p.line(a, top, a, top + 4. * h)
        }
        for i in 0..=4 {
            let y = top + h * i as f32;
            p.line(left, y, right, y);
            if i == 4 {
                break;
            }
            if i > 0 {
                let name = if i == 1 && k == 0 {
                    "输入电压".into()
                } else {
                    format!("Q{}", r.int(7))
                };
                g.push(vec![
                    name,
                    format!("Line {k} source {i}"),
                    format!("{}", r.int(50)),
                ]);
            }
            for (j, s) in g.last().unwrap().iter().enumerate() {
                if i == 1 && k == 0 && j == 0 {
                    p.raw(&format!("BT /C 10 Tf 1 0 0 -1 62 {} Tm <02020203> Tj 1 0 0 -1 62 {} Tm <02040205> Tj ET",y+12.,y+24.));
                    p.word(s);
                } else {
                    p.text(
                        if i == 0 { "B" } else { "H" },
                        p.size,
                        x[j] + 4.,
                        y + 19.,
                        s,
                    )
                }
            }
        }
        p.case.tables.push(Table::grid(&g));
    }
    p.rect(right - 34., start + 161., 34., 8.);
    p.text("H", 10., left, start + 168., "All levels are typical.");
    p.case.must.push("All levels are typical.".into());
}

/// Adjacent short vertical strokes, a shaded bit header and a missing
/// internal rule. Section text is painted in reverse stream order.
pub(super) fn bitrows(p: &mut Plate, r: &mut Rng) {
    let top = 92.;
    let h = r.range(13., 18.);
    let mut grid = Vec::new();
    p.text("B", 10., 186., top - 4., "Table 1. Control fields");
    for i in 0..=3 {
        let y = top + i as f32 * h;
        if i != 2 {
            p.line(56., y, 552., y);
        }
        if i == 3 {
            break;
        }
        let mut row = Vec::new();
        for j in 0..=8 {
            let x = 56. + 62. * j as f32;
            p.line(x, y, x, y + h);
            if j == 8 {
                break;
            }
            let t = match i {
                0 => format!("D{}", 7 - j),
                1 => format!("F{}", r.int(8)),
                _ => format!("({})", r.int(2)),
            };
            if i == 0 {
                p.raw(&format!("q 0.91 g {x} {y} 62 {h} re f Q"))
            }
            p.text(
                if i == 0 { "B" } else { "H" },
                8.,
                x + 25.,
                y + h * 0.71,
                &t,
            );
            row.push(t);
        }
        grid.push(row);
    }
    p.case.tables.push(Table::grid(&grid));
    p.line(75., 184., 531., 184.);
    p.line(75., 259., 531., 259.);
    let lines = [
        (55., 171., "1 Calibration"),
        (289., 202., "Note"),
        (80., 232., "Do not apply a reference during power up."),
        (55., 288., "1.1 Test conditions"),
        (55., 319., "Use the configuration listed below."),
        (55., 389., "1.2 Procedure"),
        (55., 421., "Start with the low range."),
        (55., 623., "1.2.1 Correction factors"),
        (55., 654., "Read back the complete register."),
    ];
    p.case.order.push("D7".into());
    for &(_, _, s) in &lines {
        p.case.order.push(s.into());
    }
    for (x, y, s) in lines.into_iter().rev() {
        let head = s.starts_with('1');
        p.text(
            if head { "B" } else { "H" },
            if head { 12. } else { 10. },
            x,
            y,
            s,
        )
    }
    p.case.no_figures = true;
}

pub(super) fn wide(p: &mut Plate, r: &mut Rng) {
    p.blank(true);
    let h = r.range(16., 20.);
    for y in [48., 565.] {
        p.line(25., y, 766., y);
    }
    // A small vector page ornament. Both separators are page-wide but
    // neither forms a frame.
    for i in 0..5 {
        let x = 45. + 8. * i as f32;
        p.line(x, 22., x + 7., 38.);
    }
    p.text("B", 13., 48., 86., "Packing and shipping codes");
    let mut grid = vec![strings(&[
        "Entry",
        "State",
        "Footprint",
        "Carrier",
        "Unit",
        "Lot",
        "Marking",
    ])];
    let x = |i| 46. + 100. * i as f32;
    for i in 0..18 {
        grid.push(vec![
            format!("M{}", 20 + i),
            "Active".into(),
            format!("S{}", r.int(8)),
            "Roll".into(),
            "pcs".into(),
            format!("{:03}", r.int(999)),
            format!("X{}", r.int(13)),
        ]);
    }
    for (i, row) in grid.iter().enumerate() {
        let y = 111. + i as f32 * h;
        p.line(x(0), y, x(7), y);
        for (j, t) in row.iter().enumerate() {
            p.text(
                if i == 0 { "B" } else { p.font },
                p.size,
                x(j) + 6.,
                y + h * 0.74,
                t,
            );
        }
    }
    let b = 111. + grid.len() as f32 * h;
    p.line(x(0), b, x(7), b);
    for i in 0..=7 {
        p.line(x(i), 111., x(i), b);
    }
    p.case.tables.push(Table::grid(&grid));
    p.case.no_figures = true;
}
