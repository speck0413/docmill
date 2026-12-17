//! HTML to a DoclingDocument, ported from Docling 2.157's `HTMLDocumentBackend`
//! (docling/backend/html_backend.py, MIT, see NOTICE) for its default options:
//! no browser rendering, no image fetching, the title and the content before
//! the first heading as furniture.
//! The tree comes from `pyhtml`, which builds what `BeautifulSoup(markup,
//! "html.parser")` builds. Function names follow the Python ones.
//!
//! Not ported: browser rendering (provenance boxes, page images), image fetching,
//! MHTML and `form_region` key/value extraction.
use crate::pyhtml::{Dom, Kind, ROOT, TextKind, py_space, py_strip};
use serde_json::{Value as V, json};
use std::collections::HashSet;

const BR: char = '\u{e000}';
const BLOCK_TAGS: &[&str] = &[
    "address",
    "details",
    "dl",
    "figure",
    "footer",
    "img",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ol",
    "p",
    "pre",
    "signature",
    "stamp",
    "summary",
    "table",
    "ul",
];
const PARA_BREAKERS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "div",
    "dl",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "nav",
    "ol",
    "ul",
    "li",
    "p",
    "pre",
    "section",
    "table",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "td",
];
const TEXT_BLOCK_TAGS: &[&str] = &["p", "li", "th", "td"];
const LIST_TAGS: &[&str] = &["ul", "ol", "dl"];
const CODE_TAGS: &[&str] = &["code", "kbd", "samp"];
const FORMAT_TAGS: &[&str] = &[
    "b", "strong", "i", "em", "var", "s", "del", "u", "ins", "sub", "sup", "code", "kbd", "samp",
];
const INLINE_HTML_TAGS: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "cite", "code", "data", "dfn", "em", "i", "kbd", "label",
    "mark", "q", "s", "samp", "small", "span", "strong", "sub", "sup", "u", "var",
];
const CUSTOM_CHECKBOX: &[&str] = &["checkbox", "checkbox-box", "checkbox-input"];
const CHECKBOX_CONTAINER: &[&str] = &[
    "checkbox-container",
    "checkbox-item",
    "checkbox-option",
    "option",
];
const CHECKBOX_MARKS: &[&str] = &["x", "✓", "✔", "☑"];
const MAX_COLSPAN: usize = 1000;
const MAX_ROWSPAN: usize = 65534;

/// `HTMLDocumentBackend._clean_unicode`.
pub fn clean_unicode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{a0}' | '\u{202f}' => out.push(' '),
            '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{ad}' | '\u{feff}' | '\u{2060}' => {}
            '\u{2010}'..='\u{2015}' => out.push('-'),
            '\u{2018}' | '\u{2019}' => out.push('\''),
            '\u{201c}' | '\u{201d}' => out.push('"'),
            '\u{2026}' => out.push_str("..."),
            c => out.push(c),
        }
    }
    out
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if py_space(c) {
            if !space {
                out.push(' ');
                space = true;
            }
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}
fn first_space(s: &str) -> bool {
    s.chars().next().is_some_and(py_space)
}
fn last_space(s: &str) -> bool {
    s.chars().next_back().is_some_and(py_space)
}

/// `_resolve_line_breaks`: ` *BR[ BR]*` becomes one newline.
fn resolve_line_breaks(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < c.len() {
        if c[i] == ' ' || c[i] == BR {
            let mut j = i;
            while j < c.len() && c[j] == ' ' {
                j += 1
            }
            if j < c.len() && c[j] == BR {
                j += 1;
                while j < c.len() && (c[j] == ' ' || c[j] == BR) {
                    j += 1
                }
                out.push('\n');
                i = j;
                continue;
            }
        }
        out.push(c[i]);
        i += 1;
    }
    out
}
/// `re.sub(r" *\n *", "\n", text)`.
fn tight_newlines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, part) in text.split('\n').enumerate() {
        if i > 0 {
            while out.ends_with(' ') {
                out.pop();
            }
            out.push('\n');
            out.push_str(part.trim_start_matches(' '));
        } else {
            out.push_str(part)
        }
    }
    out
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Fmt {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    script: &'static str,
}
impl Fmt {
    fn json(&self) -> V {
        json!({"bold":self.bold,"italic":self.italic,"underline":self.underline,"strikethrough":self.strike,"script":if self.script.is_empty(){"baseline"}else{self.script}})
    }
}

#[derive(Debug, Clone, Default)]
struct At {
    text: String,
    link: Option<String>,
    fmt: Option<Fmt>,
    code: bool,
    formula: bool,
}

fn simplify(list: &[At]) -> Vec<At> {
    let mut out = vec![];
    let Some(first) = list.first() else {
        return out;
    };
    let mut cur = first.clone();
    for i in 1..list.len() {
        let a = &list[i];
        if !list[i - 1].formula
            && !a.formula
            && cur.link == a.link
            && cur.fmt == a.fmt
            && cur.code == a.code
        {
            cur.text += &a.text;
        } else {
            let mut done = std::mem::replace(&mut cur, a.clone());
            done.formula = list[i - 1].formula;
            out.push(done);
        }
    }
    if !cur.text.is_empty() {
        cur.formula = list[list.len() - 1].formula;
        out.push(cur);
    }
    out
}

fn normalize_whitespace(list: &[At]) -> Vec<At> {
    let mut kept: Vec<At> = vec![];
    let mut pending = false;
    for at in list {
        if at.text.is_empty() {
            continue;
        }
        let mut core = py_strip(&at.text).to_owned();
        if core.is_empty() {
            pending = true;
            continue;
        }
        if (pending || first_space(&at.text)) && !kept.is_empty() {
            let last = kept.last_mut().unwrap();
            if !(last.code || last.formula) {
                last.text.push(' ')
            } else if !(at.code || at.formula) {
                core.insert(0, ' ')
            } else {
                kept.push(At {
                    text: " ".into(),
                    ..Default::default()
                })
            }
        }
        pending = last_space(&at.text);
        kept.push(At {
            text: core,
            ..at.clone()
        });
    }
    kept
}

fn split_by_newline(list: &[At]) -> Vec<Vec<At>> {
    let mut out = vec![];
    let mut active: Vec<At> = vec![];
    let double: String = [BR, BR].iter().collect();
    for el in list {
        if !el.text.contains(BR) {
            active.push(el.clone());
            continue;
        }
        let subs: Vec<&str> = el.text.split(double.as_str()).collect();
        for (i, t) in subs.iter().enumerate() {
            let t = tight_newlines(&t.replace(BR, "\n"));
            active.push(At {
                text: t,
                ..el.clone()
            });
            if i + 1 < subs.len() {
                out.push(std::mem::take(&mut active));
            }
        }
    }
    if !active.is_empty() {
        out.push(active)
    }
    out
}

fn to_single(list: &[At]) -> At {
    let runs: Vec<&At> = list
        .iter()
        .filter(|a| !py_strip(&a.text).is_empty())
        .collect();
    let mut fmt = runs.first().and_then(|a| a.fmt.clone());
    if runs.iter().any(|a| a.fmt != fmt) {
        fmt = None
    }
    let mut link = runs.first().and_then(|a| a.link.clone());
    if runs.iter().any(|a| a.link != link) {
        link = None
    }
    let text: String = list.iter().map(|a| a.text.as_str()).collect();
    At {
        text: py_strip(&resolve_line_breaks(&text)).to_owned(),
        link,
        fmt,
        code: list.iter().any(|a| a.code),
        formula: false,
    }
}

/// `parse_hyperlink` after `_resolve_relative_path` (no base path): a target
/// with a URL scheme stays as written (docling-core's `AnyUrl` normalizes it
/// when the graph is loaded), others are `Path`s.
fn parse_hyperlink(address: &str) -> Option<String> {
    if address.is_empty() {
        return None;
    }
    match url_scheme(address) {
        Ok(Some(s)) if s.len() > 1 => valid_url(address, &s).then(|| address.to_owned()),
        Err(()) => None,
        _ => Some(posix_path(address)),
    }
}
/// The scheme as Python's `urlsplit` finds it; Err for its ValueErrors.
pub(crate) fn url_scheme(url: &str) -> Result<Option<String>, ()> {
    let url: String = url
        .trim_start_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    let mut scheme = None;
    let mut rest = url.as_str();
    if let Some(i) = url.find(':')
        && i > 0
        && url.as_bytes()[0].is_ascii_alphabetic()
        && url[..i]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    {
        scheme = Some(url[..i].to_ascii_lowercase());
        rest = &url[i + 1..];
    }
    if let Some(r) = rest.strip_prefix("//") {
        let end = r.find(['/', '?', '#']).unwrap_or(r.len());
        let netloc = &r[..end];
        if netloc.contains('[') != netloc.contains(']') {
            return Err(());
        }
    }
    Ok(scheme)
}
/// What pydantic's `AnyUrl` rejects in the links HTML carries: a special
/// scheme with no host, or a port that is not a number up to 65535.
pub(crate) fn valid_url(url: &str, scheme: &str) -> bool {
    if !matches!(scheme, "http" | "https" | "ftp" | "ws" | "wss") {
        return true;
    }
    let rest = &url[scheme.len() + 1..];
    let rest = rest.trim_start_matches(['/', '\\']);
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let auth = rest[..end].rsplit('@').next().unwrap_or("");
    let (host, port) = if auth.starts_with('[') {
        match auth.find(']') {
            Some(i) => (&auth[..=i], auth[i + 1..].strip_prefix(':')),
            None => return false,
        }
    } else {
        match auth.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (auth, None),
        }
    };
    if host.is_empty() || host.chars().any(|c| " <>^|{}\"`".contains(c)) {
        return false;
    }
    port.is_none_or(|p| {
        p.is_empty()
            || (p.chars().all(|c| c.is_ascii_digit()) && p.parse::<u64>().is_ok_and(|n| n <= 65535))
    })
}
/// `str(PurePosixPath(s))`.
pub(crate) fn posix_path(s: &str) -> String {
    let root = if s.starts_with("//") && !s.starts_with("///") {
        "//"
    } else if s.starts_with('/') {
        "/"
    } else {
        ""
    };
    let parts: Vec<&str> = s
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    if parts.is_empty() && root.is_empty() {
        return ".".into();
    }
    format!("{root}{}", parts.join("/"))
}

