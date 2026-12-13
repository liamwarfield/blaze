//! A port of the parts of `java.net.URI` the downloader relies on.
//!
//! Bazel keeps URLs as `java.net.URI`: `toString()` returns the original text (error messages
//! such as `Error downloading [<urls>] to ...` print it verbatim), and the getters split it per
//! RFC 2396 with Java's quirks (`getHost()` is `null` for a registry-based authority such as a
//! host name containing `_`; `getPath()` and `getUserInfo()` are percent-decoded).
//!
//! PORT: character validation is a simplified version of `URI.Parser` (illegal characters are
//! rejected with Java's message shape `Illegal character in <component> at index <i>: <input>`);
//! IPv6 literals are accepted without validating their contents. Host names and IPv4 addresses
//! follow `URI.Parser.parseServer`; user info and the port keep a simplified check (see
//! `parse_server_authority`).

use std::fmt;
use std::hash::{Hash, Hasher};

use blaze_bzlmod_model::java_uri::exceptions_trim;
use blaze_util::string_encoding::java_new_string_utf8;

/// Java `URISyntaxException` (the message is `getMessage()`: `<reason>: <input>` or
/// `<reason> at index <i>: <input>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UriSyntaxException {
    pub message: String,
}

impl fmt::Display for UriSyntaxException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UriSyntaxException {}

/// Port of `java.net.URI` (immutable).
#[derive(Clone, Debug)]
pub struct JavaUri {
    string: String,
    scheme: Option<String>,
    raw_ssp: String,
    raw_authority: Option<String>,
    raw_user_info: Option<String>,
    host: Option<String>,
    port: i32,
    raw_path: Option<String>,
    raw_query: Option<String>,
    raw_fragment: Option<String>,
}

/// `index` is a byte offset into `input`; Java's index counts chars (UTF-16 units) of the input
/// before it is trimmed.
// Java (JDK): java/net/URI.java:2995 URI.Parser.fail, :2999 (JDK 25.0.1 source): the input is
// `Exceptions.formatMsg("%s", filterNonSocketInfo(input))`. The oracle's
// conf/security/java.security:1309 sets `jdk.includeInExceptions=hostInfoExclSocket`, so the
// input and the index are kept and the input is trimmed (`exceptions_trim`).
fn fail(reason: &str, input: &str, index: Option<usize>) -> UriSyntaxException {
    UriSyntaxException {
        message: match index {
            Some(i) => format!(
                "{} at index {}: {}",
                reason,
                input.get(..i).map_or(i, |p| p.encode_utf16().count()),
                exceptions_trim(input)
            ),
            None => format!("{}: {}", reason, exceptions_trim(input)),
        },
    }
}

fn is_alpha(c: char) -> bool {
    c.is_ascii_alphabetic()
}

fn is_alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

/// RFC 2396 `unreserved | reserved | escaped | other`, minus the delimiters each component
/// excludes. Returns the index of the first illegal character, if any.
fn check_chars(s: &str, offset: usize, extra_disallowed: &str) -> Option<usize> {
    let bytes: Vec<(usize, char)> = s.char_indices().collect();
    let mut i = 0;
    while i < bytes.len() {
        let (pos, c) = bytes[i];
        if c == '%' {
            // escaped = "%" hex hex
            let ok = bytes
                .get(i + 1)
                .map(|(_, c)| c.is_ascii_hexdigit())
                .unwrap_or(false)
                && bytes
                    .get(i + 2)
                    .map(|(_, c)| c.is_ascii_hexdigit())
                    .unwrap_or(false);
            if !ok {
                return Some(offset + pos);
            }
            i += 3;
            continue;
        }
        let legal = if c.is_ascii() {
            is_alnum(c) || "-_.!~*'();/?:@&=+$,[]".contains(c)
        } else {
            // "other": non-US-ASCII characters that are neither control nor space characters.
            !c.is_control() && !c.is_whitespace()
        };
        if !legal || extra_disallowed.contains(c) {
            return Some(offset + pos);
        }
        i += 1;
    }
    None
}

