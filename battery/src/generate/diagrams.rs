use super::*;
fn arrow(p: &mut Plate, l: f32, y: f32, u: f32, both: bool) {
    p.line(l, y, u, y);
    for d in [-3., 3.] {
        p.line(u - 6., y + d, u, y);
        if both {
            p.line(l + 6., y + d, l, y);
        }
    }
}
fn caption(p: &mut Plate, kind: &str, y: f32, enabled: bool) {
    if enabled {
        p.text(
            "B",
            11.,
            206.,
            y,
            &format!("Figure {}. {kind}", p.case.page),
        );
    }
}
// The fixture uses the standard Type 1 fonts. Derive the printed
// label bounds from their advances, independently of the extractor.
fn advance(font: &str, s: &str) -> f32 {
    s.chars()
        .map(|ch| match (font, ch) {
            ("M", _) => 600,
            ("T", 'I') => 333,
            ("T", 'T' | 'L') => 611,
            ("T", 'R' | 'B' | 'E') => 667,
            ("T", 'S') => 556,
            ("T", 'C') => 667,
            ("T", '0'..='9') => 500,
            ("T", _) => 722,
            (_, 'I') => 278,
            (_, 'O' | 'Q' | 'G') => 778,
            (_, 'D' | 'C' | 'N' | 'R') => 722,
            (_, 'T') => 611,
            (_, 'L' | '0'..='9') => 556,
            _ => 667,
        } as f32)
        .sum::<f32>()
        / 1000.
}
pub(super) fn pins(p: &mut Plate, r: &mut Rng, qfn: bool) {
    let mut f = Figure {
        rect: [190., 251., 417., 472.],
        ..Figure::default()
    };
    let n = 4 + r.int(4);
    let sides = if qfn { 4 } else { 2 };
    let turn = r.int(2);
    let mut names = strings(&[
        "GND", "IN", "VSS", "SCL", "IRQ", "OUT", "D0", "CLK", "VDD", "SDA", "RESET", "TX", "RX",
        "BOOT",
    ]);
    for i in names.len()..n * sides {
        names.push(format!("IO{i}"))
    }
    for i in 0..names.len() {
        let j = r.int(names.len());
        names.swap(i, j)
    }
    let gap = r.range(6., 25.);
    let offset = r.range(-2., 2.);
    let size = p.size;
    p.rect(195., 251., 217., 221.);
    p.raw("237 293 m 246 293 246 305 237 305 c 228 305 228 293 237 293 c S");
    for s in 0..sides {
        for i in 0..n {
            let id = (s * n + i + 1).to_string();
            let name = &names[s * n + i];
            let k = if qfn { s } else { s * 2 };
            // Leave the corners clear. Two-digit pin numbers on adjacent
            // sides must not overprint each other at the largest type size.
            let center = (i + 1) as f32 / (n + 1) as f32;
            let width = size * advance(p.font, name);
            if k.is_multiple_of(2) {
                let y = 251. + 221. * if k == 0 { center } else { 1. - center };
                let x = if k == 0 { 195. } else { 412. };
                let spot = if k == 0 { x + 5. } else { x - size * 1.5 };
                let nx = if k == 0 { x - gap - width } else { x + gap };
                p.rect(if k == 0 { x - 5. } else { x }, y - 4., 5., 8.);
                p.label(spot, y + 3., &id);
                p.label(nx, y + 3. + offset, name);
                f.rect[0] = f.rect[0].min(nx);
                f.rect[2] = f.rect[2].max(nx + width);
            } else {
                let x = 195. + 217. * if k == 1 { center } else { 1. - center };
                let y = if k == 1 { 472. } else { 251. };
                p.rect(x - 4., if k == 1 { y } else { y - 5. }, 8., 5.);
                let ny = if k == 1 { y + gap + width } else { y - gap };
                p.label(
                    x - size * 0.27 * id.len() as f32,
                    if k == 1 { y - 4. } else { y + size + 3. },
                    &id,
                );
                p.print(p.font, size, x + size * 0.32 + offset, ny, name, true);
                f.rect[1] = f.rect[1].min(ny - width);
                f.rect[3] = f.rect[3].max(ny);
            }
            f.labels.extend([id.clone(), name.clone()]);
            f.links.push(vec!["pin".into(), id, name.clone()]);
        }
    }
    p.figure(f);
    caption(p, "Top view", 561., turn == 0);
}