/// docling's `normalize_code_language` / `detect_code_language`.
pub(crate) mod code_language {
    use fancy_regex::Regex;
    use std::sync::LazyLock;
    const LABELS: &[&str] = &[
        "Ada",
        "Awk",
        "Bash",
        "bc",
        "C",
        "C#",
        "C++",
        "CMake",
        "COBOL",
        "CSS",
        "Ceylon",
        "Clojure",
        "Crystal",
        "Cuda",
        "Cython",
        "D",
        "Dart",
        "dc",
        "Dockerfile",
        "DocLang",
        "Elixir",
        "Erlang",
        "FORTRAN",
        "Forth",
        "Go",
        "HTML",
        "Haskell",
        "Haxe",
        "Java",
        "JavaScript",
        "JSON",
        "Julia",
        "Kotlin",
        "Latex",
        "Lisp",
        "Lua",
        "Matlab",
        "MoonScript",
        "Nim",
        "OCaml",
        "ObjectiveC",
        "Octave",
        "PHP",
        "Pascal",
        "Perl",
        "Prolog",
        "Python",
        "Racket",
        "Ruby",
        "Rust",
        "SML",
        "SQL",
        "Scala",
        "Scheme",
        "Swift",
        "Tikz",
        "TypeScript",
        "unknown",
        "VisualBasic",
        "XML",
        "YAML",
    ];
    const ALIASES: &[(&str, &str)] = &[
        ("py", "Python"),
        ("python2", "Python"),
        ("python3", "Python"),
        ("golang", "Go"),
        ("js", "JavaScript"),
        ("jsx", "JavaScript"),
        ("node", "JavaScript"),
        ("nodejs", "JavaScript"),
        ("ts", "TypeScript"),
        ("tsx", "TypeScript"),
        ("cpp", "C++"),
        ("cxx", "C++"),
        ("cc", "C++"),
        ("cs", "C#"),
        ("csharp", "C#"),
        ("yml", "YAML"),
        ("mysql", "SQL"),
        ("postgres", "SQL"),
        ("postgresql", "SQL"),
        ("psql", "SQL"),
        ("sqlite", "SQL"),
        ("plsql", "SQL"),
        ("tsql", "SQL"),
        ("sh", "Bash"),
        ("shell", "Bash"),
        ("zsh", "Bash"),
        ("rb", "Ruby"),
        ("rs", "Rust"),
        ("kt", "Kotlin"),
        ("kts", "Kotlin"),
        ("objc", "ObjectiveC"),
        ("objective-c", "ObjectiveC"),
        ("tex", "Latex"),
        ("vb", "VisualBasic"),
        ("vbnet", "VisualBasic"),
        ("htm", "HTML"),
        ("html5", "HTML"),
        ("xhtml", "HTML"),
    ];
    pub const PREFIXES: &[&str] = &["language-", "lang-"];
    pub fn normalize(hint: &str) -> &'static str {
        let mut token = crate::pyhtml::py_strip(hint).to_lowercase();
        for p in PREFIXES {
            if let Some(t) = token.strip_prefix(p) {
                token = t.to_owned();
                break;
            }
        }
        if let Some(l) = LABELS.iter().find(|l| l.to_lowercase() == token) {
            return l;
        }
        ALIASES
            .iter()
            .find(|(a, _)| *a == token)
            .map_or("unknown", |(_, l)| l)
    }
    fn re(p: &str) -> Regex {
        Regex::new(p).unwrap()
    }
    static SHEBANG: LazyLock<Regex> =
        LazyLock::new(|| re(r"^#![^\n]*?\b(bash|zsh|sh|node|perl|php|python|ruby)[0-9.]*\b"));
    static PHP: LazyLock<Regex> = LazyLock::new(|| re(r"<\?php\b"));
    static HTML: LazyLock<Regex> =
        LazyLock::new(|| re(r"(?i)<!doctype\s+html\b|</(html|head|body)>|<(head|body)[\s>]"));
    static DOCKER_FROM: LazyLock<Regex> = LazyLock::new(|| re(r"(?im)^[ \t]*FROM\s+\S+"));
    static DOCKER_DIRECTIVE: LazyLock<Regex> =
        LazyLock::new(|| re(r"(?im)^[ \t]*(RUN|CMD|COPY|ADD|ENTRYPOINT|WORKDIR|ENV|EXPOSE)\b"));
    static CPP: LazyLock<Regex> =
        LazyLock::new(|| re(r"\bstd::|\bcout\b|\btemplate\s*<|\bnamespace\b"));
    static C: LazyLock<Regex> =
        LazyLock::new(|| re(r"\bint\s+main\s*\(|\bprintf\s*\(|\bscanf\s*\("));
    static RULES: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
        vec![
            (
                "Go",
                re(
                    r"(?m)^[ \t]*package\s+main\b|\bfunc\s+\(\w+\s+\*?\w+\)|\bfmt\.(Print|Println|Printf)\b",
                ),
            ),
            (
                "Rust",
                re(r"\bfn\s+main\s*\(|\blet\s+mut\b|\bprintln!\s*\(|\bfn\s+\w+[^\n]*->"),
            ),
            (
                "Python",
                re(
                    r"(?m)^[ \t]*def\s+\w+\s*\([^\n]*\)\s*(->[^\n:]+)?:|^[ \t]*elif\b|\b__name__\b|^[ \t]*from\s+\S+\s+import\b",
                ),
            ),
            (
                "Java",
                re(r"\bimport\s+java\.|\bSystem\.out\.print|\bpublic\s+static\s+void\s+main"),
            ),
            (
                "C#",
                re(
                    r"\busing\s+System\b|\bConsole\.(Write|WriteLine)\b|\bnamespace\s+\w+(\.\w+)+\s*[{;]",
                ),
            ),
            (
                "SQL",
                re(concat!(
                    r"(?im)^[ \t]*select\b(?:(?!\bfrom\b)[^\n])*(?:\n[ \t]*)?\bfrom\b",
                    r"(?:(?!\bwhere\b|\bjoin\b|\bgroup\s+by\b|\border\s+by\b|;)[^\n])*",
                    r"(?:\n[ \t]*)?(\bwhere\b|\bjoin\b|\bgroup\s+by\b|\border\s+by\b|;)",
                    r"|^[ \t]*insert\s+into\s+\w+\s*(\(|values\b|select\b)",
                    r"|^[ \t]*update\s+\w+\s+set\b[^\n]*?=",
                    r"|^[ \t]*delete\s+from\s+\w+\s*(\bwhere\b|;)",
                    r"|^[ \t]*create\s+(table|view|index|database)\s+(if\s+not\s+exists\s+)?",
                    r"\w+\s*(\(|as\b)",
                    r"|^[ \t]*alter\s+table\s+\w+\s+(add|drop|modify|alter|rename)\b",
                    r"|^[ \t]*drop\s+(table|view|index|database)\s+(if\s+exists\s+)?\w+\s*;"
                )),
            ),
            (
                "TypeScript",
                re(
                    r"\b(readonly|public|private|protected)\s+\w+\s*:\s*\w+|:\s*(string|number|boolean)(\[\])?\s*[;,)=]",
                ),
            ),
            (
                "JavaScript",
                re(
                    r"\bconsole\.log\s*\(|\brequire\s*\(|\bmodule\.exports\b|\bdocument\.(getElementById|querySelector)\b",
                ),
            ),
        ]
    });
    fn hit(r: &Regex, t: &str) -> bool {
        r.is_match(t).unwrap_or(false)
    }
    pub fn detect(text: &str, hint: Option<&str>) -> &'static str {
        let label = hint.map_or("unknown", normalize);
        if label != "unknown" {
            return label;
        }
        if crate::pyhtml::py_strip(text).is_empty() {
            return "unknown";
        }
        let head = text.trim_start_matches(crate::pyhtml::py_space);
        if let Ok(Some(c)) = SHEBANG.captures(head) {
            return match &c[1] {
                "bash" | "sh" | "zsh" => "Bash",
                "node" => "JavaScript",
                "perl" => "Perl",
                "php" => "PHP",
                "python" => "Python",
                _ => "Ruby",
            };
        }
        if hit(&PHP, text) {
            return "PHP";
        }
        if hit(&HTML, text) {
            return "HTML";
        }
        if hit(&DOCKER_FROM, text) && hit(&DOCKER_DIRECTIVE, text) {
            return "Dockerfile";
        }
        if text.contains("#include") {
            if hit(&CPP, text) {
                return "C++";
            }
            if hit(&C, text) {
                return "C";
            }
        }
        for (label, r) in RULES.iter() {
            if hit(r, text) {
                return label;
            }
        }
        let s = crate::pyhtml::py_strip(text);
        if (s.starts_with('{') || s.starts_with('['))
            && serde_json::from_str::<serde_json::Value>(s).is_ok()
        {
            return "JSON";
        }
        "unknown"
    }
}

/// The DoclingDocument under construction, with docling-core's `add_*` rules.
struct Doc {
    texts: Vec<V>,
    groups: Vec<V>,
    tables: Vec<V>,
    pictures: Vec<V>,
    body: Vec<V>,
}
type Ref = String;

impl Doc {
    fn node(&mut self, r: &str) -> &mut V {
        let (coll, idx) = r
            .trim_start_matches("#/")
            .split_once('/')
            .unwrap_or(("body", "0"));
        let i: usize = idx.parse().unwrap_or(0);
        match coll {
            "texts" => &mut self.texts[i],
            "groups" => &mut self.groups[i],
            "tables" => &mut self.tables[i],
            _ => &mut self.pictures[i],
        }
    }
    fn get(&self, r: &str) -> &V {
        let (coll, idx) = r
            .trim_start_matches("#/")
            .split_once('/')
            .unwrap_or(("body", "0"));
        let i: usize = idx.parse().unwrap_or(0);
        match coll {
            "texts" => &self.texts[i],
            "groups" => &self.groups[i],
            "tables" => &self.tables[i],
            _ => &self.pictures[i],
        }
    }
    fn children_mut(&mut self, parent: Option<&str>) -> &mut Vec<V> {
        match parent {
            None | Some("#/body") => &mut self.body,
            Some(p) => self.node(p)["children"].as_array_mut().unwrap(),
        }
    }
    fn add(&mut self, coll: &str, parent: Option<&str>, mut item: V, layer: &str) -> Ref {
        let len = match coll {
            "texts" => self.texts.len(),
            "groups" => self.groups.len(),
            "tables" => self.tables.len(),
            _ => self.pictures.len(),
        };
        let r = format!("#/{coll}/{len}");
        item["self_ref"] = json!(r);
        item["parent"] = json!({"$ref": parent.unwrap_or("#/body")});
        item["children"] = json!([]);
        item["content_layer"] = json!(layer);
        match coll {
            "texts" => self.texts.push(item),
            "groups" => self.groups.push(item),
            "tables" => self.tables.push(item),
            _ => self.pictures.push(item),
        }
        self.children_mut(parent).push(json!({"$ref": r}));
        r
    }
    fn label(&self, r: &str) -> String {
        self.get(r)["label"].as_str().unwrap_or("").to_owned()
    }
    fn group(&mut self, parent: Option<&str>, label: &str, name: &str, layer: &str) -> Ref {
        self.add("groups", parent, json!({"name":name,"label":label}), layer)
    }
    /// `add_list_item`: a parent that is not a list group gets one first.
    #[allow(clippy::too_many_arguments)]
    fn list_item(
        &mut self,
        parent: Option<&str>,
        text: &str,
        orig: &str,
        enumerated: bool,
        marker: &str,
        at: Option<&At>,
        layer: &str,
    ) -> Ref {
        let parent = match parent {
            Some(p) if self.label(p) == "list" => p.to_owned(),
            p => self.group(p, "list", "group", "body"),
        };
        let mut v = text_json("list_item", text, orig, at);
        v["enumerated"] = json!(enumerated);
        v["marker"] = json!(marker);
        self.add("texts", Some(&parent), v, layer)
    }
}

