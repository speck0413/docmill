//! DoclingDocument 1.13. References are JSON pointers into the typed collections.
//! Keep one graph for file export, inline formatting and reading order.
use super::*;
use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value as V, json};

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub enum ImageMode {
    #[default]
    Placeholder,
    Referenced,
    Embedded,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Output {
    Markdown,
    Json,
    Text,
}
pub struct DoclingDocument(pub V);
fn mime(kind: &str) -> &'static str {
    match kind {
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.template",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "md" | "markdown" => "text/markdown",
        _ => "text/html",
    }
}
fn language(name: &str) -> &'static str {
    if name == "rs" {
        return "Rust";
    }
    "Ada Awk Bash bc C C# C++ CMake COBOL CSS Ceylon Clojure Crystal Cuda Cython D Dart dc Dockerfile DocLang Elixir Erlang FORTRAN Forth Go HTML Haskell Haxe Java JavaScript JSON Julia Kotlin Lisp Lua Matlab MoonScript Nim OCaml ObjectiveC Octave PHP Pascal Perl Prolog Python Racket Ruby Rust SML SQL Scala Scheme Swift Tikz TypeScript VisualBasic XML YAML".split_whitespace().find(|l|l.eq_ignore_ascii_case(name)).unwrap_or("unknown")
}
fn floating(item: &mut V) {
    for key in ["captions", "references", "footnotes"] {
        if item.get(key).is_none() {
            item[key] = json!([])
        }
    }
}
fn props(run: &Run, item: &mut V) {
    if run.bold || run.italic || run.strike {
        item["formatting"] = json!({"bold":run.bold,"italic":run.italic,"underline":false,"strikethrough":run.strike,"script":"baseline"});
    }
    if let Some(url) = &run.link {
        item["hyperlink"] = json!(url)
    }
}
fn text_item(label: &str, t: &str) -> V {
    json!({"label":label,"text":t,"orig":t,"prov":[]})
}
fn provenance(page: &Page, rect: [f32; 4], len: usize, pdf: bool) -> V {
    let [l, t, r, b] = rect;
    let (t, b, origin) = if pdf {
        (page.height - t, page.height - b, "BOTTOMLEFT")
    } else {
        (t, b, "TOPLEFT")
    };
    json!([{"page_no":page.number,"bbox":{"l":l,"t":t,"r":r,"b":b,"coord_origin":origin},"charspan":[0,len]}])
}
impl DoclingDocument {
    fn push(&mut self, parent: &str, collection: &str, mut item: V) -> String {
        let path = format!(
            "#/{collection}/{}",
            self.0[collection].as_array().unwrap().len()
        );
        item["self_ref"] = json!(path);
        item["parent"] = json!({"$ref":parent});
        item["children"] = json!([]);
        if item.get("content_layer").is_none() {
            item["content_layer"] = json!("body")
        }
        self.0.pointer_mut(&parent[1..]).unwrap()["children"]
            .as_array_mut()
            .unwrap()
            .push(json!({"$ref":path}));
        self.0[collection].as_array_mut().unwrap().push(item);
        path
    }
    fn group(&mut self, parent: &str, label: &str, name: &str) -> String {
        self.push(parent, "groups", json!({"label":label,"name":name}))
    }
    fn inline(&mut self, parent: &str, runs: &[Run]) -> String {
        let group = self.group(parent, "inline", "inline");
        for run in runs {
            let mut item = text_item(if run.code { "code" } else { "text" }, &run.text);
            if run.code {
                floating(&mut item);
                item["code_language"] = json!("unknown")
            }
            props(run, &mut item);
            self.push(&group, "texts", item);
        }
        group
    }
    fn table(&mut self, parent: &str, block: &Block, mut item: V) -> String {
        let (rows, cols, heads) = match block {
            Block::Table(g) => (g.len(), g.iter().map(Vec::len).max().unwrap_or(0), 1),
            Block::RichTable(g, h) => (g.len(), g.iter().map(Vec::len).max().unwrap_or(0), *h),
            _ => unreachable!(),
        };
        item["label"] = json!("table");
        item["annotations"] = json!([]);
        floating(&mut item);
        let path = self.push(parent, "tables", item);
        let mut cells = vec![];
        for i in 0..rows {
            for j in 0..cols {
                let mut reference = None;
                let (mut height, mut width) = (1, 1);
                let value = match block {
                    Block::Table(g) => g[i].get(j).cloned().unwrap_or_default(),
                    Block::RichTable(g, _) => {
                        let Some(cell) = g[i].get(j) else { continue };
                        if cell.width == 0 {
                            continue;
                        }
                        height = cell.height;
                        width = cell.width;
                        let runs = &cell.runs;
                        if runs
                            .iter()
                            .any(|r| r.bold || r.link.is_some() || r.italic || r.code || r.strike)
                        {
                            reference = Some(self.inline(&path, runs))
                        }
                        runs.iter().map(|r| r.text.as_str()).collect()
                    }
                    _ => unreachable!(),
                };
                let mut cell = json!({"row_span":height,"col_span":width,"start_row_offset_idx":i,"end_row_offset_idx":i+height,"start_col_offset_idx":j,"end_col_offset_idx":j+width,"text":value,"column_header":i<heads,"row_header":false,"row_section":false,"fillable":false});
                if let Some(r) = reference {
                    cell["ref"] = json!({"$ref":r})
                }
                cells.push(cell)
            }
        }
        let mut data = json!({"num_rows":rows,"num_cols":cols,"orientation":"rot_0"});
        data["table_cells"] = V::Array(cells);
        self.0.pointer_mut(&path[1..]).unwrap()["data"] = data;
        path
    }
    fn page(&mut self, doc: &Document, page: &Page, mode: ImageMode, dir: &Path) {
        let mut root = "#/body".to_owned();
        if let Some(n) = page.number {
            self.0["pages"][n.to_string()] =
                json!({"page_no":n,"size":{"width":page.width,"height":page.height}});
            // Docling's page model ignores unknown keys. Say where a page's
            // text did not come from its text layer.
            if !doc.strict_docling && (page.no_text || page.ocr) {
                self.0["pages"][n.to_string()]["docmill__text_layer"] =
                    json!(if page.no_text { "none" } else { "ocr" });
            }
            match doc.kind.as_str() {
                "pptx" => root = self.group(&root, "chapter", &format!("slide-{}", n - 1)),
                "xlsx" => root = self.group(&root, "sheet", &page.name),
                _ => {}
            }
        }
        if doc.kind == "docx" && matches!(page.blocks.first(),Some(Block::Heading(n,_)) if *n>=2) {
            root = self.group(&root, "section", "header-0")
        }
        let mut lists: Vec<(String, String)> = vec![];
        let mut sections: Vec<(usize, String)> = vec![];
        let mut caption: Option<String> = None;
        let mut owner: Option<String> = None;
        let mut starts = vec![];
        if page.furniture_prefix > 0 {
            for key in ["texts", "groups", "pictures", "tables"] {
                starts.push((key, self.0[key].as_array().unwrap().len()))
            }
        }
        for (idx, b) in page.blocks.iter().enumerate() {
            if idx == page.furniture_prefix {
                for (key, offset) in starts.drain(..) {
                    for node in &mut self.0[key].as_array_mut().unwrap()[offset..] {
                        node["content_layer"] = json!("furniture")
                    }
                }
                lists.clear();
            }

            if let Block::Heading(level, _) | Block::RichHeading(level, _) = b {
                while sections.last().is_some_and(|(l, _)| l >= level) {
                    sections.pop();
                }
            }
            let mut parent = sections.last().map_or(&root, |s| &s.1).clone();
            let attachment = doc.html_parents.get(&idx);
            if let Some(owner) = attachment {
                match *owner {
                    web::Parent::Item(level) => {
                        if let Some((_, item)) = lists.get(level) {
                            parent = item.clone();
                        }
                    }
                    web::Parent::Descriptions(depth) => {
                        let depth = depth.min(lists.len());
                        lists.truncate(depth + 1);
                        if lists.len() == depth
                            && let Some((_, owner)) = lists.last()
                        {
                            let group = self.group(owner, "list", "descriptions");
                            lists.push((group.clone(), group));
                        }
                        if let Some((group, _)) = lists.get(depth) {
                            parent = group.clone()
                        }
                    }
                }
            }
            let mut runs = None;
            let mut item = match b {
                Block::RichHeading(level, r) => {
                    let mut v = text_item(
                        if *level == 1 {
                            "title"
                        } else {
                            "section_header"
                        },
                        "",
                    );
                    if *level != 1 {
                        v["level"] = json!(level.saturating_sub(1))
                    }
                    if !r.is_empty() {
                        runs = Some(r)
                    }
                    v
                }
                Block::Heading(1, t) => text_item("title", t),
                Block::Heading(n, t) => {
                    let mut v = text_item("section_header", t);
                    v["level"] = json!(n.saturating_sub(1).clamp(1, 100));
                    v
                }
                Block::Caption(t) => text_item("caption", t),
                Block::Footnote(t) => {
                    if let Some(path) = &owner {
                        parent = path.clone()
                    }
                    text_item("footnote", t)
                }
                Block::Text(t) => {
                    let mut v = text_item("text", t);
                    // PageItem has no metadata field. Keep the signal on a
                    // page-local text item so Python round-trips preserve it.
                    if page.no_text && !doc.strict_docling && idx + 1 == page.blocks.len() {
                        v["meta"] = json!({"docmill__no_text_layer":true});
                    }
                    v
                }
                Block::Furniture(header, t) => {
                    let mut v = text_item(
                        if *header {
                            "page_header"
                        } else {
                            "page_footer"
                        },
                        t,
                    );
                    v["content_layer"] = json!("furniture");
                    parent = root.clone();
                    v
                }
                Block::Inline(r) if r.len() == 1 && !r[0].code => {
                    let mut v = text_item("text", &r[0].text);
                    props(&r[0], &mut v);
                    if doc.kind == "docx" && v.get("formatting").is_none() {
                        v["formatting"] = json!({"bold":false,"italic":false,"underline":false,"strikethrough":false,"script":"baseline"})
                    }
                    v
                }
                Block::Inline(r) => {
                    self.inline(&parent, r);
                    caption = None;
                    owner = None;
                    lists.clear();
                    continue;
                }
                Block::Code(lang, t) => {
                    let mut v = text_item("code", t);
                    floating(&mut v);
                    v["code_language"] = json!(language(lang));
                    v
                }
                Block::List { depth, marker, .. } | Block::RichList(depth, marker, _) => {
                    let depth = (*depth).min(lists.len()).min(64);
                    lists.truncate(depth + 1);
                    if lists.len() == depth {
                        let owner = lists.last().map_or(&parent, |p| &p.1);
                        lists.push((self.group(owner, "list", "list"), String::new()));
                    }
                    parent = lists[depth].0.clone();
                    let mut v = match b {
                        Block::List { text, .. } => text_item("list_item", text),
                        Block::RichList(_, _, r) => {
                            if r.len() == 1 && !r[0].code {
                                let mut v = text_item("list_item", &r[0].text);
                                props(&r[0], &mut v);
                                v
                            } else {
                                if !r.is_empty() {
                                    runs = Some(r);
                                }
                                text_item("list_item", "")
                            }
                        }
                        _ => unreachable!(),
                    };
                    v["enumerated"] = json!(marker.starts_with(char::is_numeric));
                    v["marker"] = json!(if marker == "-" { "" } else { marker });
                    v
                }
                _ => json!({"prov":[]}),
            };
            if page.number.is_some() {
                let len = item["text"].as_str().unwrap_or("").chars().count();
                let [l, t, r, bot] =
                    page.bounds
                        .get(idx)
                        .copied()
                        .unwrap_or([0., 0., page.width, page.height]);
                // PDF links belong to the source annotations, never to bracket syntax in the text.
                if doc.kind == "pdf" && len > 0 {
                    let mut urls = page.cells.iter().filter_map(|c| {
                        let url = c.hyperlink.as_deref()?;
                        let [x, y, a, b] = c.bbox;
                        ((l..=r).contains(&((x + a) * 0.5))
                            && (t..=bot).contains(&((y + b) * 0.5))
                            && !c.text.trim().is_empty())
                        .then_some((url, c.text.trim().chars().count()))
                    });
                    if let Some((url, k)) = urls.next() {
                        let covered = k + urls
                            .filter(|(u, _)| *u == url)
                            .map(|(_, k)| k)
                            .sum::<usize>();
                        if covered * 5 >= len * 4 {
                            item["hyperlink"] = json!(url)
                        }
                    }
                }
                item["prov"] = provenance(page, [l, t, r, bot], len, doc.kind == "pdf");
            }
            if attachment.is_none() && !matches!(b, Block::List { .. } | Block::RichList(..)) {
                lists.clear()
            }
            let floating_block = matches!(
                b,
                Block::Table(_) | Block::RichTable(..) | Block::Picture(_) | Block::MissingPicture
            );
            if floating_block && let Some(c) = &caption {
                item["captions"] = json!([{"$ref":c}])
            }
            let path = match b {
                Block::Table(_) | Block::RichTable(..) => self.table(&parent, b, item),
                Block::Picture(_) | Block::MissingPicture => {
                    item["label"] = json!("picture");
                    floating(&mut item);
                    item["annotations"] = json!([]);
                    if let Block::Picture(i) = b
                        && mode != ImageMode::Placeholder
                    {
                        let a = &doc.assets[*i];
                        let uri = if mode == ImageMode::Embedded {
                            format!("data:image/png;base64,{}", STANDARD.encode(&a.png))
                        } else {
                            dir.join(&a.path).to_string_lossy().replace('\\', "/")
                        };
                        item["image"] = json!({"mimetype":"image/png","dpi":if doc.kind=="pdf"{144}else{72},"size":{"width":a.width,"height":a.height},"uri":uri})
                    }
                    self.push(&parent, "pictures", item)
                }
                _ => self.push(&parent, "texts", item),
            };
            if floating_block {
                owner = Some(path.clone());
                if let Some(c) = caption.take() {
                    // A caption is a child of its floating item, not a second body paragraph.
                    self.0.pointer_mut(&parent[1..]).unwrap()["children"]
                        .as_array_mut()
                        .unwrap()
                        .retain(|r| r["$ref"] != c);
                    self.0.pointer_mut(&c[1..]).unwrap()["parent"] = json!({"$ref":path});
                    self.0.pointer_mut(&path[1..]).unwrap()["children"]
                        .as_array_mut()
                        .unwrap()
                        .insert(0, json!({"$ref":c}));
                }
                if !doc.strict_docling
                    && doc.kind == "pdf"
                    && matches!(b, Block::Picture(_) | Block::MissingPicture)
                    && let Some(n) = page.number
                    && let Some(figure) = doc.pdf_labels.get(&(n, idx))
                {
                    // Docling permits namespaced custom metadata. Row lengths
                    // index the ordinary TextItem children, never the caption.
                    let mut meta = json!({"docmill__label_rows":figure.rows.iter().map(Vec::len).collect::<Vec<_>>()});
                    if !figure.associations.is_empty() {
                        meta["docmill__associations"] = json!(figure.associations);
                    }
                    self.0.pointer_mut(&path[1..]).unwrap()["meta"] = meta;
                    for (name, bounds) in figure.rows.iter().flatten() {
                        let mut child = text_item("text", name);
                        child["prov"] = provenance(page, *bounds, name.chars().count(), true);
                        self.push(&path, "texts", child);
                    }
                }
            } else if matches!(b, Block::Footnote(_)) {
                if let Some(ref owner) = owner {
                    self.0.pointer_mut(&owner[1..]).unwrap()["footnotes"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"$ref":path}));
                }
            } else {
                owner = None
            }
            if let Some(r) = runs {
                self.inline(&path, r);
            }
            if matches!(b, Block::List { .. } | Block::RichList(..))
                && let Some(list) = lists.last_mut()
            {
                list.1 = path.clone()
            }
            if let Block::Heading(n, _) | Block::RichHeading(n, _) = b
                && doc.kind != "pptx"
                && doc.kind != "pdf"
            {
                sections.push((*n, path.clone()))
            }
            caption = matches!(b, Block::Caption(_)).then_some(path);
        }
    }
}
impl Document {
    pub fn model(&self, mode: ImageMode) -> DoclingDocument {
        self.model_at(mode, Path::new(""))
    }
    fn model_at(&self, mode: ImageMode, dir: &Path) -> DoclingDocument {
        let root = |layer| json!({"self_ref":format!("#/{layer}"),"children":[],"content_layer":layer,"name":"_root_","label":"unspecified"});
        // Docling's origin uses the low 64 bits. The index retains the full digest.
        let binary_hash = u64::from_be_bytes(self.sha256[24..].try_into().unwrap());
        let mut m = DoclingDocument(
            json!({"schema_name":"DoclingDocument","version":"1.13.0","name":self.name,"origin":{"mimetype":mime(&self.kind),"filename":self.filename,"binary_hash":binary_hash},"body":root("body"),"furniture":root("furniture"),"groups":[],"texts":[],"pictures":[],"tables":[],"key_value_items":[],"form_items":[],"pages":{}}),
        );
        if let Some(g) = &self.graph {
            for key in ["texts", "groups", "tables", "pictures"] {
                m.0[key] = g[key].clone();
            }
            m.0["body"]["children"] = g["body"].clone();
            // A reader that decoded a picture names its asset; the image
            // follows the requested mode.
            for p in m.0["pictures"].as_array_mut().into_iter().flatten() {
                let Some(i) = p.as_object_mut().and_then(|o| o.remove("docmill__asset")) else {
                    continue;
                };
                let Some(a) = i.as_u64().and_then(|i| self.assets.get(i as usize)) else {
                    continue;
                };
                if mode == ImageMode::Placeholder {
                    continue;
                }
                let uri = if mode == ImageMode::Embedded {
                    format!("data:image/png;base64,{}", STANDARD.encode(&a.png))
                } else {
                    dir.join(&a.path).to_string_lossy().replace('\\', "/")
                };
                p["image"] = json!({"mimetype":"image/png","dpi":72,"size":{"width":a.width,"height":a.height},"uri":uri});
            }
            // Slides carry their pages, and video or audio objects are tracks.
            for key in ["pages", "tracks"] {
                if let Some(v) = g.get(key) {
                    m.0[key] = v.clone();
                }
            }
            // Pictures name their image by asset index until the mode is known.
            for p in m.0["pictures"].as_array_mut().into_iter().flatten() {
                let Some(i) = p["image"]["uri"]
                    .as_str()
                    .and_then(|u| u.strip_prefix("docmill-asset:"))
                    .and_then(|i| i.parse::<usize>().ok())
                else {
                    continue;
                };
                let a = &self.assets[i];
                p["image"] = match mode {
                    ImageMode::Placeholder => V::Null,
                    ImageMode::Embedded => {
                        p["image"]["uri"] =
                            json!(format!("data:image/png;base64,{}", STANDARD.encode(&a.png)));
                        p["image"].clone()
                    }
                    ImageMode::Referenced => {
                        p["image"]["uri"] =
                            json!(dir.join(&a.path).to_string_lossy().replace('\\', "/"));
                        p["image"].clone()
                    }
                };
            }
        }
        for page in &self.pages {
            m.page(self, page, mode, dir)
        }
        m
    }
    pub fn to_markdown(&self) -> String {
        self.model(self.image_mode)
            .export_markdown(self.image_mode, self.markdown_options)
    }
    pub fn markdown(&self, mode: ImageMode) -> String {
        self.model(mode).markdown(mode)
    }
    pub fn to_json(&self) -> String {
        self.json_with_mode(self.image_mode)
    }
    pub fn json_with_mode(&self, mode: ImageMode) -> String {
        self.model(mode).json()
    }
    pub fn to_text(&self) -> String {
        self.model(ImageMode::Placeholder).text()
    }
    /// Write the PNG assets named by referenced Markdown and JSON.
    /// Returns the paths under the supplied output directory.
    pub fn write_referenced_images(&self, dir: impl AsRef<Path>) -> crate::Result<Vec<PathBuf>> {
        let dir = dir.as_ref();
        fs::create_dir_all(dir.join(format!("{}_artifacts", self.name)))?;
        self.assets
            .iter()
            .map(|a| {
                let relative = Path::new(&a.path);
                if relative.parent() != Some(Path::new(&format!("{}_artifacts", self.name)))
                    || relative.file_name().is_none()
                {
                    return Err(Error::Parse("invalid image artifact path".into()));
                }
                let path = dir.join(relative);
                fs::write(&path, &a.png)?;
                Ok(path)
            })
            .collect()
    }
    /// Write Markdown, its sidecar and any referenced images under `dir`.
    /// Returns the Markdown and index paths in that order.
    pub fn save_indexed(&self, dir: impl AsRef<Path>) -> crate::Result<(PathBuf, PathBuf)> {
        let dir = dir.as_ref();
        fs::create_dir_all(dir)?;
        if self.image_mode == ImageMode::Referenced {
            self.write_referenced_images(dir)?;
        }
        let root = if dir.is_absolute() {
            dir
        } else {
            Path::new("")
        };
        let model = self.model_at(self.image_mode, root);
        let (md, idx) =
            model.export_indexed(self.image_mode, self.markdown_options, self.index_source());
        let file = dir.join(format!("{}.md", self.name));
        let sidecar = dir.join(format!("{}.index.json", self.name));
        fs::write(&file, md)?;
        fs::write(&sidecar, idx.json())?;
        Ok((file, sidecar))
    }
    pub fn write(&self, dir: impl AsRef<Path>) -> Result<PathBuf> {
        self.save(dir, Output::Markdown, ImageMode::Referenced)
    }
    pub fn save(&self, dir: impl AsRef<Path>, format: Output, mode: ImageMode) -> Result<PathBuf> {
        self.save_with_options(dir, format, mode, MarkdownOptions::default())
    }
    pub fn save_with_options(
        &self,
        dir: impl AsRef<Path>,
        format: Output,
        mode: ImageMode,
        options: MarkdownOptions,
    ) -> Result<PathBuf> {
        let dir = dir.as_ref();
        fs::create_dir_all(dir)?;
        if mode == ImageMode::Referenced && format != Output::Text {
            self.write_referenced_images(dir)?;
        }
        let model = self.model_at(
            if format == Output::Text {
                ImageMode::Placeholder
            } else {
                mode
            },
            if dir.is_absolute() {
                dir
            } else {
                Path::new("")
            },
        );
        let (ext, data) = match format {
            Output::Markdown => ("md", model.export_markdown(mode, options)),
            Output::Json => ("json", model.json()),
            Output::Text => ("txt", model.text()),
        };
        let path = dir.join(format!("{}.{ext}", self.name));
        fs::write(&path, data)?;
        Ok(path)
    }
}
impl DoclingDocument {
    /// Convert embedded picture data to PNG artifacts. External URIs are never opened.
    /// Paths come from the caller's output stem, never from JSON.
    pub fn reference_images(&mut self, stem: &str, dir: &Path) -> Result<Vec<Asset>> {
        anyhow::ensure!(
            Path::new(stem).file_name().and_then(|s| s.to_str()) == Some(stem),
            "invalid output stem"
        );
        let mut assets = vec![];
        for (i, picture) in self.0["pictures"]
            .as_array_mut()
            .context("missing pictures")?
            .iter_mut()
            .enumerate()
        {
            let Some(encoded) = picture["image"]["uri"]
                .as_str()
                .filter(|s| s.starts_with("data:image/"))
                .and_then(|s| s.split_once(";base64,"))
                .map(|(_, v)| v)
            else {
                continue;
            };
            let bytes = STANDARD.decode(encoded)?;
            let img = image::load_from_memory(&bytes)?;
            let asset = Asset::encode(stem, i, &img)?;
            picture["image"]["uri"] =
                json!(dir.join(&asset.path).to_string_lossy().replace('\\', "/"));
            assets.push(asset);
        }
        Ok(assets)
    }
}