/// Percent-decodes a raw component (Java `URI.decode`).
fn decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    // java.net.URI decodes the escaped bytes as UTF-8, replacing malformed input. The other
    // chars are copied, so their UTF-8 bytes decode to themselves.
    java_new_string_utf8(&out)
}

/// `URI.Parser.scan(start, n, lowMask, highMask)` for a mask without escapes: the end of the run
/// of bytes from `start` that `pred` accepts. Non-ASCII bytes match no such mask.
fn scan_while(s: &[u8], start: usize, n: usize, pred: impl Fn(u8) -> bool) -> usize {
    let mut p = start;
    while p < n && pred(s[p]) {
        p += 1;
    }
    p
}

/// `URI.Parser.scan(start, n, c)`: one `c` at `start`.
fn scan_char(s: &[u8], start: usize, n: usize, c: u8) -> usize {
    if start < n && s[start] == c {
        start + 1
    } else {
        start
    }
}

/// A run of decimal digits whose value fits in a byte.
// Java (JDK): java/net/URI.java:3431 URI.Parser.scanByte (JDK 25.0.1 source)
fn scan_byte(s: &[u8], start: usize, n: usize) -> usize {
    let p = start;
    let q = scan_while(s, p, n, |c| c.is_ascii_digit());
    if q <= p {
        return q;
    }
    // Handle leading zeros.
    let i = scan_while(s, p, q, |c| c == b'0');
    // The number of significant digits (after leading zeros).
    let significant_digits_num = q - i;
    if significant_digits_num < 3 {
        // Definitely < 255.
        return q;
    }
    // If more than 3 significant digits, it's definitely > 255.
    if significant_digits_num > 3 {
        return p;
    }
    // `Integer.parseInt(input, p, q, 10)`; the leading zeros do not change the value.
    let v: u32 = std::str::from_utf8(&s[i..q])
        .expect("ASCII digits")
        .parse()
        .expect("three digits");
    if v > 255 {
        return p;
    }
    q
}

/// `scanIPv4Address(start, n, false)`: the end of an IPv4 address at the start of
/// `s[start..n]`; `None` stands for Java's -1.
// Java (JDK): java/net/URI.java:3469 URI.Parser.scanIPv4Address (JDK 25.0.1 source)
fn scan_ipv4_address(s: &[u8], start: usize, n: usize) -> Option<usize> {
    let mut p = start;
    let m = scan_while(s, p, n, |c| c.is_ascii_digit() || c == b'.');
    if m <= p {
        return None;
    }
    for byte in 0..4 {
        if byte > 0 {
            let q = scan_char(s, p, m, b'.');
            if q <= p {
                return None;
            }
            p = q;
        }
        let q = scan_byte(s, p, m);
        if q <= p {
            return None;
        }
        p = q;
    }
    if p < m {
        return None;
    }
    Some(p)
}

/// The end of an IPv4 address that is all of `s[start..n]` or is followed by `:`; `None`
/// stands for Java's -1.
// Java (JDK): java/net/URI.java:3510 URI.Parser.parseIPv4Address (JDK 25.0.1 source)
fn parse_ipv4_address(s: &[u8], start: usize, n: usize) -> Option<usize> {
    let p = scan_ipv4_address(s, start, n)?;
    if p > start && p < n {
        // An IPv4 address may only be followed by ":".
        if s[p] != b':' {
            return None;
        }
    }
    Some(p)
}

