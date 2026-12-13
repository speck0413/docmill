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
    let mut grid = vec![headers.map(str::to_string).to_vec()];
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
    // A carried header is source text on the preceding page.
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
