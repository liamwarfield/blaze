//! Tests of `blaze_protos::text_format` (port of protobuf-java 33.4 `TextFormat`).
//!
//! Two sources:
//! - Oracle goldens (`tests/data/text`, written by `scripts/record-text-goldens` from Bazel
//!   9.3.2): `--build_event_binary_file` and `--build_event_text_file` of one build, cquery
//!   `--output=proto` and `--output=textproto`, aquery `--output=textproto`. The printer must
//!   reproduce Bazel's text from Bazel's binary output byte for byte, the parser must read
//!   Bazel's text back to the same messages, and printing those again must give Bazel's bytes.
//! - Ported from `java/core/src/test/java/com/google/protobuf/TextFormatTest.java` (same
//!   release). Its tests of protobuf's own test protos (`proto2_unittest.TestAllTypes`,
//!   `TestMap`, `TestRecursiveMessage`, ...; edition-2023 and 2024 files that Blaze does not
//!   compile) run on [`DynamicMessage`]s of a descriptor set `protoc` made from them
//!   (`tests/data/test_protos`), with the `TestUtil` helpers they use ported onto
//!   [`DynamicMessage`]. Those of features no Bazel code reaches (extension registries, the
//!   parser's log, the parse info tree) are `#[ignore]`d as not applicable (root's ruling,
//!   2026-12-13, `docs/not-ported.md`); the two tests of the printer's private `MapEntryAdapter`
//!   are unit tests in `src/text_format/printer.rs`. PORT: a few string tests use
//!   `build.bazel.remote.execution.v2.OutputFile` (`string path = 1`) in place of
//!   `TestAllTypes.optional_string`; the unknown-field tests use
//!   `build.bazel.remote.execution.v2.Digest` (no fields 5, 8 or 15) in place of
//!   `TestEmptyMessage`.

use blaze_protos::JavaMessage;
use blaze_protos::analysis::CqueryResult;
use blaze_protos::build::bazel::remote::execution::v2::{Digest, OutputFile};
use blaze_protos::build_event_stream::BuildEvent;
use blaze_protos::descriptors::{
    Descriptor, DescriptorPool, FieldDescriptor, JavaType, build_from_descriptor_set, pool,
};
use blaze_protos::dynamic_message::{DynamicMessage, UnknownField, UnknownFieldSet, Value};
use blaze_protos::text_format::{
    self, InvalidEscapeSequenceException, ParseException, Parser, SingularOverwritePolicy,
    TypeRegistry, default_format_printer, escape_bytes, escape_double_quotes_and_backslashes,
    escape_text, get_parser, parse_int32, parse_int64, parse_uint32, parse_uint64, printer,
    unescape_bytes, unescape_text,
};
use prost::Message as _;
use std::sync::OnceLock;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/text");

fn read(name: &str) -> Vec<u8> {
    std::fs::read(format!("{DATA}/{name}")).unwrap()
}

fn read_text(name: &str) -> String {
    String::from_utf8(read(name)).expect("TextFormat output is ASCII")
}

// ---------------------------------------------------------------------------------------------
// Oracle goldens.

/// `writeDelimitedTo` records.
fn delimited<M: JavaMessage>(mut data: &[u8]) -> Vec<M> {
    let mut out = Vec::new();
    while let Some(m) = blaze_protos::java::parse_delimited_from::<M>(&mut data).unwrap() {
        out.push(m);
    }
    out
}

/// `--build_event_text_file` of the same build as `--build_event_binary_file`: each event is
/// `TextFormatFileTransport.serializeEvent` of it.
#[test]
fn oracle_bep_text_file_is_printer_output_of_binary_file() {
    let events: Vec<BuildEvent> = delimited(&read("bep.pb"));
    let mut text = String::new();
    for event in &events {
        text.push_str("event {\n");
        text.push_str(&printer().print_to_string(event));
        text.push_str("}\n\n");
    }
    assert_eq!(text, read_text("bep.txt"));
}

/// Each event of the text file parses back to the event of the binary file.
#[test]
fn oracle_bep_text_file_parses_back() {
    let events: Vec<BuildEvent> = delimited(&read("bep.pb"));
    let text = read_text("bep.txt");
    let blocks: Vec<&str> = text
        .strip_suffix("}\n\n")
        .unwrap()
        .split("}\n\nevent {\n")
        .collect();
    assert_eq!(blocks.len(), events.len());
    for (i, (block, event)) in blocks.iter().zip(&events).enumerate() {
        let block = if i == 0 {
            block.strip_prefix("event {\n").unwrap()
        } else {
            block
        };
        let parsed: BuildEvent = text_format::parse(block).unwrap();
        assert!(
            DynamicMessage::from_message(&parsed).java_equals(&DynamicMessage::from_message(event)),
            "event {i}"
        );
    }
}

/// cquery `--output=textproto` is `TextFormat.printer().print` of each message
/// `--output=proto` writes (a `CqueryResult` holding one result or configuration).
#[test]
fn oracle_cquery_textproto_is_printer_output_of_proto() {
    let data = read("cquery.pb");
    // The binary output is the concatenation of single-field CqueryResults: one message.
    let merged = CqueryResult::decode(data.as_slice()).unwrap();
    let mut text = String::new();
    for result in &merged.results {
        let one = CqueryResult {
            results: vec![result.clone()],
            ..Default::default()
        };
        printer().print(&one, &mut text);
    }
    for configuration in &merged.configurations {
        let one = CqueryResult {
            configurations: vec![configuration.clone()],
            ..Default::default()
        };
        printer().print(&one, &mut text);
    }
    assert_eq!(text, read_text("cquery.txt"));

    // And the whole text parses back to the merged message.
    let parsed: CqueryResult = text_format::parse(&read_text("cquery.txt")).unwrap();
    assert!(
        DynamicMessage::from_message(&parsed).java_equals(&DynamicMessage::from_message(&merged))
    );
}

/// aquery `--output=textproto` prints `<field> {\n` + `message.toString()` + `}\n` for each
/// message of the `ActionGraphContainer`; parsing each and printing it again gives the same
/// bytes.
#[test]
fn oracle_aquery_textproto_reprints_identically() {
    let text = read_text("aquery.txt");
    let container = pool()
        .find_message_type_by_name("analysis.ActionGraphContainer")
        .unwrap();
    let mut records: Vec<(String, String)> = Vec::new();
    for line in text.split_inclusive('\n') {
        match line.strip_suffix(" {\n") {
            Some(label)
                if container.find_field_by_name(label).is_some()
                    && records.last().is_none_or(|(_, b)| b.ends_with("}\n")) =>
            {
                records.push((label.to_string(), String::new()))
            }
            _ => records.last_mut().unwrap().1.push_str(line),
        }
    }
    assert!(!records.is_empty());
    let mut out = String::new();
    for (label, body) in &records {
        let field = container.find_field_by_name(label).unwrap();
        let mut m = DynamicMessage::new(field.get_message_type());
        get_parser()
            .merge_dynamic(body.strip_suffix("}\n").unwrap(), &mut m)
            .unwrap();
        out.push_str(&format!(
            "{label} {{\n{}}}\n",
            default_format_printer().print_dynamic_to_string(&m)
        ));
    }
    assert_eq!(out, text);
}

// ---------------------------------------------------------------------------------------------
// Ported from TextFormatTest.java.

fn make_unknown_field_set() -> UnknownFieldSet {
    let mut inner = UnknownFieldSet::default();
    inner.fields.insert(
        12,
        UnknownField {
            varint: vec![6],
            ..Default::default()
        },
    );
    let mut group = UnknownFieldSet::default();
    group.fields.insert(
        10,
        UnknownField {
            varint: vec![5],
            ..Default::default()
        },
    );
    let mut set = UnknownFieldSet::default();
    set.fields.insert(
        5,
        UnknownField {
            varint: vec![1],
            fixed32: vec![2],
            fixed64: vec![3],
            length_delimited: vec![b"4".to_vec(), inner.to_byte_array()],
            group: vec![group],
        },
    );
    set.fields.insert(
        8,
        UnknownField {
            varint: vec![1, 2, 3],
            ..Default::default()
        },
    );
    set.fields.insert(
        15,
        UnknownField {
            varint: vec![0xABCDEF1234567890u64 as i64],
            fixed32: vec![0xABCD1234u32 as i32],
            fixed64: vec![0xABCDEF1234567890u64 as i64],
            ..Default::default()
        },
    );
    set
}

#[test]
fn test_print_unknown_fields() {
    // Test printing of unknown fields in a message.
    let descriptor = pool().find_message_type_by_name(Digest::FULL_NAME).unwrap();
    let message =
        DynamicMessage::parse_from(descriptor, &make_unknown_field_set().to_byte_array()).unwrap();

    assert_eq!(
        printer().print_dynamic_to_string(&message),
        "5: 1\n\
         5: 0x00000002\n\
         5: 0x0000000000000003\n\
         5: \"4\"\n\
         5: {\n\
         \x20 12: 6\n\
         }\n\
         5 {\n\
         \x20 10: 5\n\
         }\n\
         8: 1\n\
         8: 2\n\
         8: 3\n\
         15: 12379813812177893520\n\
         15: 0xabcd1234\n\
         15: 0xabcdef1234567890\n"
    );
}

#[test]
fn test_short_debug_string_unknown() {
    assert_eq!(
        printer()
            .emitting_single_line(true)
            .print_unknown_fields_to_string(&make_unknown_field_set()),
        "5: 1 5: 0x00000002 5: 0x0000000000000003 5: \"4\" 5: { 12: 6 } 5 { 10: 5 } 8: 1 8: 2 \
         8: 3 15: 12379813812177893520 15: 0xabcd1234 15: 0xabcdef1234567890"
    );
}

#[test]
fn test_print_to_unicode_string_unknown() {
    let mut set = UnknownFieldSet::default();
    set.fields.insert(
        1,
        UnknownField {
            length_delimited: vec![vec![0xe3, 0x81, 0x82]],
            ..Default::default()
        },
    );
    assert_eq!(
        printer()
            .escaping_non_ascii(false)
            .print_unknown_fields_to_string(&set),
        "1: \"\\343\\201\\202\"\n"
    );
}

#[test]
fn test_character_not_in_unicode_block() {
    let actual = unescape_bytes("\\U000358da").unwrap();
    assert_eq!(actual.len(), 4);
}

#[test]
fn test_escape_question_mark() {
    assert_eq!(unescape_text("?").unwrap(), "?");
    assert_eq!(unescape_text("\\?").unwrap(), "?");
}

const ESCAPE_TEST_STRING: &str =
    "\"A string with ' characters \n and \r newlines and \t tabs and \u{1} slashes \\";
const ESCAPE_TEST_STRING_ESCAPED: &str =
    "\\\"A string with \\' characters \\n and \\r newlines and \\t tabs and \\001 slashes \\\\";

fn message(input: &str) -> String {
    match unescape_text(input) {
        Err(InvalidEscapeSequenceException(m)) => m,
        Ok(v) => panic!("Should have thrown an exception; got {v:?}"),
    }
}

#[test]
fn test_escape() {
    // Escape sequences.
    assert_eq!(
        escape_bytes(b"\0\x01\x07\x08\x0c\n\r\t\x0b\\'\"\x7f"),
        "\\000\\001\\a\\b\\f\\n\\r\\t\\v\\\\\\'\\\"\\177"
    );
    assert_eq!(
        escape_text("\0\u{1}\u{7}\u{8}\u{c}\n\r\t\u{b}\\'\"\u{7f}"),
        "\\000\\001\\a\\b\\f\\n\\r\\t\\v\\\\\\'\\\"\\177"
    );
    assert_eq!(
        unescape_bytes("\\000\\001\\a\\b\\f\\n\\r\\t\\v\\\\\\'\\\"").unwrap(),
        b"\0\x01\x07\x08\x0c\n\r\t\x0b\\'\"".to_vec()
    );
    assert_eq!(
        unescape_text("\\000\\001\\a\\b\\f\\n\\r\\t\\v\\\\\\'\\\"").unwrap(),
        "\0\u{1}\u{7}\u{8}\u{c}\n\r\t\u{b}\\'\""
    );
    assert_eq!(escape_text(ESCAPE_TEST_STRING), ESCAPE_TEST_STRING_ESCAPED);
    assert_eq!(
        unescape_text(ESCAPE_TEST_STRING_ESCAPED).unwrap(),
        ESCAPE_TEST_STRING
    );

    // Invariant
    assert_eq!(escape_bytes(b"hello"), "hello");
    assert_eq!(escape_text("hello"), "hello");
    assert_eq!(unescape_bytes("hello").unwrap(), b"hello".to_vec());
    assert_eq!(unescape_text("hello").unwrap(), "hello");

    // Unicode handling.
    assert_eq!(escape_text("\u{1234}"), "\\341\\210\\264");
    assert_eq!(escape_bytes(&[0xe1, 0x88, 0xb4]), "\\341\\210\\264");
    assert_eq!(unescape_text("\\341\\210\\264").unwrap(), "\u{1234}");
    assert_eq!(
        unescape_bytes("\\341\\210\\264").unwrap(),
        vec![0xe1, 0x88, 0xb4]
    );
    assert_eq!(unescape_text("\\xe1\\x88\\xb4").unwrap(), "\u{1234}");
    assert_eq!(
        unescape_bytes("\\xe1\\x88\\xb4").unwrap(),
        vec![0xe1, 0x88, 0xb4]
    );
    assert_eq!(unescape_text("\\u1234").unwrap(), "\u{1234}");
    assert_eq!(unescape_bytes("\\u1234").unwrap(), vec![0xe1, 0x88, 0xb4]);
    assert_eq!(
        unescape_bytes("\\U00001234").unwrap(),
        vec![0xe1, 0x88, 0xb4]
    );
    assert_eq!(unescape_text("\\xf0\\x90\\x90\\xb7").unwrap(), "\u{10437}");
    assert_eq!(
        unescape_bytes("\\U00010437").unwrap(),
        vec![0xf0, 0x90, 0x90, 0xb7]
    );

    // Handling of strings with unescaped Unicode characters > 255.
    let zh = "\u{9999}\u{6e2f}\u{4e0a}\u{6d77}\u{23f80}\u{8c50}\u{9280}\u{884c}";
    assert_eq!(unescape_bytes(zh).unwrap(), zh.as_bytes().to_vec());

    // Errors.
    assert!(unescape_text("\\x").is_err());
    assert!(unescape_text("\\z").is_err());
    assert!(unescape_text("\\").is_err());
    assert_eq!(
        message("\\u"),
        "Invalid escape sequence: '\\u' with too few hex chars"
    );
    assert_eq!(
        message("\\ud800"),
        "Invalid escape sequence: '\\u' refers to a surrogate"
    );
    assert_eq!(
        message("\\ud800\\u1234"),
        "Invalid escape sequence: '\\u' refers to a surrogate"
    );
    assert_eq!(
        message("\\udc00"),
        "Invalid escape sequence: '\\u' refers to a surrogate"
    );
    assert_eq!(
        message("\\ud801\\udc37"),
        "Invalid escape sequence: '\\u' refers to a surrogate"
    );
    assert_eq!(
        message("\\U1234"),
        "Invalid escape sequence: '\\U' with too few hex chars"
    );
    assert_eq!(
        message("\\U1234no more hex"),
        "Invalid escape sequence: '\\U' with too few hex chars"
    );
    assert_eq!(
        message("\\U00110000"),
        "Invalid escape sequence: '\\U00110000' is not a valid code point value"
    );
    assert_eq!(
        message("\\U0000d801\\U00000dc37"),
        "Invalid escape sequence: '\\U0000d801' refers to a surrogate code unit"
    );

    // escapeDoubleQuotesAndBackslashes (TextFormat.printToUnicodeString's escaping).
    assert_eq!(
        escape_double_quotes_and_backslashes("a\\b\"c"),
        "a\\\\b\\\"c"
    );
}

#[test]
fn test_parse_integer() {
    assert_eq!(parse_int32("0").unwrap(), 0);
    assert_eq!(parse_int32("1").unwrap(), 1);
    assert_eq!(parse_int32("-1").unwrap(), -1);
    assert_eq!(parse_int32("12345").unwrap(), 12345);
    assert_eq!(parse_int32("-12345").unwrap(), -12345);
    assert_eq!(parse_int32("2147483647").unwrap(), 2147483647);
    assert_eq!(parse_int32("-2147483648").unwrap(), -2147483648);

    assert_eq!(parse_uint32("0").unwrap(), 0);
    assert_eq!(parse_uint32("1").unwrap(), 1);
    assert_eq!(parse_uint32("12345").unwrap(), 12345);
    assert_eq!(parse_uint32("2147483647").unwrap(), 2147483647);
    assert_eq!(parse_uint32("2147483648").unwrap(), 2147483648u32 as i32);
    assert_eq!(parse_uint32("4294967295").unwrap(), 4294967295u32 as i32);

    assert_eq!(parse_int64("0").unwrap(), 0);
    assert_eq!(parse_int64("1").unwrap(), 1);
    assert_eq!(parse_int64("-1").unwrap(), -1);
    assert_eq!(parse_int64("12345").unwrap(), 12345);
    assert_eq!(parse_int64("-12345").unwrap(), -12345);
    assert_eq!(parse_int64("2147483647").unwrap(), 2147483647);
    assert_eq!(parse_int64("-2147483648").unwrap(), -2147483648);
    assert_eq!(parse_int64("4294967295").unwrap(), 4294967295);
    assert_eq!(parse_int64("4294967296").unwrap(), 4294967296);
    assert_eq!(
        parse_int64("9223372036854775807").unwrap(),
        9223372036854775807
    );
    assert_eq!(
        parse_int64("-9223372036854775808").unwrap(),
        -9223372036854775808
    );

    assert_eq!(parse_uint64("0").unwrap(), 0);
    assert_eq!(parse_uint64("1").unwrap(), 1);
    assert_eq!(parse_uint64("12345").unwrap(), 12345);
    assert_eq!(parse_uint64("2147483647").unwrap(), 2147483647);
    assert_eq!(parse_uint64("4294967295").unwrap(), 4294967295);
    assert_eq!(parse_uint64("4294967296").unwrap(), 4294967296);
    assert_eq!(
        parse_uint64("9223372036854775807").unwrap(),
        9223372036854775807
    );
    assert_eq!(
        parse_uint64("9223372036854775808").unwrap(),
        -9223372036854775808
    );
    assert_eq!(parse_uint64("18446744073709551615").unwrap(), -1);

    // Hex
    assert_eq!(parse_int32("0x1234abcd").unwrap(), 0x1234abcd);
    assert_eq!(parse_int32("-0x1234abcd").unwrap(), -0x1234abcd);
    assert_eq!(parse_uint64("0xffffffffffffffff").unwrap(), -1);
    assert_eq!(
        parse_int64("0x7fffffffffffffff").unwrap(),
        0x7fffffffffffffff
    );

    // Octal
    assert_eq!(parse_int32("01234567").unwrap(), 0o1234567);

    // Out-of-range
    assert!(parse_int32("2147483648").is_err());
    assert!(parse_int32("-2147483649").is_err());
    assert!(parse_uint32("4294967296").is_err());
    assert!(parse_uint32("-1").is_err());
    assert!(parse_int64("9223372036854775808").is_err());
    assert!(parse_int64("-9223372036854775809").is_err());
    assert!(parse_uint64("18446744073709551616").is_err());
    assert!(parse_uint64("-1").is_err());

    // Not a number.
    assert!(parse_int32("abcd").is_err());
}

#[test]
fn test_parse_string() {
    let zh = "\u{9999}\u{6e2f}\u{4e0a}\u{6d77}\u{23f80}\u{8c50}\u{9280}\u{884c}";
    let mut builder = OutputFile::default();
    text_format::merge(&format!("path: \"{zh}\""), &mut builder).unwrap();
    assert_eq!(builder.path, zh);
}

#[test]
fn test_parse_long_string() {
    let long_text = "123456789012345678901234567890123456789012345678901234567890".repeat(20);
    let mut builder = OutputFile::default();
    text_format::merge(&format!("path: \"{long_text}\""), &mut builder).unwrap();
    assert_eq!(builder.path, long_text);
}

