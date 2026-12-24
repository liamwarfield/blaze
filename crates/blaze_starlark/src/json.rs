//! The `json` module.
//!
//! Java: net/starlark/java/lib/json/Json.java (encode, decode, indent, encode_indent), ported
//! with its error texts. Starlark strings are internal strings (one char per byte, PORTING.md
//! "Strings"), so offsets in decode errors count chars as Java does. `json.decode` reads the
//! byte-strings semantics flag from the evaluator (`Evaluator::utf8_byte_strings`, starlark-rust
//! patch 0034), as Java reads `INTERNAL_BAZEL_ONLY_UTF_8_BYTE_STRINGS` from the thread.

use std::fmt;

use allocative::Allocative;
use starlark::any::ProvidesStaticType;
use starlark::environment::GlobalsBuilder;
use starlark::environment::Methods;
use starlark::environment::MethodsBuilder;
use starlark::environment::MethodsStatic;
use starlark::eval::Evaluator;
use starlark::starlark_module;
use starlark::starlark_simple_value;
use starlark::values::Heap;
use starlark::values::NoSerialize;
use starlark::values::StarlarkValue;
use starlark::values::Value;
use starlark::values::dict::AllocDict;
use starlark::values::dict::DictRef;
use starlark::values::list::AllocList;
use starlark::values::starlark_value;

use crate::printer::quote;
use crate::structs::StructureMarker;

/// The stack `json.encode` and `json.decode` may use below their entry: Java's whole thread
/// stack. Java recurses without a depth limit and turns the thread's StackOverflowError into
/// "nesting depth limit exceeded"; the oracle's limit is its thread's stack (it encodes and
/// decodes 1000, 1100 and 1125 levels and fails at 1101, 1150, 1200 and above: JIT-compiled
/// frames are smaller, so there is no fixed depth; sweep-2 crash-probe.sh). See
/// [`blaze_util::java_stack`].
const JSON_STACK_BUDGET_BYTES: usize = blaze_util::java_stack::JAVA_THREAD_STACK_BYTES;

fn err(msg: String) -> starlark::Error {
    starlark::Error::new_other(anyhow::anyhow!("{msg}"))
}

const HEX: &[u8; 16] = b"0123456789abcdef";

// -------------------------------------------------------------------------------------------
// Encoder

struct Encoder<'v, 'a, 'e, 'x> {
    out: String,
    /// The thread: `Starlark.getattr` of a struct field may fail and reads it.
    eval: &'x mut Evaluator<'v, 'a, 'e>,
    /// `Encoder.semantics`, for `Encodable.objectForEncoding(semantics)`.
    semantics: std::sync::Arc<crate::semantics::StarlarkSemantics>,
    /// The stack at `encode`'s entry (see [`JSON_STACK_BUDGET_BYTES`]).
    stack: blaze_util::java_stack::JavaStack,
}

/// Java `Json.Encodable`: a value that `json.encode` encodes as another value (its
/// `objectForEncoding`), such as a `File`. A Starlark value of another crate implements it and
/// provides [`JsonEncodableRef`] from `StarlarkValue::provide`.
// Java: net/starlark/java/lib/json/Json.java:69 Json.Encodable
pub trait JsonEncodable<'v> {
    /// `objectForEncoding(semantics)`: the value to encode in this one's place (one of the
    /// values `json.encode` encodes: `None`, a bool, string, int or float, a dict, an iterable,
    /// a struct), allocated on `heap`.
    fn object_for_encoding(
        &self,
        heap: Heap<'v>,
        semantics: &crate::semantics::StarlarkSemantics,
    ) -> Value<'v>;
}

/// What a [`JsonEncodable`] value provides (`StarlarkValue::provide`).
#[derive(Clone, Copy, ProvidesStaticType)]
pub struct JsonEncodableRef<'v>(pub &'v dyn JsonEncodable<'v>);

/// Java's StackOverflowError in the encoder or decoder; never wrapped with context.
struct TooDeep;

enum EncErr {
    Msg(String),
    TooDeep,
}

impl From<TooDeep> for EncErr {
    fn from(_: TooDeep) -> Self {
        EncErr::TooDeep
    }
}