fn text_json(label: &str, text: &str, orig: &str, at: Option<&At>) -> V {
    json!({
        "label": label, "prov": [], "orig": if orig.is_empty() { text } else { orig }, "text": text,
        "formatting": at.and_then(|a| a.fmt.as_ref()).map(Fmt::json),
        "hyperlink": at.and_then(|a| a.link.clone()),
    })
}
fn floating(label: &str) -> V {
    json!({"label":label,"prov":[],"captions":[],"references":[],"footnotes":[]})
}

struct Backend {
    dom: Dom,
    doc: Doc,
    parents: Vec<Option<Ref>>,
    level: usize,
    hyperlink: Option<String>,
    format_tags: Vec<&'static str>,
    layer: &'static str,
    captioned: HashSet<usize>,
}

impl Backend {
    fn parent(&self, l: usize) -> Option<Ref> {
        self.parents.get(l).cloned().flatten()
    }
    fn set_parent(&mut self, l: usize, r: Option<Ref>) {
        if self.parents.len() <= l {
            self.parents.resize(l + 1, None)
        }
        self.parents[l] = r
    }
    fn cur(&self) -> Option<Ref> {
        self.parent(self.level)
    }
    fn formatting(&self) -> Option<Fmt> {
        let mut f = Fmt::default();
        let mut any = false;
        for t in &self.format_tags {
            match *t {
                "b" | "strong" => f.bold = true,
                "i" | "em" | "var" => f.italic = true,
                "s" | "del" => f.strike = true,
                "u" | "ins" => f.underline = true,
                "sub" => f.script = "sub",
                "sup" => f.script = "super",
                _ => continue,
            }
            any = true;
        }
        any.then_some(f)
    }
    fn with_format<T>(&mut self, tags: &[&'static str], f: impl FnOnce(&mut Self) -> T) -> T {
        let n = self.format_tags.len();
        self.format_tags.extend_from_slice(tags);
        let r = f(self);
        self.format_tags.truncate(n);
        r
    }
    fn with_hyperlink<T>(&mut self, tag: usize, f: impl FnOnce(&mut Self) -> T) -> T {
        let Some(href) = self.dom.attr(tag, "href").map(str::to_owned) else {
            return f(self);
        };
        let old = self.hyperlink.clone();
        if !href.is_empty() {
            let loc = py_strip(&href);
            let loc = loc.strip_prefix("file://").unwrap_or(loc);
            self.hyperlink = parse_hyperlink(loc);
        }
        let r = f(self);
        self.hyperlink = old;
        r
    }

    // --- visibility and checkboxes
    fn invisible(&self, n: usize) -> bool {
        if self.dom.has_attr(n, "hidden") {
            return true;
        }
        if let Some(a) = self.dom.attr(n, "aria-hidden")
            && matches!(py_strip(a).to_lowercase().as_str(), "true" | "1" | "yes")
        {
            return true;
        }
        if let Some(style) = self.dom.attr(n, "style")
            && !py_strip(style).is_empty()
        {
            let s: String = style
                .to_lowercase()
                .chars()
                .filter(|c| !py_space(*c))
                .collect();
            if s.contains("display:none")
                || s.contains("visibility:hidden")
                || s.contains("visibility:collapse")
            {
                return true;
            }
            let mut from = 0;
            while let Some(i) = s[from..].find("opacity:0") {
                let after = from + i + "opacity:0".len();
                if after == s.len() || s[after..].starts_with(';') {
                    return true;
                }
                from = after;
            }
        }
        false
    }
    fn classes(&self, n: usize) -> Vec<String> {
        self.dom.classes(n).into_iter().map(String::from).collect()
    }
    fn custom_checkbox(&self, n: usize) -> bool {
        self.dom.is_tag(n)
            && self
                .dom
                .classes(n)
                .iter()
                .any(|c| CUSTOM_CHECKBOX.contains(c))
    }
    fn input_checkbox(&self, n: usize) -> bool {
        self.dom.name(n) == "input"
            && matches!(
                py_strip(self.dom.attr(n, "type").unwrap_or(""))
                    .to_lowercase()
                    .as_str(),
                "checkbox" | "radio"
            )
    }
    fn checkbox_like(&self, n: usize) -> bool {
        self.input_checkbox(n) || self.custom_checkbox(n)
    }
    fn checkbox_label_container(&self, n: usize) -> bool {
        self.dom
            .classes(n)
            .iter()
            .any(|c| CHECKBOX_CONTAINER.contains(c))
            && self
                .dom
                .child_tags(n)
                .into_iter()
                .any(|c| self.checkbox_like(c))
    }
    fn checkbox_label_tag(&self, n: usize) -> bool {
        if self.checkbox_like(n) {
            return false;
        }
        if self.dom.classes(n).contains(&"checkbox-label") {
            return true;
        }
        self.dom
            .parent(n)
            .is_some_and(|p| self.dom.is_tag(p) && self.checkbox_label_container(p))
    }
    fn form_semantic(&self, n: usize) -> bool {
        let Some(id) = self.dom.attr(n, "id").filter(|s| !s.is_empty()) else {
            return false;
        };
        let Some(rest) = id.strip_prefix("key") else {
            return false;
        };
        let an = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric());
        if an(rest) {
            return true;
        }
        if let Some(k) = rest.strip_suffix("_marker")
            && an(k)
        {
            return true;
        }
        // key<id>_value<id>: the key id has no underscore, so split at the first one.
        if let Some((k, v)) = rest.split_once("_value") {
            return an(k) && an(v);
        }
        false
    }
    fn checkbox_checked(&self, n: usize) -> bool {
        if self.input_checkbox(n) {
            if self.dom.has_attr(n, "checked") {
                return true;
            }
            let a = py_strip(self.dom.attr(n, "aria-checked").unwrap_or("")).to_lowercase();
            return matches!(a.as_str(), "true" | "1" | "yes" | "on");
        }
        if self.dom.classes(n).contains(&"checked") {
            return true;
        }
        for key in ["aria-checked", "data-checked"] {
            let a = py_strip(self.dom.attr(n, key).unwrap_or("")).to_lowercase();
            if matches!(a.as_str(), "true" | "1" | "yes" | "on") {
                return true;
            }
        }
        let text: String = get_text(&self.dom, n)
            .chars()
            .filter(|c| !py_space(*c))
            .collect();
        CHECKBOX_MARKS.contains(&text.to_lowercase().as_str())
    }
    fn checkbox_label(&self, n: usize) -> Option<&'static str> {
        if !self.checkbox_like(n) {
            return None;
        }
        Some(if self.checkbox_checked(n) {
            "checkbox_selected"
        } else {
            "checkbox_unselected"
        })
    }
    fn normalize_checkbox_text(text: &str) -> String {
        let compact = py_strip(&collapse_ws(text)).to_owned();
        if compact.is_empty() || CHECKBOX_MARKS.contains(&compact.to_lowercase().as_str()) {
            return String::new();
        }
        clean_unicode(&compact)
    }
    fn checkbox_text(&self, cb: usize) -> String {
        let parent = self.dom.parent(cb).filter(|&p| self.dom.is_tag(p));
        if self.dom.name(cb) == "input" {
            let mut labels: Vec<usize> = vec![];
            let add = |l: usize, labels: &mut Vec<usize>| {
                if !labels.contains(&l) {
                    labels.push(l)
                }
            };
            if let Some(id) = self.dom.attr(cb, "id").filter(|s| !s.is_empty()) {
                for l in self.dom.find_all(ROOT, &["label"]) {
                    if self.dom.attr(l, "for") == Some(id) {
                        add(l, &mut labels)
                    }
                }
                if let Some(p) = parent {
                    for s in self.dom.child_tags(p) {
                        if self.dom.name(s) == "label" && self.dom.attr(s, "for") == Some(id) {
                            add(s, &mut labels)
                        }
                    }
                }
            }
            if let Some(l) = self.dom.find_parent(cb, &["label"]) {
                add(l, &mut labels)
            }
            if let Some(ids) = self.dom.attr(cb, "aria-labelledby") {
                for id in ids.split(py_space).filter(|s| !s.is_empty()) {
                    if let Some(t) = self
                        .dom
                        .descendants(ROOT)
                        .into_iter()
                        .find(|&d| self.dom.attr(d, "id") == Some(id))
                    {
                        add(t, &mut labels)
                    }
                }
            }
            let texts: Vec<String> = labels
                .iter()
                .map(|&l| Self::normalize_checkbox_text(&get_text(&self.dom, l)))
                .filter(|t| !t.is_empty())
                .collect();
            if !texts.is_empty() {
                return texts.join(" ");
            }
        }
        if let Some(p) = parent {
            let classes = self.classes(p);
            if classes.iter().any(|c| c == "checkbox-container") {
                let texts: Vec<String> = self
                    .dom
                    .child_tags(p)
                    .into_iter()
                    .filter(|&s| s != cb && self.dom.classes(s).contains(&"checkbox-label"))
                    .map(|s| Self::normalize_checkbox_text(&get_text(&self.dom, s)))
                    .filter(|t| !t.is_empty())
                    .collect();
                if !texts.is_empty() {
                    return texts.join(" ");
                }
            }
            if classes
                .iter()
                .any(|c| matches!(c.as_str(), "checkbox-item" | "checkbox-option" | "option"))
            {
                let text = Self::normalize_checkbox_text(&text_excluding(&self.dom, p, cb));
                if !text.is_empty() {
                    return text;
                }
            }
        }
        if self.dom.name(cb) != "input" {
            let text = Self::normalize_checkbox_text(&get_text(&self.dom, cb));
            if !text.is_empty() {
                return text;
            }
        }
        String::new()
    }

    // --- text extraction
    fn extract(
        &mut self,
        item: usize,
        ignore_list: bool,
        find_parent: bool,
        keep_newlines: bool,
    ) -> Vec<At> {
        if find_parent {
            let tags: Vec<&'static str> = FORMAT_TAGS
                .iter()
                .copied()
                .filter(|t| self.dom.parents(item).any(|p| self.dom.name(p) == *t))
                .collect();
            let anchor = self.dom.parents(item).find(|&p| {
                self.dom.name(p) == "a" && self.dom.attr(p, "href").is_some_and(|h| !h.is_empty())
            });
            if let Some(a) = anchor {
                return self.with_format(&tags, |s| {
                    s.with_hyperlink(a, |s| s.extract(item, ignore_list, false, false))
                });
            }
        }
        if let Some((raw, kind)) = self.dom.text(item) {
            if kind != TextKind::Normal {
                return vec![];
            }
            let raw = raw.to_owned();
            if let Some(p) = self.dom.parent(item)
                && self.dom.is_tag(p)
                && (self.invisible(p) || self.checkbox_label_container(p))
            {
                return vec![];
            }
            let text = if keep_newlines {
                raw.clone()
            } else {
                collapse_ws(&raw)
            };
            let code = self.format_tags.iter().any(|t| CODE_TAGS.contains(t));
            if !text.is_empty() {
                return vec![At {
                    text,
                    link: self.hyperlink.clone(),
                    fmt: self.formatting(),
                    code,
                    formula: false,
                }];
            }
            if keep_newlines && raw.trim_matches(['\n', '\r']).is_empty() {
                return vec![At {
                    text: "\n".into(),
                    link: self.hyperlink.clone(),
                    fmt: self.formatting(),
                    code,
                    formula: false,
                }];
            }
            return vec![];
        }
        let tag = item;
        if self.invisible(tag) || self.checkbox_like(tag) || self.checkbox_label_tag(tag) {
            return vec![];
        }
        let name = self.dom.name(tag).to_owned();
        if ignore_list
            && name == "figcaption"
            && let Some(p) = self.dom.parent(tag)
            && self.dom.name(p) == "figure"
            && !self.dom.find_all(p, &["img"]).is_empty()
        {
            return vec![];
        }
        if name == "span"
            && let Some(tex) = self.dom.attr(tag, "data-math-tex")
            && !py_strip(tex).is_empty()
        {
            return vec![At {
                text: py_strip(tex).to_owned(),
                link: self.hyperlink.clone(),
                fmt: self.formatting(),
                code: false,
                formula: true,
            }];
        }
        let mut result: Vec<At> = vec![];
        let mut edges: Vec<usize> = vec![];
        if !ignore_list || !(LIST_TAGS.contains(&name.as_str()) || name == "table") {
            for child in self.dom.children(tag).to_vec() {
                let cname = self.dom.name(child).to_owned();
                if let Some(&f) = FORMAT_TAGS.iter().find(|&&t| t == cname) {
                    let r = self.with_format(&[f], |s| {
                        s.extract(child, ignore_list, false, keep_newlines)
                    });
                    result.extend(r);
                } else if self.dom.is_tag(child) && cname == "a" {
                    let r = self.with_hyperlink(child, |s| {
                        s.extract(child, ignore_list, false, keep_newlines)
                    });
                    result.extend(r);
                } else {
                    let r = self.extract(child, ignore_list, false, keep_newlines);
                    if PARA_BREAKERS.contains(&cname.as_str()) {
                        edges.push(result.len());
                        edges.push(result.len() + r.len());
                    }
                    result.extend(r);
                }
            }
        }
        if !keep_newlines {
            edges.sort();
            edges.dedup();
            for i in edges {
                if 0 < i
                    && i < result.len()
                    && !last_space(&result[i - 1].text)
                    && !first_space(&result[i].text)
                {
                    result[i - 1].text.push(' ')
                }
            }
        }
        result
    }

    // --- emitting runs
    fn inline_group(&mut self, n: usize, force: bool) -> Option<Ref> {
        if !force && n <= 1 {
            return None;
        }
        let g = self
            .doc
            .group(self.cur().as_deref(), "inline", "group", self.layer);
        self.set_parent(self.level + 1, Some(g.clone()));
        self.level += 1;
        Some(g)
    }
    fn end_inline_group(&mut self, g: &Option<Ref>) {
        if g.is_some() {
            self.set_parent(self.level, None);
            self.level -= 1;
        }
    }
    fn add_text(
        &mut self,
        label: &str,
        text: &str,
        orig: &str,
        at: Option<&At>,
        parent: Option<&str>,
    ) -> Ref {
        let v = text_json(label, text, orig, at);
        self.doc.add("texts", parent, v, self.layer)
    }
    fn add_code(&mut self, text: &str, orig: &str, lang: &str, at: Option<&At>) -> Ref {
        let mut v = floating("code");
        let t = text_json("code", text, orig, at);
        for k in ["orig", "text", "formatting", "hyperlink"] {
            v[k] = t[k].clone()
        }
        v["code_language"] = json!(lang);
        let p = self.cur();
        self.doc.add("texts", p.as_deref(), v, self.layer)
    }
    /// Emit normalized runs as text and code items (in an inline group when
    /// there are several); returns the refs the caller records.
    fn emit_runs(&mut self, part: &[At], force: bool) -> Vec<Ref> {
        let mut refs = vec![];
        let g = self.inline_group(part.len(), force);
        for at in part {
            if at.text.is_empty() {
                continue;
            }
            let clean = clean_unicode(&at.text);
            let r = if at.code {
                self.add_code(&clean, &at.text, "unknown", Some(at))
            } else {
                let p = self.cur();
                self.add_text(
                    if at.formula { "formula" } else { "text" },
                    &clean,
                    &at.text,
                    Some(at),
                    p.as_deref(),
                )
            };
            if g.is_none() {
                refs.push(r)
            }
        }
        self.end_inline_group(&g);
        if let Some(g) = g {
            refs.push(g)
        }
        refs
    }

    // --- walking
    fn walk(&mut self, element: usize, skip: &[&str]) -> Vec<Ref> {
        let nodes = self.dom.children(element).to_vec();
        self.walk_nodes(element, &nodes, skip)
    }
    fn flush(&mut self, element: usize, buffer: &mut Vec<At>, refs: &mut Vec<Ref>) {
        if buffer.is_empty() {
            return;
        }
        let list = simplify(buffer);
        let parts = split_by_newline(&list);
        buffer.clear();
        if list.iter().all(|a| a.text.is_empty()) {
            return;
        }
        for part in parts {
            let part = normalize_whitespace(&part);
            let force =
                part.len() == 1 && part[0].code && !matches!(self.dom.name(element), "p" | "pre");
            refs.extend(self.emit_runs(&part, force));
        }
    }
    fn walk_nodes(&mut self, element: usize, nodes: &[usize], skip: &[&str]) -> Vec<Ref> {
        let mut refs: Vec<Ref> = vec![];
        let mut buffer: Vec<At> = vec![];
        for &node in nodes {
            if self.dom.is_tag(node) {
                let name = self.dom.name(node).to_lowercase();
                if skip.contains(&name.as_str()) {
                    self.flush(element, &mut buffer, &mut refs);
                    continue;
                }
                if self.invisible(node) {
                    if name == "br" {
                        self.flush(element, &mut buffer, &mut refs);
                    }
                    continue;
                }
                let block_desc = self.dom.descendants(node).into_iter().any(|d| {
                    self.dom.is_tag(d)
                        && (BLOCK_TAGS.contains(&self.dom.name(d))
                            || self.dom.name(d) == "input"
                            || self.custom_checkbox(d))
                });
                if self.classes(node).iter().any(|c| c == "info-text") && !self.form_semantic(node)
                {
                    self.flush(element, &mut buffer, &mut refs);
                    let raw = get_text(&self.dom, node);
                    let clean = clean_unicode(py_strip(&collapse_ws(&raw)));
                    if !clean.is_empty() {
                        let p = self.cur();
                        refs.push(self.add_text("text", &clean, &raw, None, p.as_deref()));
                    }
                    continue;
                }
                if self.custom_checkbox(node) {
                    self.flush(element, &mut buffer, &mut refs);
                    refs.extend(self.emit_custom_checkbox(node));
                    continue;
                }
                if name == "img" {
                    self.flush(element, &mut buffer, &mut refs);
                    refs.push(self.emit_image(node));
                } else if name == "input" {
                    self.flush(element, &mut buffer, &mut refs);
                    refs.extend(self.emit_input(node));
                } else if let Some(&f) = FORMAT_TAGS.iter().find(|&&t| t == name) {
                    if block_desc {
                        self.flush(element, &mut buffer, &mut refs);
                        let r = self.with_format(&[f], |s| s.walk(node, &[]));
                        refs.extend(r);
                    } else {
                        let r = self.with_format(&[f], |s| s.extract(node, false, true, false));
                        buffer.extend(r);
                    }
                } else if name == "a" {
                    if block_desc {
                        self.flush(element, &mut buffer, &mut refs);
                        let r = self.with_hyperlink(node, |s| s.walk(node, &[]));
                        refs.extend(r);
                    } else {
                        let r = self.with_hyperlink(node, |s| s.extract(node, false, true, false));
                        buffer.extend(r);
                    }
                } else if BLOCK_TAGS.contains(&name.as_str()) {
                    self.flush(element, &mut buffer, &mut refs);
                    refs.extend(self.handle_block(node));
                } else if block_desc {
                    self.flush(element, &mut buffer, &mut refs);
                    refs.extend(self.walk(node, &[]));
                } else if INLINE_HTML_TAGS.contains(&name.as_str())
                    || (name == "div" && inline_display(self.dom.attr(node, "style")))
                {
                    let r = self.extract(node, false, true, false);
                    buffer.extend(r);
                } else {
                    self.flush(element, &mut buffer, &mut refs);
                    refs.extend(self.walk(node, &[]));
                }
            } else if let Some(t) = self.dom.plain_text(node) {
                if t.trim_matches(['\n', '\r']).is_empty() {
                    let in_cell = self
                        .dom
                        .parent(node)
                        .is_some_and(|p| matches!(self.dom.name(p), "td" | "th"));
                    if in_cell && t.contains('\n') {
                        self.flush(element, &mut buffer, &mut refs);
                    }
                    continue;
                }
                let r = self.extract(node, false, true, false);
                buffer.extend(r);
            }
        }
        self.flush(element, &mut buffer, &mut refs);
        refs
    }

    fn handle_block(&mut self, tag: usize) -> Vec<Ref> {
        let name = self.dom.name(tag).to_lowercase();
        let mut refs = vec![];
        match name.as_str() {
            "figure" => {
                refs.extend(self.walk(tag, &["figcaption"]));
                let image = refs.iter().any(|r| r.starts_with("#/pictures/"));
                if !image
                    && !self.captioned.contains(&tag)
                    && let Some(cap) = self
                        .dom
                        .child_tags(tag)
                        .into_iter()
                        .find(|&c| self.dom.name(c) == "figcaption")
                    && let Some(c) = self.emit_caption(cap)
                    && let Some(first) = refs.first()
                    && first.starts_with("#/tables/")
                {
                    let first = first.clone();
                    self.doc.node(&first)["captions"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"$ref": c}));
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => refs.extend(self.handle_heading(tag)),
            "ul" | "ol" | "dl" => refs.extend(self.handle_list(tag)),
            "p" | "address" | "summary" => {
                let list = self.extract(tag, false, true, false);
                let list = simplify(&list);
                for part in split_by_newline(&list) {
                    let part = normalize_whitespace(&part);
                    refs.extend(self.emit_runs(&part, false));
                }
                for img in self.dom.find_all(tag, &["img"]) {
                    self.emit_image(img);
                }
                for input in self.dom.find_all(tag, &["input"]) {
                    refs.extend(self.emit_input(input));
                }
                for cb in self.dom.descendants(tag) {
                    if self.custom_checkbox(cb) {
                        refs.extend(self.emit_custom_checkbox(cb));
                    }
                }
            }
            "table" => {
                let (rows, cols) = self.table_row_col(tag);
                let cap = self
                    .dom
                    .child_tags(tag)
                    .into_iter()
                    .find(|&c| self.dom.name(c) == "caption")
                    .and_then(|c| self.emit_caption(c));
                let mut v = floating("table");
                v["annotations"] = json!([]);
                v["data"] = json!({"table_cells": [], "num_rows": rows, "num_cols": cols});
                if let Some(c) = cap {
                    v["captions"] = json!([{"$ref": c}]);
                }
                let p = self.cur();
                let t = self.doc.add("tables", p.as_deref(), v, self.layer);
                refs.push(t.clone());
                self.parse_table_data(tag, &t, rows, cols);
            }
            "stamp" | "signature" => {
                let class = if name == "stamp" {
                    "stamp"
                } else {
                    "signature"
                };
                let mut v = floating("picture");
                v["annotations"] = json!([]);
                v["image"] = V::Null;
                v["meta"] = json!({"classification":{"predictions":[{"class_name":class}]}});
                let p = self.cur();
                let pic = self.doc.add("pictures", p.as_deref(), v, self.layer);
                let text = py_strip(&get_text(&self.dom, tag)).to_owned();
                let v = text_json("text", &clean_unicode(&text), &text, None);
                self.doc.add("texts", Some(&pic), v, "body");
            }
            "pre" => {
                let list = self.extract(tag, false, true, true);
                let list: Vec<At> = list.into_iter().map(|a| At { code: false, ..a }).collect();
                let mut list = simplify(&list);
                if !list.is_empty() {
                    let t = list[0].text.trim_start_matches('\n').to_owned();
                    list[0].text = t;
                    let last = list.len() - 1;
                    let t = list[last].text.trim_end_matches(py_space).to_owned();
                    list[last].text = t;
                }
                let hint = self.code_language_hint(tag);
                let g = self.inline_group(list.len(), false);
                let n = list.len();
                for (i, at) in list.iter().enumerate() {
                    let orig = at.text.replace(BR, "\n");
                    if orig.is_empty() {
                        continue;
                    }
                    if at.text.contains(BR) && py_strip(&orig).is_empty() {
                        if 0 < i && i + 1 < n {
                            let p = self.cur();
                            self.add_text("text", "\n", "", None, p.as_deref());
                        }
                        continue;
                    }
                    let clean = clean_unicode(&orig);
                    let lang = code_language::detect(&clean, hint.as_deref());
                    let r = self.add_code(&clean, &orig, lang, Some(at));
                    if g.is_none() {
                        refs.push(r)
                    }
                }
                self.end_inline_group(&g);
                if let Some(g) = g {
                    refs.push(g)
                }
            }
            "footer" => {
                let old = self.layer;
                self.layer = "furniture";
                let p = self.cur();
                let g = self
                    .doc
                    .group(p.as_deref(), "section", "footer", self.layer);
                self.set_parent(self.level + 1, Some(g));
                self.level += 1;
                self.walk(tag, &[]);
                self.set_parent(self.level + 1, None);
                self.level -= 1;
                self.layer = old;
            }
            "details" => {
                let p = self.cur();
                let g = self
                    .doc
                    .group(p.as_deref(), "section", "details", self.layer);
                self.set_parent(self.level + 1, Some(g.clone()));
                self.level += 1;
                self.walk(tag, &[]);
                self.set_parent(self.level + 1, None);
                self.level -= 1;
                refs.push(g);
            }
            _ => {}
        }
        refs
    }

    fn code_language_hint(&self, tag: usize) -> Option<String> {
        let mut tokens: Vec<String> = self.classes(tag);
        for c in self.dom.find_all(tag, &["code"]) {
            tokens.extend(self.classes(c));
        }
        tokens.sort();
        tokens.dedup();
        let (prefixed, bare): (Vec<String>, Vec<String>) = tokens.into_iter().partition(|t| {
            let l = t.to_lowercase();
            code_language::PREFIXES.iter().any(|p| l.starts_with(p))
        });
        prefixed
            .into_iter()
            .chain(bare)
            .find(|t| code_language::normalize(t) != "unknown")
    }

    fn handle_heading(&mut self, tag: usize) -> Vec<Ref> {
        self.layer = "body";
        let level: usize = (self.dom.name(tag).as_bytes()[1] - b'0') as usize;
        let list = self.extract(tag, false, true, false);
        let at = to_single(&normalize_whitespace(&list));
        let clean = clean_unicode(&at.text);
        let mut refs = vec![];
        if level == 1 {
            for p in self.parents.iter_mut() {
                *p = None
            }
            self.level = 0;
            let v = text_json("title", &clean, "", Some(&at));
            let t = self.doc.add("texts", None, v, self.layer);
            self.set_parent(1, Some(t.clone()));
            refs.push(t);
        } else {
            let level = level - 1;
            if level > self.level {
                for i in self.level..level {
                    let p = self.parent(i);
                    let g = self.doc.group(
                        p.as_deref(),
                        "section",
                        &format!("header-{}", i + 1),
                        self.layer,
                    );
                    self.set_parent(i + 1, Some(g));
                }
                self.level = level;
            } else if level < self.level {
                for k in level + 2..self.parents.len() {
                    self.parents[k] = None
                }
                self.level = level;
            }
            let mut v = text_json("section_header", &clean, &at.text, Some(&at));
            v["level"] = json!(self.level);
            let p = self.parent(self.level);
            let h = self.doc.add("texts", p.as_deref(), v, self.layer);
            self.set_parent(self.level + 1, Some(h.clone()));
            refs.push(h);
        }
        self.level += 1;
        for img in self.dom.find_all(tag, &["img"]) {
            refs.push(self.emit_image(img));
        }
        refs
    }

    fn has_list_ancestor(&self, elem: usize, boundary: usize) -> bool {
        for p in self.dom.parents(elem) {
            if p == boundary {
                return false;
            }
            if LIST_TAGS.contains(&self.dom.name(p)) {
                return true;
            }
        }
        false
    }
    fn process_nested(&mut self, elem: usize, li: usize, seen: &mut HashSet<usize>) {
        if !seen.insert(elem) || !self.dom.is_tag(elem) {
            return;
        }
        let name = self.dom.name(elem).to_owned();
        if name == "img" {
            self.emit_image(elem);
        } else if LIST_TAGS.contains(&name.as_str()) {
            if !self.has_list_ancestor(elem, li) {
                self.handle_block(elem);
                self.set_parent(self.level + 1, None);
            }
        } else if name == "table" {
            self.handle_block(elem);
            self.set_parent(self.level + 1, None);
        } else {
            for c in self.dom.children(elem).to_vec() {
                self.process_nested(c, li, seen)
            }
        }
    }
    fn process_item_content(&mut self, li: usize) {
        let mut seen = HashSet::new();
        for c in self.dom.children(li).to_vec() {
            self.process_nested(c, li, &mut seen)
        }
    }
    fn with_item<T>(&mut self, item: Option<Ref>, f: impl FnOnce(&mut Self) -> T) -> T {
        match item {
            Some(i) => {
                self.set_parent(self.level + 1, Some(i));
                self.level += 1;
                let r = f(self);
                self.set_parent(self.level + 1, None);
                self.level -= 1;
                r
            }
            None => f(self),
        }
    }

    fn add_list_item_with_content(
        &mut self,
        tag: usize,
        parent: Option<&str>,
        enumerated: bool,
        marker: &str,
        bold: bool,
    ) -> Option<Ref> {
        let parts = self.extract(tag, true, true, false);
        let min = normalize_whitespace(&simplify(&parts));
        let joined: String = min.iter().map(|a| a.text.as_str()).collect();
        let item_text = py_strip(&resolve_line_breaks(&joined)).to_owned();
        if item_text.is_empty() {
            return None;
        }
        let with_bold = |f: &Option<Fmt>| -> Option<Fmt> {
            if bold {
                let mut f = f.clone().unwrap_or_default();
                f.bold = true;
                Some(f)
            } else {
                f.clone()
            }
        };
        if min.len() > 1 || min[0].formula {
            let item = self
                .doc
                .list_item(parent, "", "", enumerated, marker, None, self.layer);
            self.set_parent(self.level + 1, Some(item.clone()));
            self.level += 1;
            let g = self.inline_group(min.len(), false);
            let mut texts: Vec<String> = min.iter().map(|a| resolve_line_breaks(&a.text)).collect();
            let blank: Vec<usize> = (0..texts.len())
                .filter(|&i| !py_strip(&texts[i]).is_empty())
                .collect();
            let (first, last) = (blank[0], *blank.last().unwrap());
            texts[first] = texts[first].trim_start_matches(py_space).to_owned();
            texts[last] = texts[last].trim_end_matches(py_space).to_owned();
            for (i, at) in min.iter().enumerate() {
                let t = &texts[i];
                if t.is_empty() || i < first || i > last {
                    continue;
                }
                let clean = clean_unicode(t);
                let a = At {
                    fmt: with_bold(&at.fmt),
                    ..at.clone()
                };
                if at.code {
                    self.add_code(&clean, t, "unknown", Some(&a));
                } else {
                    let p = self.cur();
                    self.add_text(
                        if at.formula { "formula" } else { "text" },
                        &clean,
                        t,
                        Some(&a),
                        p.as_deref(),
                    );
                }
            }
            self.end_inline_group(&g);
            self.set_parent(self.level, None);
            self.level -= 1;
            Some(item)
        } else {
            let at = &min[0];
            let text = py_strip(&resolve_line_breaks(&collapse_ws(&at.text))).to_owned();
            let clean = clean_unicode(&text);
            let a = At {
                fmt: with_bold(&at.fmt),
                ..at.clone()
            };
            Some(self.doc.list_item(
                parent,
                &clean,
                &text,
                enumerated,
                marker,
                Some(&a),
                self.layer,
            ))
        }
    }

    fn handle_list(&mut self, tag: usize) -> Vec<Ref> {
        let mut refs: Vec<Ref> = vec![];
        let tname = self.dom.name(tag).to_lowercase();
        let ordered = tname == "ol";
        let description = tname == "dl";
        let mut start: Option<u64> = None;
        let name = if description {
            "description list".to_owned()
        } else if ordered {
            start = self.dom.attr(tag, "start").and_then(parse_ol_start);
            format!(
                "ordered list{}",
                start.map(|s| format!(" start {s}")).unwrap_or_default()
            )
        } else {
            "list".to_owned()
        };
        let contents = self.dom.children(tag).to_vec();
        let mut leading: Vec<usize> = vec![];
        if !description {
            leading = contents
                .iter()
                .copied()
                .take_while(|&c| !(self.dom.is_tag(c) && self.dom.name(c) == "li"))
                .collect();
            let r = self.walk_nodes(tag, &leading, &[]);
            refs.extend(r);
        }
        let open = |s: &mut Self, refs: &mut Vec<Ref>, group_start: Option<u64>| -> Ref {
            let n = match group_start {
                Some(g) if ordered => format!("ordered list start {g}"),
                _ => name.clone(),
            };
            let p = s.cur();
            let g = s.doc.group(p.as_deref(), "list", &n, s.layer);
            refs.push(g.clone());
            s.set_parent(s.level + 1, Some(g.clone()));
            s.level += 1;
            g
        };
        if !ordered && !description && self.invisible_wrapper_list(tag) {
            for li in self.dom.child_tags(tag) {
                if self.dom.name(li) != "li" {
                    continue;
                }
                for sub in self.dom.child_tags(li) {
                    if LIST_TAGS.contains(&self.dom.name(sub)) {
                        self.handle_block(sub);
                    }
                }
            }
            return refs;
        }
        let mut list_group = Some(open(self, &mut refs, start));
        let mut counter: u64 = 0;
        if description {
            let mut current_dt: Option<Ref> = None;
            let mut dd_group: Option<Ref> = None;
            let group = list_group.clone().unwrap();
            for child in self.description_children(tag) {
                match self.dom.name(child) {
                    "dt" => {
                        dd_group = None;
                        current_dt =
                            self.add_list_item_with_content(child, Some(&group), false, "", true);
                        if let Some(dt) = &current_dt {
                            self.set_parent(self.level + 1, Some(dt.clone()));
                        }
                        let nested: Vec<usize> = self
                            .dom
                            .child_tags(child)
                            .into_iter()
                            .filter(|&c| self.dom.name(c) == "dl")
                            .collect();
                        self.with_item(current_dt.clone(), |s| {
                            for n in nested {
                                s.handle_list(n);
                            }
                        });
                    }
                    "dd" => {
                        let nested_dl = self
                            .dom
                            .child_tags(child)
                            .into_iter()
                            .any(|c| self.dom.name(c) == "dl");
                        if nested_dl && current_dt.is_some() {
                            dd_group = None;
                            self.with_item(current_dt.clone(), |s| s.process_item_content(child));
                        } else {
                            if dd_group.is_none()
                                && let Some(dt) = &current_dt
                            {
                                dd_group = Some(self.doc.group(
                                    Some(dt),
                                    "list",
                                    "descriptions",
                                    self.layer,
                                ));
                            }
                            let dd_parent = dd_group.clone().unwrap_or(group.clone());
                            let item = self.add_list_item_with_content(
                                child,
                                Some(&dd_parent),
                                false,
                                "",
                                false,
                            );
                            let content_parent = item.or(Some(dd_parent));
                            self.with_item(content_parent, |s| s.process_item_content(child));
                        }
                    }
                    _ => {}
                }
            }
            self.set_parent(self.level + 1, None);
            self.level -= 1;
            return refs;
        }
        let mut prev_item: Option<Ref> = None;
        for &li in &contents[leading.len()..] {
            if let Some((t, kind)) = self.dom.text(li)
                && (kind != TextKind::Normal || py_strip(t).is_empty())
            {
                continue;
            }
            if !(self.dom.is_tag(li) && self.dom.name(li) == "li") {
                if self.dom.is_tag(li)
                    && matches!(self.dom.name(li), "ul" | "ol")
                    && prev_item.is_some()
                {
                    self.with_item(prev_item.clone(), |s| {
                        s.walk_nodes(tag, &[li], &[]);
                    });
                } else {
                    if list_group.is_some() {
                        self.set_parent(self.level + 1, None);
                        self.level -= 1;
                    }
                    let parent = self.cur();
                    let count = |s: &Self| s.doc_children_len(parent.as_deref());
                    let before = count(self);
                    let r = self.walk_nodes(tag, &[li], &[]);
                    refs.extend(r);
                    if list_group.is_some() && count(self) == before {
                        self.set_parent(self.level + 1, list_group.clone());
                        self.level += 1;
                    } else {
                        list_group = None;
                        prev_item = None;
                    }
                }
                continue;
            }
            if list_group.is_none() {
                if ordered && start.is_none() {
                    start = Some(1)
                }
                list_group = Some(open(self, &mut refs, start.map(|s| s + counter)));
            }
            let marker = self.list_style_marker(li).unwrap_or_else(|| match start {
                Some(s) if ordered => format!("{}.", s + counter),
                _ => String::new(),
            });
            let inputs: Vec<usize> = self
                .dom
                .find_all(li, &["input"])
                .into_iter()
                .filter(|&i| self.dom.find_parent(i, &["li"]) == Some(li))
                .collect();
            let checkboxes: Vec<usize> = self
                .dom
                .descendants(li)
                .into_iter()
                .filter(|&c| {
                    self.custom_checkbox(c) && self.dom.find_parent(c, &["li"]) == Some(li)
                })
                .collect();
            let task = !inputs.is_empty()
                && checkboxes.is_empty()
                && inputs.iter().all(|&i| self.input_checkbox(i))
                && self.dom.find_all(li, BLOCK_TAGS).is_empty();
            let mut item = None;
            let group = list_group.clone();
            if !task {
                item =
                    self.add_list_item_with_content(li, group.as_deref(), ordered, &marker, false);
                if item.is_none()
                    && self
                        .dom
                        .find_all(li, &["table", "img"])
                        .into_iter()
                        .any(|e| !self.has_list_ancestor(e, li))
                {
                    item = Some(self.doc.list_item(
                        group.as_deref(),
                        "",
                        "",
                        ordered,
                        &marker,
                        None,
                        self.layer,
                    ));
                }
            }
            if item.is_some() {
                counter += 1;
                prev_item = item.clone();
            }
            if item.is_some() || !inputs.is_empty() || !checkboxes.is_empty() {
                if task {
                    for i in inputs {
                        self.emit_input(i);
                    }
                    continue;
                }
                self.with_item(item, |s| {
                    for &i in &inputs {
                        s.emit_input(i);
                    }
                    for &c in &checkboxes {
                        s.emit_custom_checkbox(c);
                    }
                    s.process_item_content(li);
                });
            } else {
                for sub in self.dom.find_all(li, LIST_TAGS) {
                    if !self.has_list_ancestor(sub, li) {
                        self.handle_block(sub);
                    }
                }
            }
        }
        if list_group.is_some() {
            self.set_parent(self.level + 1, None);
            self.level -= 1;
        }
        refs
    }
    fn doc_children_len(&self, parent: Option<&str>) -> usize {
        match parent {
            None | Some("#/body") => self.doc.body.len(),
            Some(p) => self.doc.get(p)["children"].as_array().map_or(0, Vec::len),
        }
    }
    fn description_children(&self, dl: usize) -> Vec<usize> {
        let mut out = vec![];
        for c in self.dom.child_tags(dl) {
            match self.dom.name(c) {
                "div" => out.extend(self.description_children(c)),
                "dt" | "dd" => out.push(c),
                _ => {}
            }
        }
        out
    }
    fn list_style_marker(&self, li: usize) -> Option<String> {
        let v = css_property(self.dom.attr(li, "style")?, "list-style-type")?;
        let c: Vec<char> = v.chars().collect();
        if c.len() >= 2 && (c[0] == '\'' || c[0] == '"') && c[c.len() - 1] == c[0] {
            let inner: String = c[1..c.len() - 1].iter().collect();
            let s = py_strip(&inner).to_owned();
            return (!s.is_empty()).then_some(s);
        }
        None
    }
    fn invisible_wrapper_list(&self, ul: usize) -> bool {
        let mut found = false;
        for li in self.dom.child_tags(ul) {
            if self.dom.name(li) != "li" {
                continue;
            }
            found = true;
            let style = self.dom.attr(li, "style").unwrap_or("");
            match css_property(style, "list-style-type") {
                Some(v) if v.to_lowercase() == "none" => {}
                _ => return false,
            }
            if self.text_outside_sublists(li) {
                return false;
            }
        }
        found
    }
    fn text_outside_sublists(&self, e: usize) -> bool {
        for &c in self.dom.children(e) {
            if self.dom.is_tag(c) {
                if LIST_TAGS.contains(&self.dom.name(c)) {
                    continue;
                }
                if self.text_outside_sublists(c) {
                    return true;
                }
            } else if let Some((t, _)) = self.dom.text(c)
                && !py_strip(t).is_empty()
            {
                return true;
            }
        }
        false
    }

    // --- tables
    fn unwrap_sections(&mut self, tag: usize) {
        for t in self.dom.child_tags(tag) {
            if self.dom.name(t) == "tfoot" {
                self.dom.append(tag, t)
            }
        }
        for t in self.dom.child_tags(tag) {
            if matches!(self.dom.name(t), "thead" | "tbody" | "tfoot") {
                self.dom.unwrap(t)
            }
        }
    }
    fn rows(&self, tag: usize) -> Vec<usize> {
        self.dom
            .child_tags(tag)
            .into_iter()
            .filter(|&r| self.dom.name(r) == "tr")
            .collect()
    }
    fn cells(&self, row: usize) -> Vec<usize> {
        self.dom
            .child_tags(row)
            .into_iter()
            .filter(|&c| matches!(self.dom.name(c), "td" | "th"))
            .collect()
    }
    fn table_row_col(&mut self, tag: usize) -> (usize, usize) {
        self.unwrap_sections(tag);
        let mut num_rows = 0;
        let mut spans: Vec<Vec<(usize, usize)>> = vec![];
        for row in self.rows(tag) {
            let mut cs = vec![];
            let mut header = true;
            for cell in self.cells(row) {
                let (c, r) = cell_spans(&self.dom, cell);
                cs.push((c, r));
                if self.dom.name(cell) == "td" || r == 1 {
                    header = false
                }
            }
            spans.push(cs);
            if !header {
                num_rows += 1
            }
        }
        (num_rows, table_width(&spans))
    }
    fn rich_cell(&mut self, cell: usize) -> bool {
        let children: Vec<usize> = self
            .dom
            .descendants(cell)
            .into_iter()
            .filter(|&d| self.dom.is_tag(d))
            .collect();
        let has = |s: &Self, n: &str| children.iter().any(|&c| s.dom.name(c) == n);
        let has_input = has(self, "input");
        let has_image = has(self, "img");
        let has_cb = children.iter().any(|&c| self.custom_checkbox(c));
        let has_br = has(self, "br");
        let direct = self
            .dom
            .child_tags(cell)
            .into_iter()
            .filter(|&c| matches!(self.dom.name(c), "p" | "div" | "li"))
            .count();
        if children.iter().any(|&c| self.form_semantic(c)) {
            return true;
        }
        if has_br || direct > 1 {
            return true;
        }
        if children.is_empty() {
            let strings = self
                .dom
                .children(cell)
                .iter()
                .filter(|&&c| !self.dom.is_tag(c))
                .count();
            return strings > 1;
        }
        let ann = normalize_whitespace(&self.extract(cell, false, true, false));
        match ann.len() {
            0 => true,
            1 => {
                let a = &ann[0];
                a.fmt.is_some()
                    || a.link.is_some()
                    || a.code
                    || a.formula
                    || has_input
                    || has_image
                    || has_cb
            }
            _ => true,
        }
    }
    fn parse_table_data(&mut self, tag: usize, table: &str, num_rows: usize, num_cols: usize) {
        self.unwrap_sections(tag);
        let mut grid = vec![vec![false; num_cols]; num_rows];
        let mut start_row_span = 0usize;
        let mut row_idx: isize = -1;
        for row in self.rows(tag) {
            let row_section = self
                .dom
                .classes(row)
                .iter()
                .any(|c| c.to_lowercase() == "row_section");
            let cells = self.cells(row);
            let mut col_header = true;
            let mut row_header = true;
            for &c in &cells {
                let (_, rs) = cell_spans(&self.dom, c);
                if self.dom.name(c) == "td" {
                    col_header = false;
                    row_header = false;
                } else if rs == 1 {
                    row_header = false
                }
            }
            if !row_header {
                row_idx += 1;
                start_row_span = 0;
            } else {
                start_row_span += 1;
            }
            let mut col_idx = 0usize;
            for cell in cells {
                let cell_section = row_section
                    || self
                        .dom
                        .classes(cell)
                        .iter()
                        .any(|c| c.to_lowercase() == "row_section");
                for f in self.dom.find_all(cell, &["inline-formula"]) {
                    let t = get_text(&self.dom, f);
                    let parts: Vec<&str> = t.split("$$").collect();
                    if parts.len() == 3 {
                        let s = self
                            .dom
                            .new_text(format!("$${}$$", parts[1]), TextKind::Normal);
                        self.dom.replace_with(f, s);
                    }
                }
                let mut rich = self.rich_cell(cell);
                let mut rich_ref = None;
                if rich {
                    let level = self.level;
                    let parents = self.parents.clone();
                    let provs = self.walk(cell, &[]);
                    self.level = level;
                    self.parents = parents;
                    let ntables = self.doc.tables.len();
                    let name = format!(
                        "rich_cell_group_{ntables}_{col_idx}_{}",
                        start_row_span as isize + row_idx
                    );
                    if provs.is_empty() {
                        rich = false
                    } else {
                        let g = self.doc.group(Some(table), "unspecified", &name, "body");
                        for p in provs {
                            self.doc.node(&g)["children"]
                                .as_array_mut()
                                .unwrap()
                                .push(json!({"$ref": p}));
                            let old = self.doc.get(&p)["parent"]["$ref"]
                                .as_str()
                                .unwrap_or("#/body")
                                .to_owned();
                            let r = json!({"$ref": p});
                            self.doc.children_mut(Some(&old)).retain(|c| *c != r);
                            self.doc.node(&p)["parent"] = json!({"$ref": g});
                        }
                        rich_ref = Some(g);
                    }
                }
                let text = clean_unicode(py_strip(&get_text(&self.dom, cell)));
                let (col_span, mut row_span) = cell_spans(&self.dom, cell);
                if row_header {
                    row_span -= 1;
                }
                let r0 = (row_idx + start_row_span as isize).max(0) as usize;
                while col_idx < num_cols && r0 < num_rows && grid[r0][col_idx] {
                    col_idx += 1
                }
                let row_span = row_span.min(num_rows.saturating_sub(r0).max(1));
                let col_span = col_span.min(num_cols.saturating_sub(col_idx).max(1));
                for r in start_row_span..start_row_span + row_span {
                    for c in 0..col_span {
                        let rr = row_idx + r as isize;
                        if rr >= 0 && (rr as usize) < num_rows && col_idx + c < num_cols {
                            grid[rr as usize][col_idx + c] = true;
                        }
                    }
                }
                let (is_col, is_row) = self.header_flags(cell, col_header, row_header);
                let start_row = start_row_span as isize + row_idx;
                let mut v = json!({
                    "text": text, "row_span": row_span, "col_span": col_span,
                    "start_row_offset_idx": start_row, "end_row_offset_idx": start_row + row_span as isize,
                    "start_col_offset_idx": col_idx, "end_col_offset_idx": col_idx + col_span,
                    "column_header": is_col, "row_header": is_row, "row_section": cell_section,
                });
                if rich && let Some(r) = rich_ref {
                    v["ref"] = json!({"$ref": r});
                }
                self.doc.node(table)["data"]["table_cells"]
                    .as_array_mut()
                    .unwrap()
                    .push(v);
            }
        }
    }
    fn header_flags(&self, cell: usize, col_header: bool, row_header: bool) -> (bool, bool) {
        if self.dom.name(cell) == "th"
            && let Some(scope) = self.dom.attr(cell, "scope")
        {
            match scope.to_lowercase().as_str() {
                "col" | "colgroup" => return (true, false),
                "row" | "rowgroup" => return (false, true),
                _ => {}
            }
        }
        (
            col_header && !row_header,
            row_header || (!col_header && self.dom.name(cell) == "th"),
        )
    }

    // --- images, captions, inputs
    fn emit_caption(&mut self, cap: usize) -> Option<Ref> {
        let list = self.extract(cap, false, true, false);
        let at = to_single(&normalize_whitespace(&list));
        if py_strip(&at.text).is_empty() {
            return None;
        }
        let text = clean_unicode(py_strip(&at.text));
        let p = self.cur();
        Some(self.add_text("caption", &text, &at.text, Some(&at), p.as_deref()))
    }
    fn emit_image(&mut self, img: usize) -> Ref {
        let figure = self.dom.find_parent(img, &["figure"]);
        let mut caption: Vec<At> = vec![];
        let parent = self.cur();
        let link = self.dom.parents(img).find_map(|p| {
            (self.dom.name(p) == "a")
                .then(|| self.dom.attr(p, "href"))
                .flatten()
                .filter(|h| !h.is_empty())
        });
        if let Some(href) = link {
            caption.push(At {
                text: self.dom.attr(img, "alt").unwrap_or("").to_owned(),
                link: Some(
                    if url_scheme(href).ok().flatten().is_some_and(|s| s.len() > 1) {
                        href.to_owned()
                    } else {
                        posix_path(href)
                    },
                ),
                ..Default::default()
            });
        }
        if let Some(f) = figure
            && !self.captioned.contains(&f)
            && let Some(cap) = self
                .dom
                .child_tags(f)
                .into_iter()
                .find(|&c| self.dom.name(c) == "figcaption")
        {
            caption = self.extract(cap, false, true, false);
            self.captioned.insert(f);
        }
        if caption.is_empty()
            && let Some(alt) = self.dom.attr(img, "alt").filter(|a| !a.is_empty())
        {
            caption = vec![At {
                text: alt.to_owned(),
                ..Default::default()
            }];
        }
        let mut v = floating("picture");
        v["annotations"] = json!([]);
        v["image"] = V::Null;
        let pic = self.doc.add("pictures", parent.as_deref(), v, self.layer);
        let at = to_single(&normalize_whitespace(&caption));
        if !at.text.is_empty() {
            let clean = clean_unicode(&at.text);
            let c = self.add_text("caption", &clean, &at.text, Some(&at), Some(&pic));
            self.doc.node(&pic)["captions"]
                .as_array_mut()
                .unwrap()
                .push(json!({"$ref": c}));
        }
        pic
    }
    fn emit_input(&mut self, input: usize) -> Option<Ref> {
        if self.invisible(input) {
            return None;
        }
        let ty = self.dom.attr(input, "type").unwrap_or("").to_lowercase();
        if ty == "hidden" {
            return None;
        }
        let (label, text) = match self.checkbox_label(input) {
            Some(label) => {
                let mut text = self.checkbox_text(input);
                if text.is_empty()
                    && let Some(p) = self.dom.parent(input)
                    && self.dom.name(p) == "li"
                    && self.dom.find_all(p, BLOCK_TAGS).is_empty()
                {
                    text = Self::normalize_checkbox_text(&text_excluding(&self.dom, p, input));
                }
                (label, text)
            }
            None => {
                let mut t = String::new();
                for a in ["value", "placeholder", "name"] {
                    t = py_strip(self.dom.attr(input, a).unwrap_or("")).to_owned();
                    if !t.is_empty() {
                        break;
                    }
                }
                ("text", if t.is_empty() { t } else { clean_unicode(&t) })
            }
        };
        let at = At {
            link: self.hyperlink.clone(),
            fmt: self.formatting(),
            ..Default::default()
        };
        let p = self.cur();
        Some(self.add_text(label, &text, "", Some(&at), p.as_deref()))
    }
    fn emit_custom_checkbox(&mut self, cb: usize) -> Option<Ref> {
        if self.invisible(cb) {
            return None;
        }
        let label = self.checkbox_label(cb)?;
        let text = self.checkbox_text(cb);
        let at = At {
            link: self.hyperlink.clone(),
            fmt: self.formatting(),
            ..Default::default()
        };
        let p = self.cur();
        Some(self.add_text(label, &text, "", Some(&at), p.as_deref()))
    }
}

