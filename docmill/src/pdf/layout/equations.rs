//! A displayed equation can be painted one symbol at a time with
//! all subscripts before the bases. Resolve each side of the bar first.
use super::*;

pub(in crate::pdf) fn equation_fractions(cells: &mut [Cell], rules: &[[f32; 4]]) {
    for i in 0..cells.len() {
        if cells[i].text != "=" {
            continue;
        }
        let [_, a, x, b] = cells[i].bbox;
        let em = cells[i].size;
        let Some(&[l, t, r, _]) = rules.iter().find(|&&[l, t, r, z]| {
            (t - z).abs() < 0.5
                && ((a + b) * 0.5 - t).abs() < em * 0.15
                && (0.0..em).contains(&(l - x))
                && (em..em * 18.).contains(&(r - l))
        }) else {
            continue;
        };
        let inside = |c: &Cell| {
            c.bbox[0] >= l - 0.5
                && c.bbox[2] <= r + 0.5
                && (c.bbox[1] + c.bbox[3] - t * 2.).abs() < em * 2.7
                && !c.text.trim().is_empty()
        };
        let terms = lines(cells.iter().filter(|c| inside(c)).map(Part::from).collect());
        let [num, den] = terms.as_slice() else {
            continue;
        };
        let (num, den) = (flatten(num), flatten(den));
        if num.bottom > t + 0.5
            || den.top < t - 0.5
            || (num.x + num.end - l - r).abs() > em * 0.6
            || (den.x + den.end - l - r).abs() > em * 0.6
            || (num.end - num.x).max(den.end - den.x) < (r - l) * 0.8
        {
            continue;
        }
        let group = |s: String| {
            if s.contains([' ', '+', '−', '-']) {
                format!("({s})")
            } else {
                s
            }
        };
        for c in cells.iter_mut().filter(|c| inside(c)) {
            c.text.clear();
        }
        let mut formula = format!("= {}/{}", group(num.t), group(den.t));
        // A right-aligned equation number may share the denominator's
        // baseline. Bring it back to the formula before ordering columns.
        let mut end = r;
        let mut right = cells.iter_mut().filter(|c| {
            c.bbox[0] > r
                && c.bbox[1] < den.bottom
                && c.bbox[3] > num.top
                && !c.text.trim().is_empty()
        });
        if let Some(tag) = right.next()
            && right.next().is_none()
            && tag.bbox[0] - r > 8. * em
            && captions::note(&tag.text)
            && tag.text.ends_with(')')
            && tag.text.len() <= 7
        {
            formula.push(' ');
            formula.push_str(&tag.text);
            end = tag.bbox[2];
            tag.text.clear();
        }
        cells[i].text = formula;
        cells[i].bbox[2] = end;
    }
}
