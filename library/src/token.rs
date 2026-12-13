//! Shared engineering tokenizer. Normalization affects the index, never the evidence.
use unicode_normalization::UnicodeNormalization;

pub const MAX_TERM: usize = 128;

fn unit(s: &str) -> bool {
    if matches!(
        s,
        "°" | "°c" | "°f" | "%" | "db" | "dbm" | "rpm" | "mil" | "bit" | "bits" | "ppm" | "megaohm"
    ) {
        return true;
    }
    let base = |u: &str| {
        matches!(
            u,
            "a" | "v"
                | "w"
                | "s"
                | "f"
                | "h"
                | "hz"
                | "ohm"
                | "c"
                | "m"
                | "g"
                | "j"
                | "k"
                | "l"
                | "pa"
                | "sps"
                | "bps"
                | "wh"
                | "ah"
                | "rad"
                | "vpp"
                | "vrms"
        )
    };
    base(s) || (s.starts_with(['f', 'p', 'n', 'u', 'm', 'k', 'g', 't']) && base(&s[1..]))
}

// Returns the numeric prefix only when the remainder is a recognized unit.
// An unknown suffix belongs to the identifier (e.g. 74HC595, 1001000b).
fn quantity(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    let mut i = usize::from(s.starts_with(['+', '-']));
    let mut dot = false;
    let mut digit = false;
    while let Some(&ch) = bytes.get(i) {
        if ch.is_ascii_digit() {
            digit = true
        } else if ch == b'.' && !dot {
            dot = true
        } else {
            break;
        }
        i += 1;
    }
    if !digit {
        return None;
    }
    if bytes.get(i) == Some(&b'e') {
        i += 1;
        if matches!(bytes.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let start = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            return None;
        }
    }
    let suffix = s[i..].trim_start_matches('-');
    (suffix.is_empty() || unit(suffix)).then_some((&s[..i], suffix))
}

// A bare measurement is more specific than two unrelated OR terms.
// A split table may put the unit in the column header, so require the
// number and unit in the same chunk, but do not require adjacency.
pub fn measurement(terms: &[String]) -> bool {
    terms.len() == 3
        && terms.iter().any(|t| {
            quantity(t).is_some_and(|(num, u)| {
                !u.is_empty() && terms.iter().any(|s| s == num) && terms.iter().any(|s| s == u)
            })
        })
}

fn normalize(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut iter = input.nfkc().peekable();
    while let Some(ch) = iter.next() {
        // Preserve MΩ vs mΩ before folding the rest. These are nine
        // orders of magnitude apart and both common in component data.
        if ch == 'M' && matches!(iter.peek(), Some('Ω' | 'ω' | 'O' | 'o')) {
            out.push('M');
            continue;
        }
        match ch {
            'μ' | 'µ' | 'Μ' => out.push('u'),
            'ω' | 'Ω' => out.push_str("ohm"),
            '−' | '–' | '‑' | '‐' => out.push('-'),
            '_' if out.ends_with('\\') => {
                out.pop();
                out.push('_');
            }
            _ => out.extend(ch.to_lowercase()),
        }
    }
    if out.contains("Mohm") {
        out = out.replace("Mohm", "megaohm");
    }
    out.make_ascii_lowercase();
    out
}

fn core(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '°' | '%')
}

