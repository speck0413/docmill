//! The tree Docling's HTML backend walks: Python's `html.parser` (3.13) feeding
//! Beautiful Soup's tree builder (4.15). html5ever builds a different tree for
//! the same markup (it closes a `<p>` at a `<div>`, drops the newline after
//! `<pre>`, inserts `<tbody>`), and Docling's output follows from this one, so
//! the tokenizer and the tag stack are ported rule for rule.

/// What a text node is. Beautiful Soup's preformatted strings (comments,
/// declarations, doctypes, processing instructions) are skipped by Docling's
/// text extraction; CDATA is preformatted too but counts for `get_text`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    Normal,
    CData,
    Other,
}

#[derive(Debug, Clone)]
pub enum Kind {
    Element {
        name: String,
        attrs: Vec<(String, String)>,
    },
    Text(String, TextKind),
}

#[derive(Debug, Clone)]
pub struct Node {
    pub kind: Kind,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
}

/// An arena DOM. Node 0 is the document (`[document]`).
#[derive(Debug, Clone)]
pub struct Dom {
    pub nodes: Vec<Node>,
}

pub const ROOT: usize = 0;

/// Python's `str.isspace`.
pub fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}
/// Python's `str.strip()`.
pub fn py_strip(s: &str) -> &str {
    s.trim_matches(py_space)
}

impl Dom {
    pub fn name(&self, n: usize) -> &str {
        match &self.nodes[n].kind {
            Kind::Element { name, .. } => name,
            Kind::Text(..) => "",
        }
    }
    pub fn is_tag(&self, n: usize) -> bool {
        matches!(self.nodes[n].kind, Kind::Element { .. })
    }
    pub fn text(&self, n: usize) -> Option<(&str, TextKind)> {
        match &self.nodes[n].kind {
            Kind::Text(s, k) => Some((s, *k)),
            _ => None,
        }
    }
    /// A NavigableString that is not preformatted.
    pub fn plain_text(&self, n: usize) -> Option<&str> {
        match &self.nodes[n].kind {
            Kind::Text(s, TextKind::Normal) => Some(s),
            _ => None,
        }
    }
    pub fn attr(&self, n: usize, key: &str) -> Option<&str> {
        match &self.nodes[n].kind {
            Kind::Element { attrs, .. } => attrs
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str()),
            _ => None,
        }
    }
    pub fn has_attr(&self, n: usize, key: &str) -> bool {
        self.attr(n, key).is_some()
    }
    /// Beautiful Soup keeps `class` as a list split at whitespace.
    pub fn classes(&self, n: usize) -> Vec<&str> {
        self.attr(n, "class")
            .map(|c| c.split(py_space).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default()
    }
    pub fn children(&self, n: usize) -> &[usize] {
        &self.nodes[n].children
    }
    pub fn parent(&self, n: usize) -> Option<usize> {
        self.nodes[n].parent
    }
    pub fn parents(&self, n: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(self.parent(n), |&p| self.parent(p))
    }
    /// Element children only (`find_all(recursive=False)`).
    pub fn child_tags(&self, n: usize) -> Vec<usize> {
        self.children(n)
            .iter()
            .copied()
            .filter(|&c| self.is_tag(c))
            .collect()
    }
    /// All descendants in document order.
    pub fn descendants(&self, n: usize) -> Vec<usize> {
        let mut out = vec![];
        let mut stack: Vec<usize> = self.children(n).iter().rev().copied().collect();
        while let Some(x) = stack.pop() {
            out.push(x);
            stack.extend(self.children(x).iter().rev());
        }
        out
    }
    /// `find_all(names)`: descendant elements with one of the names.
    pub fn find_all(&self, n: usize, names: &[&str]) -> Vec<usize> {
        self.descendants(n)
            .into_iter()
            .filter(|&d| self.is_tag(d) && names.contains(&self.name(d)))
            .collect()
    }
    pub fn find_parent(&self, n: usize, names: &[&str]) -> Option<usize> {
        self.parents(n)
            .find(|&p| self.is_tag(p) && names.contains(&self.name(p)))
    }
    pub fn index_in_parent(&self, n: usize) -> Option<(usize, usize)> {
        let p = self.parent(n)?;
        let i = self.nodes[p].children.iter().position(|&c| c == n)?;
        Some((p, i))
    }
    /// `extract()`: detach from the parent.
    pub fn extract(&mut self, n: usize) {
        if let Some((p, i)) = self.index_in_parent(n) {
            self.nodes[p].children.remove(i);
        }
        self.nodes[n].parent = None;
    }
    /// `insert(i, node)`.
    pub fn insert(&mut self, parent: usize, i: usize, n: usize) {
        self.extract(n);
        let i = i.min(self.nodes[parent].children.len());
        self.nodes[parent].children.insert(i, n);
        self.nodes[n].parent = Some(parent);
    }
    pub fn append(&mut self, parent: usize, n: usize) {
        self.extract(n);
        self.nodes[parent].children.push(n);
        self.nodes[n].parent = Some(parent);
    }
    /// `anchor.insert_after(n)`.
    pub fn insert_after(&mut self, anchor: usize, n: usize) {
        if n == anchor {
            return;
        }
        self.extract(n);
        if let Some((p, i)) = self.index_in_parent(anchor) {
            self.nodes[p].children.insert(i + 1, n);
            self.nodes[n].parent = Some(p);
        }
    }
    /// `old.replace_with(new)`.
    pub fn replace_with(&mut self, old: usize, new: usize) {
        if let Some((p, i)) = self.index_in_parent(old) {
            self.extract(new);
            self.nodes[p].children[i] = new;
            self.nodes[new].parent = Some(p);
            self.nodes[old].parent = None;
        }
    }
    /// `unwrap()`: replace the element by its children.
    pub fn unwrap(&mut self, n: usize) {
        if let Some((p, i)) = self.index_in_parent(n) {
            let kids = std::mem::take(&mut self.nodes[n].children);
            for &k in &kids {
                self.nodes[k].parent = Some(p);
            }
            self.nodes[p].children.splice(i..=i, kids);
            self.nodes[n].parent = None;
        }
    }
    pub fn new_text(&mut self, s: String, kind: TextKind) -> usize {
        self.nodes.push(Node {
            kind: Kind::Text(s, kind),
            parent: None,
            children: vec![],
        });
        self.nodes.len() - 1
    }
    pub fn new_tag(&mut self, name: &str) -> usize {
        self.nodes.push(Node {
            kind: Kind::Element {
                name: name.into(),
                attrs: vec![],
            },
            parent: None,
            children: vec![],
        });
        self.nodes.len() - 1
    }
    /// Is the node still in the document?
    pub fn attached(&self, n: usize) -> bool {
        n == ROOT || self.parents(n).any(|p| p == ROOT)
    }
    /// `get_text(strip=True)` is not empty: some NavigableString or CDATA below
    /// holds more than whitespace.
    pub fn has_stripped_text(&self, n: usize) -> bool {
        self.descendants(n).into_iter().any(|d| {
            matches!(&self.nodes[d].kind, Kind::Text(s, TextKind::Normal | TextKind::CData) if !py_strip(s).is_empty())
        })
    }
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "keygen", "link", "menuitem",
    "meta", "param", "source", "track", "wbr", "basefont", "bgsound", "command", "frame", "image",
    "isindex", "nextid", "spacer",
];
const CDATA_CONTENT: &[&str] = &["script", "style", "xmp", "iframe", "noembed", "noframes"];
const RCDATA_CONTENT: &[&str] = &["textarea", "title"];

