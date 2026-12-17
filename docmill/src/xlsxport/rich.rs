//! Images placed in cells ("Place in Cell" and `IMAGE()`), which Excel keeps
//! as rich values: Docling's `_rich_value_images` and `_find_cell_images`.
use super::*;

const RD: &str = "http://schemas.microsoft.com/office/spreadsheetml/2017/richdata";
const RVREL: &str = "http://schemas.microsoft.com/office/spreadsheetml/2022/richvaluerel";
const WI: &str = "http://schemas.microsoft.com/office/spreadsheetml/2020/richdatawebimage";

fn named<'a, 'b>(
    n: Node<'a, 'b>,
    ns: &'b str,
    name: &'b str,
) -> impl Iterator<Item = Node<'a, 'b>> {
    n.children().filter(move |c| {
        c.is_element() && c.tag_name().namespace() == Some(ns) && local(*c) == name
    })
}

/// The images of one kind, by position in its part.
fn targets(
    z: &mut Zip,
    parts: &HashMap<String, String>,
    part: &str,
    entry: (&str, &str),
    blip: bool,
) -> Result<HashMap<usize, String>> {
    let Some(path) = parts.get(part) else {
        return Ok(HashMap::new());
    };
    let rp = rels_path(path);
    let image_type = format!("{REL}/image");
    let rels: HashMap<String, String> = if z.has(&rp) {
        dependents(z, &rp)?
            .into_iter()
            .filter(|r| r.typ == image_type && !r.id.is_empty())
            .map(|r| (r.id, r.target))
            .collect()
    } else {
        HashMap::new()
    };
    let s = z.text(path)?;
    let doc = parse_xml(&s)?;
    let mut out = HashMap::new();
    for (i, e) in named(doc.root_element(), entry.0, entry.1).enumerate() {
        let node = if blip {
            named(e, WI, "blip").next()
        } else {
            Some(e)
        };
        if let Some(t) = node
            .and_then(|n| rel_att(n, "id"))
            .and_then(|id| rels.get(id))
        {
            out.insert(i, t.clone());
        }
    }
    Ok(out)
}

/// `_rich_value_images`: the image of each `vm` index (1-based).
pub(super) fn rich_value_images(z: &mut Zip, wb_rels: &[Rel]) -> Result<HashMap<i64, CellImage>> {
    let mut parts: HashMap<String, String> = HashMap::new();
    for r in wb_rels {
        let name = r.typ.rsplit('/').next().unwrap_or("");
        if matches!(
            name,
            "sheetMetadata"
                | "rdRichValue"
                | "rdRichValueStructure"
                | "richValueRel"
                | "rdRichValueWebImage"
        ) {
            parts.insert(name.to_owned(), r.target.clone());
        }
    }
    let base = ["sheetMetadata", "rdRichValue", "rdRichValueStructure"];
    if !base.iter().all(|p| parts.contains_key(*p))
        || !(parts.contains_key("richValueRel") || parts.contains_key("rdRichValueWebImage"))
    {
        return Ok(HashMap::new());
    }
    let s = z.text(&parts["sheetMetadata"])?;
    let meta = parse_xml(&s)?;
    let root = meta.root_element();
    let names: Vec<Option<&str>> = named(root, MAIN, "metadataTypes")
        .flat_map(|t| named(t, MAIN, "metadataType"))
        .map(|t| att(t, "name"))
        .collect();
    let Some(pos) = names.iter().position(|n| *n == Some("XLRICHVALUE")) else {
        return Ok(HashMap::new());
    };
    let rich_type = (pos + 1).to_string();
    let future: Vec<Option<String>> = named(root, MAIN, "futureMetadata")
        .filter(|f| att(*f, "name") == Some("XLRICHVALUE"))
        .flat_map(|f| named(f, MAIN, "bk"))
        .map(|bk| {
            bk.descendants()
                .find(|d| d.tag_name().namespace() == Some(RD) && local(*d) == "rvb")
                .and_then(|r| att(r, "i").map(String::from))
        })
        .collect();
    let s = z.text(&parts["rdRichValueStructure"])?;
    let doc = parse_xml(&s)?;
    let structures: Vec<(Option<String>, Vec<Option<String>>)> = named(doc.root_element(), RD, "s")
        .map(|n| {
            (
                att(n, "t").map(String::from),
                named(n, RD, "k")
                    .map(|k| att(k, "n").map(String::from))
                    .collect(),
            )
        })
        .collect();
    let local_images = targets(z, &parts, "richValueRel", (RVREL, "rel"), false)?;
    let web_images = targets(z, &parts, "rdRichValueWebImage", (WI, "webImageSrd"), true)?;
    let s = z.text(&parts["rdRichValue"])?;
    let doc = parse_xml(&s)?;
    let mut images: HashMap<usize, CellImage> = HashMap::new();
    for (index, node) in named(doc.root_element(), RD, "rv").enumerate() {
        let st: i64 = att(node, "s").unwrap_or("-1").trim().parse()?;
        if st < 0 || st as usize >= structures.len() {
            continue;
        }
        let (kind, keys) = &structures[st as usize];
        let (key, map) = match kind.as_deref() {
            Some("_localImage") => ("_rvRel:LocalImageIdentifier", &local_images),
            Some("_webimage") => ("WebImageIdentifier", &web_images),
            _ => continue,
        };
        let mut fields: HashMap<&str, String> = HashMap::new();
        for (k, v) in keys.iter().zip(named(node, RD, "v")) {
            if let Some(k) = k {
                fields.insert(k, lead_text(v).unwrap_or("").to_owned());
            }
        }
        let position: i64 = fields
            .get(key)
            .map_or("-1", |s| s.as_str())
            .trim()
            .parse()?;
        if position >= 0
            && let Some(t) = map.get(&(position as usize))
        {
            images.insert(
                index,
                CellImage {
                    target: t.clone(),
                    alt: fields.get("Text").filter(|t| !t.is_empty()).cloned(),
                },
            );
        }
    }
    let mut by_vm = HashMap::new();
    let records = named(root, MAIN, "valueMetadata")
        .flat_map(|v| named(v, MAIN, "bk"))
        .flat_map(|bk| named(bk, MAIN, "rc"));
    for (vm, rc) in records.enumerate() {
        let fi: i64 = att(rc, "v").unwrap_or("-1").trim().parse()?;
        if att(rc, "t") != Some(rich_type.as_str()) || fi < 0 || fi as usize >= future.len() {
            continue;
        }
        let i: i64 = future[fi as usize]
            .as_deref()
            .unwrap_or("-1")
            .trim()
            .parse()?;
        if i >= 0
            && let Some(image) = images.get(&(i as usize))
        {
            by_vm.insert(vm as i64 + 1, image.clone());
        }
    }
    Ok(by_vm)
}