/// The end of the host name at the start of `s[start..n]`, or the reason and index Java fails
/// with. Where Java's `skipParseException` returns `p` in place of the first failure (an
/// illegal char after the name), the caller treats both alike: the authority is not a server.
//
// hostname      = domainlabel [ "." ] | 1*( domainlabel "." ) toplabel [ "." ]
// domainlabel   = alphanum | alphanum *( alphanum | "-" ) alphanum
// toplabel      = alpha | alpha *( alphanum | "-" ) alphanum
// Java (JDK): java/net/URI.java:3542 URI.Parser.parseHostname (JDK 25.0.1 source)
fn parse_hostname(s: &[u8], start: usize, n: usize) -> Result<usize, (&'static str, usize)> {
    let mut p = start;
    // Start of the last parsed label.
    let mut l: Option<usize> = None;
    loop {
        // domainlabel = alphanum [ *( alphanum | "-" ) alphanum ]
        let q = scan_while(s, p, n, |c| c.is_ascii_alphanumeric());
        if q <= p {
            break;
        }
        l = Some(p);
        p = q;
        let q = scan_while(s, p, n, |c| c.is_ascii_alphanumeric() || c == b'-');
        if q > p {
            if s[q - 1] == b'-' {
                return Err(("Illegal character in hostname", q - 1));
            }
            p = q;
        }
        let q = scan_char(s, p, n, b'.');
        if q <= p {
            break;
        }
        p = q;
        if p >= n {
            break;
        }
    }
    if p < n && s[p] != b':' {
        return Err(("Illegal character in hostname", p));
    }
    let Some(l) = l else {
        return Err(("Expected hostname", start));
    };
    // For a fully qualified hostname check that the rightmost label starts with an alpha
    // character.
    if l > start && !s[l].is_ascii_alphabetic() {
        return Err(("Illegal character in hostname", l));
    }
    Ok(p)
}

impl JavaUri {
    /// `URI.create` / `new URI(String)`.
    pub fn create(input: &str) -> Result<JavaUri, UriSyntaxException> {
        Self::parse(input, false)
    }

    fn parse(input: &str, require_server_authority: bool) -> Result<JavaUri, UriSyntaxException> {
        let mut uri = JavaUri {
            string: input.to_string(),
            scheme: None,
            raw_ssp: String::new(),
            raw_authority: None,
            raw_user_info: None,
            host: None,
            port: -1,
            raw_path: None,
            raw_query: None,
            raw_fragment: None,
        };
        if input.is_empty() {
            // new URI("") is a valid empty relative reference.
            uri.raw_path = Some(String::new());
            return Ok(uri);
        }
        // scheme
        let delim = input.find([':', '/', '?', '#']);
        let mut rest_start = 0;
        if let Some(d) = delim
            && input.as_bytes()[d] == b':'
        {
            if d == 0 {
                return Err(fail("Expected scheme name", input, Some(0)));
            }
            let scheme = &input[..d];
            let mut cs = scheme.chars();
            let first = cs.next().unwrap();
            if !is_alpha(first) {
                return Err(fail("Illegal character in scheme name", input, Some(0)));
            }
            if let Some(p) = scheme
                .char_indices()
                .find(|(_, c)| !(is_alnum(*c) || "+-.".contains(*c)))
                .map(|(i, _)| i)
            {
                return Err(fail("Illegal character in scheme name", input, Some(p)));
            }
            uri.scheme = Some(scheme.to_string());
            rest_start = d + 1;
            if rest_start == input.len() {
                return Err(fail(
                    "Expected scheme-specific part",
                    input,
                    Some(rest_start),
                ));
            }
        }
        let rest = &input[rest_start..];
        // fragment
        let (body, fragment) = match rest.find('#') {
            Some(h) => (&rest[..h], Some(&rest[h + 1..])),
            None => (rest, None),
        };
        if let Some(f) = fragment {
            if let Some(i) = check_chars(f, rest_start + body.len() + 1, "#") {
                return Err(fail("Illegal character in fragment", input, Some(i)));
            }
            uri.raw_fragment = Some(f.to_string());
        }
        uri.raw_ssp = body.to_string();
        if uri.scheme.is_some() && !body.starts_with('/') {
            // Opaque URI.
            if let Some(i) = check_chars(body, rest_start, "") {
                return Err(fail("Illegal character in opaque part", input, Some(i)));
            }
            return Ok(uri);
        }
        // Hierarchical.
        let (hier, query) = match body.find('?') {
            Some(q) => (&body[..q], Some(&body[q + 1..])),
            None => (body, None),
        };
        if let Some(q) = query {
            if let Some(i) = check_chars(q, rest_start + hier.len() + 1, "") {
                return Err(fail("Illegal character in query", input, Some(i)));
            }
            uri.raw_query = Some(q.to_string());
        }
        let path_start;
        let path = if let Some(after) = hier.strip_prefix("//") {
            let auth_end = after.find('/').unwrap_or(after.len());
            let authority = &after[..auth_end];
            let auth_offset = rest_start + 2;
            if let Some(i) = check_chars(authority, auth_offset, "/?#") {
                return Err(fail("Illegal character in authority", input, Some(i)));
            }
            if !authority.is_empty() {
                uri.raw_authority = Some(authority.to_string());
                uri.parse_server_authority(
                    authority,
                    input,
                    auth_offset,
                    require_server_authority,
                )?;
            } else if uri.scheme.is_some() && after[auth_end..].is_empty() {
                return Err(fail("Expected authority", input, Some(auth_offset)));
            }
            path_start = auth_offset + auth_end;
            &after[auth_end..]
        } else {
            path_start = rest_start;
            hier
        };
        if let Some(i) = check_chars(path, path_start, "?") {
            return Err(fail("Illegal character in path", input, Some(i)));
        }
        uri.raw_path = Some(path.to_string());
        Ok(uri)
    }