/// Beautiful Soup's side: the tag stack and the pending text.
struct Builder {
    dom: Dom,
    stack: Vec<usize>,
    open: std::collections::HashMap<String, usize>,
    preserve: Vec<usize>,
    data: Vec<String>,
    closed_empty: Vec<String>,
}

impl Builder {
    fn current(&self) -> usize {
        *self.stack.last().unwrap()
    }
    fn end_data(&mut self, kind: TextKind) {
        if self.data.is_empty() {
            return;
        }
        let mut s = self.data.concat();
        self.data.clear();
        if self.preserve.is_empty() && s.chars().all(|c| " \n\t\x0c\r".contains(c)) {
            s = if s.contains('\n') { "\n" } else { " " }.into();
        }
        let n = self.dom.new_text(s, kind);
        let cur = self.current();
        self.dom.nodes[cur].children.push(n);
        self.dom.nodes[n].parent = Some(cur);
    }
    fn pop(&mut self) {
        let Some(t) = self.stack.pop() else { return };
        let name = self.dom.name(t).to_owned();
        if let Some(c) = self.open.get_mut(&name) {
            *c = c.saturating_sub(1)
        }
        if self.preserve.last() == Some(&t) {
            self.preserve.pop();
        }
    }
    fn start(&mut self, name: &str, attrs: Vec<(String, Option<String>)>) -> usize {
        self.end_data(TextKind::Normal);
        let mut dict: Vec<(String, String)> = vec![];
        for (k, v) in attrs {
            let v = v.unwrap_or_default();
            if let Some(e) = dict.iter_mut().find(|(x, _)| *x == k) {
                e.1 = v
            } else {
                dict.push((k, v))
            }
        }
        let n = self.dom.nodes.len();
        self.dom.nodes.push(Node {
            kind: Kind::Element {
                name: name.into(),
                attrs: dict,
            },
            parent: Some(self.current()),
            children: vec![],
        });
        let cur = self.current();
        self.dom.nodes[cur].children.push(n);
        self.stack.push(n);
        *self.open.entry(name.into()).or_default() += 1;
        if name == "pre" || name == "textarea" {
            self.preserve.push(n)
        }
        n
    }
    fn end(&mut self, name: &str) {
        self.end_data(TextKind::Normal);
        // _popToTag: pop up to and including the most recent open tag of that name.
        let mut i = self.stack.len() - 1;
        while i > 0 {
            if self.open.get(name).copied().unwrap_or(0) == 0 {
                break;
            }
            let t = self.stack[i];
            let found = self.dom.name(t) == name;
            self.pop();
            if found {
                break;
            }
            i -= 1;
        }
    }
    // BeautifulSoupHTMLParser
    fn handle_starttag(&mut self, tag: &str, attrs: Vec<(String, Option<String>)>, empty: bool) {
        self.start(tag, attrs);
        if empty && VOID.contains(&tag) {
            self.end(tag);
            self.closed_empty.push(tag.into());
        }
    }
    fn handle_endtag(&mut self, tag: &str, check: bool) {
        if check && let Some(i) = self.closed_empty.iter().position(|t| t == tag) {
            self.closed_empty.remove(i);
        } else {
            self.end(tag)
        }
    }
    fn handle_data(&mut self, s: &str) {
        self.data.push(s.into())
    }
    fn special(&mut self, s: &str, kind: TextKind) {
        self.end_data(TextKind::Normal);
        self.handle_data(s);
        self.end_data(kind);
    }
    fn handle_charref(&mut self, name: &str) {
        let (hex, digits) = match name.strip_prefix(['x', 'X']) {
            Some(rest) => (true, rest),
            None => (false, name),
        };
        let radix = if hex { 16 } else { 10 };
        // The fallback pattern is `^([0-9a-f]+)(.*)`: lowercase hex digits only.
        let valid = |c: char| c.is_ascii_digit() || (hex && ('a'..='f').contains(&c));
        // int(name, base) accepts surrounding whitespace and underscores between
        // digits; the fallback regex takes the leading digits and the rest of the line.
        let parsed = py_int(digits, radix);
        let (value, extra) = match parsed {
            Some(v) => (Some(v), String::new()),
            None => {
                let lead: String = digits.chars().take_while(|&c| valid(c)).collect();
                if lead.is_empty() {
                    (None, digits.to_owned())
                } else {
                    let rest: String = digits[lead.len()..]
                        .chars()
                        .take_while(|&c| c != '\n')
                        .collect();
                    (u128::from_str_radix(&lead, radix).ok(), rest)
                }
            }
        };
        if let Some(v) = value {
            self.handle_data(&numeric_reference(v))
        }
        if value.is_none() || !extra.is_empty() {
            self.handle_data(&extra)
        }
    }
    fn handle_entityref(&mut self, name: &str) {
        match entity(name) {
            Some(c) => self.handle_data(&c),
            None => self.handle_data(&format!("&{name}")),
        }
    }
}