fn inline_display(style: Option<&str>) -> bool {
    let Some(style) = style else { return false };
    let lower = style.to_lowercase();
    let Some(i) = lower.find("display") else {
        return false;
    };
    // display\s*:\s*([^;]+)
    let rest = lower[i + 7..].trim_start_matches(py_space);
    let Some(rest) = rest.strip_prefix(':') else {
        return inline_display(Some(&style[i + 7..]));
    };
    let v = rest.trim_start_matches(py_space);
    let v = py_strip(v.split(';').next().unwrap_or(""));
    if v.is_empty() {
        return false;
    }
    v.starts_with("inline") || v == "contents"
}
fn css_property(style: &str, name: &str) -> Option<String> {
    for decl in style.split(';') {
        if let Some((p, v)) = decl.split_once(':')
            && py_strip(p).to_lowercase() == name
        {
            return Some(py_strip(v).to_owned());
        }
    }
    None
}
fn parse_ol_start(v: &str) -> Option<u64> {
    let v = v.trim_start_matches(['\t', '\n', '\r', '\x0c', ' ']);
    let v = v.strip_prefix('+').unwrap_or(v);
    let digits: String = v.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let d = digits.trim_start_matches('0');
    if d.len() > 10 {
        return None;
    }
    let n: u64 = if d.is_empty() { 0 } else { d.parse().ok()? };
    (n < (1u64 << 31)).then_some(n)
}
fn cell_spans(dom: &Dom, cell: usize) -> (usize, usize) {
    let num = |s: &str| -> usize {
        if s.chars().next().is_some_and(|c| c.is_numeric()) {
            let digits: String = s
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if !digits.is_empty() {
                let d = digits.trim_start_matches('0');
                if d.len() > 5 {
                    return MAX_ROWSPAN;
                }
                return d.parse::<usize>().unwrap_or(0).max(1);
            }
        }
        1
    };
    let c = num(dom.attr(cell, "colspan").unwrap_or("1")).clamp(1, MAX_COLSPAN);
    let r = num(dom.attr(cell, "rowspan").unwrap_or("1")).clamp(1, MAX_ROWSPAN);
    (c, r)
}
fn table_width(rows: &[Vec<(usize, usize)>]) -> usize {
    let mut width = 0;
    let mut last: isize = -1;
    for cells in rows {
        let mut col = 0;
        for &(cs, _) in cells {
            last = last.max(col as isize);
            col += cs;
        }
        width = width.max(col);
    }
    let declared = (width as isize).min(last + 1).max(0) as usize;
    let mut covered: std::collections::HashMap<usize, usize> = Default::default();
    let mut last_start: isize = -1;
    for (ri, cells) in rows.iter().enumerate() {
        let mut col = 0;
        for &(cs, rs) in cells {
            while covered.get(&col).copied().unwrap_or(0) > ri {
                col += 1
            }
            last_start = last_start.max(col as isize);
            for c in col..(col + cs).min(declared) {
                let e = covered.entry(c).or_insert(0);
                *e = (*e).max(ri + rs);
            }
            col += cs;
        }
    }
    declared.max((last_start + 1).max(0) as usize)
}
/// `HTMLDocumentBackend.get_text`.
fn get_text(dom: &Dom, n: usize) -> String {
    fn rec(dom: &Dom, n: usize) -> String {
        if let Some(t) = dom.plain_text(n) {
            return t.replace(BR, "\n");
        }
        if !dom.is_tag(n) {
            return String::new();
        }
        let mut parts: Vec<String> = vec![];
        for &c in dom.children(n) {
            let s = rec(dom, c);
            if dom.is_tag(c)
                && TEXT_BLOCK_TAGS.contains(&dom.name(c))
                && parts
                    .last()
                    .is_some_and(|p| !p.is_empty() && !last_space(p))
            {
                parts.push(" ".into())
            }
            parts.push(s)
        }
        let mut s = parts.concat();
        if TEXT_BLOCK_TAGS.contains(&dom.name(n)) {
            s.push(' ')
        }
        s
    }
    rec(dom, n)
}
/// `_extract_text_excluding_tag_obj_ids` with one excluded element.
fn text_excluding(dom: &Dom, n: usize, skip: usize) -> String {
    if let Some((t, _)) = dom.text(n) {
        return t.replace(BR, "\n");
    }
    if n == skip {
        return String::new();
    }
    let mut s: String = dom
        .children(n)
        .iter()
        .map(|&c| text_excluding(dom, c, skip))
        .collect();
    if matches!(
        dom.name(n),
        "p" | "li" | "div" | "label" | "span" | "td" | "th"
    ) {
        s.push(' ')
    }
    s
}

