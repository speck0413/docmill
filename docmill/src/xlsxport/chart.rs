//! Native charts, as Docling's Excel backend reads them through openpyxl
//! (`_find_chart_in_sheet`, `_chart_to_table_data`, and Docling's
//! `backend/utils/charts.py`).
use super::*;

const MAX_CELLS: usize = 100_000;
const MAX_LEVELS: usize = 16;

const PLOTS: [&str; 16] = [
    "areaChart",
    "area3DChart",
    "lineChart",
    "line3DChart",
    "stockChart",
    "radarChart",
    "scatterChart",
    "pieChart",
    "pie3DChart",
    "doughnutChart",
    "barChart",
    "bar3DChart",
    "ofPieChart",
    "surfaceChart",
    "surface3DChart",
    "bubbleChart",
];

fn label(tag: &str) -> &'static str {
    match tag {
        "barChart" | "bar3DChart" => "bar_chart",
        "lineChart" | "line3DChart" => "line_chart",
        "pieChart" | "pie3DChart" | "doughnutChart" => "pie_chart",
        "scatterChart" => "scatter_chart",
        _ => "other_chart",
    }
}

/// A data source: its `numRef/f`, `strRef/f`, and multi-level cache.
#[derive(Default)]
struct Source {
    num: Option<String>,
    string: Option<String>,
    levels: Option<Vec<Vec<(i64, String)>>>,
    literal: Option<String>,
}
impl Source {
    fn read(n: Option<Node>) -> Option<Source> {
        let n = n?;
        let f = |tag| {
            kid(n, tag)
                .and_then(|r| kid(r, "f"))
                .and_then(lead_text)
                .filter(|s| !s.is_empty())
                .map(String::from)
        };
        let levels = kid(n, "multiLvlStrRef")
            .and_then(|m| kid(m, "multiLvlStrCache"))
            .map(|c| {
                kids(c, "lvl")
                    .map(|l| {
                        kids(l, "pt")
                            .map(|p| {
                                (
                                    att(p, "idx")
                                        .and_then(|i| i.trim().parse().ok())
                                        .unwrap_or(0),
                                    kid(p, "v").and_then(lead_text).unwrap_or("").to_owned(),
                                )
                            })
                            .collect()
                    })
                    .collect()
            });
        Some(Source {
            num: f("numRef"),
            string: f("strRef"),
            levels,
            literal: kid(n, "v").and_then(lead_text).map(String::from),
        })
    }
}

struct Series {
    order: i64,
    tx: Option<Source>,
    cat: Option<Source>,
    val: Option<Source>,
    x: Option<Source>,
    y: Option<Source>,
}
struct Plot {
    tag: String,
    series: Vec<Series>,
    axis_title: Option<String>,
}
struct Chart {
    plots: Vec<Plot>,
    title: Option<String>,
}

/// `_title_text`: a cell-linked title's cache, else the rich text runs.
fn title_text(title: Option<Node>) -> Option<String> {
    let tx = kid(title?, "tx")?;
    let mut runs = vec![];
    if let Some(cache) = kid(tx, "strRef").and_then(|r| kid(r, "strCache")) {
        for p in kids(cache, "pt") {
            if let Some(v) = kid(p, "v").and_then(lead_text).filter(|v| !v.is_empty()) {
                runs.push(v.to_owned())
            }
        }
    } else if let Some(rich) = kid(tx, "rich") {
        for p in kids(rich, "p") {
            for r in kids(p, "r") {
                if let Some(t) = kid(r, "t").and_then(lead_text).filter(|t| !t.is_empty()) {
                    runs.push(t.to_owned())
                }
            }
        }
    }
    let t = runs.concat();
    let t = t.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c));
    (!t.is_empty()).then(|| t.to_owned())
}

