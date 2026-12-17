//! docling_ibm_models/tableformer/otsl.py: OTSL to HTML and back. TFPredictor turns the
//! predicted OTSL tags into HTML (otsl_to_html), and CellMatcher turns that HTML back into
//! OTSL (html_to_otsl) only to learn each cell's spans. Ported line for line, including
//! the quirks (padding with lcel, spans keyed by the HTML cell index).

use std::collections::HashMap;

const CELLS: [&str; 5] = ["fcel", "ched", "rhed", "srow", "ecel"];

fn is_cell(t: &str) -> bool {
    CELLS.contains(&t)
}

/// `[list(group) for k, group in groupby(rs, lambda x: x == "nl") if not k]`
fn split_rows(rs: &[String]) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut cur: Vec<String> = Vec::new();
    for t in rs {
        if t == "nl" {
            if !cur.is_empty() {
                rows.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(t.clone());
        }
    }
    if !cur.is_empty() {
        rows.push(cur);
    }
    rows
}

/// otsl_sqr_chk: every row has as many tags as the first.
pub fn is_square(rs: &[String]) -> bool {
    let rows = split_rows(rs);
    rows.iter().all(|r| r.len() == rows.first().map_or(0, |f| f.len()))
}

/// otsl_pad_to_sqr
fn pad_to_square(rs: &[String], pad: &str) -> Vec<String> {
    let rows = split_rows(rs);
    let max = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let mut out = Vec::new();
    for mut r in rows {
        while r.len() < max {
            r.push(pad.to_string());
        }
        r.push("nl".to_string());
        out.extend(r);
    }
    out
}

fn check_down(rs: &[Vec<String>], x: usize, mut y: usize) -> usize {
    let mut distance = 1;
    let good = ["fcel", "ched", "rhed", "srow", "ecel", "lcel", "nl"];
    let mut elem = "ucel".to_string();
    while !good.contains(&elem.as_str()) && y + 1 < rs.len() {
        y += 1;
        distance += 1;
        elem = rs[y][x].clone();
    }
    if good.contains(&elem.as_str()) {
        distance -= 1;
    }
    distance
}

fn check_right(rs: &[Vec<String>], mut x: usize, y: usize) -> usize {
    let mut distance = 1;
    let good = ["fcel", "ched", "rhed", "srow", "ecel", "ucel", "nl"];
    let mut elem = "lcel".to_string();
    while !good.contains(&elem.as_str()) && x + 1 < rs[y].len() {
        x += 1;
        distance += 1;
        elem = rs[y][x].clone();
    }
    if good.contains(&elem.as_str()) {
        distance -= 1;
    }
    distance
}

/// otsl_to_html
pub fn otsl_to_html(rs: &[String]) -> Vec<String> {
    if rs.is_empty() {
        return Vec::new();
    }
    if !is_cell(&rs[0]) {
        return rs.to_vec();
    }
    let rs = if is_square(rs) { rs.to_vec() } else { pad_to_square(rs, "lcel") };
    let rows = split_rows(&rs);
    let mut html = Vec::new();
    let mut registry: Vec<(usize, usize)> = Vec::new();
    let mut thead = false;
    let s = |v: &str| v.to_string();
    for (ri, row) in rows.iter().enumerate() {
        let mut list = Vec::new();
        if !thead && row.iter().any(|t| t == "ched") {
            list.push(s("<thead>"));
            thead = true;
        }
        if thead && !row.iter().any(|t| t == "ched") {
            list.push(s("</thead>"));
            thead = false;
        }
        list.push(s("<tr>"));
        for (ci, cell) in row.iter().enumerate() {
            if !is_cell(cell) {
                continue;
            }
            let (mut rdist, mut ddist, mut xrdist, mut xddist) = (0, 0, 0, 0);
            let mut span = false;
            if ci + 1 < row.len() && row[ci + 1] == "lcel" {
                rdist = check_right(&rows, ci, ri);
                span = true;
            }
            if ri + 1 < rows.len() && rows[ri + 1][ci] == "ucel" {
                ddist = check_down(&rows, ci, ri);
                span = true;
            }
            if ci + 1 < row.len() && row[ci + 1] == "xcel" {
                xrdist = check_right(&rows, ci, ri);
                xddist = check_down(&rows, ci, ri);
                span = true;
                for x in ci..xrdist + ci {
                    for y in ri..xddist + ri {
                        if registry.contains(&(x, y)) {
                            span = false;
                        }
                    }
                }
                if span {
                    for x in ci..xrdist + ci {
                        for y in ri..xddist + ri {
                            registry.push((x, y));
                        }
                    }
                }
            }
            if span {
                list.push(s("<td"));
                if rdist > 1 {
                    list.push(format!(" colspan=\"{rdist}\""));
                }
                if ddist > 1 {
                    list.push(format!(" rowspan=\"{ddist}\""));
                }
                if xrdist > 1 {
                    list.push(format!(" rowspan=\"{xddist}\""));
                    list.push(format!(" colspan=\"{xrdist}\""));
                }
                list.push(s(">"));
                list.push(s("</td>"));
            } else {
                list.push(s("<td>"));
                list.push(s("</td>"));
            }
        }
        list.push(s("</tr>"));
        html.extend(list);
    }
    html
}