/// The `<q>` quotation marks (outer, inner) for a language.
fn quote_marks(lang: Option<&str>) -> [(&'static str, &'static str); 2] {
    let en = [("\u{201c}", "\u{201d}"), ("\u{2018}", "\u{2019}")];
    let Some(lang) = lang else { return en };
    let primary = py_strip(lang).to_lowercase();
    let primary = primary.split('-').next().unwrap_or("");
    match primary {
        "cs" | "de" => [("\u{201e}", "\u{201c}"), ("\u{201a}", "\u{2018}")],
        "el" | "es" | "it" => [("\u{ab}", "\u{bb}"), ("\u{201c}", "\u{201d}")],
        "fr" => [
            ("\u{ab}\u{a0}", "\u{a0}\u{bb}"),
            ("\u{2039}\u{a0}", "\u{a0}\u{203a}"),
        ],
        "ja" => [("\u{300c}", "\u{300d}"), ("\u{300e}", "\u{300f}")],
        "nl" => [("\u{2018}", "\u{2019}"), ("\u{201c}", "\u{201d}")],
        "pl" => [("\u{201e}", "\u{201d}"), ("\u{ab}", "\u{bb}")],
        "pt" => [("\u{201c}", "\u{201d}"), ("\u{2018}", "\u{2019}")],
        "ru" | "uk" => [("\u{ab}", "\u{bb}"), ("\u{201e}", "\u{201c}")],
        "sv" => [("\u{201d}", "\u{201d}"), ("\u{2019}", "\u{2019}")],
        "zh" => [("\u{201c}", "\u{201d}"), ("\u{2018}", "\u{2019}")],
        _ => en,
    }
}