/// Python `int(s, base)` for the digit strings html.parser hands over.
fn py_int(s: &str, radix: u32) -> Option<u128> {
    let t = py_strip(s);
    if t.is_empty() || t.starts_with('_') || t.ends_with('_') || t.contains("__") {
        return None;
    }
    let digits: String = t.chars().filter(|&c| c != '_').collect();
    if !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    // Values beyond u128 are past 0x10FFFF either way.
    Some(u128::from_str_radix(&digits, radix).unwrap_or(u128::MAX))
}

/// UnicodeDammit.numeric_character_reference.
fn numeric_reference(n: u128) -> String {
    let rep = "\u{fffd}".to_string();
    if n == 0 || n > 0x10ffff || (0xd800..=0xdfff).contains(&n) {
        return rep;
    }
    let n = n as u32;
    if (0x80..=0x9f).contains(&n) {
        let b = [n as u8];
        let (s, _, _) = encoding_rs::WINDOWS_1252.decode(&b);
        let c = s.chars().next().unwrap_or('\u{fffd}');
        // Bytes the table leaves undefined resolve as they are.
        if c != '\u{fffd}' && c as u32 != n {
            return c.to_string();
        }
    }
    char::from_u32(n).map_or(rep, String::from)
}

/// HTML5 named entities, with or without their semicolon, as Beautiful Soup
/// looks them up (the name without `;`).
pub fn entity(name: &str) -> Option<String> {
    let map = &markup5ever::data::NAMED_ENTITIES;
    let get = |k: &str| map.get(k).copied().filter(|&(a, _)| a != 0);
    let (a, b) = get(&format!("{name};")).or_else(|| get(name))?;
    let mut s = String::new();
    s.extend(char::from_u32(a));
    if b != 0 {
        s.extend(char::from_u32(b));
    }
    Some(s)
}

