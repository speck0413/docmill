//! Regression expectations from the page images and native text layer.
//! Use the original books so page numbers, inherited fonts and continuations
//! are real. Only retain the small set of pages used by each suite.
use docmill::{DoclingDocument, ImageMode};
use serde_json::Value;
use std::{path::Path, sync::OnceLock};

struct Book {
    graph: DoclingDocument,
    markdown: String,
}

fn load(path: &str, pages: &[usize]) -> Option<Book> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../REFERENCE/corpus/docs");
    if !root.exists() {
        return None;
    }
    let mut doc = docmill::convert(root.join(path)).unwrap();
    doc.pages.retain(|p| pages.contains(&p.number.unwrap()));
    let graph = doc.model(ImageMode::Placeholder);
    let markdown = graph.anchored(ImageMode::Placeholder);
    Some(Book { graph, markdown })
}

macro_rules! book {
    ($name:ident, $path:literal, $pages:expr) => {
        fn $name() -> Option<&'static Book> {
            static BOOK: OnceLock<Option<Book>> = OnceLock::new();
            BOOK.get_or_init(|| load($path, $pages)).as_ref()
        }
    };
}
book!(
    ads,
    "ti/ads1115/vA/ads1115.pdf",
    &[1, 6, 7, 12, 21, 22, 23, 24, 25, 27, 29, 31, 39, 42, 45]
);
book!(
    tmp,
    "ti/tmp102/vA/tmp102.pdf",
    &[1, 3, 5, 7, 13, 14, 16, 17]
);
book!(
    tps,
    "ti/tps22916/vD/tps22916.pdf",
    &[1, 3, 8, 15, 17, 20, 22, 24, 27]
);
book!(
    rp20,
    "rpi/rp2040/v1/rp2040-datasheet.pdf",
    &[14, 232, 435, 436, 567]
);
book!(
    rp23,
    "rpi/rp2350/v1/rp2350-datasheet.pdf",
    &[16, 17, 19, 22, 542, 823, 902]
);

impl Book {
    fn page(&self, n: usize) -> &str {
        self.markdown
            .split_once(&format!("<!-- page: {n} -->"))
            .unwrap()
            .1
            .split("<!-- page:")
            .next()
            .unwrap()
    }
    fn items(&self, n: usize, key: &str) -> Vec<&Value> {
        self.graph.0[key]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["prov"][0]["page_no"] == n)
            .collect()
    }
    fn child(&self, r: &Value) -> &Value {
        self.graph
            .0
            .pointer(&r["$ref"].as_str().unwrap()[1..])
            .unwrap()
    }
    fn caption(&self, item: &Value) -> &str {
        let Some(r) = item["captions"].get(0) else {
            return "";
        };
        self.child(r)["text"].as_str().unwrap()
    }
    fn labels(&self, n: usize, prefix: &str) -> Vec<&str> {
        let pics = self.items(n, "pictures");
        let pic = pics
            .iter()
            .find(|p| self.caption(p).starts_with(prefix))
            .unwrap_or_else(|| {
                panic!(
                    "missing {prefix} on page {n}: {:?}",
                    pics.iter().map(|p| self.caption(p)).collect::<Vec<_>>()
                )
            });
        self.picture_text(pic)
    }
    fn picture_text(&self, pic: &Value) -> Vec<&str> {
        pic["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| self.child(r))
            .filter(|v| v["label"] == "text")
            .map(|v| {
                assert_eq!(v["parent"]["$ref"], pic["self_ref"]);
                let p = &v["prov"][0];
                assert_eq!(p["page_no"], pic["prov"][0]["page_no"]);
                let b = &p["bbox"];
                assert!(
                    b["l"].as_f64() < b["r"].as_f64() && b["b"].as_f64() < b["t"].as_f64(),
                    "{b}"
                );
                let t = v["text"].as_str().unwrap();
                assert_eq!(p["charspan"][1], t.chars().count());
                t
            })
            .collect()
    }
    fn table(&self, n: usize, ordinal: usize) -> Vec<Vec<&str>> {
        let data = &self.items(n, "tables")[ordinal]["data"];
        let mut result = vec![
            vec![""; data["num_cols"].as_u64().unwrap() as usize];
            data["num_rows"].as_u64().unwrap() as usize
        ];
        for cell in data["table_cells"].as_array().unwrap() {
            let at = |k: &str| cell[k].as_u64().unwrap() as usize;
            for r in &mut result[at("start_row_offset_idx")..at("end_row_offset_idx")] {
                r[at("start_col_offset_idx")..at("end_col_offset_idx")]
                    .fill(cell["text"].as_str().unwrap());
            }
        }
        result
    }
}

