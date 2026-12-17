//! Office Math (OMML) to LaTeX, ported from Docling 2.157's
//! docling/backend/docx/latex/omml.py and latex_dict.py (MIT, see NOTICE;
//! adapted there from dwml). Characters go through pylatexenc's encoder,
//! whose single-character results are in `latexenc`.
use roxmltree::Node;
use std::collections::HashMap;

pub const NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
const CHARS: &[char] = &['{', '}', '_', '^', '#', '&', '$', '%', '~'];
const MATH_CHARS: &[char] = &['\\', '<', '>', '=', '+', '*', '/', '^', '_', '{', '}'];
const BRK: &str = "\\\\";
const FUNC_PLACE: &str = "{fe}";

fn chr(k: &str) -> Option<&'static str> {
    Some(match k {
        "\u{0300}" => "\\grave{%s}",
        "\u{0301}" => "\\acute{%s}",
        "\u{0302}" => "\\hat{%s}",
        "\u{0303}" => "\\tilde{%s}",
        "\u{0304}" => "\\bar{%s}",
        "\u{0305}" => "\\overbar{%s}",
        "\u{0306}" => "\\breve{%s}",
        "\u{0307}" => "\\dot{%s}",
        "\u{0308}" => "\\ddot{%s}",
        "\u{0309}" => "\\ovhook{%s}",
        "\u{030a}" => "\\ocirc{%s}",
        "\u{030c}" => "\\check{%s}",
        "\u{0310}" => "\\candra{%s}",
        "\u{0312}" => "\\oturnedcomma{%s}",
        "\u{0315}" => "\\ocommatopright{%s}",
        "\u{031a}" => "\\droang{%s}",
        "\u{0338}" => "\\not{%s}",
        "\u{20d0}" => "\\leftharpoonaccent{%s}",
        "\u{20d1}" => "\\rightharpoonaccent{%s}",
        "\u{20d2}" => "\\vertoverlay{%s}",
        "\u{20d6}" => "\\overleftarrow{%s}",
        "\u{20d7}" => "\\vec{%s}",
        "\u{20db}" => "\\dddot{%s}",
        "\u{20dc}" => "\\ddddot{%s}",
        "\u{20e1}" => "\\overleftrightarrow{%s}",
        "\u{20e7}" => "\\annuity{%s}",
        "\u{20e9}" => "\\widebridgeabove{%s}",
        "\u{20f0}" => "\\asteraccent{%s}",
        "\u{0330}" => "\\wideutilde{%s}",
        "\u{0331}" => "\\underbar{%s}",
        "\u{20e8}" => "\\threeunderdot{%s}",
        "\u{20ec}" => "\\underrightharpoondown{%s}",
        "\u{20ed}" => "\\underleftharpoondown{%s}",
        "\u{20ee}" => "\\underledtarrow{%s}",
        "\u{20ef}" => "\\underrightarrow{%s}",
        "\u{23b4}" => "\\overbracket{%s}",
        "\u{23dc}" => "\\overparen{%s}",
        "\u{23de}" => "\\overbrace{%s}",
        "\u{23b5}" => "\\underbracket{%s}",
        "\u{23dd}" => "\\underparen{%s}",
        "\u{23df}" => "\\underbrace{%s}",
        _ => return None,
    })
}
fn chr_bo(k: &str) -> Option<&'static str> {
    Some(match k {
        "\u{2140}" => "\\Bbbsum",
        "\u{220f}" => "\\prod",
        "\u{2210}" => "\\coprod",
        "\u{2211}" => "\\sum",
        "\u{222b}" => "\\int",
        "\u{222c}" => "\\iint",
        "\u{222d}" => "\\iiint",
        "\u{222e}" => "\\oint",
        "\u{222f}" => "\\oiint",
        "\u{2230}" => "\\oiiint",
        "\u{22c0}" => "\\bigwedge",
        "\u{22c1}" => "\\bigvee",
        "\u{22c2}" => "\\bigcap",
        "\u{22c3}" => "\\bigcup",
        "\u{2a00}" => "\\bigodot",
        "\u{2a01}" => "\\bigoplus",
        "\u{2a02}" => "\\bigotimes",
        _ => return None,
    })
}
fn t_map(k: &str) -> Option<&'static str> {
    let mut c = k.chars();
    let (Some(ch), None) = (c.next(), c.next()) else {
        return None;
    };
    const GREEK: [&str; 32] = [
        "\\alpha ",
        "\\beta ",
        "\\gamma ",
        "\\theta ",
        "\\epsilon ",
        "\\zeta ",
        "\\eta ",
        "\\theta ",
        "\\iota ",
        "\\kappa ",
        "\\lambda ",
        "\\m ",
        "\\n ",
        "\\xi ",
        "\\omicron ",
        "\\pi ",
        "\\rho ",
        "\\varsigma ",
        "\\sigma ",
        "\\ta ",
        "\\upsilon ",
        "\\phi ",
        "\\chi ",
        "\\psi ",
        "\\omega ",
        "\\partial ",
        "\\varepsilon ",
        "\\vartheta ",
        "\\varkappa ",
        "\\varphi ",
        "\\varrho ",
        "\\varpi ",
    ];
    const LATIN: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefg";
    let cp = ch as u32;
    if (0x1d6fc..=0x1d71b).contains(&cp) {
        return Some(GREEK[(cp - 0x1d6fc) as usize]);
    }
    if (0x1d434..=0x1d454).contains(&cp) {
        let i = (cp - 0x1d434) as usize;
        return Some(&LATIN[i..i + 1]);
    }
    if (0x1d456..=0x1d467).contains(&cp) {
        const REST: &str = "ijklmnopqrstuvwxyz";
        let i = (cp - 0x1d456) as usize;
        return Some(&REST[i..i + 1]);
    }
    Some(match ch {
        '\u{2190}' => "\\leftarrow ",
        '\u{2191}' => "\\uparrow ",
        '\u{2192}' => "\\rightarrow ",
        '\u{2193}' => "\\downright ",
        '\u{2194}' => "\\leftrightarrow ",
        '\u{2195}' => "\\updownarrow ",
        '\u{2196}' => "\\nwarrow ",
        '\u{2197}' => "\\nearrow ",
        '\u{2198}' => "\\searrow ",
        '\u{2199}' => "\\swarrow ",
        '\u{22ee}' => "\\vdots ",
        '\u{22ef}' => "\\cdots ",
        '\u{22f0}' => "\\adots ",
        '\u{22f1}' => "\\ddots ",
        '\u{2260}' => "\\ne ",
        '\u{2264}' => "\\leq ",
        '\u{2265}' => "\\geq ",
        '\u{2266}' => "\\leqq ",
        '\u{2267}' => "\\geqq ",
        '\u{2268}' => "\\lneqq ",
        '\u{2269}' => "\\gneqq ",
        '\u{226a}' => "\\ll ",
        '\u{226b}' => "\\gg ",
        '\u{2208}' => "\\in ",
        '\u{2209}' => "\\notin ",
        '\u{220b}' => "\\ni ",
        '\u{220c}' => "\\nni ",
        '\u{221e}' => "\\infty ",
        '\u{00b1}' => "\\pm ",
        '\u{2213}' => "\\mp ",
        _ => return None,
    })
}
fn func(k: &str) -> Option<&'static str> {
    Some(match k {
        "sin" => "\\sin({fe})",
        "cos" => "\\cos({fe})",
        "tan" => "\\tan({fe})",
        "arcsin" => "\\arcsin({fe})",
        "arccos" => "\\arccos({fe})",
        "arctan" => "\\arctan({fe})",
        "arccot" => "\\arccot({fe})",
        "sinh" => "\\sinh({fe})",
        "cosh" => "\\cosh({fe})",
        "tanh" => "\\tanh({fe})",
        "coth" => "\\coth({fe})",
        "sec" => "\\sec({fe})",
        "csc" => "\\csc({fe})",
        "mod" => "\\mod {fe}",
        "max" => "\\max({fe})",
        "min" => "\\min({fe})",
        "log" => "\\log({fe})",
        "ln" => "\\ln({fe})",
        "exp" => "\\exp({fe})",
        "det" => "\\det({fe})",
        "gcd" => "\\gcd({fe})",
        "deg" => "\\deg({fe})",
        "hom" => "\\hom({fe})",
        "ker" => "\\ker({fe})",
        "dim" => "\\dim({fe})",
        "arg" => "\\arg({fe})",
        "inf" => "\\inf({fe})",
        "sup" => "\\sup({fe})",
        "lim" => "\\lim({fe})",
        "Pr" => "\\Pr({fe})",
        _ => return None,
    })
}
fn lim_func(k: &str) -> Option<&'static str> {
    Some(match k {
        "lim" => "\\lim_{%(lim)s}",
        "max" => "\\max_{%(lim)s}",
        "min" => "\\min_{%(lim)s}",
        "argmax" => "\\operatorname{argmax}_{%(lim)s}",
        "argmin" => "\\operatorname{argmin}_{%(lim)s}",
        _ => return None,
    })
}
const GROUPING_FUNCS: &[&str] = &[
    "\\underbrace",
    "\\overbrace",
    "\\underparen",
    "\\overparen",
    "\\underbracket",
    "\\overbracket",
];