/// Python `html.unescape` for attribute values (`_unescape_attrvalue`).
fn unescape_attr(s: &[char]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < s.len() {
        if s[i] != '&' {
            out.push(s[i]);
            i += 1;
            continue;
        }
        // attr_charref: &(#[0-9]+|#[xX][0-9a-fA-F]+|[a-zA-Z][a-zA-Z0-9]*)[;=]?
        let mut j = i + 1;
        let numeric = s.get(j) == Some(&'#');
        if numeric {
            j += 1;
            let hex = matches!(s.get(j), Some('x' | 'X'));
            let start = if hex { j + 1 } else { j };
            let mut k = start;
            while k < s.len()
                && if hex {
                    s[k].is_ascii_hexdigit()
                } else {
                    s[k].is_ascii_digit()
                }
            {
                k += 1
            }
            if k == start {
                out.push('&');
                i += 1;
                continue;
            }
            let end = if matches!(s.get(k), Some(';' | '=')) {
                k + 1
            } else {
                k
            };
            let r: String = s[i..end].iter().collect();
            out.push_str(&unescape(&r));
            i = end;
        } else if s.get(j).is_some_and(|c| c.is_ascii_alphabetic()) {
            let mut k = j + 1;
            while k < s.len() && s[k].is_ascii_alphanumeric() {
                k += 1
            }
            let term = s.get(k).copied();
            let end = if matches!(term, Some(';' | '=')) {
                k + 1
            } else {
                k
            };
            let r: String = s[i..end].iter().collect();
            // Named references are replaced only on an exact name, not before `=`.
            let name: String = s[i + 1..end].iter().collect();
            if term != Some('=') && is_html5_name(&name) {
                out.push_str(&unescape(&r))
            } else {
                out.push_str(&r)
            }
            i = end;
        } else {
            out.push('&');
            i += 1;
        }
    }
    out
}

fn is_html5_name(name: &str) -> bool {
    markup5ever::data::NAMED_ENTITIES
        .get(name)
        .is_some_and(|&(a, _)| a != 0)
}

/// Python `html.unescape`.
pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.into();
    }
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] != '&' {
            out.push(c[i]);
            i += 1;
            continue;
        }
        // _charref = &(#[0-9]+;?|#[xX][0-9a-fA-F]+;?|[^\t\n\f <&#;]{1,32};?)
        let j = i + 1;
        if c.get(j) == Some(&'#') {
            let hex = matches!(c.get(j + 1), Some('x' | 'X'));
            let start = if hex { j + 2 } else { j + 1 };
            let mut k = start;
            while k < c.len()
                && if hex {
                    c[k].is_ascii_hexdigit()
                } else {
                    c[k].is_ascii_digit()
                }
            {
                k += 1
            }
            if k == start {
                out.push('&');
                i += 1;
                continue;
            }
            let digits: String = c[start..k].iter().collect();
            let end = if c.get(k) == Some(&';') { k + 1 } else { k };
            let num = u128::from_str_radix(&digits, if hex { 16 } else { 10 }).unwrap_or(u128::MAX);
            out.push_str(&invalid_charref(num));
            i = end;
            continue;
        }
        let mut k = j;
        while k < c.len() && k - j < 32 && !"\t\n\x0c <&#;".contains(c[k]) {
            k += 1
        }
        if k == j {
            out.push('&');
            i += 1;
            continue;
        }
        let end = if c.get(k) == Some(&';') { k + 1 } else { k };
        let name: String = c[j..end].iter().collect();
        if is_html5_name(&name) {
            out.push_str(&entity(name.trim_end_matches(';')).unwrap_or_default());
        } else {
            let chars: Vec<char> = name.chars().collect();
            let mut done = false;
            for x in (2..chars.len()).rev() {
                let prefix: String = chars[..x].iter().collect();
                if is_html5_name(&prefix) {
                    out.push_str(&entity(prefix.trim_end_matches(';')).unwrap_or_default());
                    out.extend(&chars[x..]);
                    done = true;
                    break;
                }
            }
            if !done {
                out.push('&');
                out.push_str(&name)
            }
        }
        i = end;
    }
    out
}