#[test]
fn timing_symbols_and_maxima() {
    let Some(d) = ads() else { return };
    let labels = d.labels(6, "Figure 5-1. I2C Interface Timing");
    for name in [
        "SDA", "SCL", "tLOW", "tR", "tF", "tHIGH", "tSUSTA", "tSUSTO", "tSUDAT", "tHDDAT", "tBUF",
    ] {
        assert!(labels.contains(&name), "{name}: {labels:?}");
    }
    assert_eq!(labels.iter().filter(|s| **s == "tHDSTA").count(), 2);
    assert!(!d.page(6).contains("## 2C"));
    assert!(
        d.page(6)
            .split_once("<!-- image -->")
            .unwrap()
            .1
            .contains("tLOW")
    );
    let timing = d.table(6, 1);
    for (row, name) in timing.iter().rev().zip(["tR", "tF"]) {
        assert_eq!(row[0], name);
        assert_eq!(row[2..], ["", "300", "", "160", "ns"]);
    }
    assert!(d.page(6).contains("–40°C"));
}

#[test]
fn address_bits_in_wire_order_and_no_running_header() {
    let Some(d) = tmp() else { return };
    let first = d.labels(13, "Figure 6-1.");
    for name in ["t(LOW)", "t(HDSTA)", "t(SUSTO)", "tFC", "tRD", "tFD"] {
        assert!(first.contains(&name), "{first:?}");
    }
    assert!(
        !first
            .iter()
            .any(|s| s.contains("ti.com") || s.contains("REVISED"))
    );
    let bits = d.labels(13, "Figure 6-2.");
    assert!(bits.contains(&"SCL (Continued)") && bits.contains(&"SDA (Continued)"));
    let row = bits
        .iter()
        .map(|s| s.trim_end_matches("(1)"))
        .collect::<Vec<_>>();
    assert!(
        row.windows(8)
            .any(|w| w == ["1", "0", "0", "1", "0", "A1", "A0", "R/W"]),
        "{row:?}"
    );
    assert_eq!(
        bits.windows(8)
            .filter(|w| *w == ["D7", "D6", "D5", "D4", "D3", "D2", "D1", "D0"])
            .count(),
        2
    );
}

#[test]
fn waveform_bits_and_inline_code_stay_with_the_right_figure() {
    let (Some(a), Some(b)) = (rp20(), rp23()) else {
        return;
    };
    for (d, page, start) in [(a, 435, 74), (a, 436, 78), (b, 902, 82)] {
        for id in start..start + 4 {
            let key = format!("Figure {id}.");
            let labels = d.labels(page, &key);
            assert!(
                labels
                    .windows(7)
                    .any(|w| w == ["A6", "A5", "A4", "A3", "A2", "A1", "A0"]),
                "{key}: {labels:?}"
            );
            assert!(
                labels
                    .windows(8)
                    .any(|w| w == ["D7", "D6", "D5", "D4", "D3", "D2", "D1", "D0"])
            );
            assert!(labels.contains(&"FIFO_EMPTY"));
            if matches!(id, 76 | 77 | 79 | 81 | 83 | 84) {
                assert!(labels.contains(&"SR"), "{key}");
            }
            let next = d
                .page(page)
                .split_once(&key)
                .unwrap()
                .1
                .split_once("<!-- image -->")
                .unwrap()
                .0;
            assert!(!next.contains("illustrate"), "{key}{next}");
            if matches!(id,76..=78|80|83..=85) {
                assert!(next.contains("IC\\_DATA\\_CMD"), "{key}{next}");
            }
        }
    }
    assert!(
        a.labels(435, "Figure 74.")
            .contains(&"STOP bit enabled triggers STOP condition on bus")
    );
    assert!(a.labels(567, "Figure 157.").contains(&"ssi_oe_n[N:0]"));
}