/// `get_val`: the key's entry in `store`, the key itself, or the default.
fn get_val(key: Option<&str>, default: &str, store: fn(&str) -> Option<&'static str>) -> String {
    match key {
        Some(k) => store(k).unwrap_or(k).to_owned(),
        None => default.to_owned(),
    }
}
/// `template % (value,)` for templates with one `%s`.
fn pct1(template: &str, value: &str) -> String {
    template.replacen("%s", value, 1)
}
/// `template % {...}` for named `%(name)s` fields. Python prints None as "None".
fn pct(template: &str, fields: &[(&str, Option<&str>)]) -> String {
    let mut out = template.to_owned();
    for (k, v) in fields {
        out = out.replace(&format!("%({k})s"), v.unwrap_or("None"));
    }
    out
}

pub fn escape_latex(s: &str) -> String {
    let s = s.replace("\\\\", "\\");
    let mut out = String::new();
    let mut last = None;
    for c in s.chars() {
        if CHARS.contains(&c) && last != Some('\\') {
            out.push('\\');
        }
        out.push(c);
        last = Some(c);
    }
    out
}

fn unwrap_ensuremath(text: &str) -> String {
    let prefix = "\\ensuremath{";
    let mut text: Vec<char> = text.chars().collect();
    let p: Vec<char> = prefix.chars().collect();
    while let Some(start) = text.windows(p.len()).position(|w| w == p.as_slice()) {
        let mut depth = 1;
        let mut idx = start + p.len();
        while depth > 0 && idx < text.len() {
            let ch = text[idx];
            if ch == '\\' {
                idx += 2;
                continue;
            }
            if ch == '{' {
                depth += 1
            } else if ch == '}' {
                depth -= 1
            }
            idx += 1;
        }
        if depth != 0 {
            break;
        }
        let inner: String = text[start + p.len()..idx - 1].iter().collect();
        let head: String = text[..start].iter().collect();
        let tail: String = text[idx..].iter().collect();
        text = format!("{head} {inner} {tail}").chars().collect();
    }
    text.into_iter().collect()
}