/// html.unescape's numeric rules (`_invalid_charrefs`, `_invalid_codepoints`).
fn invalid_charref(num: u128) -> String {
    if num == 0x00 {
        return "\u{fffd}".into();
    }
    if num == 0x0d {
        return "\r".into();
    }
    if (0x80..=0x9f).contains(&num) {
        let n = num as u8;
        let b = [n];
        let (s, _, _) = encoding_rs::WINDOWS_1252.decode(&b);
        let ch = s.chars().next().unwrap_or('\u{fffd}');
        if ch != '\u{fffd}' && ch as u32 != num as u32 {
            return ch.to_string();
        }
    }
    if (0xd800..=0xdfff).contains(&num) || num > 0x10ffff {
        return "\u{fffd}".into();
    }
    let n = num as u32;
    let invalid = (0x1..=0x8).contains(&n)
        || (0xe..=0x1f).contains(&n)
        || (0x7f..=0x9f).contains(&n)
        || (0xfdd0..=0xfdef).contains(&n)
        || n == 0xb
        || (n & 0xfffe) == 0xfffe;
    if invalid {
        return String::new();
    }
    char::from_u32(n).map(String::from).unwrap_or_default()
}

fn ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\x0c' | ' ')
}

/// Python's HTMLParser over the whole input (feed, then close).
struct Parser<'a> {
    r: &'a [char],
    b: Builder,
    cdata: Option<String>,
    escapable: bool,
}