pub(super) fn blocks(p: &mut Plate, r: &mut Rng) {
    let mut f = Figure {
        rect: [72., 201., 544., 448.],
        ..Figure::default()
    };
    let mut block = strings(&["Mux", "Buffer", "Latch", "Counter", "Divider", "Filter"]);
    let mut names = strings(&["READY", "TICK", "SYNC", "GATE"]);
    for i in 0..6 {
        block.swap(i, r.int(6))
    }
    for i in 0..4 {
        names.swap(i, r.int(4))
    }
    let width = r.range(76., 108.);
    for row in 0..2 {
        let y = 200. + row as f32 * 175.;
        for j in 0..3 {
            let x = 72. + j as f32 * (472. - width) / 2.;
            let i = 3 * row + j;
            p.rect(x, y, width, 74.);
            p.label(x + 12., y + 39., &block[i]);
            if j == 2 {
                continue;
            }
            let l = x + width;
            let u = x + (472. - width) / 2.;
            let a = &names[row * 2 + j];
            let ay = y + r.range(28., 47.);
            if row == 0 {
                arrow(p, l, ay, u, false);
            } else {
                p.line(l, ay, u, ay);
                p.line(l + 6., ay - 3., l, ay);
                p.line(l + 6., ay + 3., l, ay);
            }
            let target = if row == 0 { i + 1 } else { i };
            p.label(
                (l + u) * 0.5 - a.len() as f32 * p.size * 0.27,
                ay - r.range(3., 12.),
                a,
            );
            f.links
                .push(vec!["signal".into(), a.clone(), block[target].clone()]);
        }
    }
    f.labels = block;
    f.labels.extend(names);
    p.figure(f);
    caption(p, "Signal flow", 481., r.int(2) == 0);
}

pub(super) fn timing(p: &mut Plate, r: &mut Rng) {
    let mut f = Figure {
        rect: [45., 190., 560., 433.],
        ..Figure::default()
    };
    let mut names = strings(&["CLK", "DATA", "EN"]);
    names.swap(0, r.int(3));
    let edges: Vec<_> = (0..4)
        .map(|i| 134. + i as f32 * 109. + r.range(-10., 10.))
        .collect();
    for i in 0..3 {
        let y = 227. + i as f32 * 97.;
        p.label(48., y - 9., &names[i]);
        p.raw(&format!(
            "96 {y} m {} {y} l {} {} l {} {} l {} {y} l 560 {y} l S",
            edges[i],
            edges[i],
            y - 31.,
            edges[i + 1],
            y - 31.,
            edges[i + 1]
        ));
    }
    for j in 0..2 {
        let y = 260. + j as f32 * 97.;
        let (l, u) = (edges[j], edges[j + 1]);
        p.raw("[3 2] 0 d");
        p.line(l, y - 32., l, y + 10.);
        p.line(u, y - 10., u, y + 34.);
        p.raw("[] 0 d");
        arrow(p, l, y, u, true);
        let t = format!("t{}", r.int(8) + j * 10 + 1);
        p.label((l + u) * 0.5 - 7., y - 6., &t);
        f.labels.push(t.clone());
        f.spans.push((t.clone(), l, u));
        f.links.push(vec![
            "timing".into(),
            t,
            names[j].clone(),
            names[j + 1].clone(),
        ]);
    }
    f.labels.extend(names);
    p.figure(f);
    caption(p, "Serial interface", 459., r.int(2) == 0);
}

pub(super) fn plot(p: &mut Plate, r: &mut Rng) {
    let mut f = Figure {
        rect: [68., 157., 549., 534.],
        ..Figure::default()
    };
    let mut series = strings(&["Cold", "Warm"]);
    series.swap(0, r.int(2));
    p.line(126., 158., 126., 490.);
    p.line(126., 490., 516., 490.);
    for i in 0..6 {
        let x = 126. + i as f32 * 78.;
        let y = 490. - i as f32 * 62.;
        p.line(x, 490., x, 495.);
        p.line(120., y, 126., y);
        p.label(x - 3., 508., &i.to_string());
        p.label(97., y + 4., &(i * 20).to_string());
    }
    let (x, y) = if r.int(2) == 0 {
        (["Time", "(ms)"], ["Power", "(W)"])
    } else {
        (["Bias", "(V)"], ["Gain", "(dB)"])
    };
    p.label(269., 531., x[0]);
    p.label(308., 531., x[1]);
    p.print(p.font, p.size, 79., 358., y[0], true);
    p.print(p.font, p.size, 79., 315., y[1], true);
    for axis in [x, y] {
        f.links.push(strings(&["axis", axis[0], axis[1]]));
        f.labels.extend(strings(&axis));
    }
    let bend = r.range(210., 280.);
    for (i, name) in series.into_iter().enumerate() {
        let y = 183. + i as f32 * 25.;
        let tag = format!("K{}", r.int(9) + 10 * i);
        let y2 = 246. + (1 - i) as f32 * 100. + r.range(-10., 10.);
        let style = if i == 0 {
            "0.8 0.15 0.1 RG 1.4 w"
        } else {
            "0.1 0.25 0.7 RG 1.4 w [4 2] 0 d"
        };
        p.raw(&format!(
            "q {style} 155 {y} m 194 {y} l S 126 {} m {bend} {} 350 {y2} 510 {y2} c S Q",
            y2 + 110.,
            y2 + 80.
        ));
        p.label(205., y + 3., &name);
        p.label(518., y2 + 3., &tag);
        let samples = [0.08_f32, 0.37, 0.78, 0.96]
            .into_iter()
            .map(|t| {
                let s = 1. - t;
                [
                    126. * s * s * s
                        + 3. * bend * s * s * t
                        + 3. * 350. * s * t * t
                        + 510. * t * t * t,
                    y2 + 110. * s * s * s + 240. * s * s * t,
                ]
            })
            .collect();
        f.traces.push((name.clone(), samples));
        f.links
            .push(vec!["series".into(), name.clone(), tag.clone()]);
        f.labels.extend([name, tag]);
    }
    p.figure(f);
    caption(p, "Measured response", 562., r.int(2) == 0);
}