fn encode(c: char) -> String {
    let cp = c as u32;
    match crate::latexenc::TABLE.binary_search_by_key(&cp, |e| e.0) {
        Ok(i) => crate::latexenc::TABLE[i].1.to_owned(),
        Err(_) => c.to_string(),
    }
}

fn process_unicode(s: char) -> String {
    match s {
        '\u{2013}' | '\u{2014}' | '\u{2212}' => return "-".into(),
        '^' => return "^".into(),
        '\u{d7}' => return "\\times ".into(),
        _ => {}
    }
    let mut out = encode(s);
    if s != '{' && out.starts_with('{') && s != '}' && out.ends_with('}') && out.len() >= 2 {
        out = format!(" {} ", &out[1..out.len() - 1]);
    }
    if out.contains("ensuremath") {
        out = unwrap_ensuremath(&out);
    }
    if crate::pyhtml::py_strip(&out).starts_with("\\text") {
        out = format!(" \\text{{{out}}} ");
    }
    out
}

/// The text of an element as lxml has it once comments are removed.
pub fn elem_text(n: Node) -> String {
    let mut s = String::new();
    for c in n.children() {
        if c.is_element() {
            break;
        }
        if c.is_text() {
            s += c.text().unwrap_or("");
        }
    }
    s
}

fn is_m(n: Node) -> bool {
    n.is_element() && n.tag_name().namespace() == Some(NS)
}