#[test]
fn test_parse_adjacent_string_literals() {
    let mut builder = OutputFile::default();
    text_format::merge("path: \"foo\" 'corge' \"grault\"", &mut builder).unwrap();
    assert_eq!(builder.path, "foocorgegrault");
}

#[test]
fn test_print_message() {
    let java_text = printer().print_dynamic_to_string(&get_all_set());

    assert_eq!(java_text, ALL_FIELDS_SET_TEXT);
}

#[test]
fn test_print_message_builder() {
    // `TestUtil.getAllSetBuilder()`: a DynamicMessage is its own builder.
    let java_text = printer().print_dynamic_to_string(&get_all_set());

    assert_eq!(java_text, ALL_FIELDS_SET_TEXT);
}

#[test]
fn test_print_extensions() {
    let java_text = printer().print_dynamic_to_string(&get_all_extensions_set());

    assert_eq!(java_text, ALL_EXTENSIONS_SET_TEXT);
}

// ---------------------------------------------------------------------------------------------
// Protobuf's own test schemas.
//
// `tests/data/test_protos/test_protos.desc` (see its README) holds protobuf 33.4's
// `unittest.proto`, `unittest_delimited.proto`, `map_test.proto` and their imports, built by
// `protoc` 33.4. Java's generated classes (`TestAllTypes`, `TestDelimited`, `TestMap`, ...) are
// [`DynamicMessage`]s of those types here: `newBuilder()` is [`new_builder`], `setX(v)` is
// `set_field`, `putX(k, v)` adds a map entry, `getX()` reads the field.

/// The pool of the test schemas, built once per test binary.
fn test_pool() -> &'static DescriptorPool {
    static POOL: OnceLock<&'static DescriptorPool> = OnceLock::new();
    *POOL.get_or_init(|| {
        build_from_descriptor_set(include_bytes!("data/test_protos/test_protos.desc"))
    })
}

/// `<Type>.newBuilder()` of the test type with this full name.
fn new_builder(full_name: &str) -> DynamicMessage {
    DynamicMessage::new(
        test_pool()
            .find_message_type_by_name(full_name)
            .unwrap_or_else(|| panic!("no test type {full_name}")),
    )
}

/// `<Type>.getDescriptor().findFieldByName(name)`.
fn test_field(full_name: &str, name: &str) -> &'static FieldDescriptor {
    test_pool()
        .find_message_type_by_name(full_name)
        .unwrap_or_else(|| panic!("no test type {full_name}"))
        .find_field_by_name(name)
        .unwrap_or_else(|| panic!("no field {name} in {full_name}"))
}

/// The field `name` of `message`'s type.
fn field_of(message: &DynamicMessage, name: &str) -> &'static FieldDescriptor {
    let descriptor = message.get_descriptor_for_type();
    descriptor
        .find_field_by_name(name)
        .unwrap_or_else(|| panic!("no field {name} in {}", descriptor.full_name))
}

/// The extension with this full name of `message`'s type (Java: the generated extension
/// identifier of `UnittestDelimited`).
fn extension_of(message: &DynamicMessage, full_name: &str) -> &'static FieldDescriptor {
    let descriptor = message.get_descriptor_for_type();
    descriptor
        .extensions
        .iter()
        .find(|x| x.full_name == full_name)
        .unwrap_or_else(|| panic!("no extension {full_name} of {}", descriptor.full_name))
}

/// `builder.setX(value)` for the field `name`.
fn set(mut message: DynamicMessage, name: &str, value: Value) -> DynamicMessage {
    let field = field_of(&message, name);
    message.set_field(field, value);
    message
}

/// `builder.setExtension(extension, value)`.
fn set_extension(mut message: DynamicMessage, full_name: &str, value: Value) -> DynamicMessage {
    let extension = extension_of(&message, full_name);
    message.set_field(extension, value);
    message
}

/// `builder.putX(key, value)` for the map field `name`.
///
/// PORT: the entry is appended; the keys each test puts are distinct, so this is the map
/// Java's builder holds.
fn put(mut message: DynamicMessage, name: &str, key: Value, value: Value) -> DynamicMessage {
    let field = field_of(&message, name);
    let entry = set(
        set(DynamicMessage::new(field.get_message_type()), "key", key),
        "value",
        value,
    );
    message.add_repeated_field(field, Value::Message(entry));
    message
}

/// `getXMap().get(key)` of the map field `name`: the value of the last entry with this key
/// (parsing a generated map field keeps the last); `None` if no entry has the key or that entry
/// has no value.
fn map_get(message: &DynamicMessage, name: &str, key: &Value) -> Option<Value> {
    let entry = message
        .get_by_name(name)
        .iter()
        .rev()
        .find_map(|entry| match entry {
            Value::Message(entry) if entry.get_by_name("key").first() == Some(key) => Some(entry),
            _ => None,
        })?;
    entry.get_by_name("value").first().cloned()
}

/// The singular message field `name` of `message` (`None` when unset).
fn get_message<'a>(message: &'a DynamicMessage, name: &str) -> Option<&'a DynamicMessage> {
    match message.get_by_name(name).first() {
        Some(Value::Message(m)) => Some(m),
        _ => None,
    }
}

/// `Type.newBuilder().setA(a).build()` of a test type with an `int32 a` field.
fn with_a(full_name: &str, a: i32) -> Value {
    Value::Message(set(new_builder(full_name), "a", Value::Int(a)))
}

/// `builder.addX(value)` for the repeated field `name`.
fn add(mut message: DynamicMessage, name: &str, value: Value) -> DynamicMessage {
    let field = field_of(&message, name);
    message.add_repeated_field(field, value);
    message
}

/// The two texts of JDK 25's `Double.parseDouble` and `Float.parseFloat` that JDK 21 wrote
/// differently, as `Couldn't parse number: ...` shows them: a second point in a hexadecimal
/// significand (`multiple points`; JDK 21: `For input string: ...`) and an input of more than
/// 1000 characters (shortened around `" ... "`; JDK 21 printed all of it). Expected texts: the
/// oracle's JDK (`java.runtime.version=25.0.2+10-LTS`) for the same strings, recorded with
/// `scripts/jdk-float-probe/run` on 2026-12-13 (`d 0x1.2.3p1`, `f 0x1.2.3p1`, `dlong 1000 1  x`,
/// `flong 1100 1  x`).
#[test]
fn test_parse_errors_floating_point_messages_of_jdk_25() {
    assert_parse_error(
        "1:18: Couldn't parse number: multiple points",
        "optional_double: 0x1.2.3p1",
    );
    assert_parse_error(
        "1:17: Couldn't parse number: multiple points",
        "optional_float: 0x1.2.3p1",
    );
    let long = format!("{}x", "1".repeat(1000));
    assert_parse_error(
        &format!(
            "1:18: Couldn't parse number: For input string: \"{} ... {}\"",
            &long[..497],
            &long[long.len() - 498..]
        ),
        &format!("optional_double: {long}"),
    );
    let long = format!("{}x", "1".repeat(1100));
    assert_parse_error(
        &format!(
            "1:17: Couldn't parse number: For input string: \"{} ... {}\"",
            &long[..497],
            &long[long.len() - 498..]
        ),
        &format!("optional_float: {long}"),
    );
}

/// `optional_double` and `optional_float` of hexadecimal literals at the edges of rounding,
/// overflow and underflow. Expected bits: the oracle's JDK (`java.runtime.version=25.0.2+10-LTS`),
/// `Double.doubleToRawLongBits(Double.parseDouble(s))` and `Float.floatToRawIntBits(Float.parseFloat(s))`
/// recorded with `scripts/jdk-float-probe/run` (inputs: the `ok` rows of its 2026-12-13 run).
#[test]
fn test_parse_hexadecimal_floating_point_edges() {
    for (input, bits) in [
        ("0x0p99999999999", 0x0u64),
        ("-0x0p99999999999", 0x8000000000000000u64),
        ("0x1p2147483648", 0x7ff0000000000000u64),
        ("0x1p-2147483649", 0x0u64),
        ("-0x1p99999999999", 0xfff0000000000000u64),
        ("0x1p1023", 0x7fe0000000000000u64),
        ("0x1p1024", 0x7ff0000000000000u64),
        ("0x1.fffffffffffff8p1023", 0x7ff0000000000000u64),
        ("0x1p-1074", 0x1u64),
        ("0x1p-1075", 0x0u64),
        ("0x1.8p-1074", 0x2u64),
    ] {
        let message = parse_test(
            &format!("optional_double: {input}"),
            "proto2_unittest.TestAllTypes",
        )
        .unwrap();
        match message.get_by_name("optional_double") {
            [Value::Double(v)] => assert_eq!(v.to_bits(), bits, "{input}"),
            other => panic!("{input}: {other:?}"),
        }
    }
    for (input, bits) in [
        ("0x1p127", 0x7f000000u32),
        ("0x1.ffffffp127", 0x7f800000u32),
        ("0x1p-149", 0x1u32),
        ("0x1p-150", 0x0u32),
        ("0x1.000001p-150", 0x1u32),
        ("0x1.fffffep127", 0x7f7fffffu32),
    ] {
        let message = parse_test(
            &format!("optional_float: {input}"),
            "proto2_unittest.TestAllTypes",
        )
        .unwrap();
        match message.get_by_name("optional_float") {
            [Value::Float(v)] => assert_eq!(v.to_bits(), bits, "{input}"),
            other => panic!("{input}: {other:?}"),
        }
    }
}

/// `getXMap().size()` of the map field `name`: the number of distinct keys (a generated map
/// field holds one entry per key).
fn map_size(message: &DynamicMessage, name: &str) -> usize {
    let mut keys: Vec<&Value> = Vec::new();
    for entry in message.get_by_name(name) {
        if let Value::Message(entry) = entry
            && let Some(key) = entry.get_by_name("key").first()
            && !keys.contains(&key)
        {
            keys.push(key);
        }
    }
    keys.len()
}

/// `assertParseError(error, text)`: both `TextFormat.merge` and `TextFormat.parse` fail with
/// `error`.
///
/// PORT: Java passes `TestUtil.getFullExtensionRegistry()`; the inputs that use it are in
/// `test_parse_errors_extension_of_another_type`.
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TextFormatTest.java:850 TextFormatTest.assertParseError
fn assert_parse_error(error: &str, text: &str) {
    // Test merge().
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    match merge_test(text, &mut builder) {
        Ok(()) => panic!("Expected parse exception."),
        Err(e) => assert_eq!(e.get_message(), error),
    }

    // Test parse().
    match parse_test(text, "proto2_unittest.TestAllTypes") {
        Ok(_) => panic!("Expected parse exception."),
        Err(e) => assert_eq!(e.get_message(), error),
    }
}

/// `Value` of a Java `String` (its UTF-8 bytes).
fn string(s: &str) -> Value {
    Value::String(s.as_bytes().to_vec())
}

/// `TestUtil.TEST_REQUIRED_UNINITIALIZED`: `TestRequired.newBuilder().setA(1).buildPartial()`.
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TestUtil.java:509 TestUtil.TEST_REQUIRED_UNINITIALIZED
fn test_required_uninitialized() -> DynamicMessage {
    set(
        new_builder("proto2_unittest.TestRequired"),
        "a",
        Value::Int(1),
    )
}

/// `TestUtil.TEST_REQUIRED_INITIALIZED`: `TestRequired.newBuilder().setA(1).setB(2).setC(3)`.
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TestUtil.java:511 TestUtil.TEST_REQUIRED_INITIALIZED
fn test_required_initialized() -> DynamicMessage {
    set(
        set(test_required_uninitialized(), "b", Value::Int(2)),
        "c",
        Value::Int(3),
    )
}

/// `builder.isInitialized()`.
fn is_initialized(message: &DynamicMessage) -> bool {
    message.find_missing_fields().is_empty()
}

/// `builder.build()`: the `UninitializedMessageException` message when a required field is
/// missing, as [`text_format::parse`] raises it.
fn build(message: DynamicMessage) -> Result<DynamicMessage, String> {
    let missing = message.find_missing_fields();
    if missing.is_empty() {
        Ok(message)
    } else {
        Err(format!(
            "Message missing required fields: {}",
            missing.join(", ")
        ))
    }
}

// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TextFormatTest.java:69 TextFormatTest.EXOTIC_TEXT
const EXOTIC_TEXT: &str = concat!(
    "",
    "repeated_int32: -1\n",
    "repeated_int32: -2147483648\n",
    "repeated_int64: -1,\n",
    "repeated_int64: -9223372036854775808\n",
    "repeated_uint32: 4294967295\n",
    "repeated_uint32: 2147483648\n",
    "repeated_uint64: 18446744073709551615\n",
    "repeated_uint64: 9223372036854775808\n",
    "repeated_double: 123.0\n",
    "repeated_double: 123.5\n",
    "repeated_double: 0.125\n",
    "repeated_double: .125\n",
    "repeated_double: -.125\n",
    "repeated_double: .0\n",
    "repeated_double: 1.23E17\n",
    "repeated_double: 1.23E+17\n",
    "repeated_double: -1.23e-17\n",
    "repeated_double: .23e+17\n",
    "repeated_double: -.23E17\n",
    "repeated_double: 1.235E22\n",
    "repeated_double: 1.235E-18\n",
    "repeated_double: 123.456789\n",
    "repeated_double: Infinity\n",
    "repeated_double: -Infinity\n",
    "repeated_double: NaN\n",
    "repeated_string: \"\\000\\001\\a\\b\\f\\n\\r\\t\\v\\\\\\'\\\"",
    "\\341\\210\\264\"\n",
    "repeated_bytes: \"\\000\\001\\a\\b\\f\\n\\r\\t\\v\\\\\\'\\\"\\376\"\n",
);

/// `CANONICAL_EXOTIC_TEXT`.
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TextFormatTest.java:100 TextFormatTest.CANONICAL_EXOTIC_TEXT
fn canonical_exotic_text() -> String {
    EXOTIC_TEXT
        .replace(": .", ": 0.")
        .replace(": -.", ": -0.") // short-form double
        .replace("23e", "23E")
        .replace("E+", "E")
        .replace("0.23E17", "2.3E16")
        .replace(',', "")
}

// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TextFormatTest.java:109 TextFormatTest.MESSAGE_SET_TEXT
const MESSAGE_SET_TEXT: &str = concat!(
    "",
    "[proto2_unittest.TestMessageSetExtension1] {\n",
    "  i: 123\n",
    "}\n",
    "[proto2_unittest.TestMessageSetExtension2] {\n",
    "  str: \"foo\"\n",
    "}\n",
);

/// `TypeRegistry.newBuilder().add(<Type>.getDescriptor()).build()` of a test type.
fn type_registry_of(full_name: &str) -> TypeRegistry {
    TypeRegistry::new_builder()
        .add_descriptor(
            test_pool()
                .find_message_type_by_name(full_name)
                .unwrap_or_else(|| panic!("no test type {full_name}")),
        )
        .build()
}

/// `TestAllTypes.newBuilder().setOptionalInt32(12345).build().toByteString()`.
fn optional_int32_12345_bytes() -> Vec<u8> {
    set(
        new_builder("proto2_unittest.TestAllTypes"),
        "optional_int32",
        Value::Int(12345),
    )
    .to_byte_array()
}

/// `createDescriptorForAny(fields)`: the type `Any` of a proto3 file `any.proto` of package
/// `google.protobuf` with these fields, built with no dependencies.
///
/// PORT: Java builds the file with `FileDescriptor.buildFrom`; here it is a descriptor set of
/// that one file given to [`build_from_descriptor_set`].
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TextFormatTest.java:608 TextFormatTest.createDescriptorForAny
fn create_descriptor_for_any(
    fields: Vec<prost_types::FieldDescriptorProto>,
) -> &'static Descriptor {
    let set = prost_types::FileDescriptorSet {
        file: vec![prost_types::FileDescriptorProto {
            name: Some("any.proto".to_string()),
            package: Some("google.protobuf".to_string()),
            syntax: Some("proto3".to_string()),
            message_type: vec![prost_types::DescriptorProto {
                name: Some("Any".to_string()),
                field: fields,
                ..Default::default()
            }],
            ..Default::default()
        }],
    };
    build_from_descriptor_set(&set.encode_to_vec())
        .find_message_type_by_name("google.protobuf.Any")
        .unwrap()
}

/// `FieldDescriptorProto.newBuilder().setName(name).setNumber(number)
/// .setLabel(LABEL_OPTIONAL).setType(type).build()`.
fn optional_field_proto(
    name: &str,
    number: i32,
    type_: prost_types::field_descriptor_proto::Type,
) -> prost_types::FieldDescriptorProto {
    prost_types::FieldDescriptorProto {
        name: Some(name.to_string()),
        number: Some(number),
        label: Some(prost_types::field_descriptor_proto::Label::Optional as i32),
        r#type: Some(type_ as i32),
        ..Default::default()
    }
}

/// `DynamicMessage.newBuilder(descriptor).setField(descriptor.findFieldByNumber(n), v)...`.
fn dynamic_with(descriptor: &'static Descriptor, values: Vec<(i32, Value)>) -> DynamicMessage {
    let mut message = DynamicMessage::new(descriptor);
    for (number, value) in values {
        let field = descriptor.find_field_by_number(number).unwrap();
        message.set_field(field, value);
    }
    message
}

/// `assertPrintFieldValue(expect, value, fieldName)`.
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TextFormatTest.java:1326 TextFormatTest.assertPrintFieldValue
fn assert_print_field_value(expect: &str, value: Value, field_name: &str) {
    let mut sb = String::new();
    printer().print_field_value_to(
        test_field("proto2_unittest.TestAllTypes", field_name),
        &value,
        &mut sb,
    );
    assert_eq!(sb, expect);
}

/// `assertPrintFieldThrowsClassCastException(value, fieldName)`: Java's `ClassCastException` is
/// a panic whose message starts with its name.
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TextFormatTest.java:1350 TextFormatTest.assertPrintFieldThrowsClassCastException
fn assert_print_field_throws_class_cast_exception(value: Value, field_name: &str) {
    let field_descriptor = test_field("proto2_unittest.TestAllTypes", field_name);
    let result = std::panic::catch_unwind(|| {
        let mut string_builder = String::new();
        printer().print_field_value_to(field_descriptor, &value, &mut string_builder);
    });
    let payload = result.expect_err("expected ClassCastException");
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("");
    assert!(message.starts_with("ClassCastException"), "{message}");
}

// ---------------------------------------------------------------------------------------------
// TestUtil (protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TestUtil.java) on
// DynamicMessages. `set_all_fields`, `assert_all_fields_set` and `set_all_extensions` and the
// two texts were generated line by line from the Java by
// ~/.cache/blaze/work/sweep-2/gen/testutil_gen.py (each Java statement is one call below).

/// The field `name` of `message`'s type, or, for a name with a dot, the extension with that
/// full name (Java: the generated accessor or extension identifier).
fn fd(message: &DynamicMessage, name: &str) -> &'static FieldDescriptor {
    if name.contains('.') {
        extension_of(message, name)
    } else {
        field_of(message, name)
    }
}

/// A Java numeric literal `x` given to the setter of `name`: Java widens it to the field's type.
fn num(message: &DynamicMessage, name: &str, x: i64) -> Value {
    match fd(message, name).get_java_type() {
        JavaType::Int => Value::Int(x as i32),
        JavaType::Long => Value::Long(x),
        JavaType::Float => Value::Float(x as f32),
        JavaType::Double => Value::Double(x as f64),
        t => panic!("{name} is a {t:?} field"),
    }
}

/// `<Type>.newBuilder().set<Inner>(x).build()` for the message field `name` (`x` widened to
/// the inner field's type, see [`num`]).
fn sub(message: &DynamicMessage, name: &str, inner: &str, x: i64) -> Value {
    let builder = DynamicMessage::new(fd(message, name).get_message_type());
    let v = num(&builder, inner, x);
    Value::Message(set(builder, inner, v))
}