/// The spans dictionary html_to_otsl leaves in "otsl_spans": HTML cell index ->
/// (colspan, rowspan). Only the colspan and rowspan attributes 2..=20 are recognised,
/// as in the Python tables. An empty map when the conversion gives up (returns False);
/// Err where the Python code would raise.
pub fn html_spans(tokens: &[String]) -> anyhow::Result<HashMap<i64, (i64, i64)>> {
    let span_of = |t: &str, attr: &str| -> Option<i64> {
        let rest = t.strip_prefix(&format!(" {attr}=\""))?.strip_suffix('"')?;
        let n: i64 = rest.parse().ok()?;
        // pos_colspans / pos_rowspans list exactly these spellings.
        if (2..=20).contains(&n) && rest == n.to_string() { Some(n) } else { None }
    };
    let col = |t: &str| span_of(t, "colspan");
    let row = |t: &str| span_of(t, "rowspan");
    let oob = || anyhow::anyhow!("html_to_otsl failed (IndexError) on the predicted structure");

    let mut t_expands: Vec<Vec<[i64; 2]>> = Vec::new();
    let mut spans: HashMap<i64, (i64, i64)> = HashMap::new();
    let mut current_line = 0usize;
    let mut current_column = 0usize;
    let mut cell_ind: i64 = 0;
    let mut line_tags: Vec<&str> = Vec::new();
    let mut line_expands: Vec<[i64; 2]> = Vec::new();
    for i in 0..tokens.len() {
        let tag = tokens[i].as_str();
        let prev = if i > 0 { tokens[i - 1].as_str() } else { "" };
        let next = if i + 1 < tokens.len() { tokens[i + 1].as_str() } else { "" };
        if tag == "<thead>" || tag == "<tbody>" {
            continue;
        }
        if (tag == "<td>" || tag == "<td" || tag == "</tr>") && current_line > 0 {
            let above = &t_expands[current_line - 1];
            if current_column >= above.len() {
                return Ok(HashMap::new());
            }
            let mut up = above[current_column];
            while up[1] > 0 {
                if up[0] == 0 {
                    line_tags.push("ucel");
                    line_expands.push([0, up[1] - 1]);
                    current_column += 1;
                } else {
                    for ci in 0..up[0] {
                        line_tags.push("xcel");
                        line_expands.push([up[0] - ci, up[1] - 1]);
                        current_column += 1;
                    }
                }
                up = *above.get(current_column).ok_or_else(oob)?;
            }
        }
        if tag == "</tr>" && current_line > 0 {
            let cur_len = line_expands.len();
            let pre_len = t_expands[current_line - 1].len();
            if cur_len < pre_len {
                let extra = pre_len - cur_len - 1;
                for clm in 0..extra {
                    let up = t_expands[current_line - 1][cur_len + clm];
                    if up[0] == 0 {
                        line_tags.push("ucel");
                        line_expands.push([0, up[1] - 1]);
                    } else {
                        line_tags.push("xcel");
                        line_expands.push([up[0], up[1] - 1]);
                    }
                }
            }
        }
        if tag == "<td>" || tag == "<td" {
            // No cell contents are given, so every cell counts as filled (fcel).
            line_tags.push("fcel");
            line_expands.push([0, 0]);
            cell_ind += 1;
            current_column += 1;
        }
        if tag == "</tr>" {
            line_tags.clear();
            line_expands.push([-1, -1]);
            t_expands.push(std::mem::take(&mut line_expands));
            current_column = 0;
            current_line += 1;
        }
        if let Some(c) = col(tag) {
            if row(prev).is_none() && row(next).is_none() {
                spans.insert(cell_ind - 1, (c, 1));
                *line_expands.last_mut().ok_or_else(oob)? = [c, 0];
                for ci in 0..c - 1 {
                    line_tags.push("lcel");
                    line_expands.push([c - ci - 1, 0]);
                    current_column += 1;
                }
            }
        }
        if let Some(r) = row(tag) {
            if col(prev).is_none() && col(next).is_none() {
                spans.insert(cell_ind - 1, (1, r));
                *line_expands.last_mut().ok_or_else(oob)? = [0, r - 1];
            }
            for c in [col(prev), col(next)].into_iter().flatten() {
                spans.insert(cell_ind - 1, (c, r));
                *line_expands.last_mut().ok_or_else(oob)? = [c, r - 1];
                for ci in 0..c - 1 {
                    line_tags.push("xcel");
                    line_expands.push([c - ci - 1, r - 1]);
                }
            }
        }
    }
    Ok(spans)
}