pub(super) fn schematic(p: &mut Plate, r: &mut Rng) {
    let mut f = Figure {
        rect: [70., 201., 541., 444.],
        ..Figure::default()
    };
    p.line(68., 201., 545., 201.);
    p.line(68., 443., 545., 443.);
    for i in 0..4 {
        let x = 93. + i as f32 * 123.;
        let unit = if i % 2 == 0 { "kΩ" } else { "µF" };
        let designator = format!(
            "{}{}",
            if i % 2 == 0 { "R" } else { "C" },
            i * 10 + r.int(9) + 1
        );
        let value = format!("{}.{} {unit}", r.int(9) + 1, r.int(10));
        p.line(x, 201., x, 298.);
        if i % 2 == 0 {
            p.raw(&format!(
                "{x} 298 m {} 305 l {} 315 l {} 325 l {} 335 l {x} 345 l S",
                x - 5.,
                x + 5.,
                x - 5.,
                x + 5.
            ));
        } else {
            p.line(x, 298., x, 318.);
            p.line(x - 11., 318., x + 11., 318.);
            p.line(x - 11., 324., x + 11., 324.);
            p.line(x, 324., x, 345.);
        }
        p.line(x, 345., x, 443.);
        p.label(x + 17., 313., &designator);
        p.label(x + 17. + r.range(-3., 3.), 313. + r.range(12., 22.), &value);
        f.links
            .push(vec!["component".into(), designator.clone(), value.clone()]);
        f.labels.extend([designator, value]);
    }
    p.figure(f);
    caption(p, "Bias network", 478., r.int(2) == 0);
}

pub(super) fn montage(p: &mut Plate, r: &mut Rng) {
    let n = 3 + r.int(2);
    for i in 0..n {
        for j in 0..2 {
            let l = 78. + j as f32 * 244.;
            let t = 100. + i as f32 * 154.;
            p.rect(l, t, 188., 109.);
            for k in 0..5 {
                let x = l + 31. * (k + 1) as f32;
                p.line(x, t, x, t + 109.);
            }
            p.raw(&format!(
                "{} {} m {} {} {} {} {} {} c S",
                l,
                t + 87.,
                l + 48.,
                t + 96.,
                l + 83.,
                t + 10.,
                l + 188.,
                t + 14.
            ));
            let label = format!("Trace {}", i * 2 + j + 1);
            p.label(l + 60., t + 124., &label);
            p.figure(Figure {
                rect: [l, t, l + 188., t + 124.],
                panel: true,
                labels: vec![label],
                ..Figure::default()
            });
        }
    }
}
pub(super) fn composite(p: &mut Plate, r: &mut Rng) {
    p.text("B", 17., 50., 119., "Outline and marking");
    p.raw("q 39 0 0 30 489 83 cm /Tile Do Q");
    for (x, y) in [(90, 184), (210, 184), (90, 264), (210, 264)] {
        p.raw(&format!("q 120 0 0 80 {x} {y} cm /Tile Do Q"));
    }
    for i in 0..8 {
        let x = 377. + i as f32 * 17.;
        p.rect(x, 365., 8., 56.);
        p.rect(x, 546., 8., 56.);
    }
    p.rect(358., 420., 169., 126.);
    p.line(358., 565., 358., 651.);
    p.line(527., 565., 527., 651.);
    arrow(p, 358., 640., 527., true);
    let dim = format!("{}.{} mm", r.int(4) + 1, r.int(10));
    p.label(421., 634., &dim);
    p.figure(Figure {
        rect: [90., 184., 330., 344.],
        ..Figure::default()
    });
    p.figure(Figure {
        rect: [358., 365., 527., 651.],
        spans: vec![(dim.clone(), 358., 527.)],
        labels: vec![dim],
        ..Figure::default()
    });
}