/// The constant `value` of the enum type of the field `name`.
fn en(message: &DynamicMessage, name: &str, value: &str) -> Value {
    let field = fd(message, name);
    Value::Enum(
        field
            .get_enum_type()
            .find_value_by_name(value)
            .unwrap_or_else(|| panic!("no {value} in the enum of {name}"))
            .number,
    )
}

/// `TestUtil.toBytes(str)`: `ByteString.copyFromUtf8(str)`.
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TestUtil.java:515 TestUtil.toBytes
fn to_bytes(s: &str) -> Value {
    Value::Bytes(s.as_bytes().to_vec())
}

/// `message.set<Name>(v)` / `message.setExtension(<name>, v)`.
fn set_by(message: &mut DynamicMessage, name: &str, v: Value) {
    let field = fd(message, name);
    message.set_field(field, v);
}

/// `message.add<Name>(v)` / `message.addExtension(<name>, v)`.
fn add_by(message: &mut DynamicMessage, name: &str, v: Value) {
    let field = fd(message, name);
    message.add_repeated_field(field, v);
}

/// `Assert.assertTrue(message.has<Name>())` (`want` true) or `assertFalse` (`want` false).
fn assert_has(message: &DynamicMessage, name: &str, want: bool) {
    assert_eq!(message.has_field(fd(message, name)), want, "has {name}");
}

/// `Assert.assertTrue(message.get<Name>().has<Inner>())`.
fn assert_sub_has(message: &DynamicMessage, name: &str, inner: &str) {
    let sub = get_message(message, name).unwrap_or_else(|| panic!("{name} unset"));
    assert!(sub.has_field(field_of(sub, inner)), "{name}.has {inner}");
}

/// `Assert.assertEquals(count, message.get<Name>Count())`.
fn assert_count(message: &DynamicMessage, name: &str, count: usize) {
    assert_eq!(
        message.get_values(fd(message, name)).len(),
        count,
        "{name} count"
    );
}

/// `Assert.assertEquals(want, message.get<Name>(index))` (index 0 for a singular field).
fn assert_value(message: &DynamicMessage, name: &str, index: usize, want: Value) {
    assert_eq!(
        message.get_values(fd(message, name)).get(index),
        Some(&want),
        "{name}[{index}]"
    );
}

/// `Assert.assertEquals(want, message.get<Name>(index).get<Inner>())` (`want` widened to the
/// inner field's type, see [`num`]).
fn assert_sub_value(message: &DynamicMessage, name: &str, index: usize, inner: &str, want: i64) {
    match message.get_values(fd(message, name)).get(index) {
        Some(Value::Message(sub)) => assert_eq!(
            sub.get_by_name(inner),
            [num(sub, inner, want)],
            "{name}[{index}].{inner}"
        ),
        other => panic!("{name}[{index}]: {other:?}"),
    }
}

/// `Assert.assertEquals(<Case>, message.get<Oneof>Case())`: the set member of the oneof `oneof`
/// is the field `member`.
fn assert_oneof_case(message: &DynamicMessage, oneof: &str, member: &str) {
    let descriptor = message.get_descriptor_for_type();
    let index = descriptor
        .oneofs
        .iter()
        .find(|o| o.name == oneof)
        .unwrap_or_else(|| panic!("no oneof {oneof}"))
        .index;
    assert_eq!(
        message
            .get_oneof_field_descriptor(index)
            .map(|f| f.name.as_str()),
        Some(member)
    );
}

/// `TestUtil.getAllSet()` (and `getAllSetBuilder()`: a builder prints as its message).
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TestUtil.java:530 TestUtil.getAllSet
fn get_all_set() -> DynamicMessage {
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    set_all_fields(&mut builder);
    builder
}

/// `TestUtil.getAllExtensionsSet()`.
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TestUtil.java:550 TestUtil.getAllExtensionsSet
fn get_all_extensions_set() -> DynamicMessage {
    let mut builder = new_builder("proto2_unittest.TestAllExtensions");
    set_all_extensions(&mut builder);
    builder
}

/// `TestUtil.setOneof(builder)`.
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TestUtil.java:2853 TestUtil.setOneof
fn set_oneof(m: &mut DynamicMessage) {
    let v = sub(m, "foo_lazy_message", "moo_int", 100);
    set_by(m, "foo_lazy_message", v);
    set_by(m, "bar_string", string("101"));
    let v = num(m, "baz_int", 102);
    set_by(m, "baz_int", v);
    set_by(m, "baz_string", string("103"));
}

/// `TestUtil.assertOneofSet(message)`.
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TestUtil.java:2860 TestUtil.assertOneofSet
fn assert_oneof_set(m: &DynamicMessage) {
    assert_has(m, "foo_lazy_message", true);
    assert_sub_has(m, "foo_lazy_message", "moo_int");

    assert_has(m, "bar_string", true);
    assert_has(m, "baz_int", true);
    assert_has(m, "baz_string", true);

    assert_sub_value(m, "foo_lazy_message", 0, "moo_int", 100);
    assert_value(m, "bar_string", 0, string("101"));
    assert_value(m, "baz_int", 0, Value::Int(102));
    assert_value(m, "baz_string", 0, string("103"));
}

// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TestUtil.java:575 TestUtil.setAllFields
fn set_all_fields(m: &mut DynamicMessage) {
    let v = num(m, "optional_int32", 101);
    set_by(m, "optional_int32", v);
    let v = num(m, "optional_int64", 102);
    set_by(m, "optional_int64", v);
    let v = num(m, "optional_uint32", 103);
    set_by(m, "optional_uint32", v);
    let v = num(m, "optional_uint64", 104);
    set_by(m, "optional_uint64", v);
    let v = num(m, "optional_sint32", 105);
    set_by(m, "optional_sint32", v);
    let v = num(m, "optional_sint64", 106);
    set_by(m, "optional_sint64", v);
    let v = num(m, "optional_fixed32", 107);
    set_by(m, "optional_fixed32", v);
    let v = num(m, "optional_fixed64", 108);
    set_by(m, "optional_fixed64", v);
    let v = num(m, "optional_sfixed32", 109);
    set_by(m, "optional_sfixed32", v);
    let v = num(m, "optional_sfixed64", 110);
    set_by(m, "optional_sfixed64", v);
    let v = num(m, "optional_float", 111);
    set_by(m, "optional_float", v);
    let v = num(m, "optional_double", 112);
    set_by(m, "optional_double", v);
    let v = Value::Boolean(true);
    set_by(m, "optional_bool", v);
    let v = string("115");
    set_by(m, "optional_string", v);
    let v = to_bytes("116");
    set_by(m, "optional_bytes", v);
    let v = sub(m, "optionalgroup", "a", 117);
    set_by(m, "optionalgroup", v);
    let v = sub(m, "optional_nested_message", "bb", 118);
    set_by(m, "optional_nested_message", v);
    let v = sub(m, "optional_foreign_message", "c", 119);
    set_by(m, "optional_foreign_message", v);
    let v = sub(m, "optional_import_message", "d", 120);
    set_by(m, "optional_import_message", v);
    let v = sub(m, "optional_public_import_message", "e", 126);
    set_by(m, "optional_public_import_message", v);
    let v = sub(m, "optional_lazy_message", "bb", 127);
    set_by(m, "optional_lazy_message", v);
    let v = sub(m, "optional_unverified_lazy_message", "bb", 128);
    set_by(m, "optional_unverified_lazy_message", v);
    let v = en(m, "optional_nested_enum", "BAZ");
    set_by(m, "optional_nested_enum", v);
    let v = en(m, "optional_foreign_enum", "FOREIGN_BAZ");
    set_by(m, "optional_foreign_enum", v);
    let v = en(m, "optional_import_enum", "IMPORT_BAZ");
    set_by(m, "optional_import_enum", v);
    let v = string("124");
    set_by(m, "optional_string_piece", v);
    let v = string("125");
    set_by(m, "optional_cord", v);
    let v = num(m, "repeated_int32", 201);
    add_by(m, "repeated_int32", v);
    let v = num(m, "repeated_int64", 202);
    add_by(m, "repeated_int64", v);
    let v = num(m, "repeated_uint32", 203);
    add_by(m, "repeated_uint32", v);
    let v = num(m, "repeated_uint64", 204);
    add_by(m, "repeated_uint64", v);
    let v = num(m, "repeated_sint32", 205);
    add_by(m, "repeated_sint32", v);
    let v = num(m, "repeated_sint64", 206);
    add_by(m, "repeated_sint64", v);
    let v = num(m, "repeated_fixed32", 207);
    add_by(m, "repeated_fixed32", v);
    let v = num(m, "repeated_fixed64", 208);
    add_by(m, "repeated_fixed64", v);
    let v = num(m, "repeated_sfixed32", 209);
    add_by(m, "repeated_sfixed32", v);
    let v = num(m, "repeated_sfixed64", 210);
    add_by(m, "repeated_sfixed64", v);
    let v = num(m, "repeated_float", 211);
    add_by(m, "repeated_float", v);
    let v = num(m, "repeated_double", 212);
    add_by(m, "repeated_double", v);
    let v = Value::Boolean(true);
    add_by(m, "repeated_bool", v);
    let v = string("215");
    add_by(m, "repeated_string", v);
    let v = to_bytes("216");
    add_by(m, "repeated_bytes", v);
    let v = sub(m, "repeatedgroup", "a", 217);
    add_by(m, "repeatedgroup", v);
    let v = sub(m, "repeated_nested_message", "bb", 218);
    add_by(m, "repeated_nested_message", v);
    let v = sub(m, "repeated_foreign_message", "c", 219);
    add_by(m, "repeated_foreign_message", v);
    let v = sub(m, "repeated_import_message", "d", 220);
    add_by(m, "repeated_import_message", v);
    let v = sub(m, "repeated_lazy_message", "bb", 227);
    add_by(m, "repeated_lazy_message", v);
    let v = en(m, "repeated_nested_enum", "BAR");
    add_by(m, "repeated_nested_enum", v);
    let v = en(m, "repeated_foreign_enum", "FOREIGN_BAR");
    add_by(m, "repeated_foreign_enum", v);
    let v = en(m, "repeated_import_enum", "IMPORT_BAR");
    add_by(m, "repeated_import_enum", v);
    let v = string("224");
    add_by(m, "repeated_string_piece", v);
    let v = string("225");
    add_by(m, "repeated_cord", v);
    let v = num(m, "repeated_int32", 301);
    add_by(m, "repeated_int32", v);
    let v = num(m, "repeated_int64", 302);
    add_by(m, "repeated_int64", v);
    let v = num(m, "repeated_uint32", 303);
    add_by(m, "repeated_uint32", v);
    let v = num(m, "repeated_uint64", 304);
    add_by(m, "repeated_uint64", v);
    let v = num(m, "repeated_sint32", 305);
    add_by(m, "repeated_sint32", v);
    let v = num(m, "repeated_sint64", 306);
    add_by(m, "repeated_sint64", v);
    let v = num(m, "repeated_fixed32", 307);
    add_by(m, "repeated_fixed32", v);
    let v = num(m, "repeated_fixed64", 308);
    add_by(m, "repeated_fixed64", v);
    let v = num(m, "repeated_sfixed32", 309);
    add_by(m, "repeated_sfixed32", v);
    let v = num(m, "repeated_sfixed64", 310);
    add_by(m, "repeated_sfixed64", v);
    let v = num(m, "repeated_float", 311);
    add_by(m, "repeated_float", v);
    let v = num(m, "repeated_double", 312);
    add_by(m, "repeated_double", v);
    let v = Value::Boolean(false);
    add_by(m, "repeated_bool", v);
    let v = string("315");
    add_by(m, "repeated_string", v);
    let v = to_bytes("316");
    add_by(m, "repeated_bytes", v);
    let v = sub(m, "repeatedgroup", "a", 317);
    add_by(m, "repeatedgroup", v);
    let v = sub(m, "repeated_nested_message", "bb", 318);
    add_by(m, "repeated_nested_message", v);
    let v = sub(m, "repeated_foreign_message", "c", 319);
    add_by(m, "repeated_foreign_message", v);
    let v = sub(m, "repeated_import_message", "d", 320);
    add_by(m, "repeated_import_message", v);
    let v = sub(m, "repeated_lazy_message", "bb", 327);
    add_by(m, "repeated_lazy_message", v);
    let v = en(m, "repeated_nested_enum", "BAZ");
    add_by(m, "repeated_nested_enum", v);
    let v = en(m, "repeated_foreign_enum", "FOREIGN_BAZ");
    add_by(m, "repeated_foreign_enum", v);
    let v = en(m, "repeated_import_enum", "IMPORT_BAZ");
    add_by(m, "repeated_import_enum", v);
    let v = string("324");
    add_by(m, "repeated_string_piece", v);
    let v = string("325");
    add_by(m, "repeated_cord", v);
    let v = num(m, "default_int32", 401);
    set_by(m, "default_int32", v);
    let v = num(m, "default_int64", 402);
    set_by(m, "default_int64", v);
    let v = num(m, "default_uint32", 403);
    set_by(m, "default_uint32", v);
    let v = num(m, "default_uint64", 404);
    set_by(m, "default_uint64", v);
    let v = num(m, "default_sint32", 405);
    set_by(m, "default_sint32", v);
    let v = num(m, "default_sint64", 406);
    set_by(m, "default_sint64", v);
    let v = num(m, "default_fixed32", 407);
    set_by(m, "default_fixed32", v);
    let v = num(m, "default_fixed64", 408);
    set_by(m, "default_fixed64", v);
    let v = num(m, "default_sfixed32", 409);
    set_by(m, "default_sfixed32", v);
    let v = num(m, "default_sfixed64", 410);
    set_by(m, "default_sfixed64", v);
    let v = num(m, "default_float", 411);
    set_by(m, "default_float", v);
    let v = num(m, "default_double", 412);
    set_by(m, "default_double", v);
    let v = Value::Boolean(false);
    set_by(m, "default_bool", v);
    let v = string("415");
    set_by(m, "default_string", v);
    let v = to_bytes("416");
    set_by(m, "default_bytes", v);
    let v = en(m, "default_nested_enum", "FOO");
    set_by(m, "default_nested_enum", v);
    let v = en(m, "default_foreign_enum", "FOREIGN_FOO");
    set_by(m, "default_foreign_enum", v);
    let v = en(m, "default_import_enum", "IMPORT_FOO");
    set_by(m, "default_import_enum", v);
    let v = string("424");
    set_by(m, "default_string_piece", v);
    let v = string("425");
    set_by(m, "default_cord", v);
    let v = num(m, "oneof_uint32", 601);
    set_by(m, "oneof_uint32", v);
    let v = sub(m, "oneof_nested_message", "bb", 602);
    set_by(m, "oneof_nested_message", v);
    let v = string("603");
    set_by(m, "oneof_string", v);
    let v = to_bytes("604");
    set_by(m, "oneof_bytes", v);
}

// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TestUtil.java:743 TestUtil.assertAllFieldsSet
fn assert_all_fields_set(m: &DynamicMessage) {
    assert_has(m, "optional_int32", true);
    assert_has(m, "optional_int64", true);
    assert_has(m, "optional_uint32", true);
    assert_has(m, "optional_uint64", true);
    assert_has(m, "optional_sint32", true);
    assert_has(m, "optional_sint64", true);
    assert_has(m, "optional_fixed32", true);
    assert_has(m, "optional_fixed64", true);
    assert_has(m, "optional_sfixed32", true);
    assert_has(m, "optional_sfixed64", true);
    assert_has(m, "optional_float", true);
    assert_has(m, "optional_double", true);
    assert_has(m, "optional_bool", true);
    assert_has(m, "optional_string", true);
    assert_has(m, "optional_bytes", true);
    assert_has(m, "optionalgroup", true);
    assert_has(m, "optional_nested_message", true);
    assert_has(m, "optional_foreign_message", true);
    assert_has(m, "optional_import_message", true);
    assert_sub_has(m, "optionalgroup", "a");
    assert_sub_has(m, "optional_nested_message", "bb");
    assert_sub_has(m, "optional_foreign_message", "c");
    assert_sub_has(m, "optional_import_message", "d");
    assert_has(m, "optional_nested_enum", true);
    assert_has(m, "optional_foreign_enum", true);
    assert_has(m, "optional_import_enum", true);
    assert_has(m, "optional_string_piece", true);
    assert_has(m, "optional_cord", true);
    let v = num(m, "optional_int32", 101);
    assert_value(m, "optional_int32", 0, v);
    let v = num(m, "optional_int64", 102);
    assert_value(m, "optional_int64", 0, v);
    let v = num(m, "optional_uint32", 103);
    assert_value(m, "optional_uint32", 0, v);
    let v = num(m, "optional_uint64", 104);
    assert_value(m, "optional_uint64", 0, v);
    let v = num(m, "optional_sint32", 105);
    assert_value(m, "optional_sint32", 0, v);
    let v = num(m, "optional_sint64", 106);
    assert_value(m, "optional_sint64", 0, v);
    let v = num(m, "optional_fixed32", 107);
    assert_value(m, "optional_fixed32", 0, v);
    let v = num(m, "optional_fixed64", 108);
    assert_value(m, "optional_fixed64", 0, v);
    let v = num(m, "optional_sfixed32", 109);
    assert_value(m, "optional_sfixed32", 0, v);
    let v = num(m, "optional_sfixed64", 110);
    assert_value(m, "optional_sfixed64", 0, v);
    let v = num(m, "optional_float", 111);
    assert_value(m, "optional_float", 0, v);
    let v = num(m, "optional_double", 112);
    assert_value(m, "optional_double", 0, v);
    let v = Value::Boolean(true);
    assert_value(m, "optional_bool", 0, v);
    let v = string("115");
    assert_value(m, "optional_string", 0, v);
    let v = to_bytes("116");
    assert_value(m, "optional_bytes", 0, v);
    assert_sub_value(m, "optionalgroup", 0, "a", 117);
    assert_sub_value(m, "optional_nested_message", 0, "bb", 118);
    assert_sub_value(m, "optional_foreign_message", 0, "c", 119);
    assert_sub_value(m, "optional_import_message", 0, "d", 120);
    assert_sub_value(m, "optional_public_import_message", 0, "e", 126);
    assert_sub_value(m, "optional_lazy_message", 0, "bb", 127);
    let v = en(m, "optional_nested_enum", "BAZ");
    assert_value(m, "optional_nested_enum", 0, v);
    let v = en(m, "optional_foreign_enum", "FOREIGN_BAZ");
    assert_value(m, "optional_foreign_enum", 0, v);
    let v = en(m, "optional_import_enum", "IMPORT_BAZ");
    assert_value(m, "optional_import_enum", 0, v);
    let v = string("124");
    assert_value(m, "optional_string_piece", 0, v);
    let v = string("125");
    assert_value(m, "optional_cord", 0, v);
    assert_count(m, "repeated_int32", 2);
    assert_count(m, "repeated_int64", 2);
    assert_count(m, "repeated_uint32", 2);
    assert_count(m, "repeated_uint64", 2);
    assert_count(m, "repeated_sint32", 2);
    assert_count(m, "repeated_sint64", 2);
    assert_count(m, "repeated_fixed32", 2);
    assert_count(m, "repeated_fixed64", 2);
    assert_count(m, "repeated_sfixed32", 2);
    assert_count(m, "repeated_sfixed64", 2);
    assert_count(m, "repeated_float", 2);
    assert_count(m, "repeated_double", 2);
    assert_count(m, "repeated_bool", 2);
    assert_count(m, "repeated_string", 2);
    assert_count(m, "repeated_bytes", 2);
    assert_count(m, "repeatedgroup", 2);
    assert_count(m, "repeated_nested_message", 2);
    assert_count(m, "repeated_foreign_message", 2);
    assert_count(m, "repeated_import_message", 2);
    assert_count(m, "repeated_lazy_message", 2);
    assert_count(m, "repeated_nested_enum", 2);
    assert_count(m, "repeated_foreign_enum", 2);
    assert_count(m, "repeated_import_enum", 2);
    assert_count(m, "repeated_string_piece", 2);
    assert_count(m, "repeated_cord", 2);
    let v = num(m, "repeated_int32", 201);
    assert_value(m, "repeated_int32", 0, v);
    let v = num(m, "repeated_int64", 202);
    assert_value(m, "repeated_int64", 0, v);
    let v = num(m, "repeated_uint32", 203);
    assert_value(m, "repeated_uint32", 0, v);
    let v = num(m, "repeated_uint64", 204);
    assert_value(m, "repeated_uint64", 0, v);
    let v = num(m, "repeated_sint32", 205);
    assert_value(m, "repeated_sint32", 0, v);
    let v = num(m, "repeated_sint64", 206);
    assert_value(m, "repeated_sint64", 0, v);
    let v = num(m, "repeated_fixed32", 207);
    assert_value(m, "repeated_fixed32", 0, v);
    let v = num(m, "repeated_fixed64", 208);
    assert_value(m, "repeated_fixed64", 0, v);
    let v = num(m, "repeated_sfixed32", 209);
    assert_value(m, "repeated_sfixed32", 0, v);
    let v = num(m, "repeated_sfixed64", 210);
    assert_value(m, "repeated_sfixed64", 0, v);
    let v = num(m, "repeated_float", 211);
    assert_value(m, "repeated_float", 0, v);
    let v = num(m, "repeated_double", 212);
    assert_value(m, "repeated_double", 0, v);
    let v = Value::Boolean(true);
    assert_value(m, "repeated_bool", 0, v);
    let v = string("215");
    assert_value(m, "repeated_string", 0, v);
    let v = to_bytes("216");
    assert_value(m, "repeated_bytes", 0, v);
    assert_sub_value(m, "repeatedgroup", 0, "a", 217);
    assert_sub_value(m, "repeated_nested_message", 0, "bb", 218);
    assert_sub_value(m, "repeated_foreign_message", 0, "c", 219);
    assert_sub_value(m, "repeated_import_message", 0, "d", 220);
    assert_sub_value(m, "repeated_lazy_message", 0, "bb", 227);
    let v = en(m, "repeated_nested_enum", "BAR");
    assert_value(m, "repeated_nested_enum", 0, v);
    let v = en(m, "repeated_foreign_enum", "FOREIGN_BAR");
    assert_value(m, "repeated_foreign_enum", 0, v);
    let v = en(m, "repeated_import_enum", "IMPORT_BAR");
    assert_value(m, "repeated_import_enum", 0, v);
    let v = string("224");
    assert_value(m, "repeated_string_piece", 0, v);
    let v = string("225");
    assert_value(m, "repeated_cord", 0, v);
    let v = num(m, "repeated_int32", 301);
    assert_value(m, "repeated_int32", 1, v);
    let v = num(m, "repeated_int64", 302);
    assert_value(m, "repeated_int64", 1, v);
    let v = num(m, "repeated_uint32", 303);
    assert_value(m, "repeated_uint32", 1, v);
    let v = num(m, "repeated_uint64", 304);
    assert_value(m, "repeated_uint64", 1, v);
    let v = num(m, "repeated_sint32", 305);
    assert_value(m, "repeated_sint32", 1, v);
    let v = num(m, "repeated_sint64", 306);
    assert_value(m, "repeated_sint64", 1, v);
    let v = num(m, "repeated_fixed32", 307);
    assert_value(m, "repeated_fixed32", 1, v);
    let v = num(m, "repeated_fixed64", 308);
    assert_value(m, "repeated_fixed64", 1, v);
    let v = num(m, "repeated_sfixed32", 309);
    assert_value(m, "repeated_sfixed32", 1, v);
    let v = num(m, "repeated_sfixed64", 310);
    assert_value(m, "repeated_sfixed64", 1, v);
    let v = num(m, "repeated_float", 311);
    assert_value(m, "repeated_float", 1, v);
    let v = num(m, "repeated_double", 312);
    assert_value(m, "repeated_double", 1, v);
    let v = Value::Boolean(false);
    assert_value(m, "repeated_bool", 1, v);
    let v = string("315");
    assert_value(m, "repeated_string", 1, v);
    let v = to_bytes("316");
    assert_value(m, "repeated_bytes", 1, v);
    assert_sub_value(m, "repeatedgroup", 1, "a", 317);
    assert_sub_value(m, "repeated_nested_message", 1, "bb", 318);
    assert_sub_value(m, "repeated_foreign_message", 1, "c", 319);
    assert_sub_value(m, "repeated_import_message", 1, "d", 320);
    assert_sub_value(m, "repeated_lazy_message", 1, "bb", 327);
    let v = en(m, "repeated_nested_enum", "BAZ");
    assert_value(m, "repeated_nested_enum", 1, v);
    let v = en(m, "repeated_foreign_enum", "FOREIGN_BAZ");
    assert_value(m, "repeated_foreign_enum", 1, v);
    let v = en(m, "repeated_import_enum", "IMPORT_BAZ");
    assert_value(m, "repeated_import_enum", 1, v);
    let v = string("324");
    assert_value(m, "repeated_string_piece", 1, v);
    let v = string("325");
    assert_value(m, "repeated_cord", 1, v);
    assert_has(m, "default_int32", true);
    assert_has(m, "default_int64", true);
    assert_has(m, "default_uint32", true);
    assert_has(m, "default_uint64", true);
    assert_has(m, "default_sint32", true);
    assert_has(m, "default_sint64", true);
    assert_has(m, "default_fixed32", true);
    assert_has(m, "default_fixed64", true);
    assert_has(m, "default_sfixed32", true);
    assert_has(m, "default_sfixed64", true);
    assert_has(m, "default_float", true);
    assert_has(m, "default_double", true);
    assert_has(m, "default_bool", true);
    assert_has(m, "default_string", true);
    assert_has(m, "default_bytes", true);
    assert_has(m, "default_nested_enum", true);
    assert_has(m, "default_foreign_enum", true);
    assert_has(m, "default_import_enum", true);
    assert_has(m, "default_string_piece", true);
    assert_has(m, "default_cord", true);
    let v = num(m, "default_int32", 401);
    assert_value(m, "default_int32", 0, v);
    let v = num(m, "default_int64", 402);
    assert_value(m, "default_int64", 0, v);
    let v = num(m, "default_uint32", 403);
    assert_value(m, "default_uint32", 0, v);
    let v = num(m, "default_uint64", 404);
    assert_value(m, "default_uint64", 0, v);
    let v = num(m, "default_sint32", 405);
    assert_value(m, "default_sint32", 0, v);
    let v = num(m, "default_sint64", 406);
    assert_value(m, "default_sint64", 0, v);
    let v = num(m, "default_fixed32", 407);
    assert_value(m, "default_fixed32", 0, v);
    let v = num(m, "default_fixed64", 408);
    assert_value(m, "default_fixed64", 0, v);
    let v = num(m, "default_sfixed32", 409);
    assert_value(m, "default_sfixed32", 0, v);
    let v = num(m, "default_sfixed64", 410);
    assert_value(m, "default_sfixed64", 0, v);
    let v = num(m, "default_float", 411);
    assert_value(m, "default_float", 0, v);
    let v = num(m, "default_double", 412);
    assert_value(m, "default_double", 0, v);
    let v = Value::Boolean(false);
    assert_value(m, "default_bool", 0, v);
    let v = string("415");
    assert_value(m, "default_string", 0, v);
    let v = to_bytes("416");
    assert_value(m, "default_bytes", 0, v);
    let v = en(m, "default_nested_enum", "FOO");
    assert_value(m, "default_nested_enum", 0, v);
    let v = en(m, "default_foreign_enum", "FOREIGN_FOO");
    assert_value(m, "default_foreign_enum", 0, v);
    let v = en(m, "default_import_enum", "IMPORT_FOO");
    assert_value(m, "default_import_enum", 0, v);
    let v = string("424");
    assert_value(m, "default_string_piece", 0, v);
    let v = string("425");
    assert_value(m, "default_cord", 0, v);
    assert_oneof_case(m, "oneof_field", "oneof_bytes");
    assert_has(m, "oneof_uint32", false);
    assert_has(m, "oneof_nested_message", false);
    assert_has(m, "oneof_string", false);
    assert_has(m, "oneof_bytes", true);
    let v = to_bytes("604");
    assert_value(m, "oneof_bytes", 0, v);
}

// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TestUtil.java:1468 TestUtil.setAllExtensions
fn set_all_extensions(m: &mut DynamicMessage) {
    let v = num(m, "proto2_unittest.optional_int32_extension", 101);
    set_by(m, "proto2_unittest.optional_int32_extension", v);
    let v = num(m, "proto2_unittest.optional_int64_extension", 102);
    set_by(m, "proto2_unittest.optional_int64_extension", v);
    let v = num(m, "proto2_unittest.optional_uint32_extension", 103);
    set_by(m, "proto2_unittest.optional_uint32_extension", v);
    let v = num(m, "proto2_unittest.optional_uint64_extension", 104);
    set_by(m, "proto2_unittest.optional_uint64_extension", v);
    let v = num(m, "proto2_unittest.optional_sint32_extension", 105);
    set_by(m, "proto2_unittest.optional_sint32_extension", v);
    let v = num(m, "proto2_unittest.optional_sint64_extension", 106);
    set_by(m, "proto2_unittest.optional_sint64_extension", v);
    let v = num(m, "proto2_unittest.optional_fixed32_extension", 107);
    set_by(m, "proto2_unittest.optional_fixed32_extension", v);
    let v = num(m, "proto2_unittest.optional_fixed64_extension", 108);
    set_by(m, "proto2_unittest.optional_fixed64_extension", v);
    let v = num(m, "proto2_unittest.optional_sfixed32_extension", 109);
    set_by(m, "proto2_unittest.optional_sfixed32_extension", v);
    let v = num(m, "proto2_unittest.optional_sfixed64_extension", 110);
    set_by(m, "proto2_unittest.optional_sfixed64_extension", v);
    let v = num(m, "proto2_unittest.optional_float_extension", 111);
    set_by(m, "proto2_unittest.optional_float_extension", v);
    let v = num(m, "proto2_unittest.optional_double_extension", 112);
    set_by(m, "proto2_unittest.optional_double_extension", v);
    let v = Value::Boolean(true);
    set_by(m, "proto2_unittest.optional_bool_extension", v);
    let v = string("115");
    set_by(m, "proto2_unittest.optional_string_extension", v);
    let v = to_bytes("116");
    set_by(m, "proto2_unittest.optional_bytes_extension", v);
    let v = sub(m, "proto2_unittest.optionalgroup_extension", "a", 117);
    set_by(m, "proto2_unittest.optionalgroup_extension", v);
    let v = sub(
        m,
        "proto2_unittest.optional_nested_message_extension",
        "bb",
        118,
    );
    set_by(m, "proto2_unittest.optional_nested_message_extension", v);
    let v = sub(
        m,
        "proto2_unittest.optional_foreign_message_extension",
        "c",
        119,
    );
    set_by(m, "proto2_unittest.optional_foreign_message_extension", v);
    let v = sub(
        m,
        "proto2_unittest.optional_import_message_extension",
        "d",
        120,
    );
    set_by(m, "proto2_unittest.optional_import_message_extension", v);
    let v = sub(
        m,
        "proto2_unittest.optional_public_import_message_extension",
        "e",
        126,
    );
    set_by(
        m,
        "proto2_unittest.optional_public_import_message_extension",
        v,
    );
    let v = sub(
        m,
        "proto2_unittest.optional_lazy_message_extension",
        "bb",
        127,
    );
    set_by(m, "proto2_unittest.optional_lazy_message_extension", v);
    let v = sub(
        m,
        "proto2_unittest.optional_unverified_lazy_message_extension",
        "bb",
        128,
    );
    set_by(
        m,
        "proto2_unittest.optional_unverified_lazy_message_extension",
        v,
    );
    let v = en(m, "proto2_unittest.optional_nested_enum_extension", "BAZ");
    set_by(m, "proto2_unittest.optional_nested_enum_extension", v);
    let v = en(
        m,
        "proto2_unittest.optional_foreign_enum_extension",
        "FOREIGN_BAZ",
    );
    set_by(m, "proto2_unittest.optional_foreign_enum_extension", v);
    let v = en(
        m,
        "proto2_unittest.optional_import_enum_extension",
        "IMPORT_BAZ",
    );
    set_by(m, "proto2_unittest.optional_import_enum_extension", v);
    let v = string("124");
    set_by(m, "proto2_unittest.optional_string_piece_extension", v);
    let v = string("125");
    set_by(m, "proto2_unittest.optional_cord_extension", v);
    let v = num(m, "proto2_unittest.repeated_int32_extension", 201);
    add_by(m, "proto2_unittest.repeated_int32_extension", v);
    let v = num(m, "proto2_unittest.repeated_int64_extension", 202);
    add_by(m, "proto2_unittest.repeated_int64_extension", v);
    let v = num(m, "proto2_unittest.repeated_uint32_extension", 203);
    add_by(m, "proto2_unittest.repeated_uint32_extension", v);
    let v = num(m, "proto2_unittest.repeated_uint64_extension", 204);
    add_by(m, "proto2_unittest.repeated_uint64_extension", v);
    let v = num(m, "proto2_unittest.repeated_sint32_extension", 205);
    add_by(m, "proto2_unittest.repeated_sint32_extension", v);
    let v = num(m, "proto2_unittest.repeated_sint64_extension", 206);
    add_by(m, "proto2_unittest.repeated_sint64_extension", v);
    let v = num(m, "proto2_unittest.repeated_fixed32_extension", 207);
    add_by(m, "proto2_unittest.repeated_fixed32_extension", v);
    let v = num(m, "proto2_unittest.repeated_fixed64_extension", 208);
    add_by(m, "proto2_unittest.repeated_fixed64_extension", v);
    let v = num(m, "proto2_unittest.repeated_sfixed32_extension", 209);
    add_by(m, "proto2_unittest.repeated_sfixed32_extension", v);
    let v = num(m, "proto2_unittest.repeated_sfixed64_extension", 210);
    add_by(m, "proto2_unittest.repeated_sfixed64_extension", v);
    let v = num(m, "proto2_unittest.repeated_float_extension", 211);
    add_by(m, "proto2_unittest.repeated_float_extension", v);
    let v = num(m, "proto2_unittest.repeated_double_extension", 212);
    add_by(m, "proto2_unittest.repeated_double_extension", v);
    let v = Value::Boolean(true);
    add_by(m, "proto2_unittest.repeated_bool_extension", v);
    let v = string("215");
    add_by(m, "proto2_unittest.repeated_string_extension", v);
    let v = to_bytes("216");
    add_by(m, "proto2_unittest.repeated_bytes_extension", v);
    let v = sub(m, "proto2_unittest.repeatedgroup_extension", "a", 217);
    add_by(m, "proto2_unittest.repeatedgroup_extension", v);
    let v = sub(
        m,
        "proto2_unittest.repeated_nested_message_extension",
        "bb",
        218,
    );
    add_by(m, "proto2_unittest.repeated_nested_message_extension", v);
    let v = sub(
        m,
        "proto2_unittest.repeated_foreign_message_extension",
        "c",
        219,
    );
    add_by(m, "proto2_unittest.repeated_foreign_message_extension", v);
    let v = sub(
        m,
        "proto2_unittest.repeated_import_message_extension",
        "d",
        220,
    );
    add_by(m, "proto2_unittest.repeated_import_message_extension", v);
    let v = sub(
        m,
        "proto2_unittest.repeated_lazy_message_extension",
        "bb",
        227,
    );
    add_by(m, "proto2_unittest.repeated_lazy_message_extension", v);
    let v = en(m, "proto2_unittest.repeated_nested_enum_extension", "BAR");
    add_by(m, "proto2_unittest.repeated_nested_enum_extension", v);
    let v = en(
        m,
        "proto2_unittest.repeated_foreign_enum_extension",
        "FOREIGN_BAR",
    );
    add_by(m, "proto2_unittest.repeated_foreign_enum_extension", v);
    let v = en(
        m,
        "proto2_unittest.repeated_import_enum_extension",
        "IMPORT_BAR",
    );
    add_by(m, "proto2_unittest.repeated_import_enum_extension", v);
    let v = string("224");
    add_by(m, "proto2_unittest.repeated_string_piece_extension", v);
    let v = string("225");
    add_by(m, "proto2_unittest.repeated_cord_extension", v);
    let v = num(m, "proto2_unittest.repeated_int32_extension", 301);
    add_by(m, "proto2_unittest.repeated_int32_extension", v);
    let v = num(m, "proto2_unittest.repeated_int64_extension", 302);
    add_by(m, "proto2_unittest.repeated_int64_extension", v);
    let v = num(m, "proto2_unittest.repeated_uint32_extension", 303);
    add_by(m, "proto2_unittest.repeated_uint32_extension", v);
    let v = num(m, "proto2_unittest.repeated_uint64_extension", 304);
    add_by(m, "proto2_unittest.repeated_uint64_extension", v);
    let v = num(m, "proto2_unittest.repeated_sint32_extension", 305);
    add_by(m, "proto2_unittest.repeated_sint32_extension", v);
    let v = num(m, "proto2_unittest.repeated_sint64_extension", 306);
    add_by(m, "proto2_unittest.repeated_sint64_extension", v);
    let v = num(m, "proto2_unittest.repeated_fixed32_extension", 307);
    add_by(m, "proto2_unittest.repeated_fixed32_extension", v);
    let v = num(m, "proto2_unittest.repeated_fixed64_extension", 308);
    add_by(m, "proto2_unittest.repeated_fixed64_extension", v);
    let v = num(m, "proto2_unittest.repeated_sfixed32_extension", 309);
    add_by(m, "proto2_unittest.repeated_sfixed32_extension", v);
    let v = num(m, "proto2_unittest.repeated_sfixed64_extension", 310);
    add_by(m, "proto2_unittest.repeated_sfixed64_extension", v);
    let v = num(m, "proto2_unittest.repeated_float_extension", 311);
    add_by(m, "proto2_unittest.repeated_float_extension", v);
    let v = num(m, "proto2_unittest.repeated_double_extension", 312);
    add_by(m, "proto2_unittest.repeated_double_extension", v);
    let v = Value::Boolean(false);
    add_by(m, "proto2_unittest.repeated_bool_extension", v);
    let v = string("315");
    add_by(m, "proto2_unittest.repeated_string_extension", v);
    let v = to_bytes("316");
    add_by(m, "proto2_unittest.repeated_bytes_extension", v);
    let v = sub(m, "proto2_unittest.repeatedgroup_extension", "a", 317);
    add_by(m, "proto2_unittest.repeatedgroup_extension", v);
    let v = sub(
        m,
        "proto2_unittest.repeated_nested_message_extension",
        "bb",
        318,
    );
    add_by(m, "proto2_unittest.repeated_nested_message_extension", v);
    let v = sub(
        m,
        "proto2_unittest.repeated_foreign_message_extension",
        "c",
        319,
    );
    add_by(m, "proto2_unittest.repeated_foreign_message_extension", v);
    let v = sub(
        m,
        "proto2_unittest.repeated_import_message_extension",
        "d",
        320,
    );
    add_by(m, "proto2_unittest.repeated_import_message_extension", v);
    let v = sub(
        m,
        "proto2_unittest.repeated_lazy_message_extension",
        "bb",
        327,
    );
    add_by(m, "proto2_unittest.repeated_lazy_message_extension", v);
    let v = en(m, "proto2_unittest.repeated_nested_enum_extension", "BAZ");
    add_by(m, "proto2_unittest.repeated_nested_enum_extension", v);
    let v = en(
        m,
        "proto2_unittest.repeated_foreign_enum_extension",
        "FOREIGN_BAZ",
    );
    add_by(m, "proto2_unittest.repeated_foreign_enum_extension", v);
    let v = en(
        m,
        "proto2_unittest.repeated_import_enum_extension",
        "IMPORT_BAZ",
    );
    add_by(m, "proto2_unittest.repeated_import_enum_extension", v);
    let v = string("324");
    add_by(m, "proto2_unittest.repeated_string_piece_extension", v);
    let v = string("325");
    add_by(m, "proto2_unittest.repeated_cord_extension", v);
    let v = num(m, "proto2_unittest.default_int32_extension", 401);
    set_by(m, "proto2_unittest.default_int32_extension", v);
    let v = num(m, "proto2_unittest.default_int64_extension", 402);
    set_by(m, "proto2_unittest.default_int64_extension", v);
    let v = num(m, "proto2_unittest.default_uint32_extension", 403);
    set_by(m, "proto2_unittest.default_uint32_extension", v);
    let v = num(m, "proto2_unittest.default_uint64_extension", 404);
    set_by(m, "proto2_unittest.default_uint64_extension", v);
    let v = num(m, "proto2_unittest.default_sint32_extension", 405);
    set_by(m, "proto2_unittest.default_sint32_extension", v);
    let v = num(m, "proto2_unittest.default_sint64_extension", 406);
    set_by(m, "proto2_unittest.default_sint64_extension", v);
    let v = num(m, "proto2_unittest.default_fixed32_extension", 407);
    set_by(m, "proto2_unittest.default_fixed32_extension", v);
    let v = num(m, "proto2_unittest.default_fixed64_extension", 408);
    set_by(m, "proto2_unittest.default_fixed64_extension", v);
    let v = num(m, "proto2_unittest.default_sfixed32_extension", 409);
    set_by(m, "proto2_unittest.default_sfixed32_extension", v);
    let v = num(m, "proto2_unittest.default_sfixed64_extension", 410);
    set_by(m, "proto2_unittest.default_sfixed64_extension", v);
    let v = num(m, "proto2_unittest.default_float_extension", 411);
    set_by(m, "proto2_unittest.default_float_extension", v);
    let v = num(m, "proto2_unittest.default_double_extension", 412);
    set_by(m, "proto2_unittest.default_double_extension", v);
    let v = Value::Boolean(false);
    set_by(m, "proto2_unittest.default_bool_extension", v);
    let v = string("415");
    set_by(m, "proto2_unittest.default_string_extension", v);
    let v = to_bytes("416");
    set_by(m, "proto2_unittest.default_bytes_extension", v);
    let v = en(m, "proto2_unittest.default_nested_enum_extension", "FOO");
    set_by(m, "proto2_unittest.default_nested_enum_extension", v);
    let v = en(
        m,
        "proto2_unittest.default_foreign_enum_extension",
        "FOREIGN_FOO",
    );
    set_by(m, "proto2_unittest.default_foreign_enum_extension", v);
    let v = en(
        m,
        "proto2_unittest.default_import_enum_extension",
        "IMPORT_FOO",
    );
    set_by(m, "proto2_unittest.default_import_enum_extension", v);
    let v = string("424");
    set_by(m, "proto2_unittest.default_string_piece_extension", v);
    let v = string("425");
    set_by(m, "proto2_unittest.default_cord_extension", v);
    let v = num(m, "proto2_unittest.oneof_uint32_extension", 601);
    set_by(m, "proto2_unittest.oneof_uint32_extension", v);
    let v = sub(
        m,
        "proto2_unittest.oneof_nested_message_extension",
        "bb",
        602,
    );
    set_by(m, "proto2_unittest.oneof_nested_message_extension", v);
    let v = string("603");
    set_by(m, "proto2_unittest.oneof_string_extension", v);
    let v = to_bytes("604");
    set_by(m, "proto2_unittest.oneof_bytes_extension", v);
}

// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TestUtil.java:234 TestUtil.ALL_FIELDS_SET_TEXT
const ALL_FIELDS_SET_TEXT: &str = concat!(
    "",
    "optional_int32: 101\n",
    "optional_int64: 102\n",
    "optional_uint32: 103\n",
    "optional_uint64: 104\n",
    "optional_sint32: 105\n",
    "optional_sint64: 106\n",
    "optional_fixed32: 107\n",
    "optional_fixed64: 108\n",
    "optional_sfixed32: 109\n",
    "optional_sfixed64: 110\n",
    "optional_float: 111.0\n",
    "optional_double: 112.0\n",
    "optional_bool: true\n",
    "optional_string: \"115\"\n",
    "optional_bytes: \"116\"\n",
    "OptionalGroup {\n",
    "  a: 117\n",
    "}\n",
    "optional_nested_message {\n",
    "  bb: 118\n",
    "}\n",
    "optional_foreign_message {\n",
    "  c: 119\n",
    "}\n",
    "optional_import_message {\n",
    "  d: 120\n",
    "}\n",
    "optional_nested_enum: BAZ\n",
    "optional_foreign_enum: FOREIGN_BAZ\n",
    "optional_import_enum: IMPORT_BAZ\n",
    "optional_string_piece: \"124\"\n",
    "optional_cord: \"125\"\n",
    "optional_public_import_message {\n",
    "  e: 126\n",
    "}\n",
    "optional_lazy_message {\n",
    "  bb: 127\n",
    "}\n",
    "optional_unverified_lazy_message {\n",
    "  bb: 128\n",
    "}\n",
    "repeated_int32: 201\n",
    "repeated_int32: 301\n",
    "repeated_int64: 202\n",
    "repeated_int64: 302\n",
    "repeated_uint32: 203\n",
    "repeated_uint32: 303\n",
    "repeated_uint64: 204\n",
    "repeated_uint64: 304\n",
    "repeated_sint32: 205\n",
    "repeated_sint32: 305\n",
    "repeated_sint64: 206\n",
    "repeated_sint64: 306\n",
    "repeated_fixed32: 207\n",
    "repeated_fixed32: 307\n",
    "repeated_fixed64: 208\n",
    "repeated_fixed64: 308\n",
    "repeated_sfixed32: 209\n",
    "repeated_sfixed32: 309\n",
    "repeated_sfixed64: 210\n",
    "repeated_sfixed64: 310\n",
    "repeated_float: 211.0\n",
    "repeated_float: 311.0\n",
    "repeated_double: 212.0\n",
    "repeated_double: 312.0\n",
    "repeated_bool: true\n",
    "repeated_bool: false\n",
    "repeated_string: \"215\"\n",
    "repeated_string: \"315\"\n",
    "repeated_bytes: \"216\"\n",
    "repeated_bytes: \"316\"\n",
    "RepeatedGroup {\n",
    "  a: 217\n",
    "}\n",
    "RepeatedGroup {\n",
    "  a: 317\n",
    "}\n",
    "repeated_nested_message {\n",
    "  bb: 218\n",
    "}\n",
    "repeated_nested_message {\n",
    "  bb: 318\n",
    "}\n",
    "repeated_foreign_message {\n",
    "  c: 219\n",
    "}\n",
    "repeated_foreign_message {\n",
    "  c: 319\n",
    "}\n",
    "repeated_import_message {\n",
    "  d: 220\n",
    "}\n",
    "repeated_import_message {\n",
    "  d: 320\n",
    "}\n",
    "repeated_nested_enum: BAR\n",
    "repeated_nested_enum: BAZ\n",
    "repeated_foreign_enum: FOREIGN_BAR\n",
    "repeated_foreign_enum: FOREIGN_BAZ\n",
    "repeated_import_enum: IMPORT_BAR\n",
    "repeated_import_enum: IMPORT_BAZ\n",
    "repeated_string_piece: \"224\"\n",
    "repeated_string_piece: \"324\"\n",
    "repeated_cord: \"225\"\n",
    "repeated_cord: \"325\"\n",
    "repeated_lazy_message {\n",
    "  bb: 227\n",
    "}\n",
    "repeated_lazy_message {\n",
    "  bb: 327\n",
    "}\n",
    "default_int32: 401\n",
    "default_int64: 402\n",
    "default_uint32: 403\n",
    "default_uint64: 404\n",
    "default_sint32: 405\n",
    "default_sint64: 406\n",
    "default_fixed32: 407\n",
    "default_fixed64: 408\n",
    "default_sfixed32: 409\n",
    "default_sfixed64: 410\n",
    "default_float: 411.0\n",
    "default_double: 412.0\n",
    "default_bool: false\n",
    "default_string: \"415\"\n",
    "default_bytes: \"416\"\n",
    "default_nested_enum: FOO\n",
    "default_foreign_enum: FOREIGN_FOO\n",
    "default_import_enum: IMPORT_FOO\n",
    "default_string_piece: \"424\"\n",
    "default_cord: \"425\"\n",
    "oneof_bytes: \"604\"\n",
);

// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TestUtil.java:369 TestUtil.ALL_EXTENSIONS_SET_TEXT
const ALL_EXTENSIONS_SET_TEXT: &str = concat!(
    "",
    "[proto2_unittest.optional_int32_extension]: 101\n",
    "[proto2_unittest.optional_int64_extension]: 102\n",
    "[proto2_unittest.optional_uint32_extension]: 103\n",
    "[proto2_unittest.optional_uint64_extension]: 104\n",
    "[proto2_unittest.optional_sint32_extension]: 105\n",
    "[proto2_unittest.optional_sint64_extension]: 106\n",
    "[proto2_unittest.optional_fixed32_extension]: 107\n",
    "[proto2_unittest.optional_fixed64_extension]: 108\n",
    "[proto2_unittest.optional_sfixed32_extension]: 109\n",
    "[proto2_unittest.optional_sfixed64_extension]: 110\n",
    "[proto2_unittest.optional_float_extension]: 111.0\n",
    "[proto2_unittest.optional_double_extension]: 112.0\n",
    "[proto2_unittest.optional_bool_extension]: true\n",
    "[proto2_unittest.optional_string_extension]: \"115\"\n",
    "[proto2_unittest.optional_bytes_extension]: \"116\"\n",
    "[proto2_unittest.optionalgroup_extension] {\n",
    "  a: 117\n",
    "}\n",
    "[proto2_unittest.optional_nested_message_extension] {\n",
    "  bb: 118\n",
    "}\n",
    "[proto2_unittest.optional_foreign_message_extension] {\n",
    "  c: 119\n",
    "}\n",
    "[proto2_unittest.optional_import_message_extension] {\n",
    "  d: 120\n",
    "}\n",
    "[proto2_unittest.optional_nested_enum_extension]: BAZ\n",
    "[proto2_unittest.optional_foreign_enum_extension]: FOREIGN_BAZ\n",
    "[proto2_unittest.optional_import_enum_extension]: IMPORT_BAZ\n",
    "[proto2_unittest.optional_string_piece_extension]: \"124\"\n",
    "[proto2_unittest.optional_cord_extension]: \"125\"\n",
    "[proto2_unittest.optional_public_import_message_extension] {\n",
    "  e: 126\n",
    "}\n",
    "[proto2_unittest.optional_lazy_message_extension] {\n",
    "  bb: 127\n",
    "}\n",
    "[proto2_unittest.optional_unverified_lazy_message_extension] {\n",
    "  bb: 128\n",
    "}\n",
    "[proto2_unittest.repeated_int32_extension]: 201\n",
    "[proto2_unittest.repeated_int32_extension]: 301\n",
    "[proto2_unittest.repeated_int64_extension]: 202\n",
    "[proto2_unittest.repeated_int64_extension]: 302\n",
    "[proto2_unittest.repeated_uint32_extension]: 203\n",
    "[proto2_unittest.repeated_uint32_extension]: 303\n",
    "[proto2_unittest.repeated_uint64_extension]: 204\n",
    "[proto2_unittest.repeated_uint64_extension]: 304\n",
    "[proto2_unittest.repeated_sint32_extension]: 205\n",
    "[proto2_unittest.repeated_sint32_extension]: 305\n",
    "[proto2_unittest.repeated_sint64_extension]: 206\n",
    "[proto2_unittest.repeated_sint64_extension]: 306\n",
    "[proto2_unittest.repeated_fixed32_extension]: 207\n",
    "[proto2_unittest.repeated_fixed32_extension]: 307\n",
    "[proto2_unittest.repeated_fixed64_extension]: 208\n",
    "[proto2_unittest.repeated_fixed64_extension]: 308\n",
    "[proto2_unittest.repeated_sfixed32_extension]: 209\n",
    "[proto2_unittest.repeated_sfixed32_extension]: 309\n",
    "[proto2_unittest.repeated_sfixed64_extension]: 210\n",
    "[proto2_unittest.repeated_sfixed64_extension]: 310\n",
    "[proto2_unittest.repeated_float_extension]: 211.0\n",
    "[proto2_unittest.repeated_float_extension]: 311.0\n",
    "[proto2_unittest.repeated_double_extension]: 212.0\n",
    "[proto2_unittest.repeated_double_extension]: 312.0\n",
    "[proto2_unittest.repeated_bool_extension]: true\n",
    "[proto2_unittest.repeated_bool_extension]: false\n",
    "[proto2_unittest.repeated_string_extension]: \"215\"\n",
    "[proto2_unittest.repeated_string_extension]: \"315\"\n",
    "[proto2_unittest.repeated_bytes_extension]: \"216\"\n",
    "[proto2_unittest.repeated_bytes_extension]: \"316\"\n",
    "[proto2_unittest.repeatedgroup_extension] {\n",
    "  a: 217\n",
    "}\n",
    "[proto2_unittest.repeatedgroup_extension] {\n",
    "  a: 317\n",
    "}\n",
    "[proto2_unittest.repeated_nested_message_extension] {\n",
    "  bb: 218\n",
    "}\n",
    "[proto2_unittest.repeated_nested_message_extension] {\n",
    "  bb: 318\n",
    "}\n",
    "[proto2_unittest.repeated_foreign_message_extension] {\n",
    "  c: 219\n",
    "}\n",
    "[proto2_unittest.repeated_foreign_message_extension] {\n",
    "  c: 319\n",
    "}\n",
    "[proto2_unittest.repeated_import_message_extension] {\n",
    "  d: 220\n",
    "}\n",
    "[proto2_unittest.repeated_import_message_extension] {\n",
    "  d: 320\n",
    "}\n",
    "[proto2_unittest.repeated_nested_enum_extension]: BAR\n",
    "[proto2_unittest.repeated_nested_enum_extension]: BAZ\n",
    "[proto2_unittest.repeated_foreign_enum_extension]: FOREIGN_BAR\n",
    "[proto2_unittest.repeated_foreign_enum_extension]: FOREIGN_BAZ\n",
    "[proto2_unittest.repeated_import_enum_extension]: IMPORT_BAR\n",
    "[proto2_unittest.repeated_import_enum_extension]: IMPORT_BAZ\n",
    "[proto2_unittest.repeated_string_piece_extension]: \"224\"\n",
    "[proto2_unittest.repeated_string_piece_extension]: \"324\"\n",
    "[proto2_unittest.repeated_cord_extension]: \"225\"\n",
    "[proto2_unittest.repeated_cord_extension]: \"325\"\n",
    "[proto2_unittest.repeated_lazy_message_extension] {\n",
    "  bb: 227\n",
    "}\n",
    "[proto2_unittest.repeated_lazy_message_extension] {\n",
    "  bb: 327\n",
    "}\n",
    "[proto2_unittest.default_int32_extension]: 401\n",
    "[proto2_unittest.default_int64_extension]: 402\n",
    "[proto2_unittest.default_uint32_extension]: 403\n",
    "[proto2_unittest.default_uint64_extension]: 404\n",
    "[proto2_unittest.default_sint32_extension]: 405\n",
    "[proto2_unittest.default_sint64_extension]: 406\n",
    "[proto2_unittest.default_fixed32_extension]: 407\n",
    "[proto2_unittest.default_fixed64_extension]: 408\n",
    "[proto2_unittest.default_sfixed32_extension]: 409\n",
    "[proto2_unittest.default_sfixed64_extension]: 410\n",
    "[proto2_unittest.default_float_extension]: 411.0\n",
    "[proto2_unittest.default_double_extension]: 412.0\n",
    "[proto2_unittest.default_bool_extension]: false\n",
    "[proto2_unittest.default_string_extension]: \"415\"\n",
    "[proto2_unittest.default_bytes_extension]: \"416\"\n",
    "[proto2_unittest.default_nested_enum_extension]: FOO\n",
    "[proto2_unittest.default_foreign_enum_extension]: FOREIGN_FOO\n",
    "[proto2_unittest.default_import_enum_extension]: IMPORT_FOO\n",
    "[proto2_unittest.default_string_piece_extension]: \"424\"\n",
    "[proto2_unittest.default_cord_extension]: \"425\"\n",
    "[proto2_unittest.oneof_uint32_extension]: 601\n",
    "[proto2_unittest.oneof_nested_message_extension] {\n",
    "  bb: 602\n",
    "}\n",
    "[proto2_unittest.oneof_string_extension]: \"603\"\n",
    "[proto2_unittest.oneof_bytes_extension]: \"604\"\n",
);

/// `TextFormat.merge(text, builder)`.
fn merge_test(text: &str, builder: &mut DynamicMessage) -> Result<(), ParseException> {
    get_parser().merge_dynamic(text, builder)
}

/// `TextFormat.parse(text, Type.class)`.
fn parse_test(text: &str, full_name: &str) -> Result<DynamicMessage, ParseException> {
    let mut builder = new_builder(full_name);
    get_parser().merge_dynamic(text, &mut builder)?;
    Ok(builder)
}

/// `PARSER_WITH_OVERWRITE_FORBIDDEN`.
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TextFormatTest.java:133 TextFormatTest.PARSER_WITH_OVERWRITE_FORBIDDEN
fn parser_with_overwrite_forbidden() -> Parser {
    Parser::new_builder()
        .set_singular_overwrite_policy(SingularOverwritePolicy::ForbidSingularOverwrites)
        .build()
}

/// `assertParseErrorWithOverwriteForbidden(error, text)`.
///
/// PORT: Java merges with `TestUtil.getFullExtensionRegistry()`; no input of these tests names
/// an extension, so the registry does not change the result.
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TextFormatTest.java:903 TextFormatTest.assertParseErrorWithOverwriteForbidden
fn assert_parse_error_with_overwrite_forbidden(error: &str, text: &str) {
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    match parser_with_overwrite_forbidden().merge_dynamic(text, &mut builder) {
        Ok(()) => panic!("Expected parse exception."),
        Err(e) => assert_eq!(e.get_message(), error),
    }
}

/// `assertParseSuccessWithOverwriteForbidden(text)` (see
/// [`assert_parse_error_with_overwrite_forbidden`] on the extension registry).
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TextFormatTest.java:914 TextFormatTest.assertParseSuccessWithOverwriteForbidden
fn assert_parse_success_with_overwrite_forbidden(text: &str) -> DynamicMessage {
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    parser_with_overwrite_forbidden()
        .merge_dynamic(text, &mut builder)
        .unwrap_or_else(|e| panic!("{text:?}: {e}"));
    builder
}

/// `makeRecursiveMessage(depth)`.
// protobuf-java 33.4 java/core/src/test/java/com/google/protobuf/TextFormatTest.java:2187 TextFormatTest.makeRecursiveMessage
fn make_recursive_message(depth: i32) -> DynamicMessage {
    let builder = new_builder("proto2_unittest.TestRecursiveMessage");
    if depth == 0 {
        set(builder, "i", Value::Int(5))
    } else {
        set(
            builder,
            "a",
            Value::Message(make_recursive_message(depth - 1)),
        )
    }
}

/// `assertThat(e).hasMessageThat().contains("too deep")` of a parse that must fail.
fn assert_too_deep(result: Result<(), ParseException>) {
    match result {
        Ok(()) => panic!("Parsing deep message should have failed"),
        Err(e) => assert!(e.get_message().contains("too deep"), "{e}"),
    }
}

#[test]
fn test_print_field() {
    let data_field = test_field("proto2_unittest.OneString", "data");
    assert_eq!(
        printer().print_field_to_string(data_field, &[Value::String(b"test data".to_vec())]),
        "data: \"test data\"\n"
    );

    let optional_field = test_field("proto2_unittest.TestAllTypes", "optional_nested_message");
    let value = set(
        new_builder("proto2_unittest.TestAllTypes.NestedMessage"),
        "bb",
        Value::Int(42),
    );

    assert_eq!(
        printer().print_field_to_string(optional_field, &[Value::Message(value)]),
        "optional_nested_message {\n  bb: 42\n}\n"
    );
}