#[test]
fn per_device_diagrams_and_multiline_register_names() {
    let (Some(d), Some(t)) = (ads(), tmp()) else {
        return;
    };
    for (i, part) in [(1, "ADS1115"), (2, "ADS1114"), (3, "ADS1113")] {
        let labels = d.labels(12, &format!("Figure 7-{i}."));
        assert!(labels.contains(&"16-Bit ΔΣ ADC"), "{labels:?}");
        assert!(
            labels.contains(&part)
                && labels.contains(&"GND")
                && labels.iter().any(|l| l.contains("I2C")),
            "{labels:?}"
        );
    }
    let labels = t.labels(16, "Figure 6-6.").join(" ");
    for s in ["Temperature Register", "TLOW Register", "THIGH Register"] {
        assert!(labels.contains(s), "{labels}");
    }
}

#[test]
fn schematics_are_separate_from_feature_lists_and_footnotes() {
    let (Some(a), Some(t), Some(p)) = (ads(), tmp(), tps()) else {
        return;
    };
    for d in [a, t, p] {
        let m = d.page(1);
        assert!(m.find("2 Applications").unwrap() < m.find("3 Description").unwrap());
        let labels = d
            .items(1, "pictures")
            .into_iter()
            .flat_map(|pic| d.picture_text(pic))
            .collect::<Vec<_>>();
        assert!(
            !labels
                .iter()
                .any(|s| s.contains("more information") || s.contains("for details"))
        );
        assert!(
            d.items(1, "tables")
                .iter()
                .all(|t| !d.caption(t).is_empty())
        );
        if std::ptr::eq(d, a) {
            assert_eq!(labels.iter().filter(|l| **l == "VDD").count(), 3);
            assert_eq!(labels.iter().filter(|l| **l == "ALERT/RDY").count(), 2);
            assert!(m.contains("See the Device Comparison Table for details."));
            assert_eq!(labels.iter().filter(|s| s.contains("I2C")).count(), 3);
            let mut panels = labels.split_inclusive(|l| *l == "GND");
            for (i, part) in ["ADS1113", "ADS1114", "ADS1115"].into_iter().enumerate() {
                let panel = panels.next().unwrap();
                assert!(panel.contains(&part), "{panel:?}");
                assert!(panel.contains(&"16-Bit ΔΣ ADC"), "{panel:?}");
                assert_eq!(
                    panel.iter().filter(|s| s.starts_with("AIN")).count(),
                    if i == 2 { 4 } else { 2 }
                );
                assert_eq!(panel.contains(&"PGA"), i >= 1);
                assert_eq!(panel.contains(&"MUX"), i == 2);
            }
        } else if std::ptr::eq(d, t) {
            assert!(labels.iter().any(|s| s.contains("5kΩ")));
            assert!(labels.iter().any(|s| s.contains("ΔΣ")));
            assert!(labels.iter().any(|s| s.contains("Temperature")));
            assert_eq!(
                d.items(1, "pictures")
                    .iter()
                    .filter(|pic| d.picture_text(pic).contains(&"SCL"))
                    .count(),
                2
            );
        } else {
            for s in ["CIN", "CL", "RL", "VIN", "VOUT"] {
                assert!(labels.contains(&s), "{labels:?}");
            }
            assert!(
                m.contains("ON ≥ VIH (ION)") && m.contains("(IRCB)") && m.contains("(IIN,RCB)")
            );
        }
    }
}