/// openpyxl's `read_chart`, or `None` where Docling's per-chart handler gives up.
fn parse(xml: &str) -> Result<Option<Chart>> {
    let doc = parse_xml(xml)?;
    let cs = doc.root_element();
    let Some(chart) = kid(cs, "chart") else {
        return Ok(None);
    };
    let Some(area) = kid(chart, "plotArea") else {
        return Ok(None);
    };
    let mut axes: HashMap<String, (String, Option<String>)> = HashMap::new();
    for a in area.children().filter(|c| c.is_element()) {
        let tag = local(a);
        if matches!(tag, "valAx" | "catAx" | "dateAx" | "serAx") {
            let id = kid(a, "axId")
                .and_then(|i| att(i, "val"))
                .unwrap_or("")
                .to_owned();
            axes.insert(id, (tag.to_owned(), title_text(kid(a, "title"))));
        }
    }
    let mut plots = vec![];
    for p in area.children().filter(|c| c.is_element()) {
        let tag = local(p);
        if !PLOTS.contains(&tag) {
            continue;
        }
        // openpyxl rejects a category or x-value source with no data, and
        // then drops the whole chart.
        let empty_axis = kids(p, "ser")
            .flat_map(|s| kids(s, "cat").chain(kids(s, "xVal")))
            .any(|c| {
                !["numRef", "numLit", "strRef", "strLit", "multiLvlStrRef"]
                    .iter()
                    .any(|k| kid(c, k).is_some())
            });
        if empty_axis {
            return Ok(None);
        }
        let series = kids(p, "ser")
            .map(|s| Series {
                order: kid(s, "order")
                    .and_then(|o| att(o, "val"))
                    .and_then(|o| o.trim().parse().ok())
                    .unwrap_or(0),
                tx: Source::read(kid(s, "tx")),
                cat: Source::read(kid(s, "cat")),
                val: Source::read(kid(s, "val")),
                x: Source::read(kid(s, "xVal")),
                y: Source::read(kid(s, "yVal")),
            })
            .collect();
        let ids: Vec<&str> = kids(p, "axId").filter_map(|a| att(a, "val")).collect();
        let mut axis_title = None;
        if matches!(tag, "scatterChart" | "bubbleChart") {
            let Some(x) = ids.first().and_then(|i| axes.get(*i)) else {
                anyhow::bail!("a scatter chart without its axes")
            };
            axis_title = x.1.clone();
        } else {
            let three_d = tag.contains("3D") || tag == "surfaceChart";
            for id in &ids {
                match axes.get(*id) {
                    None if three_d => {}
                    None => anyhow::bail!("a chart refers to a missing axis"),
                    Some((t, title)) if t == "catAx" || t == "dateAx" => axis_title = title.clone(),
                    _ => {}
                }
            }
        }
        plots.push(Plot {
            tag: tag.to_owned(),
            series,
            axis_title,
        });
    }
    anyhow::ensure!(!plots.is_empty(), "a chart without plots");
    plots[0].series.sort_by_key(|s| s.order);
    Ok(Some(Chart {
        plots,
        title: title_text(kid(chart, "title")),
    }))
}

