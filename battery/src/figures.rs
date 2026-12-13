//! Figure-box benchmark: hand-drawn boxes around every drawing on real
//! datasheet pages, scored with the acceptance rule (IoU >= 0.7 against the
//! box or an alternative, or against every panel of a montage).
use super::truth::Rect;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct FigurePage {
    pub file: String,
    pub page: usize,
    pub split: String,
    pub drawings: Vec<Drawing>,
}

#[derive(Debug, Deserialize)]
pub struct Drawing {
    pub name: String,
    #[serde(rename = "box")]
    pub rect: Rect,
    #[serde(default)]
    pub alt_boxes: Vec<Rect>,
    #[serde(default)]
    pub panels: Vec<Rect>,
    /// The same panels drawn with their titles: a title may be in or out.
    #[serde(default)]
    pub alt_panels: Vec<Rect>,
}

fn area(a: Rect) -> f32 {
    (a[2] - a[0]).max(0.) * (a[3] - a[1]).max(0.)
}
fn overlap(a: Rect, b: Rect) -> f32 {
    (a[2].min(b[2]) - a[0].max(b[0])).max(0.) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.)
}
pub fn iou(a: Rect, b: Rect) -> f32 {
    let i = overlap(a, b);
    let u = area(a) + area(b) - i;
    if u > 0. { i / u } else { 0. }
}

/// Whether some emitted picture matches the drawing, with the best IoU seen.
pub fn matched(pictures: &[Rect], d: &Drawing) -> (bool, f32) {
    let best = pictures
        .iter()
        .flat_map(|p| {
            std::iter::once(d.rect)
                .chain(d.alt_boxes.iter().copied())
                .map(|b| iou(*p, b))
        })
        .fold(0., f32::max);
    if best >= 0.7 || d.panels.is_empty() {
        return (best >= 0.7, best);
    }
    // A picture holding several whole panels counts against their union.
    let mut cover = vec![0f32; d.panels.len()];
    for panels in [&d.panels, &d.alt_panels] {
        if panels.len() != cover.len() {
            continue;
        }
        for &p in pictures {
            let held = (0..panels.len())
                .filter(|&k| overlap(p, panels[k]) >= 0.9 * area(panels[k]))
                .collect::<Vec<_>>();
            if let Some(u) = held.iter().map(|&k| panels[k]).reduce(union) {
                for &k in &held {
                    cover[k] = cover[k].max(iou(p, u));
                }
            }
            for (k, &q) in panels.iter().enumerate() {
                cover[k] = cover[k].max(iou(p, q));
            }
        }
    }
    let worst = cover.iter().copied().fold(1., f32::min);
    if worst >= 0.7 {
        (true, worst)
    } else {
        (false, best)
    }
}
fn union(a: Rect, b: Rect) -> Rect {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// Pictures of at least 5000 square points that sit mostly outside every
/// drawing, panel and alternative box on the page.
pub fn strays(pictures: &[Rect], drawings: &[Drawing]) -> usize {
    let known = drawings
        .iter()
        .flat_map(|d| {
            std::iter::once(d.rect)
                .chain(d.panels.iter().copied())
                .chain(d.alt_boxes.iter().copied())
        })
        .collect::<Vec<_>>();
    pictures
        .iter()
        .filter(|&&p| area(p) >= 5000. && !known.iter().any(|&b| overlap(p, b) >= 0.5 * area(p)))
        .count()
}

#[derive(Debug, Default)]
pub struct Tally {
    pub passed: usize,
    pub drawings: usize,
    pub strays: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn drawing(rect: Rect, panels: Vec<Rect>) -> Drawing {
        Drawing {
            name: String::new(),
            rect,
            alt_boxes: vec![],
            panels,
            alt_panels: vec![],
        }
    }
    #[test]
    fn panels_pass_separately_or_together() {
        let d = drawing(
            [0., 0., 200., 100.],
            vec![[0., 0., 90., 100.], [110., 0., 200., 100.]],
        );
        assert!(matched(&[[0., 0., 90., 100.], [110., 0., 200., 100.]], &d).0);
        assert!(matched(&[[0., 0., 200., 100.]], &d).0);
        assert!(!matched(&[[0., 0., 90., 100.]], &d).0);
        assert_eq!(strays(&[[300., 300., 400., 400.]], &[d]), 1);
    }
    #[test]
    fn inventory_is_large_enough_and_split() {
        let pages = super::super::figure_truth().unwrap();
        assert!(pages.len() >= 60);
        for split in ["train", "validation"] {
            assert!(pages.iter().any(|p| p.split == split));
        }
        assert!(
            pages
                .iter()
                .all(|p| p.split == "train" || p.split == "validation")
        );
    }
}
