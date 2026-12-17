//! Docling's conversion confidence report (ConversionResult.confidence): per-page
//! parse, layout, table and OCR scores with their mean and low grades, and the
//! document aggregate, serialized as ConfidenceReport.model_dump_json() does.

use super::numpy;
use super::types::PageScores;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::OnceLock;

/// PagePreprocessingModel.rate_text_quality for one cell's text.
pub fn rate_text_quality(text: &str) -> f64 {
    static RES: OnceLock<[Regex; 5]> = OnceLock::new();
    let [glyph, slash_g, frag, slash_number, py_word] = RES.get_or_init(|| {
        [
            Regex::new(r"GLYPH<[0-9A-Fa-f]+>").unwrap(),
            Regex::new(r"(?:/G\d+){2,}").unwrap(),
            Regex::new(r"\b[A-Za-z](?:/[a-z]{1,3}\.[a-z]{1,3}){2,}\b").unwrap(),
            // re.match: anchored at the start only.
            Regex::new(r"^(?:/\w+\s*){2,}").unwrap(),
            Regex::new(r"^[\p{L}\p{N}]$").unwrap(),
        ]
    });
    // Python's \w (str.isalnum or _) and \s (str.isspace) differ from the regex
    // crate's outside ASCII and on U+001C..U+001F. The two patterns that use them
    // run on a copy where each character stands in for its Python class.
    let mut buf = [0u8; 4];
    let py: String = text
        .chars()
        .map(|c| match c {
            '\u{1C}'..='\u{1F}' => ' ',
            c if c.is_ascii() => c,
            c if py_word.is_match(c.encode_utf8(&mut buf)) => '\u{B5}',
            c if c.is_whitespace() => ' ',
            _ => '\u{2603}',
        })
        .collect();
    if text.contains('\u{FFFD}') || glyph.is_match(text) || slash_g.is_match(text) || slash_number.is_match(&py) {
        return 0.0;
    }
    let mut penalty = 0.0;
    let frags = frag.find_iter(&py).count();
    if frags >= 3 {
        penalty += 0.1 * frags as f64;
    }
    (1.0 - penalty).max(0.0)
}

/// The page parse_score: the 10% quantile of the cells' text quality (NaN without cells).
pub fn parse_score<'a>(texts: impl Iterator<Item = &'a str>) -> f64 {
    let scores: Vec<f64> = texts.map(rate_text_quality).collect();
    numpy::nanquantile(&scores, 0.10)
}

fn grade(score: f64) -> &'static str {
    if score < 0.5 {
        "poor"
    } else if score < 0.8 {
        "fair"
    } else if score < 0.9 {
        "good"
    } else if score >= 0.9 {
        "excellent"
    } else {
        "unspecified"
    }
}

fn num(x: f64) -> Value {
    if x.is_nan() { Value::Null } else { json!(x) }
}

fn four(s: &PageScores) -> [f64; 4] {
    [s.ocr_score, s.table_score, s.layout_score, s.parse_score]
}

fn page_mean(s: &PageScores) -> f64 {
    numpy::nanmean(&four(s))
}

fn page_low(s: &PageScores) -> f64 {
    numpy::nanquantile(&four(s), 0.05)
}

fn scores_json(s: &PageScores, mean: f64, low: f64) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("parse_score".into(), num(s.parse_score));
    m.insert("layout_score".into(), num(s.layout_score));
    m.insert("table_score".into(), num(s.table_score));
    m.insert("ocr_score".into(), num(s.ocr_score));
    m.insert("mean_grade".into(), json!(grade(mean)));
    m.insert("low_grade".into(), json!(grade(low)));
    m.insert("mean_score".into(), num(mean));
    m.insert("low_score".into(), num(low));
    m
}

/// The document's ConfidenceReport, from the per-page scores in page order. The
/// document scores are those StandardPdfPipeline._assemble_document sets: mean layout,
/// table and OCR scores and the 10% quantile of the parse scores; mean_score and
/// low_score average the pages' own.
pub fn report(pages: &[(usize, PageScores)]) -> Value {
    let col = |f: fn(&PageScores) -> f64| pages.iter().map(|(_, s)| f(s)).collect::<Vec<f64>>();
    let doc = PageScores {
        layout_score: numpy::nanmean(&col(|s| s.layout_score)),
        parse_score: numpy::nanquantile(&col(|s| s.parse_score), 0.1),
        table_score: numpy::nanmean(&col(|s| s.table_score)),
        ocr_score: numpy::nanmean(&col(|s| s.ocr_score)),
    };
    let mean = numpy::nanmean(&pages.iter().map(|(_, s)| page_mean(s)).collect::<Vec<_>>());
    let low = numpy::nanmean(&pages.iter().map(|(_, s)| page_low(s)).collect::<Vec<_>>());
    let mut per_page = Map::new();
    for (no, s) in pages {
        per_page.insert(no.to_string(), Value::Object(scores_json(s, page_mean(s), page_low(s))));
    }
    let mut out = scores_json(&doc, mean, low);
    out.insert("pages".into(), Value::Object(per_page));
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_quality_matches_docling_rules() {
        assert_eq!(rate_text_quality("Supply voltage"), 1.0);
        assert_eq!(rate_text_quality("bad \u{FFFD} glyph"), 0.0);
        assert_eq!(rate_text_quality("GLYPH<0041>"), 0.0);
        assert_eq!(rate_text_quality("/G12/G13"), 0.0);
        assert_eq!(rate_text_quality("/abc /def tail"), 0.0);
        assert_eq!(rate_text_quality("tail /abc /def"), 1.0);
        assert_eq!(rate_text_quality("/x\u{B2}\u{1F}/y"), 0.0);
        assert_eq!(rate_text_quality("a/bc.de/fg.hi b/bc.de/fg.hi c/bc.de/fg.hi"), 1.0 - 0.1 * 3.0);
    }

    #[test]
    fn grades_and_report_shape() {
        let s = PageScores { parse_score: 1.0, layout_score: 0.8, ..Default::default() };
        let r = report(&[(1, s)]);
        assert_eq!(r["pages"]["1"]["mean_score"], json!(0.9));
        assert_eq!(r["mean_grade"], json!("excellent"));
        assert_eq!(r["table_score"], Value::Null);
    }
}