impl Conv<'_> {
    /// `_chart_range` and `_resolve_reference`.
    fn resolve(&mut self, reference: &str, max_cells: usize) -> Vec<String> {
        let wb = self.wb;
        let (name, range) = match reference.rsplit_once('!') {
            Some((s, r)) => {
                let s = s.trim();
                let s = if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
                    s[1..s.len() - 1].replace("''", "'")
                } else {
                    s.to_owned()
                };
                (s, r)
            }
            None => (
                wb.sheets
                    .get(wb.active)
                    .map_or(String::new(), |s| s.title.clone()),
                reference,
            ),
        };
        let Some(si) = wb.sheet(&name) else {
            return vec![];
        };
        let sheet = &wb.sheets[si];
        if sheet.chartsheet {
            return vec![];
        }
        let Some([min_col, min_row, max_col, max_row]) = range_boundaries(range) else {
            return vec![];
        };
        let min_col = min_col.unwrap_or(1);
        let min_row = min_row.unwrap_or(1);
        let max_col = max_col.unwrap_or_else(|| self.max_column(si));
        let read_rows = (max_cells as i64 / (max_col - min_col + 1).max(1)).max(1);
        let mut max_row = max_row;
        if max_row.is_none_or(|m| m - min_row + 1 > read_rows) {
            let last = match self.chart_rows.get(&name) {
                Some(l) => *l,
                None => {
                    let l = self.max_row(si);
                    self.chart_rows.insert(name.clone(), l);
                    l
                }
            };
            max_row = Some(max_row.map_or(last, |m| m.min(last)));
        }
        let mut max_row = max_row.unwrap();
        if read_rows < max_row - min_row + 1 {
            max_row = min_row + read_rows - 1;
        }
        let mut values = vec![];
        if min_row < 1 || min_col < 1 {
            return values;
        }
        for row in min_row..=max_row {
            for col in min_col..=max_col {
                // `sheet.cell()` creates the cell, which can move `max_row`.
                let e = self.created.entry(si).or_insert((0, 0));
                e.0 = e.0.max(row);
                e.1 = e.1.max(col);
                values.push(
                    sheet
                        .cells
                        .get(&(row, col))
                        .and_then(|c| c.value.as_ref())
                        .map_or(String::new(), pyval::chart_str),
                );
            }
        }
        values
    }
    fn max_row(&self, si: usize) -> i64 {
        let s = &self.wb.sheets[si];
        let made = self.created.get(&si).map_or(0, |c| c.0);
        if s.cells.is_empty() && made == 0 {
            return 1;
        }
        s.cells.keys().map(|k| k.0).max().unwrap_or(0).max(made)
    }
    fn max_column(&self, si: usize) -> i64 {
        let s = &self.wb.sheets[si];
        let made = self.created.get(&si).map_or(0, |c| c.1);
        if s.cells.is_empty() && made == 0 {
            return 1;
        }
        s.cells.keys().map(|k| k.1).max().unwrap_or(0).max(made)
    }

    /// `_chart_to_table_data`.
    fn table(&mut self, chart: &Chart) -> Option<V> {
        let plot_series: Vec<(&Plot, &Series)> = chart
            .plots
            .iter()
            .flat_map(|p| p.series.iter().map(move |s| (p, s)))
            .collect();
        if plot_series.is_empty() {
            return None;
        }
        let column_cells = (MAX_CELLS / (1 + plot_series.len())).max(1);
        let mut levels: Vec<Vec<String>> = vec![];
        let mut categories: Vec<String> = vec![];
        let mut corner = String::new();
        let axis = |p: &Plot| {
            if matches!(
                p.tag.as_str(),
                "pieChart" | "pie3DChart" | "doughnutChart" | "ofPieChart"
            ) {
                String::new()
            } else {
                p.axis_title.clone().unwrap_or_default()
            }
        };
        for (p, s) in &plot_series {
            if let Some(cache) = s.cat.as_ref().and_then(|c| c.levels.as_ref()) {
                levels = category_levels(cache, column_cells);
                corner = axis(p);
                break;
            }
            let cat_ref = s
                .cat
                .as_ref()
                .and_then(|c| c.num.clone().or(c.string.clone()))
                .or_else(|| {
                    s.x.as_ref()
                        .and_then(|c| c.num.clone().or(c.string.clone()))
                });
            if let Some(r) = cat_ref {
                categories = self.resolve(&r, column_cells);
                corner = axis(p);
                break;
            }
        }
        let mut columns: Vec<(String, Vec<String>)> = vec![];
        for (_, s) in &plot_series {
            let value_ref = s
                .val
                .as_ref()
                .and_then(|c| c.num.clone())
                .or_else(|| s.y.as_ref().and_then(|c| c.num.clone()));
            let values = value_ref.map_or(vec![], |r| self.resolve(&r, column_cells));
            let name = match s.tx.as_ref() {
                Some(t) if t.string.is_some() => self
                    .resolve(t.string.as_ref().unwrap(), 1)
                    .into_iter()
                    .next()
                    .unwrap_or_default(),
                Some(t) => t.literal.clone().unwrap_or_default(),
                None => String::new(),
            };
            columns.push((name, values));
        }
        if !levels.is_empty() {
            let n = levels.len();
            let cats = levels
                .into_iter()
                .enumerate()
                .map(|(i, l)| {
                    (
                        if i == 0 {
                            corner.clone()
                        } else {
                            String::new()
                        },
                        l,
                    )
                })
                .collect();
            return grid(cats, columns, n);
        }
        grid(vec![(corner, categories)], columns, 1)
    }
}

