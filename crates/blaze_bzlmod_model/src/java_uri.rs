//! `java.net.URI` (JDK 25.0.1 source): the one port of its parser (`URI.Parser`: component
//! order, character classes, server and registry authorities, IPv4 and IPv6 addresses, Java's
//! error messages and indices), its getters, `equals`/`hashCode`, `toString` of the original
//! input and the 7-argument constructor; with `URISyntaxException`, `URI.decode` and
//! `URLDecoder.decode`. blaze_repo_fetch's `uri` module re-exports it.
//!
//! Bazel keeps URLs as `java.net.URI`: `toString()` returns the original text (error messages
//! such as `Error downloading [<urls>] to ...` print it verbatim), and the getters split it per
//! RFC 2396 with Java's quirks (`getHost()` is `null` when the authority is a registry name, e.g.
//! a host name containing `_`; `getPath()` and `getUserInfo()` are percent-decoded).

use std::cell::Cell;
use std::fmt;
use std::hash::{Hash, Hasher};

/// `java.net.URISyntaxException`: `message` is Java's `getMessage()`,
/// `reason [at index N]: input`.
// Java (JDK): java/net/URISyntaxException.java:70 URISyntaxException.<init> (JDK 25.0.1 source)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UriSyntaxException {
    pub input: String,
    pub reason: String,
    /// -1 if unknown.
    pub index: i32,
    pub message: String,
}

impl UriSyntaxException {
    // Java (JDK): java/net/URISyntaxException.java:90 URISyntaxException.<init> (JDK 25.0.1 source)
    pub fn new(input: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::with_index(input, reason, -1)
    }

    // Java (JDK): java/net/URISyntaxException.java:70 URISyntaxException.<init> (JDK 25.0.1 source)
    pub fn with_index(input: impl Into<String>, reason: impl Into<String>, index: i32) -> Self {
        let input = input.into();
        let reason = reason.into();
        let message = if index > -1 {
            format!("{reason} at index {index}: {input}")
        } else {
            format!("{reason}: {input}")
        };
        UriSyntaxException {
            input,
            reason,
            index,
            message,
        }
    }

    // Java (JDK): java/net/URISyntaxException.java:132 URISyntaxException.getMessage (JDK 25.0.1 source)
    pub fn get_message(&self) -> String {
        self.message.clone()
    }
}

impl fmt::Display for UriSyntaxException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UriSyntaxException {}

/// `Exceptions.trim`, which `Exceptions.formatMsg` applies to every message it builds: leading
/// and trailing U+0020 chars are removed and each inner run of them becomes one. Only U+0020
/// counts; tabs and other space chars are kept.
// Java (JDK): jdk/internal/util/Exceptions.java:185 Exceptions.trim (JDK 25.0.1 source; the
// oracle's JDK 25.0.2 behaves so, probe 2026-12-13, scripts/jdk-probe)
pub fn exceptions_trim(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    let mut sb = String::with_capacity(s.len());
    // Starts true so that spaces at the start are dropped.
    let mut in_space = true;
    for c in s.chars() {
        if c == ' ' {
            if in_space {
                continue;
            }
            in_space = true;
        } else {
            in_space = false;
        }
        sb.push(c);
    }
    // A single space may remain at the end; drop it.
    if sb.ends_with(' ') {
        sb.pop();
    }
    sb
}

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
    let index = index.map_or(-1, |i| {
        input.get(..i).map_or(i, |p| p.encode_utf16().count()) as i32
    });
    UriSyntaxException::with_index(exceptions_trim(input), reason, index)
}

fn is_alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

/// A character class of `URI.Parser`: `ascii` stands for the class's low and high masks (which
/// hold only US-ASCII chars other than NUL), `escaped` for `L_ESCAPED` in the low mask (an
/// `%XX` triple or a non-ASCII char other than a space or control char then matches too,
/// `URI.Parser.scanEscape`).
// Java (JDK): java/net/URI.java:2663 URI.match, :2678-2786 the L_*/H_* masks (JDK 25.0.1 source)
#[derive(Clone, Copy)]
struct CharClass {
    ascii: fn(u8) -> bool,
    escaped: bool,
}

fn is_mark(c: u8) -> bool {
    b"-_.!~*'()".contains(&c)
}

fn is_unreserved(c: u8) -> bool {
    c.is_ascii_alphanumeric() || is_mark(c)
}

fn is_userinfo(c: u8) -> bool {
    is_unreserved(c) || b";:&=+$,".contains(&c)
}

fn is_server(c: u8) -> bool {
    is_userinfo(c) || c.is_ascii_alphanumeric() || b"-.:@[]".contains(&c)
}

fn is_uric(c: u8) -> bool {
    is_unreserved(c) || b";/?:@&=+$,[]".contains(&c)
}

fn is_path(c: u8) -> bool {
    is_unreserved(c) || b":@&=+$,;/".contains(&c)
}

fn is_reg_name(c: u8) -> bool {
    is_unreserved(c) || b"$,;:@&=+".contains(&c)
}

fn is_server_percent(c: u8) -> bool {
    is_server(c) || c == b'%'
}

fn is_scheme(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"+-.".contains(&c)
}

fn is_alpha_byte(c: u8) -> bool {
    c.is_ascii_alphabetic()
}

fn is_digit(c: u8) -> bool {
    c.is_ascii_digit()
}

fn is_hex(c: u8) -> bool {
    c.is_ascii_hexdigit()
}

fn is_alphanum(c: u8) -> bool {
    c.is_ascii_alphanumeric()
}

fn is_alphanum_dash(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-'
}

fn is_digit_dot(c: u8) -> bool {
    c.is_ascii_digit() || c == b'.'
}

fn is_scope_id(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"_.".contains(&c)
}

/// `L_URIC | H_URIC`: reserved, unreserved and escaped.
const URIC: CharClass = CharClass {
    ascii: is_uric,
    escaped: true,
};
/// `L_PATH | H_PATH`: pchar and ";/".
const PATH: CharClass = CharClass {
    ascii: is_path,
    escaped: true,
};
const USERINFO: CharClass = CharClass {
    ascii: is_userinfo,
    escaped: true,
};
const REG_NAME: CharClass = CharClass {
    ascii: is_reg_name,
    escaped: true,
};
const SERVER: CharClass = CharClass {
    ascii: is_server,
    escaped: true,
};
const SERVER_PERCENT: CharClass = CharClass {
    ascii: is_server_percent,
    escaped: true,
};
const SCHEME: CharClass = CharClass {
    ascii: is_scheme,
    escaped: false,
};
const ALPHA: CharClass = CharClass {
    ascii: is_alpha_byte,
    escaped: false,
};
const DIGIT: CharClass = CharClass {
    ascii: is_digit,
    escaped: false,
};
const HEX: CharClass = CharClass {
    ascii: is_hex,
    escaped: false,
};
const ALPHANUM: CharClass = CharClass {
    ascii: is_alphanum,
    escaped: false,
};
const ALPHANUM_DASH: CharClass = CharClass {
    ascii: is_alphanum_dash,
    escaped: false,
};
const DIGIT_DOT: CharClass = CharClass {
    ascii: is_digit_dot,
    escaped: false,
};
const SCOPE_ID: CharClass = CharClass {
    ascii: is_scope_id,
    escaped: false,
};