impl Parser<'_> {
    fn starts(&self, i: usize, s: &str) -> bool {
        (i..).zip(s.chars()).all(|(k, c)| self.r.get(k) == Some(&c))
    }
    fn find(&self, from: usize, s: &str) -> Option<usize> {
        (from..self.r.len()).find(|&k| self.starts(k, s))
    }
    fn slice(&self, a: usize, b: usize) -> String {
        self.r[a.min(self.r.len())..b.min(self.r.len())]
            .iter()
            .collect()
    }
    fn letter(&self, i: usize) -> bool {
        self.r.get(i).is_some_and(|c| c.is_ascii_alphabetic())
    }
    /// The next `<`/`&` (or, in CDATA mode, `</elem` + boundary, and `&` when escapable).
    fn interesting(&self, from: usize) -> Option<usize> {
        match &self.cdata {
            None => (from..self.r.len()).find(|&k| matches!(self.r[k], '<' | '&')),
            Some(elem) => {
                let e: Vec<char> = elem.chars().collect();
                (from..self.r.len()).find(|&k| {
                    if self.escapable && self.r[k] == '&' {
                        return true;
                    }
                    self.r[k] == '<'
                        && self.r.get(k + 1) == Some(&'/')
                        && e.iter().enumerate().all(|(x, c)| {
                            self.r
                                .get(k + 2 + x)
                                .is_some_and(|d| d.eq_ignore_ascii_case(c))
                        })
                        && self
                            .r
                            .get(k + 2 + e.len())
                            .is_some_and(|&d| ws(d) || d == '/' || d == '>')
                })
            }
        }
    }
    /// `locatetagend` from `i` (at the tag name); returns the end of the match.
    fn locate_tag_end(&self, i: usize) -> usize {
        let r = self.r;
        let n = r.len();
        let mut k = i;
        if !self.letter(k) {
            return k;
        }
        k += 1;
        while k < n && !(ws(r[k]) || r[k] == '/' || r[k] == '>') {
            k += 1
        }
        while k < n && (ws(r[k]) || r[k] == '/') {
            k += 1
        }
        loop {
            let before = k;
            let lb = k > 0
                && matches!(
                    r[k - 1],
                    '\'' | '"' | '\t' | '\n' | '\r' | '\x0c' | ' ' | '/'
                );
            if !(lb && k < n && !(ws(r[k]) || r[k] == '/' || r[k] == '>')) {
                break;
            }
            k += 1;
            while k < n && !(ws(r[k]) || matches!(r[k], '/' | '=' | '>')) {
                k += 1
            }
            if let Some(e) = self.value(k) {
                k = e
            }
            while k < n && (ws(r[k]) || r[k] == '/') {
                k += 1
            }
            if k == before {
                break;
            }
        }
        if k < n && r[k] == '>' {
            k += 1
        }
        k
    }
    /// `[\t\n\r\f ]*=[\t\n\r\f ]*(value)` at `k`: the end, or None.
    fn value(&self, mut k: usize) -> Option<usize> {
        let r = self.r;
        let n = r.len();
        while k < n && ws(r[k]) {
            k += 1
        }
        if r.get(k) != Some(&'=') {
            return None;
        }
        k += 1;
        while k < n && ws(r[k]) {
            k += 1
        }
        match r.get(k) {
            Some(&q) if q == '\'' || q == '"' => {
                let close = (k + 1..n).find(|&x| r[x] == q)?;
                Some(close + 1)
            }
            _ => {
                while k < n && !(ws(r[k]) || r[k] == '>') {
                    k += 1
                }
                Some(k)
            }
        }
    }
    fn parse_starttag(&mut self, i: usize) -> isize {
        let endpos = self.locate_tag_end(i + 1);
        if endpos == 0 || self.r[endpos - 1] != '>' {
            return -1;
        }
        let r = self.r;
        // tagfind_tolerant
        let mut k = i + 2;
        while k < endpos && !(ws(r[k]) || r[k] == '/' || r[k] == '>') {
            k += 1
        }
        let tag = self.slice(i + 1, k).to_lowercase();
        let skip = |mut k: usize| {
            while k < endpos && (ws(r[k]) || (r[k] == '/' && r.get(k + 1) != Some(&'>'))) {
                k += 1
            }
            k
        };
        k = skip(k);
        let mut attrs = vec![];
        while k < endpos {
            // attrfind_tolerant
            let lb = matches!(
                r[k - 1],
                '\'' | '"' | '\t' | '\n' | '\r' | '\x0c' | ' ' | '/'
            );
            if !lb || ws(r[k]) || r[k] == '/' || r[k] == '>' {
                break;
            }
            let ns = k;
            k += 1;
            while k < r.len() && !(ws(r[k]) || matches!(r[k], '/' | '=' | '>')) {
                k += 1
            }
            let name = self.slice(ns, k).to_lowercase();
            let mut value = None;
            if let Some(e) = self.value(k) {
                // the value text: after `=` and whitespace
                let mut v = k;
                while ws(r[v]) {
                    v += 1
                }
                v += 1;
                while v < e && ws(r[v]) {
                    v += 1
                }
                let mut raw: Vec<char> = r[v..e].to_vec();
                if raw.len() >= 2
                    && ((raw[0] == '\'' && raw[raw.len() - 1] == '\'')
                        || (raw[0] == '"' && raw[raw.len() - 1] == '"'))
                {
                    raw = raw[1..raw.len() - 1].to_vec()
                }
                value = Some(if raw.is_empty() {
                    String::new()
                } else {
                    unescape_attr(&raw)
                });
                k = e;
            }
            attrs.push((name, value));
            k = skip(k);
        }
        let end: String = self.slice(k, endpos);
        let end = end.trim_matches(py_space);
        if end != ">" && end != "/>" {
            let s = self.slice(i, endpos);
            self.b.handle_data(&s);
            return endpos as isize;
        }
        if end.ends_with("/>") {
            self.b.handle_starttag(&tag, attrs, false);
            self.b.handle_endtag(&tag, false);
        } else {
            self.b.handle_starttag(&tag, attrs, true);
            if CDATA_CONTENT.contains(&tag.as_str()) || tag == "plaintext" {
                self.cdata = Some(tag);
                self.escapable = false;
            } else if RCDATA_CONTENT.contains(&tag.as_str()) {
                self.cdata = Some(tag);
                self.escapable = true;
            }
        }
        endpos as isize
    }
    fn parse_endtag(&mut self, i: usize) -> isize {
        if self.find(i + 2, ">").is_none() {
            return -1;
        }
        if !self.letter(i + 2) {
            if self.r.get(i + 2) == Some(&'>') {
                return (i + 3) as isize;
            }
            return self.parse_bogus_comment(i);
        }
        let j = self.locate_tag_end(i + 2);
        if self.r[j - 1] != '>' {
            return -1;
        }
        let mut k = i + 3;
        while k < self.r.len() && !(ws(self.r[k]) || self.r[k] == '/' || self.r[k] == '>') {
            k += 1
        }
        let tag = self.slice(i + 2, k).to_lowercase();
        self.b.handle_endtag(&tag, true);
        self.cdata = None;
        self.escapable = true;
        j as isize
    }
    fn parse_comment(&mut self, i: usize) -> isize {
        let r = self.r;
        // commentabruptclose `-?>` right after `<!--`
        let (start, end) = if r.get(i + 4) == Some(&'>') {
            (i + 4, i + 5)
        } else if r.get(i + 4) == Some(&'-') && r.get(i + 5) == Some(&'>') {
            (i + 4, i + 6)
        } else {
            // commentclose `--!?>`
            let mut found = None;
            let mut k = i + 4;
            while k + 2 < r.len() + 1 {
                if self.starts(k, "--!>") {
                    found = Some((k, k + 4));
                    break;
                }
                if self.starts(k, "-->") {
                    found = Some((k, k + 3));
                    break;
                }
                k += 1
            }
            match found {
                Some(f) => f,
                None => return -1,
            }
        };
        let s = self.slice(i + 4, start);
        self.b.special(&s, TextKind::Other);
        end as isize
    }
    fn parse_bogus_comment(&mut self, i: usize) -> isize {
        let Some(pos) = self.find(i + 2, ">") else {
            return -1;
        };
        let s = self.slice(i + 2, pos);
        self.b.special(&s, TextKind::Other);
        (pos + 1) as isize
    }
    fn parse_html_declaration(&mut self, i: usize) -> isize {
        if self.starts(i, "<!--") {
            return self.parse_comment(i);
        }
        if self.starts(i, "<![CDATA[") {
            let Some(j) = self.find(i + 9, "]]>") else {
                return -1;
            };
            let s = self.slice(i + 3, j);
            self.unknown_decl(&s);
            return (j + 3) as isize;
        }
        if self.slice(i, i + 9).to_lowercase() == "<!doctype" {
            let Some(gt) = self.find(i + 9, ">") else {
                return -1;
            };
            let s = self.slice(i + 2, gt);
            self.decl(&s);
            return (gt + 1) as isize;
        }
        self.parse_bogus_comment(i)
    }
    fn decl(&mut self, s: &str) {
        let rest: String = s.chars().skip(8).collect();
        self.b.special(&rest, TextKind::Other)
    }
    fn unknown_decl(&mut self, s: &str) {
        if s.to_uppercase().starts_with("CDATA[") {
            let rest: String = s.chars().skip(6).collect();
            self.b.special(&rest, TextKind::CData)
        } else {
            self.b.special(s, TextKind::Other)
        }
    }
    fn parse_pi(&mut self, i: usize) -> isize {
        let Some(j) = self.find(i + 2, ">") else {
            return -1;
        };
        let s = self.slice(i + 2, j);
        self.b.special(&s, TextKind::Other);
        (j + 1) as isize
    }
    /// `charref` at `i`: the end of the match (past the terminator).
    fn charref(&self, i: usize) -> Option<usize> {
        let r = self.r;
        if !(r.get(i) == Some(&'&') && r.get(i + 1) == Some(&'#')) {
            return None;
        }
        let nonhex = |k: usize| r.get(k).is_some_and(|c| !c.is_ascii_hexdigit());
        // decimal branch, with backtracking over the digit run
        let mut k = i + 2;
        while k < r.len() && r[k].is_ascii_digit() {
            k += 1
        }
        for end in (i + 3..=k).rev() {
            if nonhex(end) {
                return Some(end + 1);
            }
        }
        if matches!(r.get(i + 2), Some('x' | 'X')) {
            let mut k = i + 3;
            while k < r.len() && r[k].is_ascii_hexdigit() {
                k += 1
            }
            for end in (i + 4..=k).rev() {
                if nonhex(end) {
                    return Some(end + 1);
                }
            }
        }
        None
    }
    /// `entityref` at `i`: (name end, match end).
    fn entityref(&self, i: usize) -> Option<(usize, usize)> {
        let r = self.r;
        if !self.letter(i + 1) {
            return None;
        }
        let mut k = i + 2;
        while k < r.len() && (r[k].is_ascii_alphanumeric() || r[k] == '-' || r[k] == '.') {
            k += 1
        }
        let term = |x: usize| r.get(x).is_some_and(|c| !c.is_ascii_alphanumeric());
        (i + 2..=k).rev().find(|&e| term(e)).map(|e| (e, e + 1))
    }
    fn goahead(&mut self) {
        let r = self.r;
        let n = r.len();
        let mut i = 0;
        while i < n {
            let j = match self.interesting(i) {
                Some(j) => j,
                None => {
                    if self.cdata.is_some() {
                        break;
                    }
                    n
                }
            };
            if i < j {
                let s = self.slice(i, j);
                self.b.handle_data(&s);
            }
            i = j;
            if i == n {
                break;
            }
            if r[i] == '<' {
                let k = if self.letter(i + 1) {
                    self.parse_starttag(i)
                } else if self.starts(i, "</") {
                    self.parse_endtag(i)
                } else if self.starts(i, "<!--") {
                    self.parse_comment(i)
                } else if self.starts(i, "<?") {
                    self.parse_pi(i)
                } else if self.starts(i, "<!") {
                    self.parse_html_declaration(i)
                } else {
                    self.b.handle_data("<");
                    (i + 1) as isize
                };
                let k = if k < 0 {
                    // end of input: what close() does with an unterminated construct
                    if self.letter(i + 1) {
                    } else if self.starts(i, "</") {
                        if i + 2 == n {
                            self.b.handle_data("</");
                        } else if self.letter(i + 2) {
                        } else {
                            let s = self.slice(i + 2, n);
                            self.b.special(&s, TextKind::Other);
                        }
                    } else if self.starts(i, "<!--") {
                        let mut j = n;
                        for suffix in ["--!", "--", "-"] {
                            let sc: Vec<char> = suffix.chars().collect();
                            if n >= i + 4 + sc.len() && r[n - sc.len()..] == sc[..] {
                                j -= sc.len();
                                break;
                            }
                        }
                        let s = self.slice(i + 4, j);
                        self.b.special(&s, TextKind::Other);
                    } else if self.starts(i, "<![CDATA[") {
                        let s = self.slice(i + 3, n);
                        self.unknown_decl(&s);
                    } else if self.slice(i, i + 9).to_lowercase() == "<!doctype" {
                        let s = self.slice(i + 2, n);
                        self.decl(&s);
                    } else if self.starts(i, "<!") || self.starts(i, "<?") {
                        let s = self.slice(i + 2, n);
                        self.b.special(&s, TextKind::Other);
                    }
                    n
                } else {
                    k as usize
                };
                i = k;
            } else if self.starts(i, "&#") {
                if let Some(end) = self.charref(i) {
                    let name = self.slice(i + 2, end - 1);
                    self.b.handle_charref(&name);
                    i = if r[end - 1] == ';' { end } else { end - 1 };
                    continue;
                }
                let incomplete = r.get(i + 2).is_some_and(|c| c.is_ascii_digit())
                    || (matches!(r.get(i + 2), Some('x' | 'X'))
                        && r.get(i + 3).is_some_and(|c| c.is_ascii_hexdigit()));
                if incomplete {
                    let s = self.slice(i + 2, n);
                    self.b.handle_charref(&s);
                    i = n;
                    break;
                } else if i + 3 < n {
                    self.b.handle_data("&#");
                    i += 2;
                } else {
                    break;
                }
            } else if r[i] == '&' {
                if let Some((name_end, end)) = self.entityref(i) {
                    let name = self.slice(i + 1, name_end);
                    self.b.handle_entityref(&name);
                    i = if r[end - 1] == ';' { end } else { end - 1 };
                    continue;
                }
                if self.letter(i + 1) || r.get(i + 1) == Some(&'#') {
                    let s = self.slice(i + 1, n);
                    self.b.handle_entityref(&s);
                    i = n;
                    break;
                } else if i + 1 < n {
                    self.b.handle_data("&");
                    i += 1;
                } else {
                    break;
                }
            }
        }
        if i < n {
            let s = self.slice(i, n);
            self.b.handle_data(&s);
        }
    }
}