    /// `[<userinfo>@]<host>[:<port>]`. When a server-based authority is not required, an
    /// authority that does not parse as a server is registry-based (host, port and user info
    /// stay undefined).
    // Java (JDK): java/net/URI.java:3362 URI.Parser.parseServer (JDK 25.0.1 source), called from
    // URI.Parser.parseAuthority
    // PORT: user info is split at the last '@' and must hold no other '@' (Java splits at the
    // first '@' and checks the user-info chars), and the port must be ':' and digits after the
    // host (Java checks the port chars up to '/'). Both decide registry-based authorities as
    // Java does; for a required server they fail with "Illegal character in hostname" at the
    // start of the authority, not with Java's message and index. Host names and IPv4 addresses
    // fail with Java's message and index.
    fn parse_server_authority(
        &mut self,
        authority: &str,
        input: &str,
        offset: usize,
        require_server_authority: bool,
    ) -> Result<(), UriSyntaxException> {
        let simplified_failure = ("Illegal character in hostname", offset);
        let (user_info, host_port, host_offset) = match authority.rfind('@') {
            Some(a) => (Some(&authority[..a]), &authority[a + 1..], offset + a + 1),
            None => (None, authority, offset),
        };
        let user_info_ok = user_info.is_none_or(|u| !u.contains('@'));
        // hostname, IPv4 address, or IPv6 address
        let hp = host_port.as_bytes();
        let host_end = if !user_info_ok {
            Err(simplified_failure)
        } else if host_port.starts_with('[') {
            // IPv6 literal: its contents are not validated (see the module PORT note).
            match host_port.find(']') {
                Some(e) if e > 1 => Ok(e + 1),
                _ => Err(simplified_failure),
            }
        } else {
            match parse_ipv4_address(hp, 0, hp.len()) {
                Some(q) => Ok(q),
                None => {
                    parse_hostname(hp, 0, hp.len()).map_err(|(reason, i)| (reason, host_offset + i))
                }
            }
        };
        let host_end = host_end.and_then(|e| {
            let port = &host_port[e..];
            let port_ok = port.is_empty()
                || (port.starts_with(':') && port[1..].chars().all(|c| c.is_ascii_digit()));
            if port_ok {
                Ok(e)
            } else {
                Err(simplified_failure)
            }
        });
        match host_end {
            Ok(e) => {
                let (host, port) = host_port.split_at(e);
                self.raw_user_info = user_info.map(str::to_string);
                self.host = Some(host.to_string());
                if port.len() > 1 {
                    self.port = match port[1..].parse::<i32>() {
                        Ok(p) => p,
                        Err(_) => {
                            return Err(fail(
                                "Malformed port number",
                                input,
                                Some(offset + authority.len() - port.len() + 1),
                            ));
                        }
                    };
                }
                Ok(())
            }
            Err((reason, index)) if require_server_authority => {
                Err(fail(reason, input, Some(index)))
            }
            // Registry-based authority: host, port and user info stay undefined.
            Err(_) => Ok(()),
        }
    }