/// `Character.isSpaceChar`: the Zs, Zl and Zp chars.
fn is_java_space_char(c: char) -> bool {
    matches!(
        c,
        ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

/// `Character.isISOControl`.
fn is_iso_control(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}')
}

/// `URI.decode`: each run of `%XX` escapes is decoded as UTF-8 (malformed input becomes U+FFFD,
/// as the JDK's replacing decoder does); every other char is copied as it is. With
/// `ignore_percent_in_brackets` (Java's one-argument `decode`, which getSchemeSpecificPart,
/// getAuthority, getUserInfo and getPath call; getQuery and getFragment pass `false`,
/// URI.java:1464, :1495) a `%` after a `[` and before the next `]` is copied undecoded.
// PORT: Java's parser has already rejected a `%` not followed by two hex digits; such a `%` is
// copied here.
// Java (JDK): java/net/URI.java:2913 URI.decode(String) (JDK 25.0.1 source)
// Java (JDK): java/net/URI.java:2919 URI.decode(String, boolean) (JDK 25.0.1 source)
fn percent_decode(s: &str, ignore_percent_in_brackets: bool) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let b = s.as_bytes();
    let escape_at = |i: usize| {
        b.get(i) == Some(&b'%')
            && b.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
            && b.get(i + 2).is_some_and(u8::is_ascii_hexdigit)
    };
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let mut between_brackets = false;
    while i < b.len() {
        match b[i] {
            b'[' => between_brackets = true,
            b']' if between_brackets => between_brackets = false,
            _ => {}
        }
        if !(between_brackets && ignore_percent_in_brackets) && escape_at(i) {
            let mut run = Vec::new();
            while escape_at(i) {
                run.push(u8::from_str_radix(&s[i + 1..i + 3], 16).expect("hex digits"));
                i += 3;
            }
            out.push_str(&blaze_util::string_encoding::java_new_string_utf8(&run));
            continue;
        }
        let c = s[i..].chars().next().expect("char boundary");
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// `URI.Parser` over `input`. Positions are byte offsets into `input` (Java's count UTF-16
/// chars; `fail` converts them); every position the parser stops at is a char boundary, since
/// it stops only before an ASCII char, after a whole char, or at the end.
// Java (JDK): java/net/URI.java:2983 URI.Parser (JDK 25.0.1 source)
struct Parser<'a> {
    input: &'a str,
    b: &'a [u8],
    require_server_authority: bool,
    ipv6_byte_count: Cell<i32>,
    uri: JavaUri,
}

/// What `parseServer` found; the URI takes it only for a server authority.
#[derive(Default)]
struct Server {
    user_info: Option<(usize, usize)>,
    host: Option<(usize, usize)>,
    port: i32,
}

type ParseResult<T> = Result<T, UriSyntaxException>;

impl<'a> Parser<'a> {
    // Error construction (the JDK's section at URI.java:2993).

    // Java (JDK): java/net/URI.java:2999 URI.Parser.fail
    fn fail(&self, reason: &str, p: usize) -> UriSyntaxException {
        fail(reason, self.input, Some(p))
    }

    // Java (JDK): java/net/URI.java:3006 URI.Parser.failExpecting; `None` is Java's -1, which
    // leaves the index out of the message.
    fn fail_expecting(&self, expected: &str, p: Option<usize>) -> UriSyntaxException {
        fail(&format!("Expected {expected}"), self.input, p)
    }

    // Reading chars of the input (the JDK's section at URI.java:3013).

    // Java (JDK): java/net/URI.java:3017 URI.Parser.at
    fn at(&self, start: usize, end: usize, c: u8) -> bool {
        start < end && self.b[start] == c
    }

    // Java (JDK): java/net/URI.java:3024 URI.Parser.at (String)
    fn at_str(&self, start: usize, end: usize, s: &[u8]) -> bool {
        s.len() <= end.saturating_sub(start) && &self.b[start..start + s.len()] == s
    }

    // Scanners (the JDK's section at URI.java:3040).

    // Java (JDK): java/net/URI.java:3070 URI.Parser.scan (char)
    fn scan_char(&self, start: usize, end: usize, c: u8) -> usize {
        if self.at(start, end, c) {
            start + 1
        } else {
            start
        }
    }

    /// `None` is Java's -1 (a char of `err` came first).
    // Java (JDK): java/net/URI.java:3083 URI.Parser.scan (err, stop)
    fn scan_err_stop(&self, start: usize, end: usize, err: &[u8], stop: &[u8]) -> Option<usize> {
        let mut p = start;
        while p < end {
            let c = self.b[p];
            if err.contains(&c) {
                return None;
            }
            if stop.contains(&c) {
                break;
            }
            p += 1;
        }
        Some(p)
    }

    // Java (JDK): java/net/URI.java:3102 URI.Parser.scan (stop)
    fn scan_stop(&self, start: usize, end: usize, stop: &[u8]) -> usize {
        let mut p = start;
        while p < end && !stop.contains(&self.b[p]) {
            p += 1;
        }
        p
    }

    // Java (JDK): java/net/URI.java:3119 URI.Parser.scanEscape
    fn scan_escape(&self, start: usize, n: usize) -> ParseResult<usize> {
        let p = start;
        let c = self.b[p];
        if c == b'%' {
            // A `%` and two hex digits.
            if p + 3 <= n && self.b[p + 1].is_ascii_hexdigit() && self.b[p + 2].is_ascii_hexdigit()
            {
                return Ok(p + 3);
            }
            return Err(self.fail("Malformed escape pair", p));
        } else if c >= 0x80 {
            let ch = self.input[p..].chars().next().expect("char boundary");
            // A non-ASCII char that is neither a space char nor a control char passes as it is
            // (Java tests each UTF-16 char; both halves of a surrogate pair pass).
            if u32::from(ch) > 128 && !is_java_space_char(ch) && !is_iso_control(ch) {
                return Ok(p + ch.len_utf8());
            }
        }
        Ok(p)
    }

    // Java (JDK): java/net/URI.java:3143 URI.Parser.scan (lowMask, highMask)
    fn scan(&self, start: usize, n: usize, class: CharClass) -> ParseResult<usize> {
        let mut p = start;
        while p < n {
            let c = self.b[p];
            if c != 0 && c.is_ascii() && (class.ascii)(c) {
                p += 1;
                continue;
            }
            if class.escaped {
                let q = self.scan_escape(p, n)?;
                if q > p {
                    p = q;
                    continue;
                }
            }
            break;
        }
        Ok(p)
    }

    // Java (JDK): java/net/URI.java:3167 URI.Parser.checkChars
    fn check_chars(
        &self,
        start: usize,
        end: usize,
        class: CharClass,
        what: &str,
    ) -> ParseResult<()> {
        let p = self.scan(start, end, class)?;
        if p < end {
            return Err(self.fail(&format!("Illegal character in {what}"), p));
        }
        Ok(())
    }

    // Java (JDK): java/net/URI.java:3179 URI.Parser.checkChar
    fn check_char(&self, p: usize, class: CharClass, what: &str) -> ParseResult<()> {
        self.check_chars(p, p + 1, class, what)
    }

    // The parse (the JDK's section at URI.java:3188).

    // An optional scheme and ':', then the scheme-specific part, then an optional '#' and
    // fragment (URI.java:3190).
    // Java (JDK): java/net/URI.java:3192 URI.Parser.parse
    fn parse(&mut self) -> ParseResult<()> {
        let n = self.b.len();
        let mut p;
        let ssp_start;
        match self.scan_err_stop(0, n, b"/?#", b":") {
            Some(colon) if self.at(colon, n, b':') => {
                if colon == 0 {
                    return Err(self.fail_expecting("scheme name", Some(0)));
                }
                self.check_char(0, ALPHA, "scheme name")?;
                self.check_chars(1, colon, SCHEME, "scheme name")?;
                self.uri.scheme = Some(self.input[..colon].to_string());
                // Past the ':'.
                p = colon + 1;
                ssp_start = p;
                if self.at(p, n, b'/') {
                    p = self.parse_hierarchical(p, n)?;
                } else {
                    // No slash after the scheme: the rest is opaque.
                    let q = self.scan_stop(p, n, b"#");
                    if q <= p {
                        return Err(self.fail_expecting("scheme-specific part", Some(p)));
                    }
                    self.check_chars(p, q, URIC, "opaque part")?;
                    p = q;
                }
            }
            _ => {
                ssp_start = 0;
                p = self.parse_hierarchical(0, n)?;
            }
        }
        // `getRawSchemeSpecificPart()`: the text between the scheme and the fragment.
        self.uri.raw_ssp = self.input[ssp_start..p].to_string();
        if self.at(p, n, b'#') {
            self.check_chars(p + 1, n, URIC, "fragment")?;
            self.uri.raw_fragment = Some(self.input[p + 1..n].to_string());
            p = n;
        }
        if p < n {
            return Err(self.fail("end of URI", p));
        }
        Ok(())
    }

    // An optional "//" and authority, then the path, then an optional '?' and query
    // (URI.java:3226).
    // Java (JDK): java/net/URI.java:3240 URI.Parser.parseHierarchical
    fn parse_hierarchical(&mut self, start: usize, n: usize) -> ParseResult<usize> {
        let mut p = start;
        if self.at(p, n, b'/') && self.at(p + 1, n, b'/') {
            p += 2;
            let q = self.scan_stop(p, n, b"/?#");
            if q > p {
                p = self.parse_authority(p, q)?;
            } else if q < n {
                // Unlike RFC 2396, an empty authority is accepted when a path, query or fragment
                // comes after it (URI.java:3250).
            } else {
                return Err(self.fail_expecting("authority", Some(p)));
            }
        }
        // The path can be empty, which RFC 2396 does not allow (URI.java:3255).
        let q = self.scan_stop(p, n, b"?#");
        self.check_chars(p, q, PATH, "path")?;
        self.uri.raw_path = Some(self.input[p..q].to_string());
        p = q;
        if self.at(p, n, b'?') {
            p += 1;
            let q = self.scan_stop(p, n, b"#");
            self.check_chars(p, q, URIC, "query")?;
            self.uri.raw_query = Some(self.input[p..q].to_string());
            p = q;
        }
        Ok(p)
    }

    // An authority is either server-based or a registry name (RFC 2396 section 3.2); text that
    // does not parse completely as a server is tried as a registry name.
    // Java (JDK): java/net/URI.java:3277 URI.Parser.parseAuthority
    fn parse_authority(&mut self, start: usize, n: usize) -> ParseResult<usize> {
        let p = start;
        // Java takes the percent class unless the authority starts with ']' (`scan(p, n, "]")`
        // returns n when there is no ']').
        let server_chars = if self.scan_stop(p, n, b"]") > p {
            self.scan(p, n, SERVER_PERCENT)? == n
        } else {
            self.scan(p, n, SERVER)? == n
        };
        let qreg = self.scan(p, n, REG_NAME)?;
        let reg_chars = qreg == n;
        if reg_chars && !server_chars {
            // Only the registry-name class matched: a registry name.
            self.uri.raw_authority = Some(self.input[p..n].to_string());
            return Ok(n);
        }
        // With no server authority demanded and the registry class matching, a failed server
        // parse makes no exception (URI.java:3306).
        let skip_parse_exception = !self.require_server_authority && reg_chars;
        let mut q = p;
        let mut ex = None;
        if server_chars {
            // Try the server form first; on failure the registry form is tried below.
            let parsed = self
                .parse_server(p, n, skip_parse_exception)
                .and_then(|(q, server)| {
                    if q < n && !skip_parse_exception {
                        Err(self.fail_expecting("end of authority", Some(q)))
                    } else {
                        Ok((q, server))
                    }
                });
            match parsed {
                // skipParseException: the results of the parse are dropped.
                Ok((end, _)) if end < n => q = p,
                Ok((end, server)) => {
                    let input = self.input;
                    self.uri.raw_user_info = server.user_info.map(|(s, e)| input[s..e].to_string());
                    self.uri.host = server.host.map(|(s, e)| input[s..e].to_string());
                    self.uri.port = server.port;
                    self.uri.raw_authority = Some(self.input[p..n].to_string());
                    q = end;
                }
                Err(x) => {
                    // A server authority was demanded: the server parse's error is the result.
                    if self.require_server_authority {
                        return Err(x);
                    }
                    // Kept, to be reported if the registry form fails too.
                    ex = Some(x);
                    q = p;
                }
            }
        }
        if q < n {
            if reg_chars {
                // Not host and port: the raw text is kept as the authority.
                self.uri.raw_authority = Some(self.input[p..n].to_string());
            } else if let Some(x) = ex {
                // The server parse's error (URI.java:3350; in practice a bad IPv6 literal).
                return Err(x);
            } else {
                return Err(self.fail(
                    "Illegal character in authority",
                    if server_chars { q } else { qreg },
                ));
            }
        }
        Ok(n)
    }

    // An optional user info and '@', the host, an optional ':' and port (URI.java:3360).
    // Java (JDK): java/net/URI.java:3362 URI.Parser.parseServer
    fn parse_server(
        &self,
        start: usize,
        n: usize,
        skip_parse_exception: bool,
    ) -> ParseResult<(usize, Server)> {
        let mut p = start;
        let mut server = Server {
            port: -1,
            ..Server::default()
        };

        // User info.
        if let Some(q) = self.scan_err_stop(p, n, b"/?#", b"@")
            && q >= p
            && self.at(q, n, b'@')
        {
            self.check_chars(p, q, USERINFO, "user info")?;
            server.user_info = Some((p, q));
            // Past the '@'.
            p = q + 1;
        }

        // Host: a bracketed IPv6 literal, an IPv4 address or a host name.
        if self.at(p, n, b'[') {
            // IPv6 literals in brackets are RFC 2732's addition to RFC 2396 (URI.java:3378).
            p += 1;
            match self.scan_err_stop(p, n, b"/?#", b"]") {
                Some(q) if q > p && self.at(q, n, b']') => {
                    // An optional scope id after a '%'.
                    let r = self.scan_stop(p, q, b"%");
                    if r > p {
                        self.parse_ipv6_reference(p, r)?;
                        if r + 1 == q {
                            return Err(fail("scope id expected", self.input, None));
                        }
                        self.check_chars(r + 1, q, SCOPE_ID, "scope id")?;
                    } else {
                        self.parse_ipv6_reference(p, q)?;
                    }
                    server.host = Some((p - 1, q + 1));
                    p = q + 1;
                }
                q => return Err(self.fail_expecting("closing bracket for IPv6 address", q)),
            }
        } else {
            let q = match self.parse_ipv4_address(p, n) {
                Some(q) if q > p => {
                    server.host = Some((p, q));
                    q
                }
                _ => {
                    let q = self.parse_hostname(p, n, skip_parse_exception)?;
                    server.host = Some((p, q));
                    q
                }
            };
            p = q;
        }

        // Port.
        if self.at(p, n, b':') {
            p += 1;
            let q = self.scan_stop(p, n, b"/");
            if q > p {
                self.check_chars(p, q, DIGIT, "port number")?;
                server.port = match self.input[p..q].parse::<i32>() {
                    Ok(v) => v,
                    Err(_) => return Err(self.fail("Malformed port number", p)),
                };
                p = q;
            }
        } else if p < n && skip_parse_exception {
            return Ok((p, server));
        }
        if p < n {
            return Err(self.fail_expecting("port number", Some(p)));
        }
        Ok((p, server))
    }

    // Decimal digits with a value of at most 255; returns `start` when the value is larger.
    // Java (JDK): java/net/URI.java:3431 URI.Parser.scanByte
    fn scan_byte(&self, start: usize, n: usize) -> usize {
        let p = start;
        let q = self.scan(p, n, DIGIT).expect("no escapes in the class");
        if q <= p {
            return q;
        }
        // Past the leading zeros.
        let mut i = p;
        loop {
            let j = self.scan_char(i, q, b'0');
            if j <= i {
                break;
            }
            i = j;
        }
        // Digits after the leading zeros.
        let significant_digits_num = q - i;
        if significant_digits_num < 3 {
            // At most two digits: below 256.
            return q;
        }
        // Four or more digits: above 255.
        if significant_digits_num > 3 {
            return p;
        }
        // `Integer.parseInt(input, p, q, 10)`; the leading zeros do not change the value.
        let v: u32 = self.input[i..q].parse().expect("three digits");
        if v > 255 {
            return p;
        }
        q
    }

    /// Reads dotted-decimal IPv4 text from `start`. With `strict` the interval holds nothing
    /// else; without it, it
    /// starts with one. `None` is Java's -1.
    // Java (JDK): java/net/URI.java:3469 URI.Parser.scanIPv4Address
    fn scan_ipv4_address(
        &self,
        start: usize,
        n: usize,
        strict: bool,
    ) -> ParseResult<Option<usize>> {
        let mut p = start;
        let m = self.scan(p, n, DIGIT_DOT)?;
        if m <= p || (strict && m != n) {
            return Ok(None);
        }
        // Four dot-separated parts, each `scan_byte` (at most three digits after the leading
        // zeros, value at most 255; URI.java:3480-3486).
        let q = 'parse: {
            let mut q;
            q = self.scan_byte(p, m);
            if q <= p {
                break 'parse q;
            }
            p = q;
            q = self.scan_char(p, m, b'.');
            if q <= p {
                break 'parse q;
            }
            p = q;
            q = self.scan_byte(p, m);
            if q <= p {
                break 'parse q;
            }
            p = q;
            q = self.scan_char(p, m, b'.');
            if q <= p {
                break 'parse q;
            }
            p = q;
            q = self.scan_byte(p, m);
            if q <= p {
                break 'parse q;
            }
            p = q;
            q = self.scan_char(p, m, b'.');
            if q <= p {
                break 'parse q;
            }
            p = q;
            q = self.scan_byte(p, m);
            if q <= p {
                break 'parse q;
            }
            if q < m {
                break 'parse q;
            }
            return Ok(Some(q));
        };
        if strict {
            return Err(self.fail("Malformed IPv4 address", q));
        }
        Ok(None)
    }

    // An IPv4 address that fills the interval, else an error naming `expected`.
    // Java (JDK): java/net/URI.java:3497 URI.Parser.takeIPv4Address
    fn take_ipv4_address(&self, start: usize, n: usize, expected: &str) -> ParseResult<usize> {
        match self.scan_ipv4_address(start, n, true)? {
            Some(p) if p > start => Ok(p),
            _ => Err(self.fail_expecting(expected, Some(start))),
        }
    }

    /// Parses an IPv4 address, allowing `:<characters>` after it; `None` is Java's -1.
    // Java (JDK): java/net/URI.java:3510 URI.Parser.parseIPv4Address
    fn parse_ipv4_address(&self, start: usize, n: usize) -> Option<usize> {
        // Java catches the URISyntaxException of the scan (only a strict scan throws).
        let p = self.scan_ipv4_address(start, n, false).ok()??;
        if p > start && p < n {
            // Only a ':' (a port) may come after the address.
            if self.b[p] != b':' {
                return None;
            }
        }
        Some(p)
    }

    // The host name grammar of RFC 2396 section 3.2.2 (the JDK states it at URI.java:3538-3540):
    // dot-separated labels of letters, digits and inner hyphens; the last label starts with a
    // letter when there is more than one.
    // Java (JDK): java/net/URI.java:3542 URI.Parser.parseHostname
    fn parse_hostname(
        &self,
        start: usize,
        n: usize,
        skip_parse_exception: bool,
    ) -> ParseResult<usize> {
        let mut p = start;
        // Where the latest label began.
        let mut l: Option<usize> = None;
        loop {
            // One label (URI.java:3550).
            let q = self.scan(p, n, ALPHANUM)?;
            if q <= p {
                break;
            }
            l = Some(p);
            p = q;
            let q = self.scan(p, n, ALPHANUM_DASH)?;
            if q > p {
                if self.b[q - 1] == b'-' {
                    return Err(self.fail("Illegal character in hostname", q - 1));
                }
                p = q;
            }
            let q = self.scan_char(p, n, b'.');
            if q <= p {
                break;
            }
            p = q;
            if p >= n {
                break;
            }
        }
        if p < n && !self.at(p, n, b':') {
            if skip_parse_exception {
                return Ok(p);
            }
            return Err(self.fail("Illegal character in hostname", p));
        }
        let Some(l) = l else {
            return Err(self.fail_expecting("hostname", Some(start)));
        };
        // With more than one label, the last must begin with a letter.
        if l > start && !self.b[l].is_ascii_alphabetic() {
            return Err(self.fail("Illegal character in hostname", l));
        }
        Ok(p)
    }

    // IPv6 text forms of RFC 2373 (appendix B), with the JDK's own revision of that grammar so
    // that a "::" may be followed by an embedded IPv4 address (stated at URI.java:3588-3627).
    // Java (JDK): java/net/URI.java:3631 URI.Parser.parseIPv6Reference
    fn parse_ipv6_reference(&self, start: usize, n: usize) -> ParseResult<usize> {
        let mut p = start;
        let mut compressed_zeros = false;
        match self.scan_hex_seq(p, n)? {
            Some(q) if q > p => {
                p = q;
                if self.at_str(p, n, b"::") {
                    compressed_zeros = true;
                    p = self.scan_hex_post(p + 2, n)?;
                } else if self.at(p, n, b':') {
                    p = self.take_ipv4_address(p + 1, n, "IPv4 address")?;
                    self.ipv6_byte_count.set(self.ipv6_byte_count.get() + 4);
                }
            }
            _ => {
                if self.at_str(p, n, b"::") {
                    compressed_zeros = true;
                    p = self.scan_hex_post(p + 2, n)?;
                }
            }
        }
        let count = self.ipv6_byte_count.get();
        if p < n {
            return Err(self.fail("Malformed IPv6 address", start));
        }
        if count > 16 {
            return Err(self.fail("IPv6 address too long", start));
        }
        if !compressed_zeros && count < 16 {
            return Err(self.fail("IPv6 address too short", start));
        }
        if compressed_zeros && count == 16 {
            return Err(self.fail("Malformed IPv6 address", start));
        }
        Ok(p)
    }

    // Java (JDK): java/net/URI.java:3665 URI.Parser.scanHexPost
    fn scan_hex_post(&self, start: usize, n: usize) -> ParseResult<usize> {
        let mut p = start;
        if p == n {
            return Ok(p);
        }
        match self.scan_hex_seq(p, n)? {
            Some(q) if q > p => {
                p = q;
                if self.at(p, n, b':') {
                    p += 1;
                    p = self.take_ipv4_address(p, n, "hex digits or IPv4 address")?;
                    self.ipv6_byte_count.set(self.ipv6_byte_count.get() + 4);
                }
            }
            _ => {
                p = self.take_ipv4_address(p, n, "hex digits or IPv4 address")?;
                self.ipv6_byte_count.set(self.ipv6_byte_count.get() + 4);
            }
        }
        Ok(p)
    }

    /// Scans a hexseq; `None` is Java's -1.
    // Java (JDK): java/net/URI.java:3691 URI.Parser.scanHexSeq
    fn scan_hex_seq(&self, start: usize, n: usize) -> ParseResult<Option<usize>> {
        let mut p = start;
        let q = self.scan(p, n, HEX)?;
        if q <= p {
            return Ok(None);
        }
        // A '.' here means the digits begin an IPv4 address.
        if self.at(q, n, b'.') {
            return Ok(None);
        }
        if q > p + 4 {
            return Err(self.fail("IPv6 hexadecimal digit sequence too long", p));
        }
        self.ipv6_byte_count.set(self.ipv6_byte_count.get() + 2);
        p = q;
        while p < n {
            if !self.at(p, n, b':') {
                break;
            }
            if self.at(p + 1, n, b':') {
                // A double colon ends the sequence.
                break;
            }
            p += 1;
            let q = self.scan(p, n, HEX)?;
            if q <= p {
                return Err(self.fail_expecting("digits for an IPv6 address", Some(p)));
            }
            if self.at(q, n, b'.') {
                // The group begins an IPv4 address: end before its ':'.
                p -= 1;
                break;
            }
            if q > p + 4 {
                return Err(self.fail("IPv6 hexadecimal digit sequence too long", p));
            }
            self.ipv6_byte_count.set(self.ipv6_byte_count.get() + 2);
            p = q;
        }
        Ok(Some(p))
    }
}