// A mechanical drawing fills the landscape sheet. Its only image object
// is a small logo in the bottom right title block.
pub(super) fn landscape(p: &mut Plate, r: &mut Rng) {
    p.blank(true);
    p.rect(20., 19., 752., 574.);
    p.rect(33., 30., 726., 552.);
    p.rect(435., 501., 324., 81.);
    p.line(435., 541., 759., 541.);
    p.line(563., 501., 563., 582.);
    p.raw("q 83 0 0 27 450 508 cm /Tile Do Q");
    p.text("B", 14., 585., 529., "Dimensioned outline");
    p.label(450., 564., "All units mm");
    let mut labels = strings(&["Dimensioned outline", "All units mm"]);
    let mut spans = vec![];
    for (i, y) in [120., 335.].into_iter().enumerate() {
        let l = r.range(102., 135.);
        let u = l + r.range(280., 350.);
        let ht = 95. + 41. * (1 - i) as f32;
        p.rect(l, y, u - l, ht);
        for side in [l, u - 30.] {
            for k in 0..8 {
                let t = y + (k as f32 + 0.2) * ht / 8.;
                p.rect(side, t, 30., ht / 13.);
                p.line(side + 4., t + 1., side + 24., t + ht / 13.);
            }
        }
        p.line(l, y - 54., l, y);
        p.line(u, y - 54., u, y);
        arrow(p, l, y - 39., u, true);
        let span = format!("{}.{} ± 0.1", 45 + r.int(34), r.int(9));
        p.label(l + 100., y - 46., &span);
        spans.push((span.clone(), l, u));
        labels.push(span);
        p.rect(588., y, 122., ht);
        for k in 0..6 {
            p.rect(591. + (k as f32) * 19., y + 12., 16., ht - 26.);
        }
    }
    p.figure(Figure {
        rect: [20., 19., 772., 593.],
        labels,
        spans,
        ..Default::default()
    });
    p.case.no_tables = true;
}

pub(super) fn outlines(p: &mut Plate, r: &mut Rng) {
    p.blank(false);
    p.word(&format!("Page {} has no text layer", p.case.page));
    // No glyphs or pixels at all, only line art, circles and hatch marks.
    // Two views need to survive regardless of whether grouped or split.
    for x in [61., 332.] {
        let y = r.range(120., 157.);
        p.rect(x, y, 202., 173.);
        for i in 0..9 {
            for j in 0..7 {
                let a = x + 20. + i as f32 * 20.;
                let b = y + 23. + j as f32 * 21.;
                p.raw(&format!(
                    "q 1 0 0 1 {a} {b} cm 5 0 m 5 -6 -5 -6 -5 0 c -5 6 5 6 5 0 c h S Q"
                ));
                for k in 0..3 {
                    p.line(a - 2. + k as f32, b - 3., a + k as f32, b + 3.);
                }
            }
        }
        p.figure(Figure {
            rect: [x, y, x + 202., y + 173.],
            panel: true,
            ..Default::default()
        })
    }
    p.case.no_text_layer = true;
    p.case.no_tables = true;
}

// Adjacent or slightly overlapping source rasters form one photo. Keep
// the neighbouring product illustration and shallow waveform independent.
pub(super) fn fragments(p: &mut Plate, r: &mut Rng) {
    let x = r.range(247., 309.);
    p.raw(&format!("q 58 0 0 35 {x} 71 cm /Tile Do Q"));
    p.figure(Figure {
        rect: [x, 71., x + 58., 106.],
        ..Default::default()
    });
    p.text("B", 13., 83., 155., "Package photograph");
    let y = r.range(198., 234.);
    let cut = r.range(250., 350.);
    let offset = r.range(-0.75, 0.2);
    for (l, u) in [(99., cut), (cut + offset, 477.)] {
        p.raw(&format!("q {} 0 0 161 {l} {y} cm /Tile Do Q", u - l));
    }
    p.figure(Figure {
        rect: [99., y, 477., y + 161.],
        ..Default::default()
    });
    p.text("H", 10., 63., 451., "The lower trace shows the idle state.");
    p.text("B", 10., 65., 487., "Figure 3.");
    p.text("H", 10., 65., 502., "Clock at the output");
    for i in 0..2 {
        let t = 523. + i as f32 * 17.;
        for k in 0..10 {
            let a = 65. + 21. * k as f32;
            p.line(a, t, a + 9., t);
            p.line(a + 9., t, a + 9., t + 12.);
            p.line(a + 9., t + 12., a + 21., t + 12.);
            p.line(a + 21., t + 12., a + 21., t);
        }
    }
    p.figure(Figure {
        rect: [65., 523., 275., 552.],
        ..Default::default()
    });
    p.text("H", 10., 62., 603., "Select a drive strength.");
    p.case.must = strings(&["idle state", "drive strength"]);
}

