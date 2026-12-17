//! The two forms a Docling hyperlink takes: pydantic's `AnyUrl` (WHATWG URL
//! serialization, from the Rust `url` crate inside pydantic-core) and, when that
//! rejects the string, `pathlib.Path`.
//!
//! This is a subset of the WHATWG parser: scheme, authority with an ASCII host,
//! default ports, dot segments and the percent-encode sets. Hosts that need IDNA
//! (non-ASCII), IPv6 literals and IPv4 number forms are kept as written, lower-cased.

/// A text element's hyperlink: `AnyUrl` or, failing that, `Path`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hyperlink {
    Url(String),
    Path(String),
}

impl Hyperlink {
    pub fn as_str(&self) -> &str {
        match self {
            Hyperlink::Url(s) | Hyperlink::Path(s) => s,
        }
    }
    /// `AnyUrl(s)`, else `Path(s)`.
    pub fn parse(s: &str) -> Hyperlink {
        match any_url(s) {
            Some(u) => Hyperlink::Url(u),
            None => Hyperlink::Path(py_path(s)),
        }
    }
}

fn special_port(scheme: &str) -> Option<Option<u16>> {
    match scheme {
        "http" | "ws" => Some(Some(80)),
        "https" | "wss" => Some(Some(443)),
        "ftp" => Some(Some(21)),
        "file" => Some(None),
        _ => None,
    }
}

fn enc(out: &mut String, c: char, set: fn(u8) -> bool) {
    if c.is_ascii() && !set(c as u8) {
        out.push(c);
    } else {
        let mut buf = [0u8; 4];
        for b in c.encode_utf8(&mut buf).bytes() {
            out.push_str(&format!("%{b:02X}"));
        }
    }
}

fn c0(b: u8) -> bool {
    b < 0x20 || b == 0x7F
}
fn fragment_set(b: u8) -> bool {
    c0(b) || matches!(b, b' ' | b'"' | b'<' | b'>' | b'`')
}
fn query_set(b: u8) -> bool {
    c0(b) || matches!(b, b' ' | b'"' | b'#' | b'<' | b'>')
}
fn special_query_set(b: u8) -> bool {
    query_set(b) || b == b'\''
}
fn path_set(b: u8) -> bool {
    query_set(b) || matches!(b, b'?' | b'`' | b'{' | b'}' | b'^')
}
fn userinfo_set(b: u8) -> bool {
    path_set(b) || matches!(b, b'/' | b':' | b';' | b'=' | b'@' | b'[' | b'\\' | b']' | b'|')
}

/// `str(AnyUrl(s))`, or None where pydantic raises (no scheme, empty host, bad port).
pub fn any_url(input: &str) -> Option<String> {
    let s: String = input
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|&c| c != '\t' && c != '\n' && c != '\r')
        .collect();
    let colon = s.find(':')?;
    let scheme = &s[..colon];
    let mut sc = scheme.chars();
    if !sc.next()?.is_ascii_alphabetic() || !sc.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    let scheme = scheme.to_ascii_lowercase();
    let rest = &s[colon + 1..];
    let special = special_port(&scheme);
    let mut out = format!("{scheme}:");

    // Split off fragment and query.
    let (rest, fragment) = match rest.find('#') {
        Some(i) => (&rest[..i], Some(&rest[i + 1..])),
        None => (rest, None),
    };
    let (rest, query) = match rest.find('?') {
        Some(i) => (&rest[..i], Some(&rest[i + 1..])),
        None => (rest, None),
    };

    let path: &str;
    if let Some(default_port) = special {
        let r = rest.trim_start_matches(['/', '\\']);
        let end = r.find(['/', '\\']).unwrap_or(r.len());
        let (auth, p) = (&r[..end], &r[end..]);
        let (userinfo, hostport) = match auth.rfind('@') {
            Some(i) => (Some(&auth[..i]), &auth[i + 1..]),
            None => (None, auth),
        };
        let (host, port) = if hostport.starts_with('[') {
            match hostport.find(']') {
                Some(i) => (&hostport[..=i], hostport[i + 1..].strip_prefix(':')),
                None => return None,
            }
        } else {
            match hostport.rfind(':') {
                Some(i) => (&hostport[..i], Some(&hostport[i + 1..])),
                None => (hostport, None),
            }
        };
        if host.is_empty() && scheme != "file" {
            return None;
        }
        let host = percent_decode(host).to_lowercase();
        if !host.starts_with('[')
            && host.chars().any(|c| c < ' ' || matches!(c, ' ' | '#' | '/' | '<' | '>' | '?' | '@' | '[' | '\\' | ']' | '^' | '|'))
        {
            return None;
        }
        out.push_str("//");
        if let Some(ui) = userinfo {
            let (user, pass) = match ui.find(':') {
                Some(i) => (&ui[..i], Some(&ui[i + 1..])),
                None => (ui, None),
            };
            for c in user.chars() {
                enc(&mut out, c, userinfo_set);
            }
            if let Some(pw) = pass.filter(|p| !p.is_empty()) {
                out.push(':');
                for c in pw.chars() {
                    enc(&mut out, c, userinfo_set);
                }
            }
            if !ui.is_empty() {
                out.push('@');
            }
        }
        out.push_str(&host);
        if let Some(port) = port.filter(|p| !p.is_empty()) {
            let n: u32 = port.parse().ok().filter(|_| port.bytes().all(|b| b.is_ascii_digit()))?;
            if n > 65535 {
                return None;
            }
            if Some(n as u16) != default_port {
                out.push_str(&format!(":{n}"));
            }
        }
        path = p;
        // Path with dot segments removed; "/" when empty.
        let mut segs: Vec<String> = Vec::new();
        let parts: Vec<&str> = path.split(['/', '\\']).skip(1).collect();
        let n = parts.len();
        for (k, seg) in parts.iter().enumerate() {
            let last = k + 1 == n;
            let lower = seg.to_ascii_lowercase();
            let dotdot = matches!(lower.as_str(), ".." | ".%2e" | "%2e." | "%2e%2e");
            let dot = matches!(lower.as_str(), "." | "%2e");
            if dotdot {
                segs.pop();
                if last {
                    segs.push(String::new());
                }
            } else if dot {
                if last {
                    segs.push(String::new());
                }
            } else {
                let mut e = String::new();
                for c in seg.chars() {
                    enc(&mut e, c, path_set);
                }
                segs.push(e);
            }
        }
        if segs.is_empty() {
            out.push('/');
        } else {
            for seg in segs {
                out.push('/');
                out.push_str(&seg);
            }
        }
        if let Some(q) = query {
            out.push('?');
            for c in q.chars() {
                enc(&mut out, c, special_query_set);
            }
        }
    } else {
        // Non-special scheme: an opaque path (mailto:, urn:, ...) or "//authority/path".
        for c in rest.chars() {
            enc(&mut out, c, c0);
        }
        if let Some(q) = query {
            out.push('?');
            for c in q.chars() {
                enc(&mut out, c, query_set);
            }
        }
    }
    if let Some(f) = fragment {
        out.push('#');
        for c in f.chars() {
            enc(&mut out, c, fragment_set);
        }
    }
    Some(out)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `str(pathlib.PurePosixPath(s))`.
pub fn py_path(s: &str) -> String {
    let lead = if s.starts_with("//") && !s.starts_with("///") {
        "//"
    } else if s.starts_with('/') {
        "/"
    } else {
        ""
    };
    let parts: Vec<&str> = s.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    let joined = format!("{lead}{}", parts.join("/"));
    if joined.is_empty() { ".".to_string() } else { joined }
}