#[test]
fn last_packaging_rows_and_dimension_legends() {
    let (Some(a), Some(p)) = (ads(), tps()) else {
        return;
    };
    let order = a.table(42, 0);
    assert_eq!(order.len(), 30);
    assert_eq!(order[29][0], "ADS1115IDGSR.A");
    assert_eq!(order[29][9], "BOGI");
    assert_eq!(p.table(27, 0).len(), 21);
    for (d, n, rows) in [(a, 45, 16), (p, 22, 11)] {
        let grid = d.table(n, 0);
        assert_eq!(grid.len(), rows);
        assert_eq!(grid[0].len(), 13);
        let pics = d.items(n, "pictures");
        let legend = pics
            .iter()
            .map(|pic| d.picture_text(pic))
            .find(|v| v.iter().any(|s| s.contains("component width")))
            .expect("missing tape figure");
        for (key, desc) in [
            ("A0", "component width"),
            ("B0", "component length"),
            ("K0", "component thickness"),
            ("W", "Overall width"),
            ("P1", "Pitch"),
        ] {
            assert!(
                legend
                    .iter()
                    .any(|s| s.starts_with(key) && s.contains(desc)),
                "{key}: {legend:?}"
            );
        }
        assert!(pics.iter().any(|pic| {
            d.picture_text(pic)
                .windows(4)
                .any(|w| w == ["Q1", "Q2", "Q1", "Q2"])
        }));
    }
}

#[test]
fn drawing_is_not_a_grid() {
    let Some(p) = tps() else { return };
    assert!(p.items(24, "tables").is_empty());
    let labels = p
        .items(24, "pictures")
        .into_iter()
        .flat_map(|pic| p.picture_text(pic))
        .collect::<Vec<_>>();
    assert!(labels.contains(&"BALL A1 CORNER"));
    assert_eq!(labels.iter().filter(|l| **l == "0.4 TYP").count(), 2);
    for dim in ["D:", "E:"] {
        assert!(
            labels
                .iter()
                .any(|l| l.starts_with(dim) && l.contains("0.81") && l.contains("0.75"))
        );
    }
    assert_eq!(p.page(24).matches("01/2017").count(), 1);
}

#[test]
fn local_dividers_and_register_spans() {
    let Some(d) = tmp() else { return };
    let grid = d.table(5, 0);
    let pins = grid
        .iter()
        .filter(|row| row[0] == "VOL")
        .map(|row| row.join(" "))
        .collect::<Vec<_>>();
    assert_eq!(pins.len(), 4);
    for (i, row) in pins.iter().enumerate() {
        assert_eq!(row.contains("SDA"), i < 2, "{row}");
        assert_eq!(row.contains("ALERT"), i >= 2, "{row}");
    }
    assert!(
        grid.iter()
            .any(|r| r[0] == "ISD" && r.ends_with(&["0.15", "0.35", "µA"]))
    );
    assert_eq!(d.table(16, 0)[1][6..], ["Register Bits", "Register Bits"]);
    assert_eq!(d.table(17, 1)[2][7], "(1)");
}

#[test]
fn continued_gpio_tables_reuse_real_headers() {
    let (Some(a), Some(b)) = (rp20(), rp23()) else {
        return;
    };
    for (n, first, last) in [(19, "9", "33"), (542, "23", "47")] {
        let table = b.table(n, 0);
        assert_eq!(table[0][0], "GPIO");
        for i in 0..12 {
            assert_eq!(table[0][i + 1], format!("F{i}"));
        }
        assert_eq!(&table[1][..2], [first, ""]);
        assert_eq!(table.last().unwrap()[0], last);
    }
    assert!(a.caption(a.items(14, "tables")[1]).starts_with("Table 2."));
    assert_eq!(a.table(232, 0).len(), 31);
}

#[test]
fn exponents_and_stacked_fractions_are_text() {
    let (Some(d), Some(p)) = (rp23(), tps()) else {
        return;
    };
    let s = d.page(22);
    for token in ["2^5", "2^4", "log2", "RAM/16 kB", "nonvolatile/128 kB"] {
        assert!(s.contains(token), "{token}: {s}");
    }
    let s = d.page(823);
    for token in [
        "divisor of n will",
        "every n,",
        "f/n",
        "n + f/256",
        "n cycles to n + 1",
    ] {
        assert!(s.contains(token), "{token}: {s}");
    }
    let labels = d.labels(823, "Figure 56.");
    assert!(labels.contains(&"2") && labels.contains(&".5"));
    assert!(
        p.page(17)
            .contains("tFALL = – (RDIS) × CL × ln (V10% / V90%)")
    );
}