/// `HTMLDocumentBackend.convert`: the DoclingDocument's body, furniture and
/// item arrays for `source` (decoded HTML).
pub fn convert(source: &str) -> V {
    let mut dom = crate::pyhtml::parse(source);
    let mut doc = Doc {
        texts: vec![],
        groups: vec![],
        tables: vec![],
        pictures: vec![],
        body: vec![],
    };
    // title as furniture
    if let Some(title) = dom.find_all(ROOT, &["title"]).first().copied() {
        let parts: Vec<String> = dom
            .descendants(title)
            .into_iter()
            .filter_map(|d| match dom.text(d) {
                Some((s, TextKind::Normal | TextKind::CData)) => {
                    let s = py_strip(s);
                    (!s.is_empty()).then(|| s.to_owned())
                }
                _ => None,
            })
            .collect();
        let t = parts.join(" ");
        let v = text_json("title", &clean_unicode(&t), &t, None);
        doc.add("texts", None, v, "furniture");
    }
    for t in dom.find_all(ROOT, &["script", "noscript", "style", "template"]) {
        if !dom.attached(t) {
            continue;
        }
        if dom.name(t) == "template"
            && matches!(
                dom.attr(t, "shadowrootmode")
                    .unwrap_or("")
                    .to_lowercase()
                    .as_str(),
                "open" | "closed"
            )
        {
            continue;
        }
        dom.extract(t)
    }
    for t in dom.descendants(ROOT) {
        if dom.is_tag(t) && dom.has_attr(t, "hidden") {
            dom.extract(t)
        }
    }
    close_implied_end_tags(&mut dom);
    fix_invalid_paragraphs(&mut dom);
    let content = dom
        .find_all(ROOT, &["body"])
        .first()
        .copied()
        .unwrap_or(ROOT);
    for t in dom.descendants(content) {
        if let Kind::Text(s, _) = &dom.nodes[t].kind
            && s.contains(BR)
        {
            let s = s.replace(BR, "");
            let n = dom.new_text(s, TextKind::Normal);
            dom.replace_with(t, n);
        }
    }
    for br in dom.find_all(content, &["br"]) {
        let n = dom.new_text(BR.to_string(), TextKind::Normal);
        dom.replace_with(br, n);
    }
    for q in dom.find_all(content, &["q"]) {
        let lang = std::iter::once(q)
            .chain(dom.parents(q))
            .find_map(|e| dom.attr(e, "lang").or_else(|| dom.attr(e, "xml:lang")));
        let marks = quote_marks(lang);
        let depth = dom
            .parents(q)
            .filter(|&p| dom.name(p) == "q")
            .count()
            .min(marks.len() - 1);
        let (open, close) = marks[depth];
        let a = dom.new_text(open.into(), TextKind::Normal);
        dom.insert(q, 0, a);
        let b = dom.new_text(close.into(), TextKind::Normal);
        dom.append(q, b);
    }
    let mut b = Backend {
        dom,
        doc,
        parents: vec![None; 10],
        level: 0,
        hyperlink: None,
        format_tags: vec![],
        layer: "body",
        captioned: HashSet::new(),
    };
    let headers = b
        .dom
        .find_all(content, &["h1", "h2", "h3", "h4", "h5", "h6"]);
    let header = headers.into_iter().find(|&h| {
        !header_in_cell_or_item(&b.dom, h)
            && !std::iter::once(h)
                .chain(b.dom.parents(h))
                .take_while(|&t| t != content)
                .any(|t| b.invisible(t))
    });
    b.layer = if header.is_some() {
        "furniture"
    } else {
        "body"
    };
    b.walk(content, &[]);
    let d = b.doc;
    json!({"body": d.body, "texts": d.texts, "groups": d.groups, "tables": d.tables, "pictures": d.pictures})
}

