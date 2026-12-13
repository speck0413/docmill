//! Page-local graph adapted from Docling reading_order_rb.py. Coordinates
//! here increase downwards. Source order provides the consecutive IDs.
type Rect = [f32; 4];
#[test]
fn branches_rejoin_before_footer() {
    let boxes = [
        [0., 0., 90., 8.],
        [0., 10., 24., 20.],
        [35., 14., 56., 24.],
        [65., 12., 90., 26.],
        [0., 24., 24., 34.],
        [0., 40., 90., 48.],
    ];
    assert_eq!(order(&boxes, 100., 100., &[]), [0, 1, 4, 2, 3, 5]);
}
#[test]
fn displace_caption() {
    let mut matched = vec![None; 4];
    let prefs = vec![vec![1, 2], vec![], vec![], vec![1]];
    assign(0, &prefs, &mut matched);
    assign(3, &prefs, &mut matched);
    assert_eq!(matched, [None, Some(3), Some(0), None]);
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a[0] < b[2] && b[0] < a[2]
}
fn edges(
    rects: &[Rect],
    right: &[Option<usize>],
    width: f32,
    height: f32,
) -> (Vec<Vec<usize>>, Vec<Vec<usize>>) {
    let n = rects.len();
    let mut up = vec![vec![]; n];
    let mut dn = up.clone();
    for (i, &a) in rects.iter().enumerate() {
        for (j, &b) in rects.iter().enumerate() {
            if i == j {
                continue;
            }
            let same = right[i] == Some(j);
            let near = j == i + 1
                && (a[0] - b[0]).abs() < width * 0.01
                && a[1] < b[1]
                && a[3] < b[3]
                && a[3] > b[1]
                && a[3] - b[1] < height * 0.0025;
            let mut src = i;
            if !same && !near {
                if a[3] + 0.001 >= b[1] || !overlaps(a, b) {
                    continue;
                }
                if rects.iter().any(|&m| {
                    a[3] + 0.001 < m[1] && m[3] + 0.001 < b[1] && (overlaps(a, m) || overlaps(b, m))
                }) {
                    continue;
                }
                while let Some(next) = right[src] {
                    src = next;
                }
            }
            if src != j && !dn[src].contains(&j) {
                dn[src].push(j);
                up[j].push(src);
            }
        }
    }
    (up, dn)
}

pub(super) fn order(rects: &[Rect], width: f32, height: f32, rules: &[Rect]) -> Vec<usize> {
    let n = rects.len();
    // Bound graph construction on pathological pages of orphan glyphs.
    if n > 256 {
        return (0..n).collect();
    }
    // A centred notice, a wide diagram and left-aligned subsections
    // can produce disjoint horizontal projections on a one-column page.
    // When the ink occupies successive bands the vertical order is total.
    let mut sorted = (0..n).collect::<Vec<_>>();
    sorted.sort_by(|&i, &j| rects[i][1].total_cmp(&rects[j][1]));
    if sorted.windows(2).all(|w| {
        let (a, b) = (rects[w[0]], rects[w[1]]);
        a[3] <= b[1] + 0.12 * (a[3] - a[1]).min(b[3] - b[1])
    }) {
        return sorted;
    }
    let mut right = vec![None; n];
    let barriers: Vec<_> = rules
        .iter()
        .filter(|[x, y, u, v]| u - x <= 1. && v - y > height * 0.1)
        .collect();
    for (i, p) in rects.windows(2).enumerate() {
        let (a, b) = (p[0], p[1]);
        let top = a[1].max(b[1]);
        let bottom = a[3].min(b[3]);
        let between = |m: &Rect| m[2] > a[2] && m[0] < b[0] && m[1] < bottom && top < m[3];
        if a[2] < b[0]
            && bottom - top > 0.8 * (a[3].max(b[3]) - a[1].min(b[1]))
            && !rects.iter().any(between)
            && !barriers.iter().any(|m| between(m))
        {
            right[i] = Some(i + 1);
        }
    }
    let (up, dn) = edges(rects, &right, width, height);
    let mut expanded = rects.to_vec();
    for (i, &a) in rects.iter().enumerate() {
        let mut b = a;
        for &j in up[i].iter().chain(&dn[i]) {
            if (up[i] == [j] && dn[j] == [i]) || (dn[i] == [j] && up[j] == [i]) {
                b[0] = b[0].min(rects[j][0]);
                b[2] = b[2].max(rects[j][2]);
            }
        }
        let collision = |r: Rect| overlaps(b, r) && b[1] < r[3] && b[3] > r[1];
        if (a[0] - b[0]).max(b[2] - a[2]) <= width * 0.15
            && !rects
                .iter()
                .enumerate()
                .any(|(j, &r)| i != j && collision(r))
            && !barriers.iter().any(|&&r| collision(r))
        {
            expanded[i] = b;
        }
    }
    let (mut up, mut dn) = edges(&expanded, &right, width, height);
    let mut heads = (0..n).filter(|&i| up[i].is_empty()).collect::<Vec<_>>();
    for neighbors in up.iter_mut().chain(&mut dn).chain([&mut heads]) {
        // Docling's pairwise comparison can be non-transitive for overlapping
        // boxes. Insertion order keeps ties stable without assuming a total order.
        for i in 1..neighbors.len() {
            let mut j = i;
            while j > 0 {
                let a = rects[neighbors[j]];
                let b = rects[neighbors[j - 1]];
                if !(if overlaps(a, b) {
                    a[3] < b[3]
                } else {
                    a[0] < b[0]
                }) {
                    break;
                }
                neighbors.swap(j, j - 1);
                j -= 1;
            }
        }
    }
    let mut seen = vec![false; n];
    let mut result = vec![];
    let mut walked = vec![0; n];
    for root in heads.into_iter().chain(0..n) {
        if seen[root] {
            continue;
        }
        let mut stack = vec![root];
        while let Some(mut k) = stack.pop() {
            if seen[k] {
                continue;
            }
            let stamp = result.len() + 1;
            walked[k] = stamp;
            while let Some(&a) = up[k].iter().find(|&&a| !seen[a] && walked[a] != stamp) {
                k = a;
                walked[k] = stamp;
            }
            seen[k] = true;
            result.push(k);
            stack.extend(dn[k].iter().rev().copied());
        }
    }
    result
}

#[cfg(any(test, feature = "full"))]
pub(super) fn assign(id: usize, prefs: &[Vec<usize>], matched: &mut [Option<usize>]) {
    let mut seen = vec![false; matched.len()];
    let mut stack = vec![(id, 0)];
    while let Some((c, k)) = stack.last_mut() {
        let Some(&g) = prefs[*c].get(*k) else {
            stack.pop();
            continue;
        };
        *k += 1;
        if seen[g] {
            continue;
        }
        seen[g] = true;
        if let Some(next) = matched[g] {
            stack.push((next, 0))
        } else {
            for (c, k) in stack {
                matched[prefs[c][k - 1]] = Some(c)
            }
            break;
        }
    }
}