#[test]
fn diagram_keys_retain_their_associations_and_exclude_running_logos() {
    let (Some(t), Some(a), Some(d)) = (tmp(), ads(), rp23()) else {
        return;
    };
    for key in ["Simplified Schematic", "Block Diagram"] {
        let labels = t.labels(1, key);
        for (k, name) in ["SCL", "GND", "ALERT", "ADD0", "V+", "SDA"]
            .iter()
            .enumerate()
        {
            let n = (k + 1).to_string();
            assert!(
                labels.windows(2).any(|w| w == [n.as_str(), *name]),
                "{labels:?}"
            );
        }
    }
    for (key, name) in [
        ("Supply Voltage", "1.4V to 3.6V"),
        ("Supply Bypass Capacitor", "0.01µF"),
        ("Pullup Resistors", "5kΩ"),
    ] {
        assert!(
            t.labels(1, "Simplified Schematic")
                .windows(2)
                .any(|w| w == [key, name])
        );
    }
    let labels = d.labels(22, "Figure 4.");
    for (key, name) in [
        ("RP", "Raspberry Pi"),
        ("2", "Number of cores"),
        ("3", "Type of core"),
        ("5", "floor(log2(RAM"),
        ("0", "floor(log2(nonvolatile"),
    ] {
        assert!(
            labels
                .windows(2)
                .any(|w| w[0] == key && w[1].starts_with(name)),
            "{labels:?}"
        );
    }
    for (doc, n) in [(a, 6), (a, 12), (t, 16)] {
        assert!(!doc.page(n).contains("www.ti.com"), "running header on {n}");
    }
    assert!(!d.page(22).trim_end().ends_with("Introduction"));
}

#[test]
fn distinguish_small_sections_addendum_titles_and_notes() {
    let (Some(t), Some(p), Some(a)) = (tmp(), tps(), ads()) else {
        return;
    };
    assert!(t.page(16).contains("## 6.4.5.2 Interrupt Mode"));
    for id in 1..=3 {
        assert!(t.page(17).contains(&format!("## 6.5.3.{id} ")));
    }
    assert!(!p.page(17).contains("## Where"));
    assert!(p.page(1).contains("0.5-mm height"));
    let outline = p.page(24);
    assert!(outline.contains("YFP0004") && !outline.contains("YFP0004 DSBGA"));
    for (doc, page, date) in [(a, 42, "14-Oct-2025"), (p, 27, "9-Nov-2025")] {
        let md = doc.page(page);
        assert!(md.contains("## PACKAGE OPTION ADDENDUM"));
        assert!(md.contains(date));
    }
    let md = a.page(45);
    let reels = a.table(45, 0);
    assert_eq!(
        reels.iter().filter(|row| row.last() == Some(&"Q3")).count(),
        1
    );
    assert_eq!(
        reels
            .iter()
            .find(|row| row[0] == "ADS1115IDYNR")
            .unwrap()
            .last(),
        Some(&"Q3")
    );
    assert!(
        md.find("PACKAGE MATERIALS INFORMATION").unwrap()
            < md.find("TAPE AND REEL INFORMATION").unwrap()
    );
    assert!(md.contains("*All dimensions are nominal") && !md.contains("## *All dimensions"));
}

// Extra pages beyond the 25-page audit. Every separately numbered plot
// should own its scales and legend, even across mixed-font rotated runs.
#[test]
fn paired_charts_own_their_axes() {
    let Some(d) = ads() else { return };
    for (book, page, chapter, first) in [
        (d, 7, 5, 2),
        (tmp().unwrap(), 7, 5, 1),
        (tps().unwrap(), 8, 6, 1),
    ] {
        for n in first..first + 6 {
            let labels = book.labels(page, &format!("Figure {chapter}-{n}."));
            assert!(
                labels.len() >= 10 && !labels.iter().any(|s| s.contains("Figure ")),
                "{labels:?}"
            );
        }
    }
    let values = d.labels(7, "Figure 5-2.");
    assert!(values.contains(&"VDD = 5 V") && !values.contains(&"Supply Voltage (V)"));
    assert!(d.labels(7, "Figure 5-4.").contains(&"Offset Error (µV)"));
    assert!(d.labels(7, "Figure 5-5.").contains(&"Offset Voltage (µV)"));
    let d = tmp().unwrap();
    let first = d.labels(7, "Figure 5-1.");
    assert!(
        first.contains(&"IQ (µA)") && first.contains(&"Temperature (°C)"),
        "{first:?}"
    );
    assert!(d.labels(7, "Figure 5-2.").contains(&"ISD (nA)"));
    assert!(d.page(7).contains("Current vs Temperature"));
    assert!(d.page(7).contains("Bus Frequency (Temperature"));
    let values = tps().unwrap().labels(8, "Figure 6-1.");
    assert!(values.contains(&"RON (mΩ)"), "{values:?}");
    let temps = tps().unwrap().labels(8, "Figure 6-2.");
    assert!(temps.contains(&"−40°C"), "{temps:?}");
}