fn points(pts: &[(i64, String)], max_rows: usize) -> Vec<String> {
    let mut kept: BTreeMap<i64, &str> = BTreeMap::new();
    for (i, t) in pts {
        // A dict keeps the last text of a repeated index.
        if (0..max_rows as i64).contains(i) {
            kept.insert(*i, t);
        }
    }
    let n = kept.keys().last().map_or(0, |m| *m as usize + 1);
    let mut v = vec![String::new(); n];
    for (i, t) in kept {
        v[i as usize] = t.to_owned();
    }
    v
}
fn category_levels(levels: &[Vec<(i64, String)>], max_rows: usize) -> Vec<Vec<String>> {
    let levels = &levels[..levels.len().min(MAX_LEVELS)];
    let mut filled: Vec<Vec<String>> = levels.iter().rev().map(|l| points(l, max_rows)).collect();
    let rows = filled.iter().map(Vec::len).max().unwrap_or(0);
    for l in &mut filled {
        l.resize(rows, String::new());
    }
    for row in 1..rows {
        let first = filled.iter().position(|l| !l[row].is_empty()).unwrap_or(0);
        for level in filled.iter_mut().take(first) {
            level[row] = level[row - 1].clone();
        }
    }
    filled
}

/// `build_chart_grid`.
fn grid(
    cats: Vec<(String, Vec<String>)>,
    values: Vec<(String, Vec<String>)>,
    ncat: usize,
) -> Option<V> {
    let columns: Vec<(String, Vec<String>)> = cats.into_iter().chain(values).collect();
    let mut rows = columns.iter().map(|c| c.1.len()).max().unwrap_or(0);
    if rows == 0 {
        return None;
    }
    rows = (0..rows)
        .rev()
        .find(|r| {
            columns
                .iter()
                .any(|c| c.1.get(*r).is_some_and(|v| !v.is_empty()))
        })
        .map_or(0, |r| r + 1);
    if rows == 0 {
        return None;
    }
    let ncols = columns.len();
    if (rows + 1) * ncols > MAX_CELLS {
        rows = (MAX_CELLS / ncols.max(1)).saturating_sub(1).max(1);
    }
    let mut cells = vec![];
    for (c, (label, _)) in columns.iter().enumerate() {
        cells.push(table_cell(label, 0, c as i64, 1, 1, true, false));
    }
    for r in 0..rows {
        for (c, (_, v)) in columns.iter().enumerate() {
            let t = v.get(r).map_or("", String::as_str);
            cells.push(table_cell(t, r as i64 + 1, c as i64, 1, 1, false, c < ncat));
        }
    }
    Some(json!({"table_cells":cells,"num_rows":rows+1,"num_cols":ncols}))
}

/// `_find_chart_in_sheet`.
pub(super) fn charts(
    c: &mut Conv,
    z: &mut Zip,
    si: usize,
    group: &str,
    page: usize,
    layer: &str,
) -> Result<()> {
    let wb = c.wb;
    let sheet = &wb.sheets[si];
    let drawing_type = format!("{REL}/drawing");
    let mut found: Vec<(Chart, [i64; 4])> = vec![];
    for rel in sheet.rels.iter().filter(|r| r.typ == drawing_type) {
        let Some(drawing) = Drawing::read(z, &rel.target)? else {
            continue;
        };
        for (id, anchor) in &drawing.charts {
            let dep = drawing
                .deps
                .iter()
                .find(|d| &d.id == id)
                .context("unknown chart relationship")?;
            let xml = z.text(&dep.target)?;
            if let Some(chart) = parse(&xml)? {
                // A chart sheet anchors its chart absolutely.
                found.push((chart, if sheet.chartsheet { [0; 4] } else { *anchor }));
            }
        }
    }
    for (chart, a) in found {
        let mut labels: Vec<&str> = vec![];
        for p in &chart.plots {
            let l = label(&p.tag);
            if !labels.contains(&l) {
                labels.push(l);
            }
        }
        let table = c.table(&chart);
        let (l, t, r, b) = (a[0] as f64, a[1] as f64, a[2] as f64, a[3] as f64);
        let caption = chart.title.as_ref().map(|title| {
            c.doc.add(
                "texts",
                Some(group),
                json!({"label":"caption","prov":prov(page, l, t, r, b, title.chars().count()),"orig":title,"text":title}),
                layer,
            )
        });
        let mut meta = json!({"classification":{"predictions":labels.iter().map(|l| json!({"class_name":l})).collect::<Vec<_>>()}});
        if let Some(t) = table {
            meta["tabular_chart"] = json!({"chart_data": t});
        }
        c.doc.add(
            "pictures",
            Some(group),
            json!({"label":"picture","prov":prov(page, l, t, r, b, 0),
                "captions":caption.map_or(vec![], |c| vec![json!({"$ref":c})]),
                "references":[],"footnotes":[],"annotations":[],"meta":meta}),
            layer,
        );
    }
    Ok(())
}