pub(super) fn mixed(p: &mut Plate, r: &mut Rng) {
    p.raw("q 70 0 0 22 470 44 cm /Tile Do Q");
    p.text("B", 11., 194., 95., "Table 1. Change flags");
    p.text("B", 7., 301., 98., "SET");
    let mut grid = vec![strings(&["Bit", "Effect"])];
    for i in 0..3 {
        p.line(55., 100. + i as f32 * 17., 553., 100. + i as f32 * 17.);
        if i == 2 {
            break;
        }
        if i == 1 {
            grid.push(vec![r.int(8).to_string(), "Synchronise".into()]);
        }
        for (x, t) in [64., 173.].into_iter().zip(&grid[i]) {
            p.text(
                if i == 0 { "B" } else { "H" },
                10.,
                x,
                112. + i as f32 * 17.,
                t,
            )
        }
    }
    for x in [55., 163., 553.] {
        p.line(x, 100., x, 134.)
    }
    p.case.tables.push(Table::grid(&grid));
    p.text("B", 12., 55., 156., "3 Interface");
    p.text("B", 10., 286., 179., "Note");
    p.text(
        "H",
        10.,
        81.,
        205.,
        "Check the values in the previous section before applying a signal.",
    );
    p.text("B", 11., 55., 267., "3.1 Design");
    p.text("H", 10., 55., 287., "An example circuit is shown below.");
    p.rect(169., 346., 228., 139.);
    for i in 0..5 {
        let y = 360. + i as f32 * 24.;
        arrow(p, 93., y, 169., false);
        arrow(p, 397., y, 473., false);
    }
    p.label(260., 416., "Logic");
    p.figure(Figure {
        rect: [93., 346., 473., 485.],
        labels: vec!["Logic".into()],
        ..Default::default()
    });
    p.text("B", 11., 244., 517., "Figure 1. Test circuit");
    p.text("B", 11., 55., 571., "3.1.1 Output");
    p.text("H", 10., 55., 593., "Allow at least one cycle per sample.");
    p.case.order = strings(&[
        "Bit",
        "3 Interface",
        "Note",
        "Check the values",
        "3.1 Design",
        "Test circuit",
        "Logic",
        "3.1.1 Output",
        "one cycle",
    ]);
}

pub(super) fn listing(p: &mut Plate, r: &mut Rng) {
    p.text("B", 14., 59., 105., "Numerical examples");
    for i in 0..2 {
        let y = 173. + i as f32 * 240.;
        p.rect(56., y, 480., 43.);
        p.line(56., y + 14., 536., y + 14.);
        p.raw(&format!(
            "q 0.93 g 56 {y} 480 14 re f 56 {} 480 80 re f Q",
            y + 56.
        ));
        p.text("B", 8., 68., y + 11., "Note");
        p.text(
            "H",
            9.,
            68.,
            y + 30.,
            "Read the status flags after the operation completes.",
        );
        p.rect(56., y + 56., 480., 80.);
        p.line(56., y + 70., 536., y + 70.);
        p.text("M", 8., 75., y + 66., "Code");
        for k in 0..5 {
            let instruction = format!("ADD.f r{}, r{}, r{}", k, i, r.int(9));
            p.text("M", 8., 61., y + 82. + 11.5 * k as f32, &instruction);
            p.case.must.push(instruction);
        }
    }
    p.case.no_tables = true;
    p.case.no_figures = true;
}