#[test]
fn plot_below_a_centered_table_preserves_both() {
    let Some(d) = ads() else { return };
    let tables = d.items(23, "tables");
    assert_eq!(tables.len(), 1);
    assert!(d.caption(tables[0]).starts_with("Table 7-3."));
    let data = d.table(23, 0);
    assert_eq!(data[1][1], "7FFFh");
    assert_eq!(data.last().unwrap()[1], "8000h");
    let labels = d.labels(23, "Figure 7-12.");
    assert!(
        !labels
            .iter()
            .any(|s| s.starts_with("Table") || s.contains("Excludes"))
    );
    assert!(labels.contains(&"Input Voltage VIN"));
    assert_eq!(
        labels
            .iter()
            .filter(|s| s.contains("(2^15 - 1)/2^15"))
            .count(),
        2,
        "{labels:?}"
    );
}

#[test]
fn a_note_between_the_plot_and_its_title_is_a_footnote() {
    let Some(d) = ads() else { return };
    for (book, page, id) in [
        (d, 21, "7-9"),
        (d, 22, "7-10"),
        (d, 22, "7-11"),
        (d, 29, "9-2"),
        (d, 31, "9-4"),
        (tmp().unwrap(), 14, "6-3"),
        (tmp().unwrap(), 14, "6-4"),
    ] {
        let key = format!("Figure {id}.");
        let labels = book.labels(page, &key);
        assert!(
            !labels
                .iter()
                .any(|s| s.starts_with("NOTE:") || s.contains("The values of")),
            "{id}: {labels:?}"
        );
        assert!(
            labels.contains(&"SCL") && labels.contains(&"SDA"),
            "{id}: {labels:?}"
        );
        let pics = book.items(page, "pictures");
        let pic = pics
            .iter()
            .find(|p| book.caption(p).starts_with(&key))
            .unwrap();
        assert!(!pic["footnotes"].as_array().unwrap().is_empty(), "{key}");
        assert!(book.items(page, "tables").is_empty(), "{key}");
    }
    let bits = d.labels(21, "Figure 7-9.");
    for n in 0..16 {
        assert!(bits.contains(&format!("D{n}").as_str()), "{bits:?}");
    }
    assert_eq!(
        bits.iter().filter(|s| **s == "A1(1)").count(),
        2,
        "{bits:?}"
    );
    assert!(!bits.iter().any(|s| s.contains('¼')));
    let packages = d.labels(31, "Figure 9-4.");
    for pin in ["ADDR", "ALERT/RDY", "AIN0", "AIN1", "AIN2", "AIN3"] {
        assert_eq!(
            packages.iter().filter(|v| **v == pin).count(),
            4,
            "{pin}: {packages:?}"
        );
    }
    for id in ["11-2", "11-3"] {
        // No native labels are present in these two package drawings.
        let labels = d.labels(39, &format!("Figure {id}."));
        assert!(labels.is_empty(), "{labels:?}");
    }
}