    /// The 7-argument `URI` constructor: builds the string (quoting illegal characters) and
    /// parses it with a server-based authority required.
    // Java (JDK): java/net/URI.java:727 URI.<init> (JDK 25.0.1 source)
    pub fn from_components(
        scheme: Option<&str>,
        user_info: Option<&str>,
        host: Option<&str>,
        port: i32,
        path: Option<&str>,
        query: Option<&str>,
        fragment: Option<&str>,
    ) -> Result<JavaUri, UriSyntaxException> {
        let mut sb = String::new();
        if let Some(s) = scheme {
            sb.push_str(s);
            sb.push(':');
        }
        if let Some(h) = host {
            sb.push_str("//");
            if let Some(u) = user_info {
                sb.push_str(&quote(u, ";:&=+$,"));
                sb.push('@');
            }
            let needs_brackets = h.contains(':') && !h.starts_with('[') && !h.ends_with(']');
            if needs_brackets {
                sb.push('[');
            }
            sb.push_str(h);
            if needs_brackets {
                sb.push(']');
            }
            if port != -1 {
                sb.push(':');
                sb.push_str(&port.to_string());
            }
        }
        if let Some(p) = path {
            sb.push_str(&quote(p, "/@;:&=+$,"));
        }
        if let Some(q) = query {
            sb.push('?');
            sb.push_str(&quote(q, ";/?:@&=+$,[]"));
        }
        if let Some(f) = fragment {
            sb.push('#');
            sb.push_str(&quote(f, ";/?:@&=+$,[]"));
        }
        // The path is checked after the string is built (URI.java:735), and the message echoes
        // the whole built string, trimmed as `Exceptions.formatMsg` does.
        // Java (JDK): java/net/URI.java:2034 URI.checkPath (JDK 25.0.1 source)
        if scheme.is_some()
            && let Some(p) = path
            && !p.is_empty()
            && !p.starts_with('/')
        {
            return Err(UriSyntaxException {
                message: format!("Relative path in absolute URI: {}", exceptions_trim(&sb)),
            });
        }
        Self::parse(&sb, true)
    }

    /// `URI.getScheme()`.
    pub fn get_scheme(&self) -> Option<&str> {
        self.scheme.as_deref()
    }

    /// `URI.isOpaque()`.
    pub fn is_opaque(&self) -> bool {
        self.raw_path.is_none()
    }

    /// `URI.getRawSchemeSpecificPart()`.
    pub fn get_raw_scheme_specific_part(&self) -> &str {
        &self.raw_ssp
    }

    /// `URI.getSchemeSpecificPart()`.
    pub fn get_scheme_specific_part(&self) -> String {
        decode(&self.raw_ssp)
    }

    /// `URI.getRawAuthority()`.
    pub fn get_raw_authority(&self) -> Option<&str> {
        self.raw_authority.as_deref()
    }

    /// `URI.getUserInfo()` (decoded).
    pub fn get_user_info(&self) -> Option<String> {
        self.raw_user_info.as_deref().map(decode)
    }

    /// `URI.getRawUserInfo()`.
    pub fn get_raw_user_info(&self) -> Option<&str> {
        self.raw_user_info.as_deref()
    }