// Captions and a reference line are inside a ruled box. They describe
// the illustration, but should not be part of the cropped chip.
pub(super) fn framed(p: &mut Plate, r: &mut Rng) {
    p.text("B", 15., 48., 120., "Connections");
    for k in 0..2 {
        let x = 56. + 250. * k as f32;
        let y = 178.;
        p.rect(x, y, 250., 202.);
        let center = x + 125.;
        let t = y + 14.;
        let h = 126.;
        let w = r.range(68., 91.);
        p.rect(center - w * 0.5, t, w, h);
        let mut labels = Vec::new();
        let mut links = Vec::new();
        let mut names = strings(&["CLK", "VDD", "GND", "RX", "TX", "EN"]);
        for i in 0..6 {
            names.swap(i, r.int(6))
        }
        for (i, name) in names.into_iter().enumerate() {
            let left = i < 3;
            let y = t + 21. + (if left { i } else { 5 - i }) as f32 * 42.;
            let n = (i + 1).to_string();
            let side = center + if left { -w * 0.5 } else { w * 0.5 };
            p.rect(if left { side - 14. } else { side }, y - 6., 14., 12.);
            p.label(side + if left { 6. } else { -12. }, y + 3., &n);
            p.label(
                side + if left { -45. } else { 19. },
                y + 3. + r.range(-1.5, 1.5),
                &name,
            );
            labels.extend([n.clone(), name.clone()]);
            links.push(vec!["pin".into(), n, name])
        }
        p.text(
            "H",
            8.,
            x + 7.,
            y + 178.,
            "Dimensions are on the next sheet.",
        );
        p.text(
            "B",
            10.,
            x + 7.,
            y + 195.,
            &format!("Figure {}. Configuration {}", k + 1, k + 1),
        );
        p.figure(Figure {
            rect: [center - w * 0.5 - 45., t, center + w * 0.5 + 40., t + h],
            labels,
            links,
            ..Default::default()
        });
    }
    p.case.must.push("Dimensions are on the next sheet.".into());
    p.case.no_tables = true;
}

pub(super) fn stages(p: &mut Plate, r: &mut Rng) {
    p.text("B", 14., 49., 92., "Input circuit variants");
    for k in 0..3 {
        let x = r.range(99., 155.);
        let y = 130. + k as f32 * 168.;
        p.rect(x + 102., y, 146., 110.);
        let name = if k == 1 {
            p.text("M", 9., x + 153., y + 49., "LOW-PASS");
            p.text("M", 9., x + 158.4, y + 61., "FILTER");
            "LOW-PASS FILTER".to_owned()
        } else {
            let name = format!("Stage {}", k + 1);
            p.text("H", 10., x + 147., y + 53., &name);
            name
        };
        let sig = format!("IN{}", k + 1);
        arrow(p, x, y + 32., x + 102., false);
        p.label(x + 37., y + 24., &sig);
        p.line(x + 248., y + 84., x + 352., y + 84.);
        let value = format!("{} nF", 1 + r.int(50));
        let id = format!("C{}", k + 1);
        p.line(x + 302., y + 84., x + 302., y + 100.);
        for t in [100., 105.] {
            p.line(x + 294., y + t, x + 310., y + t)
        }
        p.line(x + 302., y + 105., x + 302., y + 117.);
        p.label(x + 317., y + 98., &id);
        p.label(x + 317., y + 111., &value);
        p.figure(Figure {
            rect: [x, y, x + 352., y + 117.],
            labels: vec![sig.clone(), name.clone(), id.clone(), value.clone()],
            links: vec![
                vec!["signal".into(), sig, name],
                vec!["component".into(), id, value],
            ],
            ..Default::default()
        });
        let q = format!("Variant {}", k + 1);
        p.text("B", 10., 209., y + 137., &q);
        p.case.separate.push(q);
    }
    p.case.no_tables = true;
}

// Several copies of a device in one circuit. Each has its own pin
// sequence. Terminal names may also sit inside the body of the symbol.
pub(super) fn stacked(p: &mut Plate, r: &mut Rng) {
    let x = r.range(201., 244.);
    for k in 0..3 {
        let t = 130. + k as f32 * 169.;
        let mut f = Figure {
            rect: [x - 22., t - 22., x + 173., t + 145.],
            panel: true,
            ..Default::default()
        };
        p.rect(x, t, 151., 123.);
        let mut pins = strings(&[
            "INT", "EN", "V+", "DATA", "GND", "CLK", "n.c.", "TX", "RX", "SYNC",
        ]);
        for i in 0..10 {
            pins.swap(i, r.int(10))
        }
        let font = p.font;
        let sz = r.range(7., 9.);
        let ns = sz * r.range(0.77, 0.98);
        for (i, name) in pins.into_iter().enumerate() {
            let id = (i + 1).to_string();
            if i == 4 || i == 9 {
                let y = if i == 4 { t + 123. } else { t };
                let d = if i == 4 { 1. } else { -1. };
                p.line(x + 76., y, x + 76., y + 22. * d);
                p.text(
                    font,
                    ns,
                    x + 76. - advance(font, &id) * ns * 0.5,
                    y + 14. * d + 3.,
                    &id,
                );
                p.text(
                    font,
                    sz,
                    x + 76. - advance(font, &name) * sz * 0.5,
                    y - 10. * d + 3.,
                    &name,
                );
            } else {
                let left = i < 4;
                let y = t + 25. + (if left { i } else { 8 - i }) as f32 * 24.;
                let side = if left { x } else { x + 151. };
                p.rect(if left { side - 22. } else { side }, y - 5., 22., 10.);
                let n = side + if left { -14. } else { 9. };
                let a = side
                    + if left {
                        7.
                    } else {
                        -7. - sz * advance(font, &name)
                    };
                p.text(font, ns, n, y + 3., &id);
                p.text(font, sz, a, y + 3. + r.range(-1., 1.), &name);
            }
            f.labels.extend([id.clone(), name.clone()]);
            f.links.push(vec!["pin".into(), id, name]);
        }
        p.figure(f);
    }
}