#[derive(Default, Clone)]
struct Pr {
    text: String,
    inner: HashMap<String, Option<String>>,
}
impl Pr {
    fn new(elm: Node) -> Pr {
        let mut pr = Pr::default();
        let mut text = String::new();
        for e in elm.children().filter(|e| is_m(*e)) {
            let stag = e.tag_name().name();
            match stag {
                "brk" => {
                    pr.inner.insert("brk".into(), Some(BRK.into()));
                    text += BRK;
                }
                "chr" | "pos" | "begChr" | "endChr" | "sepChr" | "type" => {
                    pr.inner
                        .insert(stag.into(), e.attribute((NS, "val")).map(str::to_owned));
                }
                _ => {}
            }
        }
        pr.text = text;
        pr
    }
    fn get(&self, k: &str) -> Option<&str> {
        self.inner.get(k).and_then(|v| v.as_deref())
    }
}

#[derive(Clone)]
enum Val {
    S(String),
    P(Pr),
}
impl Val {
    fn s(&self) -> String {
        match self {
            Val::S(s) => s.clone(),
            Val::P(p) => p.text.clone(),
        }
    }
}

fn children_list<'a, 'i>(
    elm: Node<'a, 'i>,
    include: Option<&[&str]>,
) -> Vec<(String, Val, Node<'a, 'i>)> {
    let mut out = vec![];
    for e in elm.children().filter(|e| is_m(*e)) {
        let stag = e.tag_name().name();
        if let Some(inc) = include
            && !inc.contains(&stag)
        {
            continue;
        }
        let t = call(e, stag).or_else(|| unknown(e, stag));
        if let Some(t) = t {
            out.push((stag.to_owned(), t, e));
        }
    }
    out
}
fn children_dict(elm: Node, include: Option<&[&str]>) -> HashMap<String, Val> {
    children_list(elm, include)
        .into_iter()
        .map(|(k, v, _)| (k, v))
        .collect()
}
fn children(elm: Node, include: Option<&[&str]>) -> String {
    children_list(elm, include)
        .into_iter()
        .map(|(_, v, _)| v.s())
        .collect()
}
fn unknown(elm: Node, stag: &str) -> Option<Val> {
    if matches!(stag, "box" | "num" | "den" | "deg" | "e") {
        Some(Val::S(children(elm, None)))
    } else if stag.ends_with("Pr") {
        Some(Val::P(Pr::new(elm)))
    } else {
        None
    }
}
fn props(d: &HashMap<String, Val>, stag: &str) -> Pr {
    match d.get(stag) {
        Some(Val::P(p)) => p.clone(),
        _ => Pr::default(),
    }
}
fn get_s(d: &HashMap<String, Val>, k: &str) -> Option<String> {
    d.get(k).map(Val::s)
}

