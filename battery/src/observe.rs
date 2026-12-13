//! Extract only emitted output. In particular do not give credit for raw PDF
//! cells which are absent from both the picture and the reading stream.
use super::truth::Rect;
use docmill::{Block, Document, ImageMode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Page {
    pub blocks: Vec<String>,
    pub grids: Vec<(Rect, Vec<Vec<String>>)>,
    pub pictures: Vec<Picture>,
    pub text_warning: bool,
    pub replacement: usize,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Picture {
    pub rect: Rect,
    pub pixels: [u32; 2],
    pub rows: Vec<Vec<String>>,
    /// Parallel to flattened rows. Retain location even on a montage.
    pub positions: Vec<Rect>,
    pub links: Vec<Vec<String>>,
    pub origins: Vec<Vec<usize>>,
    pub spans: Vec<(String, f32, f32)>,
    /// Association ordinal and emitted path samples in page coordinates.
    pub traces: Vec<(usize, Vec<[f32; 2]>)>,
}

impl Picture {
    fn read_meta(&mut self, graph: &Value, pic: &Value, height: f32) {
        let labels = pic["children"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| graph.pointer(r["$ref"].as_str()?.strip_prefix('#')?))
            .filter(|t| t["label"] == "text")
            .map(|t| {
                let b = &t["prov"][0]["bbox"];
                assert_eq!(b["coord_origin"], "BOTTOMLEFT");
                let [l, t0, r, b] = ["l", "t", "r", "b"].map(|k| b[k].as_f64().unwrap() as f32);
                self.positions.push([l, height - t0, r, height - b]);
                t["text"].as_str().unwrap().to_string()
            })
            .collect::<Vec<_>>();
        let mut pos = 0;
        for len in pic["meta"]["docmill__label_rows"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let end = pos + len.as_u64().unwrap() as usize;
            self.rows.push(labels[pos..end].to_vec());
            pos = end;
        }
        assert_eq!(pos, labels.len());
        for link in pic["meta"]["docmill__associations"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let mut a = vec![link["kind"].as_str().unwrap().to_owned()];
            let ids: Vec<usize> = serde_json::from_value(link["labels"].clone()).unwrap();
            for &i in &ids {
                a.push(labels[i].clone())
            }
            self.origins.push(ids);
            if let Some([x1, x2]) = link
                .get("span")
                .and_then(|v| serde_json::from_value::<[f32; 2]>(v.clone()).ok())
            {
                self.spans.push((a[1].clone(), x1, x2));
            }
            if let Some(trace) = link.get("trace") {
                self.traces.push((
                    self.links.len(),
                    serde_json::from_value(trace.clone()).unwrap(),
                ));
            }
            self.links.push(a);
        }
    }
}

pub fn pages(doc: &Document, selected: &BTreeSet<usize>) -> BTreeMap<usize, Page> {
    let graph = doc.model(ImageMode::Placeholder).0;
    let mut pics = graph["pictures"].as_array().unwrap().iter();
    let warned = graph["texts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["meta"]["docmill__no_text_layer"] == true)
        .filter_map(|t| t["prov"][0]["page_no"].as_u64())
        .collect::<BTreeSet<_>>();
    let mut result = BTreeMap::new();
    for (index, page) in doc.pages.iter().enumerate() {
        let n = page.number.unwrap_or(index + 1);
        let mut out = Page::default();
        let need = selected.contains(&n);
        for (i, block) in page.blocks.iter().enumerate() {
            let rect = page
                .bounds
                .get(i)
                .copied()
                .unwrap_or([0., 0., page.width, page.height]);
            let mut grid = Vec::new();
            let text = match block {
                Block::Picture(_) | Block::MissingPicture => {
                    let pic = pics.next().unwrap();
                    if !need {
                        continue;
                    }
                    let mut p = Picture {
                        rect,
                        ..Picture::default()
                    };
                    if let Block::Picture(asset) = block {
                        let a = &doc.assets[*asset];
                        p.pixels = [a.width, a.height];
                    }
                    p.read_meta(&graph, pic, page.height);
                    let s = p
                        .rows
                        .iter()
                        .flatten()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" ");
                    out.pictures.push(p);
                    s
                }
                _ if !need => continue,
                Block::Furniture(..) => continue,
                Block::Table(g) => {
                    grid.clone_from(g);
                    String::new()
                }
                Block::RichTable(g, h) => {
                    let cols = g.iter().map(Vec::len).max().unwrap_or_default();
                    grid = vec![vec![String::new(); cols]; g.len()];
                    for (r, row) in g.iter().enumerate() {
                        for (c, cell) in row.iter().enumerate() {
                            let s: String = cell.runs.iter().map(|r| r.text.as_str()).collect();
                            for rr in grid.iter_mut().skip(r).take(cell.height) {
                                for v in rr.iter_mut().skip(c).take(cell.width) {
                                    v.clone_from(&s)
                                }
                            }
                        }
                    }
                    if *h > 1 && *h <= g.len() {
                        for i in 1..*h {
                            for j in 0..cols {
                                let s = grid[i][j].clone();
                                if !s.is_empty() && grid[0][j] != s {
                                    grid[0][j].push_str(&format!(" - {s}"))
                                }
                            }
                        }
                        grid.drain(1..*h);
                    }
                    String::new()
                }
                Block::List { marker, text, .. } => format!("{marker} {text}"),
                Block::Text(s)
                | Block::Heading(_, s)
                | Block::Caption(s)
                | Block::Footnote(s)
                | Block::Code(_, s) => s.clone(),
                Block::Inline(r) | Block::RichHeading(_, r) | Block::RichList(_, _, r) => {
                    r.iter().map(|v| v.text.as_str()).collect()
                }
            };
            if grid.is_empty() {
                out.blocks.push(text)
            } else {
                out.blocks.extend(grid.iter().map(|r| r.join(" ")));
                out.grids.push((rect, grid));
            }
        }
        if need {
            out.replacement = out
                .blocks
                .iter()
                .map(|s| s.matches(char::REPLACEMENT_CHARACTER).count())
                .sum();
            out.text_warning = page.no_text && warned.contains(&(n as u64));
            result.insert(n, out);
        }
    }
    assert!(pics.next().is_none());
    result
}