impl<'v> Encoder<'v, '_, '_, '_> {
    // Java: Json.java:142 Encoder.encode
    fn encode(&mut self, x: Value<'v>) -> Result<(), EncErr> {
        // catch (StackOverflowError unused) in Json.encode
        if self.stack.overflows() {
            return Err(TooDeep.into());
        }
        self.encode_inner(x)
    }

    fn encode_inner(&mut self, x: Value<'v>) -> Result<(), EncErr> {
        // if (x instanceof Encodable) x = ((Encodable) x).objectForEncoding(semantics);
        let x = match x.request_value::<JsonEncodableRef<'v>>() {
            Some(e) => e.0.object_for_encoding(self.eval.heap(), &self.semantics),
            None => x,
        };
        if x.is_none() {
            self.out.push_str("null");
            return Ok(());
        }
        if let Some(s) = x.unpack_str() {
            append_quoted(&mut self.out, s);
            return Ok(());
        }
        if let Some(b) = x.unpack_bool() {
            self.out.push_str(if b { "true" } else { "false" });
            return Ok(());
        }
        match x.get_type() {
            "int" => {
                self.out.push_str(&x.to_str());
                return Ok(());
            }
            "float" => {
                let r = x.to_repr();
                let f: f64 = r.parse().unwrap_or(f64::NAN);
                if !f.is_finite() {
                    return Err(EncErr::Msg(format!("cannot encode non-finite float {r}")));
                }
                // Always contains a decimal point or exponent.
                self.out.push_str(&r);
                return Ok(());
            }
            _ => {}
        }

        // e.g. dict (must have string keys)
        // A key-tracking dict (`ctx.var`) records every key: Java Json.Encoder.encode of a Map: `keySet()`.
        starlark::values::dict::dict_record_all_keys_accessed(x);
        // Java `x instanceof Map`: a dict, or a native value Java implements as a `Map` (Bazel's
        // `existing_rule` views; starlark-rust patch 0069), whose `m.get(key)` are its entries.
        let map_entries: Option<Vec<(Value<'v>, Value<'v>)>> = match DictRef::from_value(x) {
            Some(d) => Some(d.iter().collect()),
            None => match starlark::values::dict::java_map_entries(x, self.eval.heap()) {
                Some(entries) => {
                    Some(entries.map_err(|e| EncErr::Msg(crate::error::bare_message(&e)))?)
                }
                None => None,
            },
        };
        if let Some(entries) = map_entries {
            let mut keyed: Vec<(&str, Value<'v>)> = Vec::with_capacity(entries.len());
            for (k, _) in &entries {
                if k.unpack_str().is_none() {
                    return Err(EncErr::Msg(format!(
                        "{} has {} key, want string",
                        x.get_type(),
                        k.get_type()
                    )));
                }
            }
            for (k, v) in &entries {
                keyed.push((k.unpack_str().unwrap(), *v));
            }
            // Sort keys for determinism (Java: Arrays.sort on Strings, UTF-16 order).
            keyed.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
            self.out.push('{');
            for (i, (k, v)) in keyed.iter().enumerate() {
                if i > 0 {
                    self.out.push(',');
                }
                append_quoted(&mut self.out, k);
                self.out.push(':');
                match self.encode(*v) {
                    Ok(()) => {}
                    Err(EncErr::Msg(m)) => {
                        return Err(EncErr::Msg(format!(
                            "in {} key {}: {}",
                            x.get_type(),
                            quote(k),
                            m
                        )));
                    }
                    Err(e) => return Err(e),
                }
            }
            self.out.push('}');
            return Ok(());
        }

        // e.g. tuple, list, set, range (Java tests StarlarkIterable before Structure)
        if let Ok(it) = x.iterate(self.eval.heap()) {
            let elems: Vec<Value<'v>> = it.collect();
            self.out.push('[');
            for (i, elem) in elems.into_iter().enumerate() {
                if i > 0 {
                    self.out.push(',');
                }
                match self.encode(elem) {
                    Ok(()) => {}
                    Err(EncErr::Msg(m)) => {
                        return Err(EncErr::Msg(format!(
                            "at {} index {}: {}",
                            x.get_type(),
                            i,
                            m
                        )));
                    }
                    Err(e) => return Err(e),
                }
            }
            self.out.push(']');
            return Ok(());
        }

        // e.g. struct
        if let Some(m) = x.request_value::<StructureMarker>() {
            let mut fields = x.dir_attr();
            fields.sort();
            self.out.push('{');
            let mut first = true;
            for field in fields {
                // Starlark.getattr(Mutability.IMMUTABLE, semantics, x, field, null): may fail
                // (the field's own error, or no such field).
                let read = match x.get_attr_fallible(&field, self.eval) {
                    Ok(Some(v)) => Ok(v),
                    Ok(None) => x.get_attr_error(&field, self.eval.heap()),
                    Err(e) => Err(e),
                };
                let v = match read {
                    Ok(v) => v,
                    Err(e) => {
                        return Err(EncErr::Msg(format!(
                            "in {} field .{}: {}",
                            x.get_type(),
                            field,
                            crate::error::bare_message(&e)
                        )));
                    }
                };
                // Only struct_fields of NativeInfo are emitted, not methods.
                if m.native_info && v.get_type() == "builtin_function_or_method" {
                    continue;
                }
                if !first {
                    self.out.push(',');
                }
                first = false;
                append_quoted(&mut self.out, &field);
                self.out.push(':');
                match self.encode(v) {
                    Ok(()) => {}
                    Err(EncErr::Msg(msg)) => {
                        return Err(EncErr::Msg(format!(
                            "in {} field .{}: {}",
                            x.get_type(),
                            field,
                            msg
                        )));
                    }
                    Err(e) => return Err(e),
                }
            }
            self.out.push('}');
            return Ok(());
        }

        Err(EncErr::Msg(format!(
            "cannot encode {} as JSON",
            json_type_name(x)
        )))
    }
}