#[test]
fn test_print_repeated_field_using_short_repeated_primitives_uses_regular_notation_for_message_type()
 {
    let repeated_message_field =
        test_field("proto2_unittest.TestAllTypes", "repeated_nested_message");
    let default_instance =
        || Value::Message(new_builder("proto2_unittest.TestAllTypes.NestedMessage"));
    assert_eq!(
        printer()
            .using_short_repeated_primitives(true)
            .print_field_to_string(
                repeated_message_field,
                &[default_instance(), default_instance()]
            ),
        "repeated_nested_message {\n}\nrepeated_nested_message {\n}\n"
    );
}

#[test]
fn test_print_repeated_field_using_short_repeated_primitives_uses_short_notation_for_primitive_type()
 {
    let repeated_int32_field = test_field("proto2_unittest.TestAllTypes", "repeated_int32");
    assert_eq!(
        printer()
            .using_short_repeated_primitives(true)
            .print_field_to_string(repeated_int32_field, &[Value::Int(0)]),
        "repeated_int32: [0]\n"
    );
    assert_eq!(
        printer()
            .using_short_repeated_primitives(true)
            .print_field_to_string(
                repeated_int32_field,
                &[Value::Int(0), Value::Int(1), Value::Int(2), Value::Int(3)]
            ),
        "repeated_int32: [0, 1, 2, 3]\n"
    );
}

#[test]
fn test_print_exotic() {
    let mut message = new_builder("proto2_unittest.TestAllTypes");
    // Signed vs. unsigned numbers.
    message = add(message, "repeated_int32", Value::Int(-1));
    message = add(message, "repeated_uint32", Value::Int(-1));
    message = add(message, "repeated_int64", Value::Long(-1));
    message = add(message, "repeated_uint64", Value::Long(-1));
    message = add(message, "repeated_int32", Value::Int(1 << 31));
    message = add(message, "repeated_uint32", Value::Int(1 << 31));
    message = add(message, "repeated_int64", Value::Long(1 << 63));
    message = add(message, "repeated_uint64", Value::Long(1 << 63));

    // Floats of various precisions and exponents.
    for d in [
        123.0,
        123.5,
        0.125,
        0.125,
        -0.125,
        0.0,
        123e15,
        123e15,
        -1.23e-17,
        0.23e17,
        -23e15,
        123.5e20,
        123.5e-20,
        123.456789,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ] {
        message = add(message, "repeated_double", Value::Double(d));
    }

    // Strings and bytes that needing escaping.
    message = add(
        message,
        "repeated_string",
        string("\0\u{1}\u{7}\u{8}\u{c}\n\r\t\u{b}\\'\"\u{1234}"),
    );
    message = add(
        message,
        "repeated_bytes",
        Value::Bytes(b"\0\x01\x07\x08\x0c\n\r\t\x0b\\'\"\xfe".to_vec()),
    );

    assert_eq!(
        printer().print_dynamic_to_string(&message),
        canonical_exotic_text()
    );
}

#[test]
fn test_roundtrip_proto3_optional() {
    let mut message = new_builder("proto2_unittest.TestProto3Optional");
    message = set(message, "optional_int32", Value::Int(1));
    message = set(message, "optional_int64", Value::Long(2));
    // NestedEnum.BAZ = 3.
    message = set(message, "optional_nested_enum", Value::Enum(3));
    let mut message2 = new_builder("proto2_unittest.TestProto3Optional");
    merge_test(&printer().print_dynamic_to_string(&message), &mut message2).unwrap();

    assert!(message2.has_field(field_of(&message2, "optional_int32")));
    assert!(message2.has_field(field_of(&message2, "optional_int64")));
    assert!(message2.has_field(field_of(&message2, "optional_nested_enum")));
    assert_eq!(message2.get_by_name("optional_int32"), [Value::Int(1)]);
    assert_eq!(message2.get_by_name("optional_int64"), [Value::Long(2)]);
    assert_eq!(
        message2.get_by_name("optional_nested_enum"),
        [Value::Enum(3)]
    );
}

#[test]
fn test_print_message_set() {
    let mut message_set = new_builder("proto2_wireformat_unittest.TestMessageSet");
    message_set = set_extension(
        message_set,
        "proto2_unittest.TestMessageSetExtension1.message_set_extension",
        Value::Message(set(
            new_builder("proto2_unittest.TestMessageSetExtension1"),
            "i",
            Value::Int(123),
        )),
    );
    message_set = set_extension(
        message_set,
        "proto2_unittest.TestMessageSetExtension2.message_set_extension",
        Value::Message(set(
            new_builder("proto2_unittest.TestMessageSetExtension2"),
            "str",
            string("foo"),
        )),
    );

    assert_eq!(
        printer().print_dynamic_to_string(&message_set),
        MESSAGE_SET_TEXT
    );
}

#[test]
fn test_merge() {
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    merge_test(ALL_FIELDS_SET_TEXT, &mut builder).unwrap();
    assert_all_fields_set(&builder);
}

#[test]
fn test_parse() {
    assert_all_fields_set(
        &parse_test(ALL_FIELDS_SET_TEXT, "proto2_unittest.TestAllTypes").unwrap(),
    );
}

#[test]
fn test_merge_initialized() {
    let mut builder = new_builder("proto2_unittest.TestRequired");
    merge_test(
        &printer().print_dynamic_to_string(&test_required_initialized()),
        &mut builder,
    )
    .unwrap();
    assert_eq!(
        printer().print_dynamic_to_string(&builder),
        printer().print_dynamic_to_string(&test_required_initialized())
    );
    assert!(is_initialized(&builder));
}