impl Conv<'_> {
    /// `_find_cell_images`, with each image decoded once.
    pub(super) fn find_cell_images(
        &mut self,
        z: &mut Zip,
        sheet: &Sheet,
    ) -> HashMap<(i64, i64), CellImage> {
        if self.wb.rich.is_empty() || !sheet.cells.values().any(|c| c.error) {
            return HashMap::new();
        }
        let found = (|| -> Result<HashMap<(i64, i64), CellImage>> {
            let s = z.text(&sheet.part)?;
            let doc = parse_xml(&s)?;
            let mut out = HashMap::new();
            for c in doc
                .descendants()
                .filter(|n| n.tag_name().namespace() == Some(MAIN) && local(*n) == "c")
            {
                if let (Some(vm), Some(r)) = (att(c, "vm"), att(c, "r")) {
                    let (row, col) = coordinate(r).context("invalid cell coordinate")?;
                    let vm: i64 = vm.trim().parse()?;
                    out.insert((row - 1, col - 1), vm);
                }
            }
            let mut images = HashMap::new();
            for (at, vm) in out {
                let Some(image) = self.wb.rich.get(&vm) else {
                    continue;
                };
                if !self.cell_refs.contains_key(&image.target) {
                    let asset = z
                        .read(&image.target)
                        .ok()
                        .and_then(|b| raster(&b))
                        .and_then(|img| {
                            let i = self.assets.len();
                            Asset::encode(&self.stem, i, &img).ok().map(|a| {
                                self.assets.push(a);
                                i
                            })
                        });
                    self.cell_refs.insert(image.target.clone(), asset);
                }
                images.insert(at, image.clone());
            }
            Ok(images)
        })();
        found.unwrap_or_default()
    }

    /// `_add_cell_image`: the picture, with the alternative text as its description.
    pub(super) fn cell_picture(
        &mut self,
        image: &CellImage,
        parent: &str,
        prov: V,
        layer: &str,
    ) -> String {
        let img = match self.cell_refs.get(&image.target).copied().flatten() {
            Some(i) => {
                let a = &self.assets[i];
                json!({"mimetype":"image/png","dpi":72,"size":{"width":a.width as f64,"height":a.height as f64},"uri":format!("docmill-asset:{i}")})
            }
            None => V::Null,
        };
        let mut item = json!({"label":"picture","prov":prov,"captions":[],"references":[],"footnotes":[],"annotations":[],"image":img});
        if let Some(alt) = &image.alt {
            item["meta"] = json!({"description":{"text":alt}});
        }
        self.doc.add("pictures", Some(parent), item, layer)
    }
}