/// Java `Starlark.type` for the "cannot encode" message (builtins are
/// `builtin_function_or_method` since starlark-rust patch 0009).
fn json_type_name(x: Value) -> String {
    x.get_type().to_owned()
}

// Java: Json.java:271 Encoder.appendQuoted
fn append_quoted(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        let cp = c as u32;
        if cp < 0x20 {
            match c {
                '\u{8}' => out.push_str("\\b"),
                '\u{c}' => out.push_str("\\f"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                _ => {
                    out.push_str("\\u00");
                    out.push(HEX[((cp >> 4) & 0xf) as usize] as char);
                    out.push(HEX[(cp & 0xf) as usize] as char);
                }
            }
            continue;
        }
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
}

/// Java: Json.encode
pub fn json_encode<'v>(x: Value<'v>, eval: &mut Evaluator<'v, '_, '_>) -> starlark::Result<String> {
    let semantics = match crate::thread::ThreadContext::get(eval) {
        Ok(ctx) => ctx.semantics.clone(),
        Err(_) => std::sync::Arc::new(crate::semantics::StarlarkSemantics::default()),
    };
    let mut enc = Encoder {
        out: String::new(),
        eval,
        semantics,
        stack: blaze_util::java_stack::JavaStack::enter(JSON_STACK_BUDGET_BYTES),
    };
    match enc.encode(x) {
        Ok(()) => Ok(enc.out),
        Err(EncErr::Msg(m)) => Err(err(m)),
        Err(EncErr::TooDeep) => Err(err("nesting depth limit exceeded".to_owned())),
    }
}

// -------------------------------------------------------------------------------------------
// Decoder

struct Decoder<'v> {
    s: Vec<char>,
    i: usize,
    heap: Heap<'v>,
    /// The stack at `decode`'s entry (see [`JSON_STACK_BUDGET_BYTES`]).
    stack: blaze_util::java_stack::JavaStack,
    /// Java `Decoder.utf8ByteStrings`.
    utf8_byte_strings: bool,
}

fn isdigit(c: char) -> bool {
    c.is_ascii_digit()
}

// Java: Json.java quoteChar
fn quote_char(c: char) -> String {
    quote(&c.to_string())
}