    /// `URI.getHost()`.
    pub fn get_host(&self) -> Option<&str> {
        self.host.as_deref()
    }

    /// `URI.getPort()`; -1 if undefined.
    pub fn get_port(&self) -> i32 {
        self.port
    }

    /// `URI.getPath()` (decoded); `None` for an opaque URI.
    pub fn get_path(&self) -> Option<String> {
        self.raw_path.as_deref().map(decode)
    }

    /// `URI.getRawPath()`.
    pub fn get_raw_path(&self) -> Option<&str> {
        self.raw_path.as_deref()
    }

    /// `URI.getQuery()` (decoded).
    pub fn get_query(&self) -> Option<String> {
        self.raw_query.as_deref().map(decode)
    }

    /// `URI.getRawQuery()`.
    pub fn get_raw_query(&self) -> Option<&str> {
        self.raw_query.as_deref()
    }

    /// `URI.getFragment()` (decoded).
    pub fn get_fragment(&self) -> Option<String> {
        self.raw_fragment.as_deref().map(decode)
    }

    /// `URI.getRawFragment()`.
    pub fn get_raw_fragment(&self) -> Option<&str> {
        self.raw_fragment.as_deref()
    }

    /// `URI.toString()`: the original text.
    pub fn as_str(&self) -> &str {
        &self.string
    }

    /// Normalized form for `equals`/`hashCode`: scheme and host compare case-insensitively.
    fn key(&self) -> (Option<String>, String, Option<String>) {
        let ssp = match (&self.host, &self.raw_authority) {
            (Some(h), Some(a)) => {
                let lowered = a.replacen(h.as_str(), &h.to_ascii_lowercase(), 1);
                self.raw_ssp.replacen(a.as_str(), &lowered, 1)
            }
            _ => self.raw_ssp.clone(),
        };
        (
            self.scheme.as_ref().map(|s| s.to_ascii_lowercase()),
            ssp,
            self.raw_fragment.clone(),
        )
    }
}

/// Java `URI.quote`: percent-encodes characters that are neither unreserved, in `allowed`, nor
/// "other" (non-ASCII, non-space, non-control).
fn quote(s: &str, allowed: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii() {
            if is_alnum(c) || "-_.!~*'()".contains(c) || allowed.contains(c) {
                out.push(c);
            } else {
                out.push_str(&format!("%{:02X}", c as u32));
            }
        } else if c.is_control() || c.is_whitespace() {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{:02X}", b));
            }
        } else {
            out.push(c);
        }
    }
    out
}

impl PartialEq for JavaUri {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for JavaUri {}

impl Hash for JavaUri {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}

impl fmt::Display for JavaUri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.string)
    }
}