// Horizontal and stacked component annotations competing on the same
// baseline, with named components and repeated units.
pub(super) fn passives(p: &mut Plate, r: &mut Rng) {
    let mut f = Figure {
        rect: [58., 138., 553., 538.],
        ..Default::default()
    };
    for k in 0..=3 {
        p.line(58., 138. + k as f32 * 133., 553., 138. + k as f32 * 133.);
    }
    for i in 0..12 {
        let x = 78. + (i % 4) as f32 * 120.;
        let y = 204. + (i / 4) as f32 * 133.;
        let kind = (i + r.int(2)) % 3;
        p.line(x, y - 66., x, y - 17.);
        p.line(x, y + 17., x, y + 67.);
        let (prefix, unit) = match kind {
            0 => {
                p.raw(&format!(
                    "{x} {} m {} {} l {} {} l {} {} l {x} {} l S",
                    y - 17.,
                    x - 7.,
                    y - 9.,
                    x + 7.,
                    y - 1.,
                    x - 7.,
                    y + 7.,
                    y + 17.
                ));
                ("R", "Ω")
            }
            1 => {
                for d in [-1., 1.] {
                    p.line(x, y + 17. * d, x, y + 3. * d);
                    p.line(x - 8., y + 3. * d, x + 8., y + 3. * d);
                }
                ("C", "pF")
            }
            _ => {
                for j in 0..4 {
                    let t = y - 17. + 8.5 * j as f32;
                    p.raw(&format!(
                        "{x} {t} m {} {t} {} {} {x} {} c S",
                        x + 10.,
                        x + 10.,
                        t + 8.5,
                        t + 8.5
                    ));
                }
                ("L", "µH")
            }
        };
        let designator = format!(
            "{prefix}{}",
            if i == 0 {
                "OUT".to_owned()
            } else {
                i.to_string()
            }
        );
        let value = format!("{} {unit}", r.int(900) + 10);
        let sz = p.size.min(10.);
        p.text(p.font, sz, x + 16., y, &designator);
        let (dx, dy) = if i % 2 == 0 {
            (
                16. + advance(p.font, &designator) * sz + r.range(8., 19.),
                r.range(-1., 1.),
            )
        } else {
            (16. + r.range(-3., 3.), r.range(12., 23.))
        };
        p.text(p.font, sz, x + dx, y + dy, &value);
        f.links
            .push(vec!["component".into(), designator.clone(), value.clone()]);
        f.labels.extend([designator, value]);
    }
    p.figure(f);
}

pub(super) fn vertical(p: &mut Plate, r: &mut Rng) {
    let mut f = Figure {
        rect: [67., 164., 544., 505.],
        ..Default::default()
    };
    for j in 0..3 {
        let x = 67. + j as f32 * 174.;
        let mid = x + 58.;
        let down = r.int(2) == 0;
        for (k, y) in [164., 420.].into_iter().enumerate() {
            p.rect(x, y, 129., 85.);
            let a = format!("Module {}", 1 + j * 2 + k);
            p.label(x + 36., y + 46., &a);
            f.labels.push(a);
        }
        let signal = format!("BUS{}", j + r.int(8) * 3);
        p.label(mid + r.range(5., 18.), 334., &signal);
        let target = f.labels[f.labels.len() - 2 + usize::from(down)].clone();
        f.links.push(vec!["signal".into(), signal.clone(), target]);
        f.labels.push(signal);
        let (tip, d, src) = if down {
            (420., 1., 249.)
        } else {
            (249., -1., 420.)
        };
        let base = tip - d * r.range(6., 10.);
        p.line(mid, src, mid, base);
        p.raw(&format!(
            "{} {base} m {mid} {tip} l {} {base} l h f",
            mid - 4.,
            mid + 4.
        ));
    }
    p.figure(f);
}