fn header_in_cell_or_item(dom: &Dom, h: usize) -> bool {
    if dom.find_parent(h, &["table", "dl"]).is_some() {
        return true;
    }
    let Some(item) = dom.find_parent(h, &["li"]) else {
        return false;
    };
    dom.find_parent(item, &["ul", "ol", "menu"])
        .is_some_and(|l| matches!(dom.name(l), "ul" | "ol"))
}

fn close_implied_end_tags(dom: &mut Dom) {
    let table: &[(&str, &[&str], &[&str])] = &[
        ("li", &["li"], &["ul", "ol", "menu"]),
        ("dt", &["dt", "dd"], &["dl"]),
        ("dd", &["dt", "dd"], &["dl"]),
        ("td", &["td", "th"], &["tr", "table"]),
        ("th", &["td", "th"], &["tr", "table"]),
        (
            "tr",
            &["tr", "td", "th"],
            &["table", "thead", "tbody", "tfoot"],
        ),
    ];
    let names: Vec<&str> = table.iter().map(|t| t.0).collect();
    for tag in dom.find_all(ROOT, &names) {
        let (_, closes, stops) = table.iter().find(|t| t.0 == dom.name(tag)).unwrap();
        loop {
            let open = dom
                .parents(tag)
                .find(|&p| closes.contains(&dom.name(p)) || stops.contains(&dom.name(p)));
            let Some(open) = open else { break };
            if stops.contains(&dom.name(open)) {
                break;
            }
            let target = dom.parent(open);
            let mut parent = dom.parent(tag);
            while let Some(p) = parent
                && Some(p) != target
            {
                let (pp, i) = dom.index_in_parent(tag).unwrap();
                let moving: Vec<usize> = dom.children(pp)[i..].to_vec();
                for &n in moving.iter().rev() {
                    dom.insert_after(p, n);
                }
                parent = dom.parent(tag);
            }
        }
    }
}

