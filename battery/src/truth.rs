//! The scorer never inspects input text or vector paths to infer an answer.
//! Coordinates are PDF points from the top left of the displayed page.
use serde::{Deserialize, Serialize};

pub type Rect = [f32; 4];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Case {
    pub file: String,
    pub page: usize,
    pub category: String,
    pub tables: Vec<Table>,
    pub figures: Vec<Figure>,
    pub order: Vec<String>,
    pub separate: Vec<String>,
    pub must: Vec<String>,
    pub forbid: Vec<String>,
    pub no_figures: bool,
    pub no_tables: bool,
    pub no_text_layer: bool,
    /// Closed vocabulary and complete inventories only for generated inputs.
    pub vocabulary: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Table {
    /// A point inside the intended table. Without an anchor, use ordinal.
    pub at: Option<[f32; 2]>,
    pub cols: usize,
    pub rows: Option<usize>,
    /// Physical expanded row (0 is header), column, header path, value.
    pub cells: Vec<(usize, usize, String, String)>,
    /// First and last bit inclusive followed by field name.
    pub fields: Vec<(u16, u16, String)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Figure {
    pub rect: Rect,
    /// True when a complete montage or separate panels are both acceptable.
    pub panel: bool,
    pub labels: Vec<String>,
    /// Kind followed by complete ordered arguments. No bag-of-words credit.
    pub links: Vec<Vec<String>>,
    /// Dimension name and x coordinates of its two measured edges.
    pub spans: Vec<(String, f32, f32)>,
    /// Legend key and at least two locations on its painted curve.
    pub traces: Vec<(String, Vec<[f32; 2]>)>,
}

impl Table {
    pub fn grid(grid: &[Vec<String>]) -> Self {
        let mut t = Self {
            cols: grid[0].len(),
            rows: Some(grid.len()),
            ..Default::default()
        };
        for (i, row) in grid.iter().enumerate() {
            assert_eq!(row.len(), t.cols);
            for (j, v) in row.iter().enumerate() {
                t.cells.push((i, j, grid[0][j].clone(), v.clone()));
            }
        }
        t
    }
}

impl Case {
    pub fn validate(&self) {
        assert!(!self.file.is_empty() && !self.category.is_empty() && self.page > 0);
        assert!(
            !self.tables.is_empty()
                || !self.figures.is_empty()
                || self.no_figures
                || self.no_tables
                || !self.must.is_empty()
                || !self.forbid.is_empty()
                || self.order.len() >= 2
                || self.separate.len() >= 2
                || self.no_text_layer
        );
        assert!(!self.no_figures || self.figures.is_empty());
        assert!(!self.no_tables || self.tables.is_empty());
        for t in &self.tables {
            assert!(t.cols >= 2 && !t.cells.is_empty());
            for (r, c, _, _) in &t.cells {
                assert!(*c < t.cols && t.rows.is_none_or(|n| *r < n));
            }
        }
        for f in &self.figures {
            let [l, t, r, b] = f.rect;
            assert!(l < r && t < b);
            for (label, points) in &f.traces {
                assert!(f.labels.contains(label) && points.len() >= 2);
                assert!(
                    points
                        .iter()
                        .all(|&[x, y]| (l..=r).contains(&x) && (t..=b).contains(&y))
                )
            }
            assert!(
                f.links
                    .iter()
                    .all(|link| link.len() >= 3 && link.iter().all(|s| !s.is_empty()))
            );
        }
    }
}