pub(super) fn periods(p: &mut Plate, r: &mut Rng) {
    let mut f = Figure {
        rect: [64., 180., 542., 428.],
        ..Default::default()
    };
    let edges = [118., 246., 371., 542.];
    let gap = r.range(18., 28.);
    for k in 0..2 {
        let y = 180. + k as f32 * 163.;
        for (i, xx) in edges.windows(2).enumerate() {
            let (l, u) = (xx[0], xx[1]);
            let center = (l + u) * 0.5;
            let text = format!("Cycle {}", i + k * 3);
            let dy = y + 22.;
            p.text("H", 9., center - 15., dy + 3., &text);
            for (x, d) in [(l, 1.), (u, -1.)] {
                p.line(x, y, x, y + 36.);
                let base = x + 6. * d;
                p.line(base, dy, center - gap * d, dy);
                p.raw(&format!(
                    "{x} {dy} m {base} {} l {base} {} l h f",
                    dy - 2.5,
                    dy + 2.5
                ));
            }
            f.spans.push((text.clone(), l, u));
            f.labels.push(text);
        }
        let top = y + 49.;
        let b = y + 85.;
        let sig = format!("Q{}", k + r.int(12) * 2);
        p.label(64., y + 72., &sig);
        f.labels.push(sig);
        p.raw(&format!("104 {b} m 118 {b} l 118 {top} l 246 {top} l 246 {b} l 371 {b} l 371 {top} l 542 {top} l S"));
    }
    p.figure(f)
}

// Two traces exchange vertical order. Only the swatch, not position
// in the legend or painting order, determines the answer.
pub(super) fn crossing(p: &mut Plate, r: &mut Rng, color: bool) {
    let mut f = Figure {
        rect: [61., 145., 532., 498.],
        ..Default::default()
    };
    p.rect(120., 146., 412., 304.);
    p.raw("q 0.7 G 0.25 w");
    for i in 0..=6 {
        let x = 120. + i as f32 * 412. / 6.;
        p.line(x, 146., x, 450.);
        p.text("H", 8., x - 2., 464., &i.to_string());
    }
    p.raw("Q");
    let axis = "Output (µV)";
    let xaxis = "Time (s)";
    // Draw adjacent rotated runs in reverse geometric order.
    for (s, y) in [("V)", 311.4), ("µ", 316.8), ("Output (", 360.)] {
        p.print("M", 9., 71., y, s, true);
    }
    p.text("H", 10., 289., 496., xaxis);
    f.labels.extend(strings(&[axis, xaxis]));
    f.links.extend([
        strings(&["axis", "Output", "(µV)"]),
        strings(&["axis", "Time", "(s)"]),
    ]);
    let mut names = strings(&["Trim A", "Trim B", "Trim C"]);
    names.swap(0, r.int(3));
    names.swap(1, r.int(3));
    let gap = r.range(8.7, 12.8);
    let styles = if color {
        ["0 0 0 RG", "0.9 0 0 RG", "0 0 0.95 RG"]
    } else {
        ["0 G", "0 G [3 3] 0 d", "0 G [8 2] 0 d"]
    };
    let mut order = vec![0, 1, 2];
    order.swap(0, r.int(3));
    for &i in &order {
        let y = 161. + gap * i as f32;
        let name = &names[i];
        p.raw(&format!("q {} 1 w 361 {y} m 383 {y} l S Q", styles[i]));
        p.text("H", 8., 389., y + 2.7, name);
        f.labels.push(name.clone());
    }
    for (i, &j) in order.iter().rev().enumerate() {
        let name = names[j].clone();
        let offset = r.range(-9., 9.);
        let mut pts = vec![];
        let mut coords = String::new();
        for k in 0..=8 {
            let x = 120. + 51.5 * k as f32;
            let y = if i == 0 {
                219. + k as f32 * 23.
            } else if i == 1 {
                409. - k as f32 * 24.
            } else {
                300. + (k as f32 - 4.).powi(2) * 3.
            } + offset;
            write!(coords, "{x} {y} {} ", if k == 0 { "m" } else { "l" }).unwrap();
            if [1, 3, 5, 7].contains(&k) {
                pts.push([x, y]);
            }
        }
        p.raw(&format!("q {} 1 w {coords} S Q", styles[j]));
        f.traces.push((name, pts));
    }
    p.figure(f);
}