fn call(e: Node, stag: &str) -> Option<Val> {
    let s = match stag {
        "acc" => {
            let d = children_dict(e, None);
            let l = get_val(props(&d, "accPr").get("chr"), "\\hat{%s}", chr);
            if l.contains("%s") {
                pct1(&l, &get_s(&d, "e").unwrap_or_default())
            } else {
                l
            }
        }
        "r" => do_r(e),
        "bar" => {
            let d = children_dict(e, None);
            let pr = props(&d, "barPr");
            let l = get_val(pr.get("pos"), "\\overline{%s}", |k| match k {
                "top" => Some("\\overline{%s}"),
                "bot" => Some("\\underline{%s}"),
                _ => None,
            });
            if l.contains("%s") {
                pr.text.clone() + &pct1(&l, &get_s(&d, "e").unwrap_or_default())
            } else {
                pr.text.clone() + &l
            }
        }
        "sSub" | "sSup" | "sSubSup" => {
            let pr = format!("{stag}Pr");
            let d = children_dict(e, Some(&["e", "sub", "sup", &pr]));
            let mut base = get_s(&d, "e").unwrap_or_default();
            base.truncate(base.trim_end_matches(crate::pyhtml::py_space).len());
            if base.contains("\\frac") || base.contains("\\sqrt") {
                base = format!("{{{base}}}")
            }
            let unwrap = |s: String, m: &str| {
                let p = format!("{m}{{");
                if s.starts_with(&p) && s.ends_with('}') && s.len() > p.len() {
                    s[p.len()..s.len() - 1].to_owned()
                } else if s == format!("{p}}}") {
                    String::new()
                } else {
                    s
                }
            };
            let sub = || unwrap(get_s(&d, "sub").unwrap_or_default(), "_");
            let sup = || unwrap(get_s(&d, "sup").unwrap_or_default(), "^");
            match stag {
                "sSub" => format!("{base}_{{{}}}", sub()),
                "sSup" => format!("{base}^{{{}}}", sup()),
                _ => format!("{base}_{{{}}}^{{{}}}", sub(), sup()),
            }
        }
        "sub" => format!("_{{{}}}", children(e, None)),
        "sup" => format!("^{{{}}}", children(e, None)),
        "f" => {
            let d = children_dict(e, None);
            let num = get_s(&d, "num");
            let den = get_s(&d, "den");
            let fields = [("num", num.as_deref()), ("den", den.as_deref())];
            match d.get("fPr") {
                Some(Val::P(pr)) => {
                    let l = get_val(pr.get("type"), "\\frac{%(num)s}{%(den)s}", |k| {
                        Some(match k {
                            "bar" => "\\frac{%(num)s}{%(den)s}",
                            "skw" => "^{%(num)s}/_{%(den)s}",
                            "noBar" => "\\genfrac{}{}{0pt}{}{%(num)s}{%(den)s}",
                            "lin" => "{%(num)s}/{%(den)s}",
                            _ => return None,
                        })
                    });
                    pr.text.clone() + &pct(&l, &fields)
                }
                Some(v) => v.s() + &pct("\\frac{%(num)s}{%(den)s}", &fields),
                None => pct("\\frac{%(num)s}{%(den)s}", &fields),
            }
        }
        "func" => {
            let d = children_dict(e, None);
            get_s(&d, "fName")
                .unwrap_or_default()
                .replace(FUNC_PLACE, &get_s(&d, "e").unwrap_or_default())
        }
        "fName" => {
            let mut t = String::new();
            for (stag, v, _) in children_list(e, None) {
                match v {
                    Val::S(s) if stag == "r" => t += func(&s).unwrap_or(&s),
                    Val::S(s) => t += &s,
                    Val::P(_) => {}
                }
            }
            if t.contains(FUNC_PLACE) {
                t
            } else {
                t + FUNC_PLACE
            }
        }
        "groupChr" => {
            let d = children_dict(e, None);
            let pr = props(&d, "groupChrPr");
            let l = get_val(pr.get("chr"), "\\underbrace{%s}", chr);
            if l.contains("%s") {
                pr.text.clone() + &pct1(&l, &get_s(&d, "e").unwrap_or_default())
            } else {
                pr.text.clone() + &l
            }
        }
        "d" => {
            let list = children_list(e, None);
            let d: HashMap<String, Val> = list
                .iter()
                .map(|(k, v, _)| (k.clone(), v.clone()))
                .collect();
            let pr = props(&d, "dPr");
            let s = get_val(pr.get("begChr"), "(", t_map);
            let en = get_val(pr.get("endChr"), ")", t_map);
            let sep = get_val(pr.get("sepChr"), "|", t_map);
            let text = list
                .iter()
                .filter(|(k, _, _)| k == "e")
                .map(|(_, v, _)| v.s())
                .collect::<Vec<_>>()
                .join(&escape_latex(&sep));
            let side = |v: &str| {
                if v.is_empty() {
                    ".".to_owned()
                } else {
                    escape_latex(v)
                }
            };
            format!("{}\\left{}{text}\\right{}", pr.text, side(&s), side(&en))
        }
        "sPre" => return None,
        "rad" => {
            let d = children_dict(e, None);
            let text = get_s(&d, "e");
            match get_s(&d, "deg").filter(|s| !s.is_empty()) {
                Some(deg) => pct(
                    "\\sqrt[%(deg)s]{%(text)s}",
                    &[("deg", Some(&deg)), ("text", text.as_deref())],
                ),
                None => pct("\\sqrt{%(text)s}", &[("text", text.as_deref())]),
            }
        }
        "eqArr" => children_list(e, Some(&["e"]))
            .into_iter()
            .map(|(_, v, _)| v.s())
            .collect::<Vec<_>>()
            .join(BRK),
        "limLow" => {
            let d = children_dict(e, Some(&["e", "lim"]));
            let base = get_s(&d, "e").unwrap_or_default();
            let lim = get_s(&d, "lim").unwrap_or_default();
            if let Some(l) = lim_func(&base) {
                pct(l, &[("lim", Some(&lim))])
            } else {
                let _ = GROUPING_FUNCS;
                format!("{base}_{{{lim}}}")
            }
        }
        "limUpp" => {
            let d = children_dict(e, Some(&["e", "lim"]));
            pct(
                "\\overset{%(lim)s}{%(text)s}",
                &[
                    ("lim", get_s(&d, "lim").as_deref()),
                    ("text", get_s(&d, "e").as_deref()),
                ],
            )
        }
        "lim" => {
            let mut r = children(e, None).replace("\\rightarrow", "\\to");
            r.truncate(r.trim_end_matches(crate::pyhtml::py_space).len());
            if r.ends_with("\\\\") {
                r.truncate(r.len() - 2);
                r.truncate(r.trim_end_matches(crate::pyhtml::py_space).len());
            }
            if !r.is_empty() && !r.contains(MATH_CHARS) {
                r = r.replace(' ', "\\ ");
            }
            r
        }
        "m" => {
            let rows: Vec<String> = children_list(e, None)
                .into_iter()
                .filter(|(k, _, _)| k == "mr")
                .map(|(_, v, _)| v.s())
                .collect();
            format!("\\begin{{matrix}}{}\\end{{matrix}}", rows.join(BRK))
        }
        "mr" => children_list(e, Some(&["e"]))
            .into_iter()
            .map(|(_, v, _)| v.s())
            .collect::<Vec<_>>()
            .join("&"),
        "nary" => {
            let mut bo = String::new();
            let mut res = String::new();
            for (k, v, _) in children_list(e, None) {
                if k == "naryPr" {
                    let c = match &v {
                        Val::P(p) => p.get("chr").map(str::to_owned),
                        Val::S(_) => None,
                    };
                    bo = get_val(c.as_deref(), "\\int", chr_bo);
                } else {
                    res += &v.s();
                }
            }
            bo + &res
        }
        _ => return None,
    };
    Some(Val::S(s))
}