impl<'v> Decoder<'v> {
    // Java: Json.java:382 Decoder.decode
    fn decode(&mut self) -> starlark::Result<Value<'v>> {
        match self.parse() {
            Ok(x) => {
                if self.skip_space() {
                    return Err(err(format!(
                        "at offset {}, unexpected character {} after value",
                        self.i,
                        quote_char(self.s[self.i])
                    )));
                }
                Ok(x)
            }
            Err(DecErr::TooDeep) => Err(err("nesting depth limit exceeded".to_owned())),
            Err(DecErr::Msg(m)) => Err(err(format!("at offset {}, {}", self.i, m))),
        }
    }

    // Java: Json.java:398 Decoder.parse
    fn parse(&mut self) -> Result<Value<'v>, DecErr> {
        // catch (StackOverflowError unused) in Decoder.decode
        if self.stack.overflows() {
            return Err(DecErr::TooDeep);
        }
        self.parse_inner()
    }

    fn starts_with(&self, lit: &str) -> bool {
        let n = lit.chars().count();
        self.i + n <= self.s.len() && self.s[self.i..self.i + n].iter().copied().eq(lit.chars())
    }

    fn parse_inner(&mut self) -> Result<Value<'v>, DecErr> {
        let c = self.next()?;
        match c {
            '"' => return Ok(self.heap.alloc(self.parse_string()?)),
            'n' if self.starts_with("null") => {
                self.i += 4;
                return Ok(Value::new_none());
            }
            't' if self.starts_with("true") => {
                self.i += 4;
                return Ok(Value::new_bool(true));
            }
            'f' if self.starts_with("false") => {
                self.i += 5;
                return Ok(Value::new_bool(false));
            }
            '[' => {
                let mut list = Vec::new();
                self.i += 1; // '['
                let mut c = self.next()?;
                if c != ']' {
                    loop {
                        let elem = self.parse()?;
                        list.push(elem);
                        c = self.next()?;
                        if c != ',' {
                            if c != ']' {
                                return Err(DecErr::Msg(format!(
                                    "got {}, want ',' or ']'",
                                    quote_char(c)
                                )));
                            }
                            break;
                        }
                        self.i += 1; // ','
                    }
                }
                self.i += 1; // ']'
                return Ok(self.heap.alloc(AllocList(list)));
            }
            '{' => {
                let mut entries: Vec<(Value<'v>, Value<'v>)> = Vec::new();
                self.i += 1; // '{'
                let mut c = self.next()?;
                if c != '}' {
                    loop {
                        let key = self.parse()?;
                        if key.unpack_str().is_none() {
                            return Err(DecErr::Msg(format!(
                                "got {} for object key, want string",
                                key.get_type()
                            )));
                        }
                        c = self.next()?;
                        if c != ':' {
                            return Err(DecErr::Msg(format!(
                                "after object key, got {}, want ':' ",
                                quote_char(c)
                            )));
                        }
                        self.i += 1; // ':'
                        let value = self.parse()?;
                        // The last value for a repeated key wins, at its first position.
                        match entries
                            .iter_mut()
                            .find(|(k, _)| k.unpack_str() == key.unpack_str())
                        {
                            Some(e) => e.1 = value,
                            None => entries.push((key, value)),
                        }
                        c = self.next()?;
                        if c != ',' {
                            if c != '}' {
                                return Err(DecErr::Msg(format!(
                                    "in object, got {}, want ',' or '}}'",
                                    quote_char(c)
                                )));
                            }
                            break;
                        }
                        self.i += 1; // ','
                    }
                }
                self.i += 1; // '}'
                return Ok(self.heap.alloc(AllocDict(entries)));
            }
            c if isdigit(c) || c == '-' => return self.parse_number(),
            _ => {}
        }
        Err(DecErr::Msg(format!(
            "unexpected character {}",
            quote_char(c)
        )))
    }

    // Java: Json.java:507 Decoder.parseString
    fn parse_string(&mut self) -> Result<String, DecErr> {
        self.i += 1; // '"'
        let mut out = String::new();
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if c == '"' {
                self.i += 1;
                return Ok(out);
            }
            if c != '\\' {
                if (c as u32) <= 0x1f {
                    return Err(DecErr::Msg(format!(
                        "invalid character '\\x{:02x}' in string literal",
                        c as u32
                    )));
                }
                self.i += 1;
                out.push(c);
                continue;
            }
            self.i += 1; // '\\'
            if self.i == self.s.len() {
                return Err(DecErr::Msg("incomplete escape".to_owned()));
            }
            let c = self.s[self.i];
            self.i += 1;
            match c {
                '\\' | '/' | '"' => out.push(c),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    if self.i + 4 >= self.s.len() {
                        return Err(DecErr::Msg("incomplete \\uXXXX escape".to_owned()));
                    }
                    let mut units = vec![self.parse_unicode_escape()?];
                    // Further \uXXXX escapes, so that surrogate pairs decode correctly.
                    while self.i + 6 < self.s.len()
                        && self.s[self.i] == '\\'
                        && self.s[self.i + 1] == 'u'
                    {
                        self.i += 2;
                        units.push(self.parse_unicode_escape()?);
                    }
                    // Java: Json.java:560-575. The escaped UTF-16 is encoded (unpaired surrogates
                    // become U+FFFD, the encoders' REPLACE action) and appended as raw bytes:
                    // with the byte-strings flag, its UTF-8 one char per byte (`new String(bytes,
                    // ISO_8859_1)`); without, the code points (`new String(bytes, UTF_16)`).
                    for r in char::decode_utf16(units) {
                        let c = r.unwrap_or('\u{FFFD}');
                        if self.utf8_byte_strings {
                            let mut buf = [0u8; 4];
                            out.extend(c.encode_utf8(&mut buf).bytes().map(char::from));
                        } else {
                            // Java's string holds a code point above U+FFFF as two UTF-16 chars
                            // (a surrogate pair); Blaze's holds the code point. The decoded
                            // string is the same text; what counts its UTF-16 units (`len`,
                            // indices, slices, positions) fails loudly in this mode (starlark-rust
                            // patch 0088, ruling of 2026-12-03).
                            out.push(c);
                        }
                    }
                }
                _ => return Err(DecErr::Msg(format!("invalid escape '\\{c}'"))),
            }
        }
        Err(DecErr::Msg("unclosed string literal".to_owned()))
    }

    // Java: Json.java:581 Decoder.parseUnicodeEscape
    fn parse_unicode_escape(&mut self) -> Result<u16, DecErr> {
        let mut hex: u16 = 0;
        for j in 0..4 {
            let c = self.s[self.i + j];
            let nybble = match c {
                '0'..='9' => c as u16 - '0' as u16,
                'a'..='f' => 10 + c as u16 - 'a' as u16,
                'A'..='F' => 10 + c as u16 - 'A' as u16,
                _ => {
                    return Err(DecErr::Msg(format!(
                        "invalid hex char {} in \\uXXXX escape",
                        quote_char(c)
                    )));
                }
            };
            hex = (hex << 4) | nybble;
        }
        self.i += 4;
        Ok(hex)
    }

    // Java: Json.java:603 Decoder.parseNumber
    fn parse_number(&mut self) -> Result<Value<'v>, DecErr> {
        let mut isfloat = false;
        let mut j = self.i + 1;
        while j < self.s.len() {
            let c = self.s[j];
            if isdigit(c) {
            } else if matches!(c, '.' | 'e' | 'E' | '+' | '-') {
                isfloat = true;
            } else {
                break;
            }
            j += 1;
        }
        let num: String = self.s[self.i..j].iter().collect();
        let mut digits = self.i;
        if self.s[self.i] == '-' {
            digits += 1;
        }
        if digits == j
            || self.s[digits] == '.'
            || self.s[j - 1] == '.'
            || num.contains(".e")
            || (self.s[digits] == '0' && j - digits > 1 && isdigit(self.s[digits + 1]))
        {
            return Err(DecErr::Msg(format!("invalid number: {num}")));
        }
        self.i = j;
        if isfloat {
            // Java Double.parseDouble accepts what this scan admits, plus forms like "1e5".
            match num.parse::<f64>() {
                Ok(x) => Ok(self.heap.alloc(x)),
                Err(_) => Err(DecErr::Msg(format!("invalid number: {num}"))),
            }
        } else {
            match num.parse::<num_bigint::BigInt>() {
                Ok(x) => Ok(self.heap.alloc(x)),
                Err(_) => Err(DecErr::Msg(format!("invalid number: {num}"))),
            }
        }
    }

    // Java: Json.java skipSpace
    fn skip_space(&mut self) -> bool {
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if c != ' ' && c != '\t' && c != '\n' && c != '\r' {
                return true;
            }
            self.i += 1;
        }
        false
    }

    // Java: Json.java next
    fn next(&mut self) -> Result<char, DecErr> {
        if self.skip_space() {
            return Ok(self.s[self.i]);
        }
        Err(DecErr::Msg("unexpected end of file".to_owned()))
    }
}