impl DoclingDocument {
    /// Remove docmill's PDF picture labels and text-layer warnings from a saved graph.
    /// Existing upstream picture children and caption references are retained.
    pub fn remove_figure_labels(&mut self) {
        use std::collections::{HashMap, HashSet};
        let mut owners = HashSet::new();
        for page in self.0["pages"]
            .as_object_mut()
            .into_iter()
            .flat_map(|p| p.values_mut())
        {
            if let Some(obj) = page.as_object_mut() {
                obj.remove("docmill__text_layer");
            }
        }
        for picture in self.0["pictures"].as_array_mut().into_iter().flatten() {
            if let Some(meta) = picture.get_mut("meta").and_then(V::as_object_mut)
                && meta.remove("docmill__label_rows").is_some()
            {
                meta.remove("docmill__associations");
                if meta.is_empty()
                    && let Some(obj) = picture.as_object_mut()
                {
                    obj.remove("meta");
                }
                if let Some(id) = picture["self_ref"].as_str() {
                    owners.insert(id.to_owned());
                }
            }
        }
        let mut removed = HashSet::new();
        let mut moved = HashMap::new();
        if let Some(texts) = self.0["texts"].as_array_mut() {
            let mut next = 0;
            texts.retain(|item| {
                let id = item["self_ref"].as_str().unwrap_or_default();
                if item["label"] == "text"
                    && (item["meta"]["docmill__no_text_layer"] == true
                        || item["parent"]["$ref"]
                            .as_str()
                            .is_some_and(|p| owners.contains(p)))
                {
                    removed.insert(id.to_owned());
                    return false;
                }
                if !removed.is_empty() {
                    moved.insert(id.to_owned(), format!("#/texts/{next}"));
                }
                next += 1;
                true
            });
        }
        fn update(node: &mut V, removed: &HashSet<String>, moved: &HashMap<String, String>) {
            match node {
                V::Array(items) => {
                    items.retain(|v| !v["$ref"].as_str().is_some_and(|r| removed.contains(r)));
                    for item in items {
                        update(item, removed, moved)
                    }
                }
                V::Object(obj) => {
                    for (key, v) in obj {
                        if matches!(key.as_str(), "$ref" | "self_ref")
                            && let Some(to) = v.as_str().and_then(|r| moved.get(r))
                        {
                            *v = V::String(to.clone());
                        } else {
                            update(v, removed, moved)
                        }
                    }
                }
                _ => {}
            }
        }
        update(&mut self.0, &removed, &moved);
    }
}