pub fn tokenize(input: &str, query: bool, mut emit: impl FnMut(&str)) {
    let s = normalize(input);
    let mut prev = None;
    let mut iter = s.char_indices().peekable();
    while let Some((start, ch)) = iter.next() {
        let signed =
            matches!(ch, '+' | '-' | '.') && iter.peek().is_some_and(|(_, c)| c.is_ascii_digit());
        // Differential inputs and active-low signals can have a leading
        // marker. Require an adjoining letter to skip list/heading syntax.
        let pin_prefix = matches!(ch, '+' | '-' | '/' | '!' | '~' | '#')
            && iter.peek().is_some_and(|(_, c)| c.is_ascii_alphabetic());
        if !core(ch) && !signed && !pin_prefix {
            if !ch.is_whitespace() && !matches!(ch, '|' | '*' | '~') {
                prev = None
            }
            continue;
        }
        let mut end = start + ch.len_utf8();
        let mut last = ch;
        let mut alpha = ch.is_alphabetic();
        let mut digit = ch.is_ascii_digit();
        while let Some(&(i, c)) = iter.peek() {
            let next = || s[i + c.len_utf8()..].chars().next();
            if core(c)
                || (c == '.' && last.is_ascii_digit() && next().is_some_and(|n| n.is_ascii_digit()))
                || (c == '.' && alpha && digit && next().is_some_and(|n| n.is_ascii_alphanumeric()))
                || (matches!(c, '-' | '/') && next().is_some_and(core))
                || (c == '+' && last == 'e' && next().is_some_and(|n| n.is_ascii_digit()))
            {
                iter.next();
                alpha |= c.is_alphabetic();
                digit |= c.is_ascii_digit();
                last = c;
                end = i + c.len_utf8();
            } else {
                if matches!(c, '+' | '-' | '#') && alpha && last.is_ascii_alphanumeric() {
                    iter.next();
                    end += 1;
                }
                break;
            }
        }
        let term = &s[start..end];
        if term.len() > MAX_TERM || !term.chars().any(char::is_alphanumeric) && term != "%" {
            prev = None;
            continue;
        }
        let term = term
            .strip_suffix("ohms")
            .map_or(term, |_| &term[..term.len() - 1]);
        if let Some((number, suffix)) = quantity(term) {
            emit(number);
            if suffix.is_empty() {
                prev = Some(number)
            } else {
                emit(suffix);
                emit(&format!("{number}{suffix}"));
                prev = None;
            }
            continue;
        }
        if let Some(number) = prev.take()
            && unit(term)
            && number.len() + term.len() <= MAX_TERM
        {
            emit(&format!("{number}{term}"));
        }
        emit(term);
        if query {
            continue;
        }
        // Secondary keys make the components searchable without weakening an
        // exact query for a particular slash pin or hyphenated part number.
        let term = if pin_prefix {
            emit(&term[1..]);
            &term[1..]
        } else {
            term
        };
        if let Some((base, _)) = term.rsplit_once('.')
            && base.chars().any(char::is_alphabetic)
        {
            emit(base);
        }
        if term.trim_end_matches('-').contains(['-', '/']) {
            for part in term.split(['-', '/']).filter(|p| !p.is_empty()) {
                emit(part);
                if let Some((number, u)) = quantity(part)
                    && !u.is_empty()
                {
                    emit(number);
                    emit(u);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tokens(s: &str) -> Vec<String> {
        let mut v = vec![];
        tokenize(s, false, |t| v.push(t.to_owned()));
        v.sort();
        v
    }
    #[test]
    fn quantities_and_identifiers() {
        for s in ["35µA", "35 μA", "35 uA", "35uA", "35 | | µA"] {
            assert_eq!(tokens(s), ["35", "35ua", "ua"], "{s}");
        }
        for s in ["2.2kΩ", "2.2 kohms", "2.2 kΩ"] {
            assert_eq!(tokens(s), ["2.2", "2.2kohm", "kohm"]);
        }
        for s in ["I²C", "I2C", "I₂C"] {
            assert_eq!(tokens(s), ["i2c"]);
        }
        let ids = tokens(r"GPIO\_A0 ABC-4L2_3 /RESET PWR_EN ALERT/RDY COMP\_QUE[1:0] V+ 0x1FC");
        for t in [
            "gpio_a0",
            "abc-4l2_3",
            "reset",
            "pwr_en",
            "alert/rdy",
            "comp_que",
            "v+",
            "0x1fc",
        ] {
            assert!(ids.iter().any(|a| a == t), "{t} {ids:?}");
        }
        assert_eq!(tokens("0.35μA"), ["0.35", "0.35ua", "ua"]);
        assert_ne!(tokens("0.35µA"), tokens("35µA"));
        assert_eq!(tokens("−40°C"), tokens("-40 °C"));
        assert_eq!(tokens("150 Ω"), tokens("150ohm"));
    }
}