fn fix_invalid_paragraphs(dom: &mut Dom) {
    let paragraphs: Vec<usize> = dom
        .find_all(ROOT, &["p"])
        .into_iter()
        .filter(|&p| {
            dom.descendants(p)
                .into_iter()
                .any(|d| dom.is_tag(d) && PARA_BREAKERS.contains(&dom.name(d)))
        })
        .collect();
    for p in paragraphs {
        let Some(parent) = dom.parent(p) else {
            continue;
        };
        let mut new_nodes: Vec<usize> = vec![];
        let mut current: Option<usize> = None;
        let start = |dom: &mut Dom, current: &mut Option<usize>, new_nodes: &mut Vec<usize>| {
            if current.is_none() {
                let t = dom.new_tag("p");
                new_nodes.push(t);
                *current = Some(t);
            }
            current.unwrap()
        };
        let flush = |dom: &Dom, current: &mut Option<usize>, new_nodes: &mut Vec<usize>| {
            if let Some(c) = current.take()
                && !dom.has_stripped_text(c)
            {
                new_nodes.retain(|&n| n != c);
            }
        };
        for node in dom.children(p).to_vec() {
            if let Some((t, _)) = dom.text(node) {
                let keep = !py_strip(t).is_empty();
                dom.extract(node);
                if keep {
                    let c = start(dom, &mut current, &mut new_nodes);
                    dom.append(c, node);
                }
                continue;
            }
            dom.extract(node);
            if PARA_BREAKERS.contains(&dom.name(node)) {
                flush(dom, &mut current, &mut new_nodes);
                new_nodes.push(node);
            } else {
                let c = start(dom, &mut current, &mut new_nodes);
                dom.append(c, node);
            }
        }
        flush(dom, &mut current, &mut new_nodes);
        let Some((_, idx)) = dom.index_in_parent(p) else {
            continue;
        };
        dom.extract(p);
        for &n in new_nodes.iter().rev() {
            dom.insert(parent, idx, n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn whitespace_helpers_follow_python() {
        assert_eq!(resolve_line_breaks("a \u{e000} \u{e000}b"), "a\nb");
        assert_eq!(tight_newlines("a  \n  b"), "a\nb");
        assert_eq!(posix_path("./a//b/"), "a/b");
        assert_eq!(posix_path("#x"), "#x");
        assert_eq!(parse_hyperlink("https://a:{p}/"), None);
        assert_eq!(code_language::detect("<?php echo 1;", None), "PHP");
        assert_eq!(code_language::normalize("language-py"), "Python");
    }
}
