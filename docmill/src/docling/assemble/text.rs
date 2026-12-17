//! docling/utils/text_normalization.py and PageAssembleModel.sanitize_text, with
//! Python's str predicates (`isspace`, `isalnum`, `\w`, ...) rebuilt from Rust's
//! Unicode tables. See [`py_isalpha`] for where the two can still disagree.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Python `str.isspace` for one character (and `\s` in a str pattern).
pub fn py_isspace(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Python `str.isalpha` for one character: general category L*.
///
/// Rust's `is_alphabetic` is the Alphabetic property, which adds letter numbers
/// (Nl) and Other_Alphabetic (mostly combining marks, plus circled and squared
/// Latin letters); those are taken out here. Characters outside these groups
/// that differ between the two definitions are not known to occur in PDFs.
pub fn py_isalpha(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphabetic();
    }
    c.is_alphabetic()
        && !is_combining_mark(c)
        && !is_letter_number(c)
        && !('\u{24B6}'..='\u{24E9}').contains(&c)
        && !('\u{1F130}'..='\u{1F189}').contains(&c)
}

fn is_letter_number(c: char) -> bool {
    matches!(c as u32,
        0x16EE..=0x16F0 | 0x2160..=0x2182 | 0x2185..=0x2188 | 0x3007 | 0x3021..=0x3029
        | 0x3038..=0x303A | 0xA6E6..=0xA6EF | 0x10140..=0x10174 | 0x10341 | 0x1034A
        | 0x103D1..=0x103D5 | 0x12400..=0x1246E)
}

/// Python `str.isalnum` for one character.
pub fn py_isalnum(c: char) -> bool {
    py_isalpha(c) || c.is_numeric()
}

/// A character of Python's `\w` in a str pattern.
pub fn py_word(c: char) -> bool {
    py_isalnum(c) || c == '_'
}

/// Python `str.isdecimal` (`\d`): general category Nd.
pub fn py_isdecimal(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_digit();
    }
    const ZEROS: [u32; 38] = [
        0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66, 0xDE6,
        0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90, 0x1B50,
        0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
        0x104A0, 0x11066,
    ];
    let u = c as u32;
    ZEROS.iter().any(|&z| u >= z && u < z + 10) || (0x1D7CE..=0x1D7FF).contains(&u)
}

/// Python `str.isdigit`: decimals plus the superscript, subscript and circled digits.
pub fn py_isdigit(c: char) -> bool {
    py_isdecimal(c)
        || matches!(c as u32,
            0xB2 | 0xB3 | 0xB9 | 0x1369..=0x1371 | 0x19DA | 0x2070 | 0x2074..=0x2079
            | 0x2080..=0x2089 | 0x2460..=0x2468 | 0x2474..=0x247C | 0x2488..=0x2490 | 0x24EA
            | 0x24F5..=0x24FD | 0x24FF | 0x2776..=0x277E | 0x2780..=0x2788 | 0x278A..=0x2792
            | 0x1F100..=0x1F10A)
}

/// Python `str.strip()` with no argument.
pub fn py_strip(s: &str) -> &str {
    s.trim_matches(py_isspace)
}

/// Python `str.lstrip()` with no argument.
pub fn py_lstrip(s: &str) -> &str {
    s.trim_start_matches(py_isspace)
}

/// Python `len(str)`: the number of code points.
pub fn py_len(s: &str) -> usize {
    s.chars().count()
}

/// `cell_text_lines`: the stripped, non-empty cell texts, STX restored to "-".
pub fn cell_text_lines<'a, I: IntoIterator<Item = &'a super::super::geom::TextCell>>(cells: I) -> Vec<String> {
    cells
        .into_iter()
        .filter(|c| !py_strip(&c.text).is_empty())
        .map(|c| py_strip(&c.text.replace('\u{2}', "-")).to_string())
        .collect()
}

fn ligature(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{FB00}' => "ff",
        '\u{FB01}' => "fi",
        '\u{FB02}' => "fl",
        '\u{FB03}' => "ffi",
        '\u{FB04}' => "ffl",
        '\u{FB05}' | '\u{FB06}' => "st",
        '\u{132}' => "IJ",
        '\u{133}' => "ij",
        '\u{F0A0}' => "",
        _ => return None,
    })
}

fn arabic_presentation(c: char) -> bool {
    matches!(c as u32, 0xFB50..=0xFDFF | 0xFE70..=0xFEFF)
}

/// `normalize_extracted_text`: typographic characters to ASCII, ligatures
/// expanded (with the spurious space after FB00-FB06 absorbed), Arabic
/// presentation forms folded with NFKC per run.
pub fn normalize_extracted_text(text: &str) -> String {
    let typo: Vec<char> = text
        .chars()
        .map(|c| match c {
            '\u{2044}' => '/',
            '\u{2019}' | '\u{2018}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            '\u{2022}' => '\u{B7}',
            c => c,
        })
        .collect();
    let mut lig = String::with_capacity(text.len());
    let mut i = 0;
    while i < typo.len() {
        let c = typo[i];
        if let Some(rep) = ligature(c) {
            lig.push_str(rep);
            let space = i + 2 < typo.len() && typo[i + 1] == ' ' && py_word(typo[i + 2]);
            if space {
                if !('\u{FB00}'..='\u{FB06}').contains(&c) {
                    lig.push(' ');
                }
                i += 2;
            } else {
                i += 1;
            }
        } else {
            lig.push(c);
            i += 1;
        }
    }
    if !lig.chars().any(arabic_presentation) {
        return lig;
    }
    let mut out = String::with_capacity(lig.len());
    let mut run = String::new();
    for c in lig.chars() {
        if arabic_presentation(c) {
            run.push(c);
        } else {
            if !run.is_empty() {
                out.extend(run.nfkc());
                run.clear();
            }
            out.push(c);
        }
    }
    if !run.is_empty() {
        out.extend(run.nfkc());
    }
    out
}

/// The maximal runs of `\w` characters (`re.findall(r"\b[\w]+\b", s)`).
pub fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if py_word(c) {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn all_alnum(s: &str) -> bool {
    !s.is_empty() && s.chars().all(py_isalnum)
}

/// PageAssembleModel.sanitize_text: join a cluster's lines, closing words
/// hyphenated across a line break, then normalize.
pub fn sanitize_text(lines: &[String]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut out: Vec<String> = lines.to_vec();
    for ix in 0..lines.len() - 1 {
        let prev_line = &lines[ix];
        let line = &lines[ix + 1];
        if prev_line.ends_with('-') {
            let prev_words = words(prev_line);
            let line_words = words(line);
            let pc: Vec<char> = prev_line.chars().collect();
            let attached = pc.len() > 1 && py_isalnum(pc[pc.len() - 2]);
            let both = !prev_words.is_empty() && !line_words.is_empty();
            let after_upper_abbrev = both
                && prev_words.last().unwrap().chars().last().unwrap().is_uppercase()
                && line_words[0].chars().next().unwrap().is_lowercase();
            if attached
                && both
                && all_alnum(prev_words.last().unwrap())
                && py_len(prev_words.last().unwrap()) > 1
                && all_alnum(&line_words[0])
                && !py_isdigit(line_words[0].chars().next().unwrap())
                && !after_upper_abbrev
            {
                out[ix].pop();
            } else if !attached {
                out[ix].push(' ');
            }
        } else {
            out[ix].push(' ');
        }
    }
    py_strip(&normalize_extracted_text(&out.concat())).to_string()
}