enum DecErr {
    Msg(String),
    TooDeep,
}

/// Java: Json.decode (without `default`); `utf8_byte_strings` is the semantics flag
/// `INTERNAL_BAZEL_ONLY_UTF_8_BYTE_STRINGS` (Bazel's default: true).
// Java: net/starlark/java/lib/json/Json.java:346 Json.decode
pub fn json_decode<'v>(
    x: &str,
    utf8_byte_strings: bool,
    heap: Heap<'v>,
) -> starlark::Result<Value<'v>> {
    Decoder {
        s: x.chars().collect(),
        i: 0,
        heap,
        stack: blaze_util::java_stack::JavaStack::enter(JSON_STACK_BUDGET_BYTES),
        utf8_byte_strings,
    }
    .decode()
}

// -------------------------------------------------------------------------------------------
// Indenter

/// Java: Json.java:715 indent (Indenter). Invalid input may fail or produce garbage, as in Java.
pub fn json_indent(s: &str, prefix: &str, indent: &str) -> anyhow::Result<String> {
    let s: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    // Java throws StringIndexOutOfBoundsException -> "input is not valid JSON".
    let at = |i: usize| -> anyhow::Result<char> {
        s.get(i)
            .copied()
            .ok_or_else(|| anyhow::anyhow!("input is not valid JSON"))
    };
    let newline = |out: &mut String, depth: i64| {
        out.push('\n');
        out.push_str(prefix);
        for _ in 0..depth.max(0) {
            out.push_str(indent);
        }
    };
    let next = |i: &mut usize| -> anyhow::Result<char> {
        while *i < s.len() {
            let c = s[*i];
            if c != ' ' && c != '\t' && c != '\n' && c != '\r' {
                return Ok(c);
            }
            *i += 1;
        }
        Err(anyhow::anyhow!("unexpected end of file"))
    };
    let slice = |a: usize, b: usize| -> anyhow::Result<String> {
        if b > s.len() || a > b {
            anyhow::bail!("input is not valid JSON");
        }
        Ok(s[a..b].iter().collect())
    };
    let mut depth: i64 = 0;
    loop {
        let mut c = next(&mut i)?;
        let start = i;
        match c {
            '"' => {
                i += 1;
                c = at(i)?;
                while c != '"' {
                    if c == '\\' {
                        i += 1;
                        c = at(i)?;
                        if c == 'u' {
                            i += 4;
                        }
                    }
                    i += 1;
                    c = at(i)?;
                }
                i += 1; // '"'
                out.push_str(&slice(start, i)?);
            }
            'n' => {
                i += 4;
                out.push_str(&slice(start, i)?);
            }
            't' => {
                i += 4;
                out.push_str(&slice(start, i)?);
            }
            'f' => {
                i += 5;
                out.push_str(&slice(start, i)?);
            }
            ',' => {
                i += 1;
                out.push(',');
                newline(&mut out, depth);
            }
            '[' | '{' => {
                i += 1;
                out.push(c);
                let c2 = next(&mut i)?;
                if c2 == ']' || c2 == '}' {
                    i += 1;
                    out.push(c2);
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            ']' | '}' => {
                i += 1;
                depth -= 1;
                newline(&mut out, depth);
                out.push(c);
            }
            ':' => {
                i += 1;
                out.push_str(": ");
            }
            _ => {
                if !(isdigit(c) || c == '-') {
                    anyhow::bail!("unexpected character {}", quote_char(c));
                }
                while i < s.len() {
                    i += 1;
                    let c = at(i)?;
                    if !(isdigit(c) || matches!(c, '.' | 'e' | 'E' | '+' | '-')) {
                        break;
                    }
                }
                out.push_str(&slice(start, i)?);
            }
        }
        if depth <= 0 {
            break;
        }
    }
    Ok(out)
}

/// The `json` module value (Java: net/starlark/java/lib/json/Json.java `Json.INSTANCE`,
/// `@StarlarkBuiltin(name = "json")`, put in the BUILD, .bzl and cquery environments by
/// StarlarkGlobalsImpl.addCommonUtilToplevels): `type(json)` is "json", and its str/repr is
/// StarlarkValue's default, `<unknown object net.starlark.java.lib.json.Json>`.
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub struct Json;

starlark_simple_value!(Json);

impl fmt::Display for Json {
    // Java: net/starlark/java/eval/StarlarkValue.java repr (default):
    // "<unknown object " + getClass().getName() + ">".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<unknown object net.starlark.java.lib.json.Json>")
    }
}

#[starlark_value(type = "json")]
impl<'v> StarlarkValue<'v> for Json {
    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic = MethodsStatic::new("json", json_methods);
        Some(RES.methods())
    }

    // Java: Json does not override Object.toString (net/starlark/java/lib/json/Json.java:58).
    // Oracle: ~/.cache/blaze/work/debugger-fix/probe-pa/p1a.txt (x_json_module).
    fn provide(&'v self, demand: &mut starlark::values::Demand<'_, 'v>) {
        demand.provide_value(crate::java_object::JavaToStringLazy(Box::new(move || {
            blaze_util::java_class::object_to_string(
                "net.starlark.java.lib.json.Json",
                blaze_util::java_class::identity_hash_code(self),
            )
        })));
    }
}

