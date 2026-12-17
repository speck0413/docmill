//! docmill's one approved deviation from Docling: a raised or lowered run printed
//! against its neighbours is joined to them instead of being spaced, so the bus name
//! printed I²C reads "I2C" where Docling writes "I 2 C", and a subscript such as
//! t_LOW reads "tLOW". A raised run joins only between letters, so footnote marks
//! ("features¹") and powers ("2⁵") keep Docling's spacing. `--pdf-spacing docling`
//! turns the rule off.

use super::geom::{BBox, TextCell};
use super::parse::Page;

/// Horizontal gap, in points, below which two runs touch (the PDFs measured have
/// at most 0.13 pt between I, the raised 2 and C).
const TOUCH: f64 = 0.5;

#[derive(Clone, Copy, PartialEq)]
enum Shift {
    Same,
    Raised,
    Lowered,
}

/// How `b` sits against `a` (top-left boxes): smaller and shifted up or down.
fn shift(a: &BBox, b: &BBox) -> Shift {
    let (ha, hb) = (a.height(), b.height());
    if ha <= 0.0 || hb > 0.85 * ha {
        return Shift::Same;
    }
    let (ca, cb) = ((a.t + a.b) / 2.0, (b.t + b.b) / 2.0);
    if cb < ca - 0.15 * ha {
        Shift::Raised
    } else if cb > ca + 0.15 * ha {
        Shift::Lowered
    } else {
        Shift::Same
    }
}

fn touch(a: &BBox, b: &BBox) -> bool {
    (b.l - a.r).abs() <= TOUCH
}

fn last_char(s: &str) -> Option<char> {
    s.chars().next_back()
}

fn first_char(s: &str) -> Option<char> {
    s.chars().next()
}

fn alnum(c: Option<char>) -> bool {
    c.is_some_and(char::is_alphanumeric)
}

fn alpha(c: Option<char>) -> bool {
    c.is_some_and(char::is_alphabetic)
}

/// For runs in reading order, whether run i joins run i + 1 without a space.
pub fn joins(runs: &[(&str, BBox)]) -> Vec<bool> {
    let n = runs.len();
    let mut out = vec![false; n.saturating_sub(1)];
    for i in 0..n.saturating_sub(1) {
        let ((ta, a), (tb, b)) = (&runs[i], &runs[i + 1]);
        if !touch(a, b) || !alnum(last_char(ta)) || !alnum(first_char(tb)) {
            continue;
        }
        // A subscript joins the run it hangs from, and a run that follows it closely.
        if shift(a, b) == Shift::Lowered || shift(b, a) == Shift::Lowered {
            out[i] = true;
        }
        // A raised run joins only between letters it touches on both sides (I²C).
        if shift(a, b) == Shift::Raised
            && alpha(last_char(ta))
            && i + 2 < n
            && touch(b, &runs[i + 2].1)
            && alpha(first_char(runs[i + 2].0))
            && shift(&runs[i + 2].1, b) == Shift::Raised
            && tb.chars().all(char::is_alphanumeric)
        {
            out[i] = true;
            out[i + 1] = true;
        }
    }
    out
}

/// Join with a space, or with nothing where [`joins`] says so.
pub fn join_text(runs: &[(&str, BBox)]) -> String {
    let j = joins(runs);
    let mut s = String::new();
    for (i, (t, _)) in runs.iter().enumerate() {
        if i > 0 && !j[i - 1] {
            s.push(' ');
        }
        s.push_str(t);
    }
    s
}

/// Rewrite each text line whose words, spaced, make up its text (docling-parse's
/// line builder), so its raised and lowered runs are joined.
pub fn join_lines(page: &mut Page) {
    let words: Vec<(BBox, &TextCell)> = page.words.iter().map(|w| (w.rect.to_bounding_box(), w)).collect();
    let mut used = vec![false; words.len()];
    for line in &mut page.lines {
        let lb = line.rect.to_bounding_box();
        let mut runs: Vec<(&str, BBox)> = Vec::new();
        let mut taken = Vec::new();
        for (k, (wb, w)) in words.iter().enumerate() {
            let (cx, cy) = ((wb.l + wb.r) / 2.0, (wb.t + wb.b) / 2.0);
            if !used[k] && cx >= lb.l && cx <= lb.r && cy >= lb.t && cy <= lb.b {
                runs.push((w.text.as_str(), *wb));
                taken.push(k);
            }
        }
        if runs.len() < 2 || runs.iter().map(|r| r.0).collect::<Vec<_>>().join(" ") != line.text {
            continue;
        }
        for k in taken {
            used[k] = true;
        }
        let joined = join_text(&runs);
        if joined != line.text {
            line.text = joined;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(l: f64, t: f64, r: f64, bottom: f64) -> BBox {
        BBox::tl(l, t, r, bottom)
    }

    #[test]
    fn bus_name_joins() {
        // TMP102 page 1: "and", "I", the raised "2", "C", "interface" (top-left boxes).
        let runs = [
            ("and", b(215.36, 267.23, 232.04, 278.39)),
            ("I", b(234.82, 267.23, 237.6, 278.39)),
            ("2", b(237.6, 266.16, 241.77, 274.53)),
            ("C", b(241.77, 267.23, 248.99, 278.39)),
            ("interface", b(251.77, 267.23, 290.12, 278.39)),
        ];
        assert_eq!(join_text(&runs), "and I2C interface");
    }

    #[test]
    fn footnote_marks_and_powers_keep_spaces() {
        let foot = [("features", b(100.0, 10.0, 140.0, 21.0)), ("1", b(140.0, 9.0, 144.0, 17.0))];
        assert_eq!(join_text(&foot), "features 1");
        let power = [
            ("2", b(100.0, 10.0, 106.0, 21.0)),
            ("5", b(106.0, 9.0, 110.0, 17.0)),
            ("x", b(110.0, 10.0, 116.0, 21.0)),
        ];
        assert_eq!(join_text(&power), "2 5 x");
    }

    #[test]
    fn subscript_joins() {
        let runs = [("t", b(100.0, 10.0, 104.0, 21.0)), ("LOW", b(104.1, 15.0, 118.0, 23.0)), ("is", b(121.0, 10.0, 128.0, 21.0))];
        assert_eq!(join_text(&runs), "tLOW is");
    }
}