/// Java `List<URI>.toString()`: `[a, b]`.
pub fn uri_list_to_string(uris: &[JavaUri]) -> String {
    let parts: Vec<&str> = uris.iter().map(JavaUri::as_str).collect();
    format!("[{}]", parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_url() {
        let u =
            JavaUri::create("https://user:pw@example.com:8080/a%20b/c.tar.gz?x=1#frag").unwrap();
        assert_eq!(u.get_scheme(), Some("https"));
        assert_eq!(u.get_host(), Some("example.com"));
        assert_eq!(u.get_port(), 8080);
        assert_eq!(u.get_user_info().as_deref(), Some("user:pw"));
        assert_eq!(u.get_path().as_deref(), Some("/a b/c.tar.gz"));
        assert_eq!(u.get_query().as_deref(), Some("x=1"));
        assert_eq!(u.get_fragment().as_deref(), Some("frag"));
        assert!(!u.is_opaque());
    }

    #[test]
    fn underscore_host_is_registry_based() {
        let u = JavaUri::create("http://my_host/x").unwrap();
        assert_eq!(u.get_host(), None);
        assert_eq!(u.get_raw_authority(), Some("my_host"));
    }

    #[test]
    fn opaque_file_uri() {
        let u = JavaUri::create("file:../archive.tgz").unwrap();
        assert!(u.is_opaque());
        assert_eq!(u.get_path(), None);
        assert_eq!(u.get_raw_scheme_specific_part(), "../archive.tgz");
    }

    #[test]
    fn rejects_space() {
        let e = JavaUri::create("http://a.com/b c").unwrap_err();
        assert_eq!(
            e.message,
            "Illegal character in path at index 14: http://a.com/b c"
        );
    }

    // Byte-strings review 2026-11-20 S2-6. Expected values from `new java.net.URI(s)` (JDK 25):
    // the index counts UTF-16 units. The internal string of `https://h/é x` has é as the two
    // chars C3 A9 (index 12, not the UTF-8 byte offset 14); 🐷 is two units.
    #[test]
    fn syntax_error_index_counts_utf16_units() {
        let e = JavaUri::create("https://h/\u{c3}\u{a9} x").unwrap_err();
        assert_eq!(
            e.message,
            "Illegal character in path at index 12: https://h/\u{c3}\u{a9} x"
        );
        let e = JavaUri::create("http://a/🐷 x").unwrap_err();
        assert_eq!(
            e.message,
            "Illegal character in path at index 11: http://a/🐷 x"
        );
        let e = JavaUri::create("f\u{c3}\u{a9}:///x").unwrap_err();
        assert_eq!(
            e.message,
            "Illegal character in scheme name at index 1: f\u{c3}\u{a9}:///x"
        );
    }

    #[test]
    fn equality_ignores_scheme_and_host_case() {
        assert_eq!(
            JavaUri::create("HTTP://Example.COM/x").unwrap(),
            JavaUri::create("http://example.com/x").unwrap()
        );
    }

    // Expected values in the tests below: the oracle's `java.net.URI`, JDK 25.0.2 (oracle), probe
    // 2026-12-13 (scripts/jdk-probe; records in ~/.cache/blaze/work/server-5/jdk25/).

    // The message echoes the input with its U+0020 runs trimmed and collapsed (tabs are kept);
    // the index counts the original input.
    #[test]
    fn syntax_error_input_is_trimmed_of_spaces() {
        let message = |s: &str| JavaUri::create(s).unwrap_err().message;
        assert_eq!(
            message("http://a.com/b  c"),
            "Illegal character in path at index 14: http://a.com/b c"
        );
        assert_eq!(
            message(" http://a.com/b"),
            "Illegal character in scheme name at index 0: http://a.com/b"
        );
        assert_eq!(
            message("http://a.com/b "),
            "Illegal character in path at index 14: http://a.com/b"
        );
        assert_eq!(message("   "), "Illegal character in path at index 0: ");
        assert_eq!(
            message("http://a.com/b    c  d"),
            "Illegal character in path at index 14: http://a.com/b c d"
        );
        assert_eq!(
            message("  http://a  .com/  "),
            "Illegal character in scheme name at index 0: http://a .com/"
        );
        assert_eq!(
            message("http://a.com:80x/  z"),
            "Illegal character in path at index 17: http://a.com:80x/ z"
        );
        assert_eq!(message(":  foo"), "Expected scheme name at index 0: : foo");
        assert_eq!(
            message("http://a.com/b\tc"),
            "Illegal character in path at index 14: http://a.com/b\tc"
        );
        assert_eq!(
            message("\thttp://a.com/b"),
            "Illegal character in scheme name at index 0: \thttp://a.com/b"
        );
        assert_eq!(
            message("http://a.com/b \t c"),
            "Illegal character in path at index 14: http://a.com/b \t c"
        );
    }

    // `new URI(s)`: an authority whose host is neither an IPv4 address (each byte at most three
    // significant digits and at most 255) nor a host name is registry-based.
    #[test]
    fn server_host_follows_parse_server() {
        let host = |s: &str| JavaUri::create(s).unwrap().get_host().map(str::to_string);
        for s in [
            "http://1.2.3.4444/x",
            "http://1.2.3.999/x",
            "http://1.2.3.256/x",
            "http://1.2.3/x",
            "http://1.2.3.4.5/x",
            "http://1.2.3.4./x",
            "http://1.2.3.4444:80/x",
            "http://a..b/x",
            "http://a_b/x",
            "http://a-/x",
            "http://-a/x",
            "http://u@1.2.3.4444/x",
        ] {
            assert_eq!(host(s), None, "{s}");
            let authority = &s["http://".len()..s.len() - "/x".len()];
            assert_eq!(
                JavaUri::create(s).unwrap().get_raw_authority(),
                Some(authority)
            );
        }
        for (s, h) in [
            ("http://123/x", "123"),
            ("http://example.com./x", "example.com."),
            ("http://1.2.3.0004/x", "1.2.3.0004"),
            ("http://1.2.3.0255/x", "1.2.3.0255"),
            ("http://1.2.3.4/x", "1.2.3.4"),
            ("http://01.2.3.4/x", "01.2.3.4"),
            ("http://1.2.3.4:80/x", "1.2.3.4"),
        ] {
            assert_eq!(host(s).as_deref(), Some(h), "{s}");
        }
        assert_eq!(
            JavaUri::create("http://1.2.3.4:80/x").unwrap().get_port(),
            80
        );
    }

    // `new URI("http", userInfo, host, port, "/x", null, null)`: a host that is not a server
    // fails at Java's index into the built string.
    #[test]
    fn from_components_host_errors_name_the_hostname_index() {
        let build = |u: Option<&str>, h: &str, port: i32| {
            JavaUri::from_components(Some("http"), u, Some(h), port, Some("/x"), None, None)
        };
        for (u, h, port, message) in [
            (
                None,
                "1.2.3.4444",
                -1,
                "Illegal character in hostname at index 13: http://1.2.3.4444/x",
            ),
            (
                None,
                "1.2.3.999",
                -1,
                "Illegal character in hostname at index 13: http://1.2.3.999/x",
            ),
            (
                None,
                "a..b",
                -1,
                "Illegal character in hostname at index 9: http://a..b/x",
            ),
            (
                None,
                "-a",
                -1,
                "Illegal character in hostname at index 7: http://-a/x",
            ),
            (
                None,
                "a-",
                -1,
                "Illegal character in hostname at index 8: http://a-/x",
            ),
            (
                None,
                "a-b.c-",
                -1,
                "Illegal character in hostname at index 12: http://a-b.c-/x",
            ),
            (
                None,
                "a.1b",
                -1,
                "Illegal character in hostname at index 9: http://a.1b/x",
            ),
            (
                Some("u"),
                "1.2.3.999",
                -1,
                "Illegal character in hostname at index 15: http://u@1.2.3.999/x",
            ),
            (
                None,
                "1.2.3.999",
                80,
                "Illegal character in hostname at index 13: http://1.2.3.999:80/x",
            ),
        ] {
            assert_eq!(build(u, h, port).unwrap_err().message, message, "{h}");
        }
        for (h, s) in [
            ("1.2.3.0004", "http://1.2.3.0004/x"),
            ("123", "http://123/x"),
            ("example.com.", "http://example.com./x"),
        ] {
            assert_eq!(build(None, h, -1).unwrap().as_str(), s);
        }
    }

    // The relative path is checked on the built string, which the message echoes whole.
    #[test]
    fn from_components_relative_path_echoes_the_built_string() {
        let message = |p: &str| {
            JavaUri::from_components(Some("http"), None, Some("a.com"), -1, Some(p), None, None)
                .unwrap_err()
                .message
        };
        assert_eq!(
            message("rel  path"),
            "Relative path in absolute URI: http://a.comrel%20%20path"
        );
        assert_eq!(
            message("  rel"),
            "Relative path in absolute URI: http://a.com%20%20rel"
        );
    }
}