#[starlark_module]
fn json_methods(builder: &mut MethodsBuilder) {
    /// Java: Json.encode
    fn encode<'v>(
        #[starlark(this)] _this: Value<'v>,
        #[starlark(require = pos)] x: Value<'v>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<String> {
        json_encode(x, eval)
    }

    /// Java: Json.decode
    fn decode<'v>(
        #[starlark(this)] _this: Value<'v>,
        #[starlark(require = pos)] x: &str,
        // Java @Param(name = "default", named = true): also positional.
        default: Option<Value<'v>>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let utf8_byte_strings = eval.utf8_byte_strings();
        match json_decode(x, utf8_byte_strings, eval.heap()) {
            Ok(v) => Ok(v),
            Err(e) => match default {
                Some(d) => Ok(d),
                None => Err(e),
            },
        }
    }

    /// Java: Json.indent
    fn indent<'v>(
        #[starlark(this)] _this: Value<'v>,
        #[starlark(require = pos)] s: &str,
        #[starlark(require = named, default = "")] prefix: &str,
        #[starlark(require = named, default = "\t")] indent: &str,
    ) -> anyhow::Result<String> {
        json_indent(s, prefix, indent)
    }

    /// Java: Json.encodeIndent
    fn encode_indent<'v>(
        #[starlark(this)] _this: Value<'v>,
        #[starlark(require = pos)] x: Value<'v>,
        #[starlark(require = named, default = "")] prefix: &str,
        #[starlark(require = named, default = "\t")] indent: &str,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<String> {
        let s = json_encode(x, eval)?;
        json_indent(&s, prefix, indent).map_err(|e| err(e.to_string()))
    }
}

