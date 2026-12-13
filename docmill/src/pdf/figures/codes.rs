//! Matrix codes, such as QR codes, drawn as vectors.
use super::*;

/// A matrix code drawn as vectors, such as a QR code on a cover page,
/// is a dense square of tiny modules on one pitch, with no text in it.
pub(super) fn codes(c: &Canvas) -> Vec<Rect> {
    // A module's size; a run of dark modules is one long rectangle and a
    // module outline is four short lines.
    let dim = |a: &Rect| {
        let (x, y) = (a[2] - a[0], a[3] - a[1]);
        if x.min(y) >= 0.4 { x.min(y) } else { x.max(y) }
    };
    let tiny = c
        .marks
        .iter()
        .copied()
        .filter(|a| {
            let (x, y) = (a[2] - a[0], a[3] - a[1]);
            x.min(y) <= 6. && x.max(y) >= 0.4 && x.max(y) <= 120.
        })
        .take(20001)
        .collect::<Vec<_>>();
    if tiny.len() < 60 || tiny.len() > 20000 {
        return vec![];
    }
    // Join modules up to one pitch apart: a light module separates
    // dark ones.
    let mut group = (0..tiny.len()).collect::<Vec<_>>();
    fn root(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i {
            g[i] = g[g[i]];
            i = g[i];
        }
        i
    }
    let mut order = (0..tiny.len()).collect::<Vec<_>>();
    order.sort_by(|&a, &b| tiny[a][0].total_cmp(&tiny[b][0]));
    for (k, &i) in order.iter().enumerate() {
        for &j in &order[k + 1..] {
            let gap = 1.1 * dim(&tiny[i]).min(dim(&tiny[j])).min(6.);
            if tiny[j][0] > tiny[i][2] + 7. {
                break;
            }
            if touches(tiny[i], tiny[j], gap) {
                let (a, b) = (root(&mut group, i), root(&mut group, j));
                group[a] = b;
            }
        }
    }
    let mut sets = std::collections::BTreeMap::<usize, Vec<Rect>>::new();
    for (i, &t) in tiny.iter().enumerate() {
        let r = root(&mut group, i);
        sets.entry(r).or_default().push(t);
    }
    let mut out = vec![];
    for items in sets.into_values().filter(|v| v.len() >= 60) {
        let [l, t, r, b] = items.iter().copied().reduce(union).unwrap();
        let (w, h) = (r - l, b - t);
        if !(20.0..=220.).contains(&w) || !(0.75..=1.33).contains(&(w / h)) {
            continue;
        }
        let mut sizes = items.iter().map(&dim).collect::<Vec<_>>();
        sizes.sort_by(f32::total_cmp);
        let pitch = sizes[sizes.len() / 4];
        if !(15.0..=180.).contains(&(w / pitch)) {
            continue;
        }
        let on = |v: f32| ((v / pitch) - (v / pitch).round()).abs() < 0.2;
        let aligned = items
            .iter()
            .filter(|a| on(a[0] - l) && on(a[1] - t))
            .count();
        // Share of module cells with ink: a code is about half dark and
        // every dark run has an edge; dotted grid lines touch few cells.
        let (cols, rows) = ((w / pitch).ceil() as usize, (h / pitch).ceil() as usize);
        let mut seen = vec![false; cols * rows];
        for a in &items {
            let cell = |v: f32, n: usize| ((v / pitch).floor().max(0.) as usize).min(n - 1);
            let (x0, x1) = (cell(a[0] - l + 0.1, cols), cell(a[2] - l - 0.1, cols));
            let (y0, y1) = (cell(a[1] - t + 0.1, rows), cell(a[3] - t - 0.1, rows));
            for y in y0..=y1.max(y0) {
                for x in x0..=x1.max(x0) {
                    seen[y * cols + x] = true;
                }
            }
        }
        let fill = seen.iter().filter(|&&v| v).count() as f32 / seen.len() as f32;
        if aligned * 10 >= items.len() * 9
            && fill >= 0.3
            && !c
                .page
                .cells
                .iter()
                .any(|p| !p.text.trim().is_empty() && inside([l, t, r, b], p.bbox))
        {
            out.push([l, t, r, b]);
        }
    }
    out
}