#[test]
fn test_parse_initialized() {
    let parsed = build(
        parse_test(
            &printer().print_dynamic_to_string(&test_required_initialized()),
            "proto2_unittest.TestRequired",
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        printer().print_dynamic_to_string(&parsed),
        printer().print_dynamic_to_string(&test_required_initialized())
    );
    assert!(is_initialized(&parsed));
}

#[test]
fn test_merge_uninitialized() {
    let mut builder = new_builder("proto2_unittest.TestRequired");
    merge_test(
        &printer().print_dynamic_to_string(&test_required_uninitialized()),
        &mut builder,
    )
    .unwrap();
    assert_eq!(
        printer().print_dynamic_to_string(&builder),
        printer().print_dynamic_to_string(&test_required_uninitialized())
    );
    assert!(!is_initialized(&builder));
}

#[test]
fn test_parse_uninitialized() {
    let parsed = parse_test(
        &printer().print_dynamic_to_string(&test_required_uninitialized()),
        "proto2_unittest.TestRequired",
    )
    .unwrap();
    match build(parsed) {
        Ok(_) => panic!("Expected UninitializedMessageException."),
        Err(e) => assert_eq!(e, "Message missing required fields: b, c"),
    }
}

#[test]
fn test_merge_reader() {
    // `TextFormat.merge(Readable, builder)` reads the whole input into a `StringBuilder`
    // (TextFormat.java:2048 toStringBuilder) and merges that; here the reader is a byte slice read
    // to a String.
    use std::io::Read as _;
    let mut text = String::new();
    ALL_FIELDS_SET_TEXT
        .as_bytes()
        .read_to_string(&mut text)
        .unwrap();
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    merge_test(&text, &mut builder).unwrap();
    assert_all_fields_set(&builder);
}

#[test]
#[ignore = "not applicable (root, 2026-12-13, no Bazel caller): an ExtensionRegistry in text parsing; TextFormat.java:1834 TextFormat.merge(CharSequence, ExtensionRegistry, Message.Builder); default path ([name] without a registry is an unknown extension): test_parse_errors ([nosuchext]), test_parse_delimited_group_like_invalid_extension"]
fn test_merge_extensions() {
    // protobuf-java 33.4 TextFormatTest.java:434 testMergeExtensions.
}

#[test]
#[ignore = "not applicable (root, 2026-12-13, no Bazel caller): an ExtensionRegistry in text parsing; TextFormat.java:1848 TextFormat.parse(CharSequence, ExtensionRegistry, Class); default path ([name] without a registry is an unknown extension): test_parse_errors ([nosuchext]), test_parse_delimited_group_like_invalid_extension"]
fn test_parse_extensions() {
    // protobuf-java 33.4 TextFormatTest.java:442 testParseExtensions.
}

#[test]
fn test_merge_and_parse_compatibility() {
    let original = "repeated_float: inf\n\
                    repeated_float: -inf\n\
                    repeated_float: nan\n\
                    repeated_float: inff\n\
                    repeated_float: -inff\n\
                    repeated_float: nanf\n\
                    repeated_float: 1.0f\n\
                    repeated_float: infinityf\n\
                    repeated_float: -Infinityf\n\
                    repeated_double: infinity\n\
                    repeated_double: -infinity\n\
                    repeated_double: nan\n";
    let canonical = "repeated_float: Infinity\n\
                     repeated_float: -Infinity\n\
                     repeated_float: NaN\n\
                     repeated_float: Infinity\n\
                     repeated_float: -Infinity\n\
                     repeated_float: NaN\n\
                     repeated_float: 1.0\n\
                     repeated_float: Infinity\n\
                     repeated_float: -Infinity\n\
                     repeated_double: Infinity\n\
                     repeated_double: -Infinity\n\
                     repeated_double: NaN\n";

    // Test merge().
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    merge_test(original, &mut builder).unwrap();
    assert_eq!(printer().print_dynamic_to_string(&builder), canonical);

    // Test parse().
    assert_eq!(
        printer().print_dynamic_to_string(
            &parse_test(original, "proto2_unittest.TestAllTypes").unwrap()
        ),
        canonical
    );
}

#[test]
fn test_merge_and_parse_exotic() {
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    merge_test(EXOTIC_TEXT, &mut builder).unwrap();

    // Too lazy to check things individually.  Don't try to debug this
    // if test_print_exotic() is failing.
    assert_eq!(
        printer().print_dynamic_to_string(&builder),
        canonical_exotic_text()
    );
    assert_eq!(
        printer().print_dynamic_to_string(
            &parse_test(EXOTIC_TEXT, "proto2_unittest.TestAllTypes").unwrap()
        ),
        canonical_exotic_text()
    );
}

#[test]
#[ignore = "not applicable (root, 2026-12-13, no Bazel caller): an ExtensionRegistry in text parsing (MessageSet extensions); TextFormat.java:1834 TextFormat.merge(CharSequence, ExtensionRegistry, Message.Builder); default path ([name] without a registry is an unknown extension): test_parse_errors ([nosuchext]), test_parse_delimited_group_like_invalid_extension"]
fn test_merge_message_set() {
    // protobuf-java 33.4 TextFormatTest.java:504 testMergeMessageSet.
}

#[test]
#[ignore = "not applicable (root, 2026-12-13, no Bazel caller): an ExtensionRegistry in text parsing (MessageSet extensions); TextFormat.java:2119 TextFormat.Parser.merge(CharSequence, ExtensionRegistry, Message.Builder); default path ([name] without a registry is an unknown extension): test_parse_errors ([nosuchext]), test_parse_delimited_group_like_invalid_extension"]
fn test_merge_message_set_with_overwrite_forbidden() {
    // protobuf-java 33.4 TextFormatTest.java:528 testMergeMessageSetWithOverwriteForbidden.
}

#[test]
fn test_merge_numeric_enum() {
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    merge_test("optional_nested_enum: 2", &mut builder).unwrap();
    // TestAllTypes.NestedEnum.BAR = 2.
    assert_eq!(
        builder.get_by_name("optional_nested_enum"),
        [Value::Enum(2)]
    );
}

#[test]
fn test_merge_angle_brackets() {
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    merge_test("OptionalGroup: < a: 1 >", &mut builder).unwrap();
    assert!(builder.has_field(field_of(&builder, "optionalgroup")));
    assert_eq!(
        get_message(&builder, "optionalgroup")
            .unwrap()
            .get_by_name("a"),
        [Value::Int(1)]
    );
}

#[test]
fn test_merge_comment() {
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    merge_test(
        "# this is a comment\n\
         optional_int32: 1  # another comment\n\
         optional_int64: 2\n\
         # EOF comment",
        &mut builder,
    )
    .unwrap();
    assert_eq!(builder.get_by_name("optional_int32"), [Value::Int(1)]);
    assert_eq!(builder.get_by_name("optional_int64"), [Value::Long(2)]);
}

#[test]
fn test_print_any_custom_built_type_registry() {
    let any = set(
        set(
            new_builder("google.protobuf.Any"),
            "type_url",
            string("type.googleapis.com/proto2_unittest.TestAllTypes"),
        ),
        "value",
        Value::Bytes(optional_int32_12345_bytes()),
    );
    let test_any = set(
        new_builder("any_test.TestAny"),
        "value",
        Value::Message(any),
    );
    let actual = printer()
        .using_type_registry(type_registry_of("proto2_unittest.TestAllTypes"))
        .print_dynamic_to_string(&test_any);
    let expected = "value {\n\
                    \x20 [type.googleapis.com/proto2_unittest.TestAllTypes] {\n\
                    \x20   optional_int32: 12345\n\
                    \x20 }\n\
                    }\n";
    assert_eq!(actual, expected);
}

#[test]
fn test_print_any_any_with_dynamic_message() {
    use prost_types::field_descriptor_proto::Type as T;
    let descriptor = create_descriptor_for_any(vec![
        optional_field_proto("type_url", 1, T::String),
        optional_field_proto("value", 2, T::Bytes),
    ]);
    let test_any = dynamic_with(
        descriptor,
        vec![
            (
                1,
                string("type.googleapis.com/proto2_unittest.TestAllTypes"),
            ),
            (2, Value::Bytes(optional_int32_12345_bytes())),
        ],
    );
    let actual = printer()
        .using_type_registry(type_registry_of("proto2_unittest.TestAllTypes"))
        .print_dynamic_to_string(&test_any);
    let expected = "[type.googleapis.com/proto2_unittest.TestAllTypes] {\n\
                    \x20 optional_int32: 12345\n\
                    }\n";
    assert_eq!(actual, expected);
}

#[test]
fn test_print_any_any_with_dynamic_message_containing_extension_treated_as_unknown() {
    use prost_types::field_descriptor_proto::Type as T;
    let descriptor = create_descriptor_for_any(vec![
        optional_field_proto("type_url", 1, T::String),
        optional_field_proto("value", 2, T::Bytes),
    ]);
    let extensions = set_extension(
        new_builder("proto2_unittest.TestAllExtensions"),
        "proto2_unittest.optional_int32_extension",
        Value::Int(12345),
    );
    let test_any = dynamic_with(
        descriptor,
        vec![
            (
                1,
                string("type.googleapis.com/proto2_unittest.TestAllExtensions"),
            ),
            (2, Value::Bytes(extensions.to_byte_array())),
        ],
    );
    let actual = printer()
        .using_type_registry(type_registry_of("proto2_unittest.TestAllTypes"))
        .print_dynamic_to_string(&test_any);
    let expected = "[type.googleapis.com/proto2_unittest.TestAllExtensions] {\n  1: 12345\n}\n";
    assert_eq!(actual, expected);
}

#[test]
#[ignore = "not applicable (root, 2026-12-13, no Bazel caller): an ExtensionRegistry in text printing; TextFormat.java:297 TextFormat.Printer.usingExtensionRegistry; default path (the extension prints as an unknown field): test_print_any_any_with_dynamic_message_containing_extension_treated_as_unknown"]
fn test_print_any_any_with_dynamic_message_containing_extension_with_registry() {
    // protobuf-java 33.4 TextFormatTest.java:697 testPrintAny_anyWithDynamicMessageContainingExtensionWithRegistry.
}

#[test]
fn test_print_any_any_from_with_no_value_field() {
    use prost_types::field_descriptor_proto::Type as T;
    let descriptor =
        create_descriptor_for_any(vec![optional_field_proto("type_url", 1, T::String)]);
    let test_any = dynamic_with(
        descriptor,
        vec![(
            1,
            string("type.googleapis.com/proto2_unittest.TestAllTypes"),
        )],
    );
    let actual = printer()
        .using_type_registry(type_registry_of("proto2_unittest.TestAllTypes"))
        .print_dynamic_to_string(&test_any);
    let expected = "type_url: \"type.googleapis.com/proto2_unittest.TestAllTypes\"\n";
    assert_eq!(actual, expected);
}

#[test]
fn test_print_any_any_from_with_no_type_url_field() {
    use prost_types::field_descriptor_proto::Type as T;
    let descriptor = create_descriptor_for_any(vec![optional_field_proto("value", 2, T::Bytes)]);
    let test_any = dynamic_with(
        descriptor,
        vec![(2, Value::Bytes(optional_int32_12345_bytes()))],
    );
    let actual = printer()
        .using_type_registry(type_registry_of("proto2_unittest.TestAllTypes"))
        .print_dynamic_to_string(&test_any);
    let expected = "value: \"\\b\\271`\"\n";
    assert_eq!(actual, expected);
}

#[test]
fn test_print_any_any_with_invalid_field_type() {
    use prost_types::field_descriptor_proto::Type as T;
    let descriptor = create_descriptor_for_any(vec![
        optional_field_proto("type_url", 1, T::String),
        optional_field_proto("value", 2, T::String),
    ]);
    let test_any = dynamic_with(
        descriptor,
        vec![
            (
                1,
                string("type.googleapis.com/proto2_unittest.TestAllTypes"),
            ),
            (2, string("test")),
        ],
    );
    let actual = printer()
        .using_type_registry(type_registry_of("proto2_unittest.TestAllTypes"))
        .print_dynamic_to_string(&test_any);
    let expected =
        "type_url: \"type.googleapis.com/proto2_unittest.TestAllTypes\"\nvalue: \"test\"\n";
    assert_eq!(actual, expected);
}

#[test]
fn test_merge_any_custom_built_type_registry() {
    let mut builder = new_builder("any_test.TestAny");
    Parser::new_builder()
        .set_type_registry(type_registry_of("proto2_unittest.TestAllTypes"))
        .build()
        .merge_dynamic(
            "value: {\n\
             [type.googleapis.com/proto2_unittest.TestAllTypes] {\n\
             optional_int32: 12345\n\
             optional_nested_message {\n\
             \x20 bb: 123\n\
             }\n\
             }\n\
             }",
            &mut builder,
        )
        .unwrap();
    let content = set(
        set(
            new_builder("proto2_unittest.TestAllTypes"),
            "optional_int32",
            Value::Int(12345),
        ),
        "optional_nested_message",
        Value::Message(set(
            new_builder("proto2_unittest.TestAllTypes.NestedMessage"),
            "bb",
            Value::Int(123),
        )),
    );
    let want = set(
        new_builder("any_test.TestAny"),
        "value",
        Value::Message(set(
            set(
                new_builder("google.protobuf.Any"),
                "type_url",
                string("type.googleapis.com/proto2_unittest.TestAllTypes"),
            ),
            "value",
            Value::Bytes(content.to_byte_array()),
        )),
    );
    assert!(builder.java_equals(&want), "{builder:?}");
}

#[test]
fn test_parse_errors() {
    assert_parse_error("1:16: Expected \":\".", "optional_int32 123");
    assert_parse_error(
        "1:23: Expected identifier. Found '?'",
        "optional_nested_enum: ?",
    );
    assert_parse_error(
        "1:18: Couldn't parse integer: Number must be positive: -1",
        "optional_uint32: -1",
    );
    assert_parse_error(
        "1:17: Couldn't parse integer: Number out of range for 32-bit signed \
         integer: 82301481290849012385230157",
        "optional_int32: 82301481290849012385230157",
    );
    assert_parse_error(
        "1:16: Expected \"true\" or \"false\". Found \"maybe\".",
        "optional_bool: maybe",
    );
    assert_parse_error(
        "1:16: Expected \"true\" or \"false\". Found \"2\".",
        "optional_bool: 2",
    );
    assert_parse_error("1:18: Expected string.", "optional_string: 123");
    assert_parse_error(
        "1:18: String missing ending quote.",
        "optional_string: \"ueoauaoe",
    );
    assert_parse_error(
        "1:18: String missing ending quote.",
        "optional_string: \"ueoauaoe\noptional_int32: 123",
    );
    assert_parse_error(
        "1:18: Invalid escape sequence: '\\z'",
        "optional_string: \"\\z\"",
    );
    assert_parse_error(
        "1:18: String missing ending quote.",
        "optional_string: \"ueoauaoe\noptional_int32: 123",
    );
    assert_parse_error(
        "1:2: Input contains unknown fields and/or extensions:\n\
         1:2:\tproto2_unittest.TestAllTypes.[nosuchext]",
        "[nosuchext]: 123",
    );
    // PORT: TextFormatTest.java:945 ("Extension ... does not extend message type") needs the
    // extension registry; it is test_parse_errors_extension_of_another_type below.
    assert_parse_error(
        "1:1: Input contains unknown fields and/or extensions:\n\
         1:1:\tproto2_unittest.TestAllTypes.nosuchfield",
        "nosuchfield: 123",
    );
    assert_parse_error("1:21: Expected \">\".", "OptionalGroup < a: 1");
    assert_parse_error(
        "1:23: Enum type \"proto2_unittest.TestAllTypes.NestedEnum\" has no \
         value named \"NO_SUCH_VALUE\".",
        "optional_nested_enum: NO_SUCH_VALUE",
    );
    assert_parse_error(
        "1:23: Enum type \"proto2_unittest.TestAllTypes.NestedEnum\" has no \
         value with number 123.",
        "optional_nested_enum: 123",
    );
    assert_parse_error(
        "1:18: Couldn't parse number: For input string: \".\"",
        "repeated_double: .",
    );
    assert_parse_error(
        "1:18: Couldn't parse number: For input string: \".+\"",
        "repeated_double: .+",
    );

    // Delimiters must match.
    assert_parse_error(
        "1:22: Expected identifier. Found '}'",
        "OptionalGroup < a: 1 }",
    );
    assert_parse_error(
        "1:22: Expected identifier. Found '>'",
        "OptionalGroup { a: 1 >",
    );
}

/// The assertion of Java's `testParseErrors` that needs `TestUtil.getFullExtensionRegistry()`:
/// with it, `[proto2_unittest.optional_int32_extension]` is found and rejected for extending
/// another type; without a registry the name is an unknown extension.
#[test]
#[ignore = "not applicable (root, 2026-12-13, no Bazel caller): an ExtensionRegistry in text parsing; TextFormat.java:1834 TextFormat.merge(CharSequence, ExtensionRegistry, Message.Builder); default path ([name] without a registry is an unknown extension): test_parse_errors ([nosuchext]), test_parse_delimited_group_like_invalid_extension"]
fn test_parse_errors_extension_of_another_type() {
    // protobuf-java 33.4 TextFormatTest.java:945 testParseErrors (the assertion "Extension ... does
    // not extend message type").
}

#[test]
fn test_parse_boolean() {
    let good_text = "repeated_bool: t  repeated_bool : 0\n\
                     repeated_bool :f repeated_bool:1\n\
                     repeated_bool: False repeated_bool: True";
    let good_text_canonical = "repeated_bool: true\n\
                               repeated_bool: false\n\
                               repeated_bool: false\n\
                               repeated_bool: true\n\
                               repeated_bool: false\n\
                               repeated_bool: true\n";
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    merge_test(good_text, &mut builder).unwrap();
    assert_eq!(
        printer().print_dynamic_to_string(&builder),
        good_text_canonical
    );

    let mut bad_builder = new_builder("proto2_unittest.TestAllTypes");
    assert!(
        merge_test("optional_bool:2", &mut bad_builder).is_err(),
        "Should have thrown an exception."
    );
    let mut bad_builder = new_builder("proto2_unittest.TestAllTypes");
    assert!(
        merge_test("optional_bool: foo", &mut bad_builder).is_err(),
        "Should have thrown an exception."
    );
}

#[test]
fn test_print_field_value() {
    assert_print_field_value("\"Hello\"", string("Hello"), "repeated_string");
    assert_print_field_value("123.0", Value::Float(123.0), "repeated_float");
    assert_print_field_value("123.0", Value::Double(123.0), "repeated_double");
    assert_print_field_value("123", Value::Int(123), "repeated_int32");
    assert_print_field_value("123", Value::Long(123), "repeated_int64");
    assert_print_field_value("true", Value::Boolean(true), "repeated_bool");
    // 0xFFFFFFFF and 0xFFFFFFFFFFFFFFFFL.
    assert_print_field_value("4294967295", Value::Int(-1), "repeated_uint32");
    assert_print_field_value("18446744073709551615", Value::Long(-1), "repeated_uint64");
    assert_print_field_value(
        "\"\\001\\002\\003\"",
        Value::Bytes(vec![1, 2, 3]),
        "repeated_bytes",
    );
}

#[test]
fn test_print_field_value_throws() {
    assert_print_field_throws_class_cast_exception(Value::Int(5), "repeated_string");
    assert_print_field_throws_class_cast_exception(Value::Long(5), "repeated_string");
    assert_print_field_throws_class_cast_exception(Value::Bytes(Vec::new()), "repeated_string");
    assert_print_field_throws_class_cast_exception(Value::Int(5), "repeated_float");
    assert_print_field_throws_class_cast_exception(Value::Double(5.0), "repeated_float");
    assert_print_field_throws_class_cast_exception(string("text"), "repeated_float");
    assert_print_field_throws_class_cast_exception(Value::Int(5), "repeated_double");
    assert_print_field_throws_class_cast_exception(Value::Float(5.0), "repeated_double");
    assert_print_field_throws_class_cast_exception(string("text"), "repeated_double");
    assert_print_field_throws_class_cast_exception(Value::Long(123), "repeated_int32");
    assert_print_field_throws_class_cast_exception(Value::Int(123), "repeated_int64");
    assert_print_field_throws_class_cast_exception(Value::Int(1), "repeated_bytes");
}

#[test]
fn test_short_debug_string() {
    let mut message = new_builder("proto2_unittest.TestAllTypes");
    message = add(message, "repeated_int32", Value::Int(1));
    message = add(message, "repeated_uint32", Value::Int(2));
    message = set(
        message,
        "optional_nested_message",
        Value::Message(set(
            new_builder("proto2_unittest.TestAllTypes.NestedMessage"),
            "bb",
            Value::Int(42),
        )),
    );
    // `TextFormat.shortDebugString(message)`: `printer().emittingSingleLine(true)
    // .printToString(message, SHORT_DEBUG_STRING)` (the field reporter level is a no-op).
    assert_eq!(
        printer()
            .emitting_single_line(true)
            .print_dynamic_to_string(&message),
        "optional_nested_message { bb: 42 } repeated_int32: 1 repeated_uint32: 2"
    );
}

#[test]
fn test_short_debug_string_field() {
    // `Printer.shortDebugString(field, value)`: `emittingSingleLine(true)
    // .printFieldToString(field, value)`.
    let data_field = test_field("proto2_unittest.OneString", "data");
    assert_eq!(
        printer()
            .emitting_single_line(true)
            .print_field_to_string(data_field, &[string("test data")]),
        "data: \"test data\""
    );

    let optional_field = test_field("proto2_unittest.TestAllTypes", "optional_nested_message");
    let value = set(
        new_builder("proto2_unittest.TestAllTypes.NestedMessage"),
        "bb",
        Value::Int(42),
    );

    assert_eq!(
        printer()
            .emitting_single_line(true)
            .print_field_to_string(optional_field, &[Value::Message(value)]),
        "optional_nested_message { bb: 42 }"
    );
}

#[test]
fn test_print_to_unicode_string() {
    let mut message = new_builder("proto2_unittest.TestAllTypes");
    message = set(message, "optional_string", string("abc\u{3042}efg"));
    message = set(
        message,
        "optional_bytes",
        Value::Bytes(vec![0xe3, 0x81, 0x82]),
    );
    message = add(message, "repeated_string", string("\u{3093}XYZ"));
    assert_eq!(
        printer()
            .escaping_non_ascii(false)
            .print_dynamic_to_string(&message),
        "optional_string: \"abc\u{3042}efg\"\n\
         optional_bytes: \"\\343\\201\\202\"\n\
         repeated_string: \"\u{3093}XYZ\"\n"
    );

    // Double quotes and backslashes should be escaped
    assert_eq!(
        printer()
            .escaping_non_ascii(false)
            .print_dynamic_to_string(&set(
                new_builder("proto2_unittest.TestAllTypes"),
                "optional_string",
                string("a\\bc\"ef\"g"),
            )),
        "optional_string: \"a\\\\bc\\\"ef\\\"g\"\n"
    );

    // Test escaping roundtrip
    let message = set(
        new_builder("proto2_unittest.TestAllTypes"),
        "optional_string",
        string("a\\bc\\\"ef\"g"),
    );
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    merge_test(
        &printer()
            .escaping_non_ascii(false)
            .print_dynamic_to_string(&message),
        &mut builder,
    )
    .unwrap();
    assert_eq!(
        builder.get_by_name("optional_string"),
        message.get_by_name("optional_string")
    );
}

#[test]
fn test_print_to_unicode_string_with_newlines() {
    let print = |s: &str| {
        printer()
            .escaping_non_ascii(false)
            .print_dynamic_to_string(&set(
                new_builder("proto2_unittest.TestAllTypes"),
                "optional_string",
                string(s),
            ))
    };
    // No newlines at start and end
    assert_eq!(
        print("test newlines\n\nin\nstring"),
        "optional_string: \"test newlines\\n\\nin\\nstring\"\n"
    );

    // Newlines at start and end
    assert_eq!(
        print("\ntest\nnewlines\n\nin\nstring\n"),
        "optional_string: \"\\ntest\\nnewlines\\n\\nin\\nstring\\n\"\n"
    );

    // Strings with 0, 1 and 2 newlines.
    assert_eq!(print(""), "optional_string: \"\"\n");
    assert_eq!(print("\n"), "optional_string: \"\\n\"\n");
    assert_eq!(print("\n\n"), "optional_string: \"\\n\\n\"\n");

    // Test escaping roundtrip
    let message = set(
        new_builder("proto2_unittest.TestAllTypes"),
        "optional_string",
        string("\ntest\nnewlines\n\nin\nstring\n"),
    );
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    merge_test(
        &printer()
            .escaping_non_ascii(false)
            .print_dynamic_to_string(&message),
        &mut builder,
    )
    .unwrap();
    assert_eq!(
        builder.get_by_name("optional_string"),
        message.get_by_name("optional_string")
    );
}

#[test]
#[ignore = "not applicable (root, 2026-12-13, no Bazel caller): the java.util.logging warnings of allow-unknown parsing; TextFormat.java:1972 TextFormat.Parser.Builder.setAllowUnknownExtensions (warnings at :2090, :2105); default path (unknown fields and extensions are an error): test_parse_errors ([nosuchext], nosuchfield)"]
fn test_parse_unknown_extensions() {
    // protobuf-java 33.4 TextFormatTest.java:1495 testParseUnknownExtensions.
}

#[test]
fn test_parse_unknown_extension_with_any_message() {
    // `assertParseSuccessWithUnknownExtensions(text)`.
    let mut builder = new_builder("proto2_unittest.TestAllTypes");
    Parser::new_builder()
        .set_allow_unknown_extensions(true)
        .build()
        .merge_dynamic(
            "[unknown_extension]: { \
             \x20 any_value { \
             \x20   [type.googleapis.com/proto2_unittest.OneString] { \
             \x20     data: 123 \
             \x20   } \
             \x20} \
             }",
            &mut builder,
        )
        .unwrap();
}

#[test]
fn test_parse_non_repeated_fields() {
    assert_parse_success_with_overwrite_forbidden("repeated_int32: 1\nrepeated_int32: 2\n");
    assert_parse_success_with_overwrite_forbidden(
        "RepeatedGroup { a: 1 }\nRepeatedGroup { a: 2 }\n",
    );
    assert_parse_success_with_overwrite_forbidden(
        "repeated_nested_message { bb: 1 }\nrepeated_nested_message { bb: 2 }\n",
    );

    assert_parse_error_with_overwrite_forbidden(
        "3:15: Non-repeated field \
         \"proto2_unittest.TestAllTypes.optional_int32\" \
         cannot be overwritten.",
        "optional_int32: 1\noptional_bool: true\noptional_int32: 1\n",
    );
    assert_parse_error_with_overwrite_forbidden(
        "2:1: Non-repeated field \
         \"proto2_unittest.TestAllTypes.optionalgroup\" \
         cannot be overwritten.",
        "OptionalGroup { a: 1 }\nOptionalGroup { }\n",
    );
    assert_parse_error_with_overwrite_forbidden(
        "2:1: Non-repeated field \
         \"proto2_unittest.TestAllTypes.optional_nested_message\" \
         cannot be overwritten.",
        "optional_nested_message { }\noptional_nested_message { bb: 3 }\n",
    );
    assert_parse_error_with_overwrite_forbidden(
        "2:14: Non-repeated field \
         \"proto2_unittest.TestAllTypes.default_int32\" \
         cannot be overwritten.",
        // the default value
        "default_int32: 41\ndefault_int32: 41\n",
    );
    assert_parse_error_with_overwrite_forbidden(
        "2:15: Non-repeated field \
         \"proto2_unittest.TestAllTypes.default_string\" \
         cannot be overwritten.",
        "default_string: \"zxcv\"\ndefault_string: \"asdf\"\n",
    );
}

#[test]
fn test_parse_short_repeated_form_of_repeated_fields() {
    assert_parse_success_with_overwrite_forbidden(
        "repeated_foreign_enum: [FOREIGN_FOO, FOREIGN_BAR]",
    );
    assert_parse_success_with_overwrite_forbidden("repeated_int32: [ 1, 2 ]\n");
    assert_parse_success_with_overwrite_forbidden("RepeatedGroup [{ a: 1 },{ a: 2 }]\n");
    assert_parse_success_with_overwrite_forbidden(
        "repeated_nested_message [{ bb: 1 }, { bb: 2 }]\n",
    );
    // See also test_map_short_form.
}

#[test]
fn test_parse_short_repeated_form_of_empty_repeated_fields() {
    assert_parse_success_with_overwrite_forbidden("repeated_foreign_enum: []");
    assert_parse_success_with_overwrite_forbidden("repeated_int32: []\n");
    assert_parse_success_with_overwrite_forbidden("RepeatedGroup []\n");
    assert_parse_success_with_overwrite_forbidden("repeated_nested_message []\n");
    // See also test_map_short_form_empty.
}

#[test]
fn test_parse_short_repeated_form_with_trailing_comma() {
    assert_parse_error_with_overwrite_forbidden(
        "1:38: Expected identifier. Found ']'",
        "repeated_foreign_enum: [FOREIGN_FOO, ]\n",
    );
    assert_parse_error_with_overwrite_forbidden(
        "1:22: Couldn't parse integer: For input string: \"]\"",
        "repeated_int32: [ 1, ]\n",
    );
    assert_parse_error_with_overwrite_forbidden(
        "1:25: Expected \"{\".",
        "RepeatedGroup [{ a: 1 },]\n",
    );
    assert_parse_error_with_overwrite_forbidden(
        "1:37: Expected \"{\".",
        "repeated_nested_message [{ bb: 1 }, ]\n",
    );
    // See also test_map_short_form_trailing_comma.
}

#[test]
fn test_parse_short_repeated_form_of_non_repeated_fields() {
    assert_parse_error_with_overwrite_forbidden(
        "1:17: Couldn't parse integer: For input string: \"[\"",
        "optional_int32: [1]\n",
    );
    assert_parse_error_with_overwrite_forbidden(
        "1:17: Couldn't parse integer: For input string: \"[\"",
        "optional_int32: []\n",
    );
}

#[test]
fn test_print_group_like_delimited() {
    let message = set(
        new_builder("editions_unittest.TestDelimited"),
        "grouplike",
        with_a("editions_unittest.TestDelimited.GroupLike", 1),
    );
    assert_eq!(
        printer().print_dynamic_to_string(&message),
        "GroupLike {\n  a: 1\n}\n"
    );
}

#[test]
fn test_print_group_like_delimited_extension() {
    let message = set_extension(
        new_builder("editions_unittest.TestDelimited"),
        "editions_unittest.grouplikefilescope",
        with_a("editions_unittest.GroupLikeFileScope", 1),
    );
    assert_eq!(
        printer().print_dynamic_to_string(&message),
        "[editions_unittest.grouplikefilescope] {\n  a: 1\n}\n"
    );
}

#[test]
fn test_print_group_like_not_delimited() {
    let message = set(
        new_builder("editions_unittest.TestDelimited"),
        "lengthprefixed",
        with_a("editions_unittest.TestDelimited.LengthPrefixed", 1),
    );
    assert_eq!(
        printer().print_dynamic_to_string(&message),
        "lengthprefixed {\n  a: 1\n}\n"
    );
}

#[test]
fn test_print_group_like_mismatched_name() {
    let message = set(
        new_builder("editions_unittest.TestDelimited"),
        "notgrouplike",
        with_a("editions_unittest.TestDelimited.GroupLike", 1),
    );
    assert_eq!(
        printer().print_dynamic_to_string(&message),
        "notgrouplike {\n  a: 1\n}\n"
    );
}

#[test]
fn test_print_group_like_extension_mismatched_name() {
    let message = set_extension(
        new_builder("editions_unittest.TestDelimited"),
        "editions_unittest.not_group_like_scope",
        with_a("editions_unittest.NotGroupLikeScope", 1),
    );
    assert_eq!(
        printer().print_dynamic_to_string(&message),
        "[editions_unittest.not_group_like_scope] {\n  a: 1\n}\n"
    );
}

#[test]
fn test_print_group_like_mismatched_scope() {
    let message = set(
        new_builder("editions_unittest.TestDelimited"),
        "notgrouplikescope",
        with_a("editions_unittest.NotGroupLikeScope", 1),
    );
    assert_eq!(
        printer().print_dynamic_to_string(&message),
        "notgrouplikescope {\n  a: 1\n}\n"
    );
}

#[test]
fn test_print_group_like_extension_mismatched_scope() {
    let message = set_extension(
        new_builder("editions_unittest.TestDelimited"),
        "editions_unittest.grouplike",
        with_a("editions_unittest.TestDelimited.GroupLike", 1),
    );
    assert_eq!(
        printer().print_dynamic_to_string(&message),
        "[editions_unittest.grouplike] {\n  a: 1\n}\n"
    );
}

#[test]
fn test_print_group_like_mismatched_file() {
    let message = set(
        new_builder("editions_unittest.TestDelimited"),
        "messageimport",
        with_a("editions_unittest.MessageImport", 1),
    );
    assert_eq!(
        printer().print_dynamic_to_string(&message),
        "messageimport {\n  a: 1\n}\n"
    );
}

#[test]
fn test_parse_delimited_group_like_type() {
    let mut message = new_builder("editions_unittest.TestDelimited");
    merge_test("GroupLike { a: 1 }", &mut message).unwrap();
    let want = set(
        new_builder("editions_unittest.TestDelimited"),
        "grouplike",
        with_a("editions_unittest.TestDelimited.GroupLike", 1),
    );
    assert!(message.java_equals(&want), "{message:?}");
}

#[test]
fn test_parse_delimited_group_like_field() {
    let mut message = new_builder("editions_unittest.TestDelimited");
    merge_test("grouplike { a: 2 }", &mut message).unwrap();
    let want = set(
        new_builder("editions_unittest.TestDelimited"),
        "grouplike",
        with_a("editions_unittest.TestDelimited.GroupLike", 2),
    );
    assert!(message.java_equals(&want), "{message:?}");
}

#[test]
#[ignore = "not applicable (root, 2026-12-13, no Bazel caller): an ExtensionRegistry in text parsing; TextFormat.java:1834 TextFormat.merge(CharSequence, ExtensionRegistry, Message.Builder); default path ([name] without a registry is an unknown extension): test_parse_errors ([nosuchext]), test_parse_delimited_group_like_invalid_extension"]
fn test_parse_delimited_group_like_extension() {
    // protobuf-java 33.4 TextFormatTest.java:1739 testParseDelimitedGroupLikeExtension.
}

#[test]
fn test_parse_delimited_group_like_invalid() {
    let mut message = new_builder("editions_unittest.TestDelimited");
    match merge_test("GROUPlike { a: 3 }", &mut message) {
        Ok(()) => panic!("Expected parse exception."),
        Err(e) => assert_eq!(
            e.get_message(),
            "1:1: Input contains unknown fields and/or extensions:\n\
             1:1:\teditions_unittest.TestDelimited.GROUPlike"
        ),
    }
}

#[test]
fn test_parse_delimited_group_like_invalid_extension() {
    // PORT: Java merges with a registry holding only `editions_unittest.grouplike`; the name
    // `editions_unittest.GroupLike` is not in it, so the lookup fails as it does without a
    // registry (TextFormat.java:2191 TextFormat.Parser.mergeField, the unknown-extension branch).
    let mut message = new_builder("editions_unittest.TestDelimited");
    match merge_test("[editions_unittest.GroupLike] { a: 2 }", &mut message) {
        Ok(()) => panic!("Expected parse exception."),
        Err(e) => assert_eq!(
            e.get_message(),
            "1:20: Input contains unknown fields and/or extensions:\n\
             1:20:\teditions_unittest.TestDelimited.[editions_unittest.GroupLike]"
        ),
    }
}

#[test]
fn test_parse_delimited() {
    let mut message = new_builder("editions_unittest.TestDelimited");
    merge_test("notgrouplike { b: 3 }", &mut message).unwrap();
    let want = set(
        new_builder("editions_unittest.TestDelimited"),
        "notgrouplike",
        Value::Message(set(
            new_builder("editions_unittest.TestDelimited.GroupLike"),
            "b",
            Value::Int(3),
        )),
    );
    assert!(message.java_equals(&want), "{message:?}");
}

#[test]
fn test_parse_delimited_invalid() {
    let mut message = new_builder("editions_unittest.TestDelimited");
    match merge_test("NotGroupLike { a: 3 }", &mut message) {
        Ok(()) => panic!("Expected parse exception."),
        Err(e) => assert_eq!(
            e.get_message(),
            "1:1: Input contains unknown fields and/or extensions:\n\
             1:1:\teditions_unittest.TestDelimited.NotGroupLike"
        ),
    }
}

#[test]
fn test_parse_delimited_invalid_scope() {
    let mut message = new_builder("editions_unittest.TestDelimited");
    match merge_test("NotGroupLikeScope { a: 3 }", &mut message) {
        Ok(()) => panic!("Expected parse exception."),
        Err(e) => assert_eq!(
            e.get_message(),
            "1:1: Input contains unknown fields and/or extensions:\n\
             1:1:\teditions_unittest.TestDelimited.NotGroupLikeScope"
        ),
    }
}

#[test]
fn test_oneof_text_format() {
    let mut builder = new_builder("proto2_unittest.TestOneof2");
    set_oneof(&mut builder);
    let message = builder;
    let mut dest = new_builder("proto2_unittest.TestOneof2");
    merge_test(
        &printer()
            .escaping_non_ascii(false)
            .print_dynamic_to_string(&message),
        &mut dest,
    )
    .unwrap();
    assert_oneof_set(&dest);
}

#[test]
fn test_oneof_overwrite_forbidden() {
    // PORT: Java merges with `TestUtil.getFullExtensionRegistry()`; the input names no
    // extension, so the registry does not change the result.
    let input = "foo_string: \"stringvalue\" foo_int: 123";
    let mut builder = new_builder("proto2_unittest.TestOneof2");
    match parser_with_overwrite_forbidden().merge_dynamic(input, &mut builder) {
        Ok(()) => panic!("Expected parse exception."),
        Err(e) => assert_eq!(
            e.get_message(),
            "1:34: Field \"proto2_unittest.TestOneof2.foo_int\" \
             is specified along with field \"proto2_unittest.TestOneof2.foo_string\", \
             another member of oneof \"foo\"."
        ),
    }
}

#[test]
fn test_oneof_overwrite_allowed() {
    // PORT: as in test_oneof_overwrite_forbidden, the registry Java passes is not needed.
    let input = "foo_string: \"stringvalue\" foo_int: 123";
    let mut builder = new_builder("proto2_unittest.TestOneof2");
    // `DEFAULT_PARSER`: `TextFormat.Parser.newBuilder().build()`.
    Parser::new_builder()
        .build()
        .merge_dynamic(input, &mut builder)
        .unwrap();
    // Only the last value sticks.
    let oneof = builder;
    assert!(!oneof.has_field(field_of(&oneof, "foo_string")));
    assert!(oneof.has_field(field_of(&oneof, "foo_int")));
}

#[test]
fn test_map_text_format() {
    let mut message = new_builder("map_test.TestMap");
    for (key, value) in [(10, "apple"), (20, "banana"), (30, "cherry")] {
        message = put(
            message,
            "int32_to_string_field",
            Value::Int(key),
            Value::String(value.as_bytes().to_vec()),
        );
    }
    let text = printer()
        .escaping_non_ascii(false)
        .print_dynamic_to_string(&message);
    {
        let mut dest = new_builder("map_test.TestMap");
        merge_test(&text, &mut dest).unwrap();
        assert!(dest.java_equals(&message), "{dest:?}");
    }
    {
        let mut dest = new_builder("map_test.TestMap");
        parser_with_overwrite_forbidden()
            .merge_dynamic(&text, &mut dest)
            .unwrap();
        assert!(dest.java_equals(&message), "{dest:?}");
    }
}

#[test]
fn test_map_duplicate_keys() {
    let input = "int32_to_int32_field: {\n  key: 1\n  value: 1\n}\n\
                 int32_to_int32_field: {\n  key: -2147483647\n  value: 5\n}\n\
                 int32_to_int32_field: {\n  key: 1\n  value: -1\n}\n";
    let msg = parse_test(input, "map_test.TestMap").unwrap();
    let i1 = map_get(&msg, "int32_to_int32_field", &Value::Int(1)).unwrap();
    let msg2 = parse_test(&printer().print_dynamic_to_string(&msg), "map_test.TestMap").unwrap();
    let i2 = map_get(&msg2, "int32_to_int32_field", &Value::Int(1)).unwrap();
    assert_eq!(i1, i2);
}

#[test]
fn test_map_short_form() {
    let text = "string_to_int32_field [{ key: 'x' value: 10 }, { key: 'y' value: 20 }]\n\
                int32_to_message_field \
                [{ key: 1 value { value: 100 } }, { key: 2 value: { value: 200 } }]\n";
    let mut dest = new_builder("map_test.TestMap");
    parser_with_overwrite_forbidden()
        .merge_dynamic(text, &mut dest)
        .unwrap();
    let message = dest;
    assert_eq!(message.get_by_name("string_to_int32_field").len(), 2);
    assert_eq!(message.get_by_name("int32_to_message_field").len(), 2);
    assert_eq!(
        map_get(
            &message,
            "string_to_int32_field",
            &Value::String(b"x".to_vec())
        ),
        Some(Value::Int(10))
    );
    match map_get(&message, "int32_to_message_field", &Value::Int(2)) {
        Some(Value::Message(value)) => assert_eq!(value.get_by_name("value"), [Value::Int(200)]),
        other => panic!("{other:?}"),
    }
}

#[test]
fn test_map_short_form_empty() {
    let text = "string_to_int32_field []\nint32_to_message_field: []\n";
    let mut dest = new_builder("map_test.TestMap");
    parser_with_overwrite_forbidden()
        .merge_dynamic(text, &mut dest)
        .unwrap();
    let message = dest;
    assert!(message.get_by_name("string_to_int32_field").is_empty());
    assert!(message.get_by_name("int32_to_message_field").is_empty());
}

#[test]
fn test_map_short_form_trailing_comma() {
    let text = "string_to_int32_field [{ key: 'x' value: 10 }, ]\n";
    let mut dest = new_builder("map_test.TestMap");
    match parser_with_overwrite_forbidden().merge_dynamic(text, &mut dest) {
        Ok(()) => panic!("Expected parse exception."),
        Err(e) => assert_eq!(e.get_message(), "1:48: Expected \"{\"."),
    }
}

#[test]
fn test_map_overwrite() {
    let text = "int32_to_int32_field { key: 1 value: 10 }\n\
                int32_to_int32_field { key: 2 value: 20 }\n\
                int32_to_int32_field { key: 1 value: 30 }\n";

    {
        // With default parser, last value set for the key holds.
        let mut builder = new_builder("map_test.TestMap");
        Parser::new_builder()
            .build()
            .merge_dynamic(text, &mut builder)
            .unwrap();
        let map = builder;
        assert_eq!(map_size(&map, "int32_to_int32_field"), 2);
        assert_eq!(
            map_get(&map, "int32_to_int32_field", &Value::Int(1)),
            Some(Value::Int(30))
        );
    }

    {
        // With overwrite forbidden, same behavior.
        // TODO: Expect parse exception here.
        let mut builder = new_builder("map_test.TestMap");
        parser_with_overwrite_forbidden()
            .merge_dynamic(text, &mut builder)
            .unwrap();
        let map = builder;
        assert_eq!(map_size(&map, "int32_to_int32_field"), 2);
        assert_eq!(
            map_get(&map, "int32_to_int32_field", &Value::Int(1)),
            Some(Value::Int(30))
        );
    }

    {
        // With overwrite forbidden and a dynamic message, same behavior.
        // TODO: Expect parse exception here.
        let mut builder = new_builder("map_test.TestMap");
        parser_with_overwrite_forbidden()
            .merge_dynamic(text, &mut builder)
            .unwrap();
        // `TestMap.parseFrom(builder.build().toByteString(), getEmptyRegistry())`.
        let map =
            DynamicMessage::parse_from(builder.get_descriptor_for_type(), &builder.to_byte_array())
                .unwrap();
        assert_eq!(map_size(&map, "int32_to_int32_field"), 2);
        assert_eq!(
            map_get(&map, "int32_to_int32_field", &Value::Int(1)),
            Some(Value::Int(30))
        );
    }
}

#[test]
fn test_map_dynamic_message() {
    let mut message = new_builder("map_test.TestMap");
    for (key, value) in [(30, "cherry"), (10, "apple"), (20, "banana")] {
        message = put(
            message,
            "int32_to_string_field",
            Value::Int(key),
            string(value),
        );
    }
    // `DynamicMessage.parseFrom(TestMap.getDescriptor(), message.toByteString(),
    // ExtensionRegistry.getEmptyRegistry())`.
    let dynamic =
        DynamicMessage::parse_from(message.get_descriptor_for_type(), &message.to_byte_array())
            .unwrap();
    assert_eq!(
        printer().print_dynamic_to_string(&dynamic),
        printer().print_dynamic_to_string(&message)
    );
}

// testMapKeyAdapterComparison (TextFormatTest.java:2005) and
// testMapKeyAdapterComparisonInvalidType (TextFormatTest.java:2033) test the private
// TextFormat.Printer.MapEntryAdapter; they are unit tests in src/text_format/printer.rs.

#[test]
#[ignore = "not applicable (root, 2026-12-13, no Bazel caller): TextFormatParseInfoTree; TextFormat.java:1983 TextFormat.Parser.Builder.setParseInfoTreeBuilder; default path (no tree builder; nothing is recorded, so there is no output to compare): every parse test, e.g. test_parse"]
fn test_parse_info_tree_building() {
    // protobuf-java 33.4 TextFormatTest.java:2045 testParseInfoTreeBuilding.
}

#[test]
fn test_sort_map_fields() {
    let mut message = new_builder("map_test.TestMap");
    for (key, value) in [("cherry", 30), ("banana", 20), ("apple", 10)] {
        message = put(
            message,
            "string_to_int32_field",
            Value::String(key.as_bytes().to_vec()),
            Value::Int(value),
        );
    }
    for (key, value) in [(30, "cherry"), (20, "banana"), (10, "apple")] {
        message = put(
            message,
            "int32_to_string_field",
            Value::Int(key),
            Value::String(value.as_bytes().to_vec()),
        );
    }
    let text = "int32_to_string_field {\n  key: 10\n  value: \"apple\"\n}\n\
                int32_to_string_field {\n  key: 20\n  value: \"banana\"\n}\n\
                int32_to_string_field {\n  key: 30\n  value: \"cherry\"\n}\n\
                string_to_int32_field {\n  key: \"apple\"\n  value: 10\n}\n\
                string_to_int32_field {\n  key: \"banana\"\n  value: 20\n}\n\
                string_to_int32_field {\n  key: \"cherry\"\n  value: 30\n}\n";
    assert_eq!(printer().print_dynamic_to_string(&message), text);
}

#[test]
fn test_preserves_floating_point_negative0() {
    let mut message = new_builder("proto3_unittest.TestAllTypes");
    message = set(message, "optional_float", Value::Float(-0.0));
    message = set(message, "optional_double", Value::Double(-0.0));
    assert_eq!(
        printer().print_dynamic_to_string(&message),
        "optional_float: -0.0\noptional_double: -0.0\n"
    );
}

#[test]
fn test_default_recursion_limit() {
    let depth100 = printer().print_dynamic_to_string(&make_recursive_message(100));
    let depth101 = printer().print_dynamic_to_string(&make_recursive_message(101));
    parse_test(&depth100, "proto2_unittest.TestRecursiveMessage").unwrap();
    assert_too_deep(parse_test(&depth101, "proto2_unittest.TestRecursiveMessage").map(|_| ()));
}

#[test]
fn test_recursion_limit_with_unknown_fields() {
    let parser = Parser::new_builder()
        .set_allow_unknown_fields(true)
        .set_recursion_limit(2)
        .build();
    let mut depth2 = new_builder("proto2_unittest.TestRecursiveMessage");
    parser
        .merge_dynamic("u { u { i: 0 } }", &mut depth2)
        .unwrap();
    let mut depth3 = new_builder("proto2_unittest.TestRecursiveMessage");
    assert_too_deep(parser.merge_dynamic("u { u { u { } } }", &mut depth3));
}

#[test]
fn test_recursion_limit_with_known_and_unknown_fields() {
    let parser = Parser::new_builder()
        .set_allow_unknown_fields(true)
        .set_recursion_limit(2)
        .build();
    let mut depth2 = new_builder("proto2_unittest.TestRecursiveMessage");
    parser
        .merge_dynamic("a { u { i: 0 } }", &mut depth2)
        .unwrap();
    let mut depth3 = new_builder("proto2_unittest.TestRecursiveMessage");
    assert_too_deep(parser.merge_dynamic("a { u { u { } } }", &mut depth3));
}

#[test]
fn test_recursion_limit_with_any() {
    let parser = Parser::new_builder()
        .set_recursion_limit(2)
        .set_type_registry(type_registry_of("proto2_unittest.TestAllTypes"))
        .build();
    let mut depth2 = new_builder("any_test.TestAny");
    parser
        .merge_dynamic(
            "value { [type.googleapis.com/proto2_unittest.TestAllTypes] { optional_int32: 1 } }",
            &mut depth2,
        )
        .unwrap();
    let mut depth3 = new_builder("any_test.TestAny");
    assert_too_deep(parser.merge_dynamic(
        "value { [type.googleapis.com/proto2_unittest.TestAllTypes] { optional_nested_message {\
         } } }",
        &mut depth3,
    ));
}

#[test]
fn test_recursion_limit_with_top_level_any() {
    let parser = Parser::new_builder()
        .set_recursion_limit(2)
        .set_type_registry(type_registry_of("proto2_unittest.TestRecursiveMessage"))
        .build();
    // `Any.newBuilder()`: the runtime's `google.protobuf.Any`, here the one of [`pool`].
    let any = || DynamicMessage::for_type_name("google.protobuf.Any").unwrap();
    let mut depth2 = any();
    parser
        .merge_dynamic(
            "[type.googleapis.com/proto2_unittest.TestRecursiveMessage] { a { i: 0 } }",
            &mut depth2,
        )
        .unwrap();
    let mut depth3 = any();
    assert_too_deep(parser.merge_dynamic(
        "[type.googleapis.com/proto2_unittest.TestRecursiveMessage] { a { a { i: 0 } } }",
        &mut depth3,
    ));
}

/// A hexadecimal literal in a double or float field: `Double.parseDouble` and
/// `Float.parseFloat` (`FloatingDecimal.parseHexString`) of the oracle's JDK 25, as raw bits.
#[test]
fn hex_floating_point_literals_round_as_java() {
    let cases: [(&str, u64, u32); 33] = [
        ("0x1p0", 0x3ff0000000000000, 0x3f800000),
        ("0x1.8p1", 0x4008000000000000, 0x40400000),
        ("-0x1.8p1", 0xc008000000000000, 0xc0400000),
        ("0X.8P1", 0x3ff0000000000000, 0x3f800000),
        ("0x1.p-2", 0x3fd0000000000000, 0x3e800000),
        ("0x0.0p5", 0x0, 0x0),
        ("-0x0p0", 0x8000000000000000, 0x80000000),
        ("0x1.fffffffffffffp1023", 0x7fefffffffffffff, 0x7f800000),
        ("0x1.fffffffffffff8p1023", 0x7ff0000000000000, 0x7f800000),
        ("0x1p1024", 0x7ff0000000000000, 0x7f800000),
        ("0x1p-1022", 0x10000000000000, 0x0),
        ("0x1p-1074", 0x1, 0x0),
        ("0x1p-1075", 0x0, 0x0),
        ("0x1.0000000000001p-1075", 0x1, 0x0),
        ("0x0.0000000000001p-1022", 0x1, 0x0),
        ("0x1.00000000000008p0", 0x3ff0000000000000, 0x3f800000),
        ("0x1.00000000000018p0", 0x3ff0000000000002, 0x3f800000),
        (
            "0x1.000000000000080000001p0",
            0x3ff0000000000001,
            0x3f800000,
        ),
        ("0x123456789abcdef0123p-20", 0x43323456789abcdf, 0x5991a2b4),
        ("0x1p2147483647", 0x7ff0000000000000, 0x7f800000),
        ("0x1p2147483648", 0x7ff0000000000000, 0x7f800000),
        ("-0x1p-2147483648", 0x8000000000000000, 0x80000000),
        ("0x00001.0p0d", 0x3ff0000000000000, 0x3f800000),
        ("0x1.000001p0f", 0x3ff0000010000000, 0x3f800000),
        ("0x1.0000018p0", 0x3ff0000018000000, 0x3f800001),
        ("0x1p-149", 0x36a0000000000000, 0x1),
        ("0x1p-150", 0x3690000000000000, 0x0),
        ("0x1.000001p-150", 0x3690000010000000, 0x1),
        ("0x1.fffffep127", 0x47efffffe0000000, 0x7f7fffff),
        ("0x1.ffffffp127", 0x47effffff0000000, 0x7f800000),
        ("0x1p128", 0x47f0000000000000, 0x7f800000),
        ("0x1.fffffefp-127", 0x380fffffef000000, 0x800000),
        ("0xffffffp-150", 0x380fffffe0000000, 0x800000),
    ];
    let double_value: &'static _ = pool()
        .find_message_type_by_name("google.protobuf.DoubleValue")
        .expect("DoubleValue");
    let float_value: &'static _ = pool()
        .find_message_type_by_name("google.protobuf.FloatValue")
        .expect("FloatValue");
    for (literal, double_bits, float_bits) in cases {
        let mut d = DynamicMessage::new(double_value);
        get_parser()
            .merge_dynamic(&format!("value: {literal}"), &mut d)
            .unwrap_or_else(|e| panic!("{literal}: {e}"));
        let got = match d.get_all_fields().first().map(|(_, v)| v.first()) {
            Some(Some(Value::Double(v))) => v.to_bits(),
            // A zero is the default value, which is not set.
            None => 0,
            other => panic!("{literal}: {other:?}"),
        };
        assert_eq!(got, double_bits, "double {literal}");
        let mut f = DynamicMessage::new(float_value);
        get_parser()
            .merge_dynamic(&format!("value: {literal}"), &mut f)
            .unwrap_or_else(|e| panic!("{literal}: {e}"));
        let got = match f.get_all_fields().first().map(|(_, v)| v.first()) {
            Some(Some(Value::Float(v))) => v.to_bits(),
            None => 0,
            other => panic!("{literal}: {other:?}"),
        };
        assert_eq!(got, float_bits, "float {literal}");
    }
}