/// Parse a document the way `BeautifulSoup(markup, "html.parser")` does.
pub fn parse(source: &str) -> Dom {
    let chars: Vec<char> = source.chars().collect();
    let mut dom = Dom { nodes: vec![] };
    dom.nodes.push(Node {
        kind: Kind::Element {
            name: "[document]".into(),
            attrs: vec![],
        },
        parent: None,
        children: vec![],
    });
    let mut p = Parser {
        r: &chars,
        b: Builder {
            dom,
            stack: vec![ROOT],
            open: Default::default(),
            preserve: vec![],
            data: vec![],
            closed_empty: vec![],
        },
        cdata: None,
        escapable: true,
    };
    p.goahead();
    p.b.end_data(TextKind::Normal);
    while p.b.stack.len() > 1 {
        p.b.pop()
    }
    p.b.dom
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dump(d: &Dom, n: usize, out: &mut String) {
        match &d.nodes[n].kind {
            Kind::Element { name, .. } => {
                out.push('<');
                out.push_str(name);
                out.push('>');
                for &c in d.children(n) {
                    dump(d, c, out)
                }
                out.push_str("</");
                out.push_str(name);
                out.push('>');
            }
            Kind::Text(s, k) => {
                if *k == TextKind::Normal {
                    out.push_str(s)
                } else {
                    out.push_str(&format!("[{s}]"))
                }
            }
        }
    }
    fn tree(s: &str) -> String {
        let d = parse(s);
        let mut out = String::new();
        for &c in d.children(ROOT) {
            dump(&d, c, &mut out)
        }
        out
    }
    #[test]
    fn keeps_html_parser_nesting() {
        assert_eq!(tree("<p>a<div>b</div>c</p>"), "<p>a<div>b</div>c</p>");
        assert_eq!(tree("<li>a<li>b"), "<li>a<li>b</li></li>");
        assert_eq!(tree("<pre>\nx</pre>"), "<pre>\nx</pre>");
        assert_eq!(tree("a<br/>b<br>c</br>"), "a<br></br>b<br></br>c");
        assert_eq!(tree("<p>  \n </p>"), "<p>\n</p>");
        assert_eq!(tree("x</b>y"), "xy");
    }
    #[test]
    fn references_follow_html_parser() {
        assert_eq!(
            tree("a &amp; b &lt;c&gt; &foo; &#65;&#x42;"),
            "a & b <c> &foo AB"
        );
        assert_eq!(tree("&amp"), "&");
        assert_eq!(tree("<a title=\"x &amp; y\">t</a>"), "<a>t</a>");
        let d = parse("<a title=\"x &amp; y &copy=\">t</a>");
        assert_eq!(d.attr(1, "title"), Some("x & y &copy="));
        assert_eq!(tree("<!-- c -->x<!DOCTYPE html>"), "[ c ]x[html]");
        assert_eq!(tree("<script>a<b></script>"), "<script>a<b></script>");
    }
}