impl JavaUri {
    /// `URI.create` / `new URI(String)`.
    pub fn create(input: &str) -> Result<JavaUri, UriSyntaxException> {
        Self::parse(input, false)
    }

    /// `new URI(str)`: the same parse as [`JavaUri::create`].
    // Java (JDK): java/net/URI.java:648 URI.<init>(String) (JDK 25.0.1 source)
    pub fn new(input: &str) -> Result<JavaUri, UriSyntaxException> {
        Self::parse(input, false)
    }

    // Java (JDK): java/net/URI.java:648 URI.<init>(String), :3192 URI.Parser.parse (JDK 25.0.1 source)
    fn parse(input: &str, require_server_authority: bool) -> Result<JavaUri, UriSyntaxException> {
        let mut parser = Parser {
            input,
            b: input.as_bytes(),
            require_server_authority,
            ipv6_byte_count: Cell::new(0),
            uri: JavaUri {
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
            },
        };
        parser.parse()?;
        Ok(parser.uri)
    }

    /// The 7-argument `URI` constructor: builds the string (quoting illegal characters) and
    /// parses it, requiring a host-and-port authority.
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
            return Err(UriSyntaxException::new(
                exceptions_trim(&sb),
                "Relative path in absolute URI",
            ));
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
        percent_decode(&self.raw_ssp, true)
    }

    /// `URI.getRawAuthority()`.
    pub fn get_raw_authority(&self) -> Option<&str> {
        self.raw_authority.as_deref()
    }

    /// `URI.getUserInfo()` (decoded).
    pub fn get_user_info(&self) -> Option<String> {
        self.raw_user_info
            .as_deref()
            .map(|s| percent_decode(s, true))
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
        self.raw_path.as_deref().map(|s| percent_decode(s, true))
    }

    /// `URI.getRawPath()`.
    pub fn get_raw_path(&self) -> Option<&str> {
        self.raw_path.as_deref()
    }

    /// `URI.getQuery()` (decoded).
    pub fn get_query(&self) -> Option<String> {
        self.raw_query.as_deref().map(|s| percent_decode(s, false))
    }

    /// `URI.getRawQuery()`.
    pub fn get_raw_query(&self) -> Option<&str> {
        self.raw_query.as_deref()
    }

    /// `URI.getFragment()` (decoded).
    pub fn get_fragment(&self) -> Option<String> {
        self.raw_fragment
            .as_deref()
            .map(|s| percent_decode(s, false))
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

/// `URLDecoder.decode(s, UTF_8)`: `+` is a space and each run of `%XX` escapes is decoded as
/// UTF-8 by `new String(bytes, UTF_8)` (malformed input becomes U+FFFD); a malformed escape is
/// an `IllegalArgumentException` (a panic with Java's message). Java works on the UTF-16
/// chars of `s`.
// Java (JDK): java/net/URLDecoder.java:171 URLDecoder.decode, loop :206-227 (JDK 25.0.1 source;
// the texts checked against the oracle's JDK 25.0.2, probe 2026-12-13)
pub fn url_decoder_decode_utf8(s: &str) -> String {
    try_url_decoder_decode_utf8(s)
        .unwrap_or_else(|message| panic!("IllegalArgumentException: {message}"))
}

/// `url_decoder_decode_utf8` for a caller that catches the `IllegalArgumentException`: `Err`
/// holds its message (`getMessage()`). `HttpConnector.connect` catches it
/// (HttpConnector.java:245-246) when `ProxyHelper` decodes a proxy's user info
/// (ProxyHelper.java:299-300) and throws an `UnrecoverableHttpException` with the message.
// Java (JDK): java/net/URLDecoder.java:171 URLDecoder.decode, loop :206-227 (JDK 25.0.1 source)
pub fn try_url_decoder_decode_utf8(s: &str) -> Result<String, String> {
    let units: Vec<u16> = s.encode_utf16().collect();
    let num_chars = units.len();
    let mut sb = String::with_capacity(s.len());
    let mut i = 0;
    while i < num_chars {
        let mut c = units[i];
        if c == u16::from(b'+') {
            sb.push(' ');
            i += 1;
        } else if c == u16::from(b'%') {
            let mut bytes = Vec::new();
            while (i + 2) < num_chars && c == u16::from(b'%') {
                let v = (from_hex_digit(units[i + 1])? << 4) | from_hex_digit(units[i + 2])?;
                bytes.push(v as u8);
                i += 3;
                if i < num_chars {
                    c = units[i];
                }
            }
            // A '%' with fewer than two chars after it is an error (URLDecoder.java:220).
            if i < num_chars && c == u16::from(b'%') {
                return Err("URLDecoder: Incomplete trailing escape (%) pattern".to_string());
            }
            sb.push_str(&blaze_util::string_encoding::java_new_string_utf8(&bytes));
        } else {
            // Copy the char; a surrogate pair is copied whole (Java copies its two chars one
            // after the other).
            let end = if (0xd800..0xdc00).contains(&c) && i + 1 < num_chars {
                i + 2
            } else {
                i + 1
            };
            sb.push_str(&String::from_utf16(&units[i..end]).expect("units of a str"));
            i = end;
        }
    }
    Ok(sb)
}

/// `HexFormat.fromHexDigits(s, i, i + 2)` digit by digit; `Err` is the message of the
/// `IllegalArgumentException` into which `URLDecoder.decode` wraps the `NumberFormatException`.
// Java (JDK): java/util/HexFormat.java:900 HexFormat.fromHexDigit, message :905 (JDK 25.0.1
// source)
fn from_hex_digit(ch: u16) -> Result<u32, String> {
    match char::from_u32(u32::from(ch)) {
        Some(c) if c.is_ascii_hexdigit() => Ok(c.to_digit(16).expect("hex digit")),
        Some(c) => Err(format!(
            "URLDecoder: Illegal hex characters in escape (%) pattern \
             - not a hexadecimal digit: \"{c}\" = {ch}"
        )),
        // PORT: an unpaired surrogate (URLDecoder reads UTF-16 units, so a '%' before a
        // supplementary char hands it the char's first unit). Java's message holds the unit; a
        // Rust string cannot, so it holds '?', which is what every reader of Java's message
        // gets: the server turns the message into bytes only where it leaves the process, and
        // each of those places replaces an unpaired surrogate with '?': the terminal
        // (AnsiTerminal.java:154 `getBytes()` with the server's `-Dfile.encoding=ISO-8859-1`,
        // src/main/cpp/blaze.cc:431), java.log and the BEP's UTF-8 JSON. No code between reads
        // the char. Oracle, 2026-12-13 (~/.cache/blaze/work/server-5/surr: a proxy user info
        // "%<U+1F600>0", ProxyHelper.java:299): stderr, java.log and the BEP JSON file all hold
        // `"?" = 55357`.
        // Java (JDK): java/lang/String.java:1051 String.encode8859_1 (JDK 25.0.1 source)
        // Java (JDK): java/lang/String.java:1360 String.encodeUTF8_UTF16 (JDK 25.0.1 source)
        None => Err(format!(
            "URLDecoder: Illegal hex characters in escape (%) pattern \
             - not a hexadecimal digit: \"?\" = {ch}"
        )),
    }
}

#[cfg(test)]
mod url_decoder_tests {
    use super::*;

    fn decode_panic(s: &str) -> String {
        let e = std::panic::catch_unwind(|| url_decoder_decode_utf8(s)).unwrap_err();
        match e.downcast_ref::<&str>() {
            Some(m) => m.to_string(),
            None => e.downcast_ref::<String>().expect("panic message").clone(),
        }
    }

    // Expected values: `URLDecoder.decode(s, UTF_8)` of the oracle's JDK 25.0.2 (oracle), probe
    // 2026-12-13 (scripts/jdk-probe).
    // Expected value: the oracle's stderr bytes for a proxy user info "%<U+1F600>0" (the unpaired
    // surrogate written as '?', see `from_hex_digit`), probe 2026-12-13
    // (~/.cache/blaze/work/server-5/surr/oracle.err).
    #[test]
    fn url_decoder_message_of_a_surrogate_after_percent_holds_a_question_mark() {
        assert_eq!(
            decode_panic("%\u{1F600}0"),
            "IllegalArgumentException: URLDecoder: Illegal hex characters in escape (%) pattern \
             - not a hexadecimal digit: \"?\" = 55357"
        );
    }

    // Expected values: the oracle's stderr for a proxy user info "%<U+1F600>0"
    // (HttpConnector.java:245-246 throws an UnrecoverableHttpException with the message; rc 32,
    // ~/.cache/blaze/work/server-5/surr/oracle.err), probe 2026-12-13; the others as in
    // `url_decoder_matches_the_oracle`.
    #[test]
    fn try_url_decoder_returns_the_message_of_a_malformed_escape() {
        assert_eq!(
            try_url_decoder_decode_utf8("%\u{1F600}0"),
            Err(
                "URLDecoder: Illegal hex characters in escape (%) pattern - not a hexadecimal \
                 digit: \"?\" = 55357"
                    .to_string()
            )
        );
        assert_eq!(
            try_url_decoder_decode_utf8("%4"),
            Err("URLDecoder: Incomplete trailing escape (%) pattern".to_string())
        );
        assert_eq!(
            try_url_decoder_decode_utf8("a+b%2Bc%C3%A9"),
            Ok("a b+c\u{e9}".to_string())
        );
    }

    #[test]
    fn url_decoder_matches_the_oracle() {
        assert_eq!(url_decoder_decode_utf8("%41%42"), "AB");
        assert_eq!(url_decoder_decode_utf8("%c3%a9"), "\u{e9}");
        assert_eq!(url_decoder_decode_utf8("%ED%A0%80"), "\u{fffd}");
        assert_eq!(url_decoder_decode_utf8("%F0%9F%90%B7"), "\u{1f437}");
        assert_eq!(url_decoder_decode_utf8("a+b%2Bc%C3%A9"), "a b+c\u{e9}");
        let illegal = |c: &str, code: u32| {
            format!(
                "IllegalArgumentException: URLDecoder: Illegal hex characters in escape (%) \
                 pattern - not a hexadecimal digit: \"{c}\" = {code}"
            )
        };
        for (s, c, code) in [
            ("%+f", "+", 43),
            ("%-f", "-", 45),
            ("%f+", "+", 43),
            ("%g0", "g", 103),
            ("%0g", "g", 103),
            ("%\u{e9}0", "\u{e9}", 233),
            ("%4\u{e9}", "\u{e9}", 233),
            ("%%41", "%", 37),
            ("%+1%41", "+", 43),
        ] {
            assert_eq!(decode_panic(s), illegal(c, code), "{s}");
        }
        for s in ["%", "%4", "a%2", "%41%"] {
            assert_eq!(
                decode_panic(s),
                "IllegalArgumentException: URLDecoder: Incomplete trailing escape (%) pattern",
                "{s}"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Expected values: `new URI(s)` / `getPath()` / `getMessage()` of the oracle's
    // `java.net.URI`, JDK 25.0.2 (oracle), probe 2026-12-13 (scripts/jdk-probe), with internal
    // strings (one char per byte) as input.

    fn path_units(s: &str) -> Vec<u32> {
        JavaUri::new(s)
            .unwrap()
            .get_path()
            .unwrap()
            .chars()
            .map(|c| c as u32)
            .collect()
    }

    fn message(s: &str) -> String {
        JavaUri::new(s).unwrap_err().get_message()
    }

    #[test]
    fn non_ascii_internal_chars_are_kept_in_the_path() {
        // "é" as an internal string.
        assert_eq!(
            path_units("file:///x\u{c3}\u{a9}"),
            [0x2f, 0x78, 0xc3, 0xa9]
        );
    }

    #[test]
    fn latin1_control_and_space_chars_are_illegal() {
        // "🐷" as an internal string: F0 9F 90 B7; 9F is an ISO control char.
        assert_eq!(
            message("file:///\u{f0}\u{9f}\u{90}\u{b7}"),
            "Illegal character in path at index 9: file:///\u{f0}\u{9f}\u{90}\u{b7}"
        );
        assert_eq!(
            message("file:///a\u{a0}b"),
            "Illegal character in path at index 9: file:///a\u{a0}b"
        );
        // Indices count chars, not UTF-8 bytes.
        assert_eq!(
            message("file:///\u{e9} x"),
            "Illegal character in path at index 9: file:///\u{e9} x"
        );
        assert_eq!(
            message("f\u{e9}:///x"),
            "Illegal character in scheme name at index 1: f\u{e9}:///x"
        );
    }

    #[test]
    fn escape_runs_decode_as_utf8_and_other_chars_are_copied() {
        assert_eq!(
            path_units("file:///a%C3%A9b\u{c3}\u{a9}"),
            [0x2f, 0x61, 0xe9, 0x62, 0xc3, 0xa9]
        );
        assert_eq!(path_units("file:///a%FFb"), [0x2f, 0x61, 0xfffd, 0x62]);
        // A run ending in a truncated sequence is replaced; the next raw char is kept.
        assert_eq!(path_units("file:///a%C3\u{a9}"), [0x2f, 0x61, 0xfffd, 0xa9]);
    }

    /// Not a JDK test (JDK-skew re-check 2, N5): the bracket rule of `URI.decode`. Expected values
    /// from the JDK on disk (`scripts/jdk-probe/run`, op `getters`, the oracle's embedded JDK
    /// 25.0.2, 2026-12-13 12:49:45; ~/.cache/blaze/work/server-5/n5/out.txt).
    #[test]
    fn decoded_getters_keep_escapes_between_brackets_except_query_and_fragment() {
        let ssp = |s: &str| JavaUri::create(s).unwrap().get_scheme_specific_part();
        assert_eq!(ssp("file:a[%41]"), "a[%41]");
        assert_eq!(ssp("file:a[%41]%42"), "a[%41]B");
        assert_eq!(ssp("file:%41[%41]%41"), "A[%41]A");
        assert_eq!(ssp("file:a[%41"), "a[%41");
        assert_eq!(ssp("mailto:x[%41]y]%41"), "x[%41]y]A");
        let u = JavaUri::create("http://h/p?a[%41]#b[%42]").unwrap();
        assert_eq!(u.get_scheme_specific_part(), "//h/p?a[%41]");
        assert_eq!(u.get_path().as_deref(), Some("/p"));
        assert_eq!(u.get_query().as_deref(), Some("a[A]"));
        assert_eq!(u.get_fragment().as_deref(), Some("b[B]"));
        let u = JavaUri::create("http://u%41@h/p%41?q").unwrap();
        assert_eq!(u.get_scheme_specific_part(), "//uA@h/pA?q");
        assert_eq!(u.get_user_info().as_deref(), Some("uA"));
        assert_eq!(u.get_path().as_deref(), Some("/pA"));
        let u = JavaUri::create("http://[::1]/p%41").unwrap();
        assert_eq!(u.get_scheme_specific_part(), "//[::1]/pA");
        assert_eq!(u.get_path().as_deref(), Some("/pA"));
    }

    #[test]
    fn exceptions_trim_touches_only_u0020() {
        assert_eq!(exceptions_trim(""), "");
        assert_eq!(exceptions_trim("   "), "");
        assert_eq!(exceptions_trim("  a  b  "), "a b");
        assert_eq!(exceptions_trim("a\t\tb"), "a\t\tb");
        assert_eq!(exceptions_trim("a \t b"), "a \t b");
        assert_eq!(
            exceptions_trim("\u{a0}a\u{a0}\u{a0}"),
            "\u{a0}a\u{a0}\u{a0}"
        );
    }

    // The message echoes the input with its U+0020 runs trimmed and collapsed; the index is a
    // position in the untrimmed input.
    #[test]
    fn syntax_error_input_is_trimmed_of_spaces() {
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
        assert_eq!(message(" "), "Illegal character in path at index 0: ");
        assert_eq!(
            message("http://a.com/b    c  d"),
            "Illegal character in path at index 14: http://a.com/b c d"
        );
        assert_eq!(
            message("  http://a  .com/  "),
            "Illegal character in scheme name at index 0: http://a .com/"
        );
        assert_eq!(
            message("ht tp://a.com/"),
            "Illegal character in scheme name at index 2: ht tp://a.com/"
        );
        assert_eq!(
            message("http://a.com:80x/  z"),
            "Illegal character in path at index 17: http://a.com:80x/ z"
        );
        assert_eq!(message(":  foo"), "Expected scheme name at index 0: : foo");
    }

    // Tabs and other space chars are not trimmed.
    #[test]
    fn syntax_error_input_keeps_tabs_and_other_spaces() {
        assert_eq!(
            message("http://a.com/b\tc"),
            "Illegal character in path at index 14: http://a.com/b\tc"
        );
        assert_eq!(
            message("\thttp://a.com/b"),
            "Illegal character in scheme name at index 0: \thttp://a.com/b"
        );
        assert_eq!(
            message("http://a.com/b\t"),
            "Illegal character in path at index 14: http://a.com/b\t"
        );
        assert_eq!(
            message("http://a.com/b \t c"),
            "Illegal character in path at index 14: http://a.com/b \t c"
        );
        assert_eq!(
            message("http://a.com/b\u{a0}\u{a0}c"),
            "Illegal character in path at index 14: http://a.com/b\u{a0}\u{a0}c"
        );
    }
}

#[cfg(test)]
mod uri_tests {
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

    // `new URI("http", ui, h, p, "/x", null, null)`: a host that is not a server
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

    // Expected values: the oracle's `java.net.URI`, JDK 25.0.2 (oracle), probe 2026-12-13
    // (scripts/jdk-probe; records in ~/.cache/blaze/work/server-5/jdk25b/).
    #[test]
    fn parser_errors_follow_uri_parser() {
        let message = |s: &str| JavaUri::create(s).unwrap_err().message;
        for (s, m) in [
            ("//", "Expected authority at index 2: //"),
            ("a:#x", "Expected scheme-specific part at index 2: a:#x"),
            (
                "http://a/[x]",
                "Illegal character in path at index 9: http://a/[x]",
            ),
            (
                "http://a[b/x",
                "Illegal character in hostname at index 8: http://a[b/x",
            ),
            (
                "http://%zz/x",
                "Malformed escape pair at index 7: http://%zz/x",
            ),
            (
                "http://u[@h/x",
                "Illegal character in user info at index 8: http://u[@h/x",
            ),
            ("http://[::1%]/x", "scope id expected: http://[::1%]/x"),
            (
                "http://[::1/x",
                "Expected closing bracket for IPv6 address at index 11: http://[::1/x",
            ),
            (
                "http://[]/x",
                "Expected closing bracket for IPv6 address at index 8: http://[]/x",
            ),
            (
                "http://<a/x",
                "Illegal character in authority at index 7: http://<a/x",
            ),
            (
                "http://a[<b/x",
                "Illegal character in authority at index 8: http://a[<b/x",
            ),
            (
                "http://a/%zz",
                "Malformed escape pair at index 9: http://a/%zz",
            ),
            (
                "http://a/b#c#d",
                "Illegal character in fragment at index 12: http://a/b#c#d",
            ),
            (
                "a:b c",
                "Illegal character in opaque part at index 3: a:b c",
            ),
            (
                "http://a/b\u{a0}",
                "Illegal character in path at index 10: http://a/b\u{a0}",
            ),
            (
                "http://a/\u{85}",
                "Illegal character in path at index 9: http://a/\u{85}",
            ),
            (
                "http://u%4@h/x",
                "Malformed escape pair at index 8: http://u%4@h/x",
            ),
            (
                "http://]a/x",
                "Illegal character in hostname at index 7: http://]a/x",
            ),
            (
                "http://]%zz/x",
                "Malformed escape pair at index 8: http://]%zz/x",
            ),
            (
                "file:///a# ",
                "Illegal character in fragment at index 10: file:///a#",
            ),
            (
                "http://a.com/b? ",
                "Illegal character in query at index 15: http://a.com/b?",
            ),
        ] {
            assert_eq!(message(s), m, "{s}");
        }
    }

    #[test]
    fn parser_accepts_what_uri_parser_accepts() {
        // (input, host, authority, path)
        for (s, host, authority, path) in [
            ("http://a@b@c/x", None, Some("a@b@c"), "/x"),
            ("http://h:8x0/x", None, Some("h:8x0"), "/x"),
            ("http://h:99999999999/x", None, Some("h:99999999999"), "/x"),
            ("http://h:/x", Some("h"), Some("h:"), "/x"),
            ("http://[::1]/x", Some("[::1]"), Some("[::1]"), "/x"),
            (
                "http://[::1%eth0]/x",
                Some("[::1%eth0]"),
                Some("[::1%eth0]"),
                "/x",
            ),
            ("http://a/b?c?d", Some("a"), Some("a"), "/b"),
            ("http://a/b?c[d", Some("a"), Some("a"), "/b"),
            ("a:/x#", None, None, "/x"),
            ("HTTP://a.com:080/x", Some("a.com"), Some("a.com:080"), "/x"),
            ("http://a.com:-1/x", None, Some("a.com:-1"), "/x"),
            ("x//y", None, None, "x//y"),
            ("//a/b", Some("a"), Some("a"), "/b"),
            ("?q", None, None, ""),
            ("#f", None, None, ""),
            ("http://\u{e9}/x", None, Some("\u{e9}"), "/x"),
            ("http://:80/x", None, Some(":80"), "/x"),
            ("http://u@/x", None, Some("u@"), "/x"),
            ("http://a.com:80:90/x", None, Some("a.com:80:90"), "/x"),
            ("http://u@h@i:80/x", None, Some("u@h@i:80"), "/x"),
            ("http://u%41@h/x", Some("h"), Some("u%41@h"), "/x"),
        ] {
            let u = JavaUri::create(s).unwrap();
            assert_eq!(u.get_host(), host, "{s}");
            assert_eq!(u.get_raw_authority(), authority, "{s}");
            assert_eq!(u.get_raw_path(), Some(path), "{s}");
        }
        assert_eq!(
            JavaUri::create("HTTP://a.com:080/x").unwrap().get_port(),
            80
        );
        assert_eq!(JavaUri::create("http://h:/x").unwrap().get_port(), -1);
        assert_eq!(
            JavaUri::create("http://u%41@h/x")
                .unwrap()
                .get_raw_user_info(),
            Some("u%41")
        );
    }

    // `new URI("http", ui, h, p, "/x", null, null)` requires a server.
    #[test]
    fn from_components_requires_a_server() {
        let build = |u: Option<&str>, h: &str, port: i32, q: Option<&str>, f: Option<&str>| {
            JavaUri::from_components(Some("http"), u, Some(h), port, Some("/x"), q, f)
        };
        for (h, m) in [
            (
                "a b",
                "Illegal character in authority at index 8: http://a b/x",
            ),
            ("a%zz", "Malformed escape pair at index 8: http://a%zz/x"),
            (
                "u[x",
                "Illegal character in hostname at index 8: http://u[x/x",
            ),
            (
                "a.com:80",
                "Malformed IPv6 address at index 8: http://[a.com:80]/x",
            ),
            (
                "]a",
                "Illegal character in hostname at index 7: http://]a/x",
            ),
        ] {
            assert_eq!(
                build(None, h, -1, None, None).unwrap_err().message,
                m,
                "{h}"
            );
        }
        for (u, h, port, q, f, s) in [
            (None, "a@b", -1, None, None, "http://a@b/x"),
            (None, "[::1]", -1, None, None, "http://[::1]/x"),
            (None, "::1", -1, None, None, "http://[::1]/x"),
            (None, "a.com", -1, None, None, "http://a.com/x"),
            (
                Some("u:p"),
                "a.com",
                8080,
                Some("q"),
                Some("f"),
                "http://u:p@a.com:8080/x?q#f",
            ),
        ] {
            assert_eq!(build(u, h, port, q, f).unwrap().as_str(), s, "{h}");
        }
    }

    // The skew re-check's inputs (docs/reviews/2026-12-13-jdk-version-skew-recheck1.md) and the
    // IPv6 and escape branches. Expected values: the oracle's `java.net.URI`, JDK 25.0.2
    // (oracle), probe 2026-12-13 (scripts/jdk-probe; ~/.cache/blaze/work/server-5/jdk25c/).
    #[test]
    fn recheck_inputs_and_ipv6_and_escape_branches() {
        let message = |s: &str| JavaUri::create(s).unwrap_err().message;
        let host = |s: &str| JavaUri::create(s).unwrap().get_host().map(str::to_string);
        assert_eq!(host("http://example.com:99999999999/x"), None);
        assert_eq!(
            JavaUri::create("http://example.com:99999999999/x")
                .unwrap()
                .get_raw_authority(),
            Some("example.com:99999999999")
        );
        for (s, m) in [
            (
                "http://u[x@host/x",
                "Illegal character in user info at index 8: http://u[x@host/x",
            ),
            (
                "http://[zz]/x",
                "Malformed IPv6 address at index 8: http://[zz]/x",
            ),
            (
                "http://[::1/x",
                "Expected closing bracket for IPv6 address at index 11: http://[::1/x",
            ),
            (
                "http://[1:2:3:4:5:6:7]/x",
                "IPv6 address too short at index 8: http://[1:2:3:4:5:6:7]/x",
            ),
            (
                "http://[1:2:3:4:5:6:7:8:9]/x",
                "IPv6 address too long at index 8: http://[1:2:3:4:5:6:7:8:9]/x",
            ),
            (
                "http://[1::2::3]/x",
                "Expected hex digits or IPv4 address at index 13: http://[1::2::3]/x",
            ),
            (
                "http://[12345::]/x",
                "IPv6 hexadecimal digit sequence too long at index 8: http://[12345::]/x",
            ),
            (
                "http://[::1.2.3]/x",
                "Malformed IPv4 address at index 15: http://[::1.2.3]/x",
            ),
            (
                "http://[::g]/x",
                "Expected hex digits or IPv4 address at index 10: http://[::g]/x",
            ),
            (
                "http://[:1]/x",
                "Malformed IPv6 address at index 8: http://[:1]/x",
            ),
            (
                "http://[1:]/x",
                "Expected digits for an IPv6 address at index 10: http://[1:]/x",
            ),
            (
                "http://[::1%e-th]/x",
                "Illegal character in scope id at index 13: http://[::1%e-th]/x",
            ),
            (
                "http://[1:2:3:4:5:6:7:8::]/x",
                "Malformed IPv6 address at index 8: http://[1:2:3:4:5:6:7:8::]/x",
            ),
            (
                "http://[::1.2.3.256]/x",
                "Malformed IPv4 address at index 16: http://[::1.2.3.256]/x",
            ),
            (
                "http://[1:2:3:4:5:6:7:1.2.3.4]/x",
                "IPv6 address too long at index 8: http://[1:2:3:4:5:6:7:1.2.3.4]/x",
            ),
            (
                "http://[::1]x/x",
                "Expected port number at index 12: http://[::1]x/x",
            ),
            (
                "http://a/%zz",
                "Malformed escape pair at index 9: http://a/%zz",
            ),
            (
                "http://a/%4",
                "Malformed escape pair at index 9: http://a/%4",
            ),
            (
                "http://a/?%zz",
                "Malformed escape pair at index 10: http://a/?%zz",
            ),
            (
                "http://a/#%zz",
                "Malformed escape pair at index 10: http://a/#%zz",
            ),
            ("a:%zz", "Malformed escape pair at index 2: a:%zz"),
        ] {
            assert_eq!(message(s), m, "{s}");
        }
        for (s, h) in [
            ("http://[::]/x", "[::]"),
            ("http://[1:2:3:4:5:6:7:8]/x", "[1:2:3:4:5:6:7:8]"),
            ("http://[::ffff:1.2.3.4]/x", "[::ffff:1.2.3.4]"),
            ("http://[1:2:3:4:5:6:1.2.3.4]/x", "[1:2:3:4:5:6:1.2.3.4]"),
            ("http://[1::1.2.3.4]/x", "[1::1.2.3.4]"),
            ("http://[1:2:3:4:5:6:7::]/x", "[1:2:3:4:5:6:7::]"),
            ("http://[fe80::1%25eth0]/x", "[fe80::1%25eth0]"),
            ("http://[::1%e_t.h0]/x", "[::1%e_t.h0]"),
            ("http://[::1]:80/x", "[::1]"),
            ("http://a/%e9", "a"),
        ] {
            assert_eq!(host(s).as_deref(), Some(h), "{s}");
        }
        assert_eq!(JavaUri::create("http://[::1]:80/x").unwrap().get_port(), 80);
        let build = |u: Option<&str>, h: &str, port: i32| {
            JavaUri::from_components(Some("http"), u, Some(h), port, Some("/x"), None, None)
                .unwrap_err()
                .message
        };
        assert_eq!(
            build(None, "[zz]", -1),
            "Malformed IPv6 address at index 8: http://[zz]/x"
        );
        assert_eq!(
            build(Some("u"), "a@b", -1),
            "Illegal character in hostname at index 10: http://u@a@b/x"
        );
        assert_eq!(
            build(None, "h", -2),
            "Illegal character in port number at index 9: http://h:-2/x"
        );
    }
}