#[test]
fn bit_grids_do_not_take_the_paragraph_above_them() {
    let Some(d) = ads() else { return };
    for (page, id, index) in [
        (24, 1, 0),
        (24, 2, 2),
        (25, 3, 0),
        (25, 4, 1),
        (25, 5, 2),
        (27, 6, 0),
    ] {
        let prefix = format!("Figure 8-{id}.");
        let table = d.items(page, "tables")[index];
        assert!(
            d.caption(table).starts_with(&prefix),
            "{prefix} {:?}",
            d.caption(table)
        );
        let n = d
            .items(page, "texts")
            .iter()
            .filter(|v| v["label"] == "caption" && v["text"].as_str().unwrap().starts_with(&prefix))
            .count();
        assert_eq!(n, 1, "{prefix}");
    }
    assert!(d.page(25).contains("## 8.1.3 "));
    let conf = d.table(25, 2);
    assert_eq!(conf[1][1..4], ["MUX[2:0]"; 3]);
    assert_eq!(conf[1][4..7], ["PGA[2:0]"; 3]);
    assert_eq!(conf[2][4..7], ["R/W-010b"; 3]);
    assert_eq!(conf[4][..3], ["DR[2:0]"; 3]);
    assert_eq!(conf[5][..3], ["R/W-100b"; 3]);
}

#[test]
fn reflected_bitmap_units_keep_their_values() {
    let Some(d) = ads() else { return };
    let inputs = d.labels(29, "Figure 9-2.");
    assert!(inputs.iter().any(|s| s.contains("0.1 µF")), "{inputs:?}");
    let pullups = d.labels(31, "Figure 9-4.");
    assert!(
        pullups.iter().any(|s| s.contains("1-kΩ to 10-kΩ")),
        "{pullups:?}"
    );
}

#[test]
fn chip_outlines_and_external_annotations_are_figure_text() {
    let Some(d) = tmp() else { return };
    let pinout = d.labels(3, "Figure 4-1.");
    assert!(
        pinout.contains(&"CBZ") && pinout.contains(&"ADD0"),
        "{pinout:?}"
    );
    let d = tps().unwrap();
    let layout = d.labels(20, "Figure 11-1.");
    for text in [
        "A1",
        "A2",
        "B1",
        "B2",
        "VIN",
        "VOUT",
        "To GPIO control",
        "VIN Bypass Capacitor",
        "VOUT Bypass Capacitor",
        "VIA to Power Ground Plane",
    ] {
        assert!(layout.contains(&text), "{text}: {layout:?}");
    }
    assert!(
        d.page(20).contains("PD(MAX) = (TJ(MAX) − TA)/RθJA (5)"),
        "{}",
        d.page(20)
    );
}

#[test]
fn edge_labels_cannot_steal_an_adjacent_caption() {
    let Some(d) = tps() else { return };
    let laser = d.labels(3, "Figure 5-1.");
    let bump = d.labels(3, "Figure 5-2.");
    assert!(laser.ends_with(&["2", "1"]), "{laser:?}");
    assert!(bump.ends_with(&["1", "2"]), "{bump:?}");
    let circuit = d.labels(15, "Figure 7-1.");
    let waveform = d.labels(15, "Figure 7-2.");
    assert!(
        circuit.contains(&"CIN") && !circuit.contains(&"tON"),
        "{circuit:?}"
    );
    assert!(
        waveform.contains(&"tON") && waveform.contains(&"tOFF"),
        "{waveform:?}"
    );
}

#[test]
fn four_sided_pinouts_pair_even_the_rotated_labels() {
    let Some(book) = rp23() else { return };
    for (page, title, n, samples) in [
        (
            16,
            "Figure 2.",
            60,
            [
                (2, "GPIO0"),
                (16, "GPIO12"),
                (21, "XIN"),
                (44, "ADC_AVDD"),
                (53, "USB_OTP_VDD"),
                (60, "QSPI_SS"),
            ],
        ),
        (
            17,
            "Figure 3.",
            80,
            [
                (1, "GPIO4"),
                (21, "GPIO21"),
                (40, "GPIO32"),
                (59, "ADC_AVDD"),
                (61, "VREG_AVDD"),
                (80, "GPIO3"),
            ],
        ),
    ] {
        let labels = book.labels(page, title);
        let mut pins = std::collections::BTreeMap::new();
        for pair in labels.windows(2) {
            if let Ok(pin) = pair[0].parse::<usize>() {
                assert!(pair[1].starts_with(char::is_alphabetic), "{page}: {pair:?}");
                assert!(pins.insert(pin, pair[1]).is_none());
            }
        }
        assert_eq!(pins.len(), n);
        for (pin, name) in samples {
            assert_eq!(pins[&pin], name);
        }
    }
}