fn do_r(e: Node) -> String {
    let t = e
        .children()
        .find(|c| is_m(*c) && c.tag_name().name() == "t")
        .map(elem_text);
    let found = t.clone().unwrap_or_default();
    let mut s = String::new();
    for c in found.chars() {
        s += &process_unicode(c);
    }
    let mut proc = escape_latex(&s);
    if !found.contains('{') && proc.contains("\\{") {
        proc = proc.replace("\\{", "{");
    }
    if !found.contains('}') && proc.contains("\\}") {
        proc = proc.replace("\\}", "}");
    }
    if found.contains('^') && proc.contains("\\^") {
        proc = proc.replace("\\^", "^");
    }
    proc
}

/// `str(oMath2Latex(element))`.
pub fn to_latex(element: Node) -> String {
    children(element, None).replace("  ", " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fraction_and_scripts() {
        let x = format!(
            r#"<m:oMath xmlns:m="{NS}"><m:f><m:num><m:r><m:t>a</m:t></m:r></m:num><m:den><m:r><m:t>b</m:t></m:r></m:den></m:f><m:sSup><m:e><m:r><m:t>x</m:t></m:r></m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:oMath>"#
        );
        let d = roxmltree::Document::parse(&x).unwrap();
        assert_eq!(to_latex(d.root_element()), "\\frac{a}{b}x^{2}");
    }
}