/// Registers the `json` module value.
pub fn register_json(builder: &mut GlobalsBuilder) {
    builder.set("json", Json);
}

#[cfg(test)]
mod encode_order_tests {
    //! Review 2026-12-12 (the analysis thread's json findings): `Json.Encodable`, the fallible
    //! read of struct fields, and the order of `Encoder.encode`'s arms. The behaviour each test
    //! expects is the oracle's (`~/.cache/blaze/work/ea-8/probe-f1/out.txt`,
    //! `out-structure.txt`): a `File` encodes as `{"path","root","short_path"}`, an
    //! `OutputGroupInfo` (iterable and a structure) as the list of its group names, and an
    //! undeclared fragment of `ctx.fragments` fails with its own error.

    use std::fmt;

    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::environment::Module;
    use starlark::eval::Evaluator;
    use starlark::values::dict::AllocDict;
    use starlark::values::{Demand, Heap, NoSerialize, StarlarkValue, Value, starlark_value};

    use super::{JsonEncodable, JsonEncodableRef, json_encode};
    use crate::structs::StructureMarker;

    /// Like a `File`: encodes as a dict of its paths.
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    struct EncodableProbe;

    impl fmt::Display for EncodableProbe {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("<probe>")
        }
    }

    impl<'v> JsonEncodable<'v> for EncodableProbe {
        fn object_for_encoding(
            &self,
            heap: Heap<'v>,
            _semantics: &crate::semantics::StarlarkSemantics,
        ) -> Value<'v> {
            heap.alloc(AllocDict([
                ("short_path", "a.txt"),
                ("root", ""),
                ("path", "a.txt"),
            ]))
        }
    }

    #[starlark_value(type = "File")]
    impl<'v> StarlarkValue<'v> for EncodableProbe {
        fn provide(&'v self, demand: &mut Demand<'_, 'v>) {
            demand.provide_value(JsonEncodableRef(self));
        }
    }

    /// Like an `OutputGroupInfo`: a structure that is also iterable.
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    struct IterableStructure;

    impl fmt::Display for IterableStructure {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("<groups>")
        }
    }

    #[starlark_value(type = "OutputGroupInfo")]
    impl<'v> StarlarkValue<'v> for IterableStructure {
        fn iterate_collect(&self, heap: Heap<'v>) -> starlark::Result<Vec<Value<'v>>> {
            Ok(vec![
                heap.alloc("_hidden_top_level_INTERNAL_"),
                heap.alloc("g"),
            ])
        }

        fn dir_attr(&self) -> Vec<String> {
            vec!["g".to_owned()]
        }

        fn get_attr(&self, _attribute: &str, heap: Heap<'v>) -> Option<Value<'v>> {
            Some(heap.alloc(1))
        }

        fn provide(&'v self, demand: &mut Demand<'_, 'v>) {
            demand.provide_value(StructureMarker { native_info: false });
        }
    }

    /// Like `ctx.fragments`: a structure whose field read fails with the field's own error.
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    struct FailingStructure;

    impl fmt::Display for FailingStructure {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("<fragments>")
        }
    }

    #[starlark_value(type = "fragments")]
    impl<'v> StarlarkValue<'v> for FailingStructure {
        fn dir_attr(&self) -> Vec<String> {
            vec!["android".to_owned()]
        }

        fn get_attr_fallible(
            &self,
            attribute: starlark::collections::Hashed<&str>,
            _eval: &mut Evaluator<'v, '_, '_>,
        ) -> starlark::Result<Option<Value<'v>>> {
            Err(starlark::Error::new_other(anyhow::anyhow!(
                "probe has to declare '{}' as a required fragment in order to access it.",
                attribute.key()
            )))
        }

        fn provide(&'v self, demand: &mut Demand<'_, 'v>) {
            demand.provide_value(StructureMarker { native_info: false });
        }
    }

    fn encode(make: impl for<'v> Fn(Heap<'v>) -> Value<'v>) -> Result<String, String> {
        Module::with_temp_heap(|module| {
            let mut eval = Evaluator::new(&module);
            let x = make(module.heap());
            json_encode(x, &mut eval).map_err(|e| crate::error::bare_message(&e))
        })
    }

    // Java: Json.java:143: `x = ((Encodable) x).objectForEncoding(semantics)` first.
    #[test]
    fn an_encodable_value_encodes_as_its_object() {
        assert_eq!(
            encode(|heap| heap.alloc_simple(EncodableProbe)),
            Ok(r#"{"path":"a.txt","root":"","short_path":"a.txt"}"#.to_owned())
        );
    }

    // Java: Json.java:200 (StarlarkIterable) before :220 (Structure).
    #[test]
    fn an_iterable_structure_encodes_as_a_list() {
        assert_eq!(
            encode(|heap| heap.alloc_simple(IterableStructure)),
            Ok(r#"["_hidden_top_level_INTERNAL_","g"]"#.to_owned())
        );
    }

    // Java: Json.java:229 `Starlark.getattr(...)` may fail; the error is the field's.
    #[test]
    fn a_failing_field_read_is_an_error() {
        assert_eq!(
            encode(|heap| heap.alloc_simple(FailingStructure)),
            Err(
                "in fragments field .android: probe has to declare 'android' as a required \
                 fragment in order to access it."
                    .to_owned()
            )
        );
    }
}
