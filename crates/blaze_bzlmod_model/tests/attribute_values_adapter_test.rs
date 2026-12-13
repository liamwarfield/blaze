//! Port of `AttributeValuesAdapterTest`.

use blaze_bzlmod_model::gson::{JsonValue, JsonWriter, parse_lenient};
use blaze_bzlmod_model::repo_spec::STRING_ESCAPE_SEQUENCE;
use blaze_bzlmod_model::{AttributeValue, AttributeValues, AttributeValuesAdapter};
use blaze_cmdline::Label;

fn s(v: &str) -> AttributeValue {
    AttributeValue::string(v)
}

#[test]
fn test_attribute_values_adapter() {
    let l1 = Label::parse_canonical_unchecked("@//foo:bar");
    let l2 = Label::parse_canonical_unchecked("@//foo:tar");
    let e = STRING_ESCAPE_SEQUENCE;
    let built = AttributeValues::create([
        ("Integer", AttributeValue::Int(56)),
        ("Boolean", AttributeValue::Bool(false)),
        ("String", s("Hello String")),
        ("StringWithAngleBrackets", s("<Hello>")),
        (
            "LabelLikeString",
            AttributeValue::List(vec![s("@//foo:bar"), s(":baz"), s("@@//baz:quz")]),
        ),
        (
            "StringsWithEscapeSequence",
            AttributeValue::List(vec![
                s(&format!("@@//foo:bar{e}")),
                s(&format!("{e}@@//foo:bar")),
                s(&format!("{e}@@//foo:bar{e}")),
                s(&format!("{e}{e}@@//foo:bar{e}{e}")),
            ]),
        ),
        ("Label", AttributeValue::Label(l1.clone())),
        (
            "ListOfInts",
            AttributeValue::List(vec![AttributeValue::Int(1), AttributeValue::Int(2)]),
        ),
        (
            "ListOfLabels",
            AttributeValue::List(vec![
                AttributeValue::Label(l1.clone()),
                AttributeValue::Label(l2.clone()),
            ]),
        ),
        (
            "ListOfStrings",
            AttributeValue::List(vec![s("Hello"), s("There!")]),
        ),
        (
            "DictOfLabel-String",
            AttributeValue::Dict(vec![
                (AttributeValue::Label(l1), s("Label#1")),
                (AttributeValue::Label(l2), s("Label#2")),
            ]),
        ),
    ]);
    let mut writer = JsonWriter::new(false);
    AttributeValuesAdapter::write(&mut writer, &built);
    let json_string = writer.into_string();
    let attribute_values =
        AttributeValuesAdapter::read(&parse_lenient(&json_string).unwrap().unwrap()).unwrap();

    // The JSON string does not contain any escaped angle brackets.
    assert!(!json_string.contains("\\u003c"));
    // "Hello String" is preserved as is.
    assert!(json_string.contains(":\"Hello String\""));
    assert_eq!(attribute_values, built);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapterTest.java:95 AttributeValuesAdapterTest.testTuple
#[test]
fn test_tuple() {
    let built =
        AttributeValues::create([("Tuple", AttributeValue::Tuple(vec![s("bzl"), s("mod")]))]);
    let mut writer = JsonWriter::new(false);
    AttributeValuesAdapter::write(&mut writer, &built);
    let json_string = writer.into_string();
    let attribute_values =
        AttributeValuesAdapter::read(&parse_lenient(&json_string).unwrap().unwrap()).unwrap();
    // containsExactly("Tuple", StarlarkList.of(Mutability.IMMUTABLE, "bzl", "mod")).
    assert_eq!(attribute_values.attributes().len(), 1);
    assert_eq!(
        attribute_values.get("Tuple"),
        Some(&AttributeValue::List(vec![s("bzl"), s("mod")]))
    );
    // Tuple.equals: a list of the same items is not the tuple.
    assert_ne!(attribute_values.get("Tuple"), built.get("Tuple"));
}

/// Not in the Java test class. Internal strings (`é`, `🐷`, the byte FF, a label-like string)
/// are written as Unicode JSON (`internalToUnicode`) and read back as internal strings
/// (`unicodeToInternal`). The JSON forms are those of the oracle's lockfile
/// (`tests/data/bytes-B1.MODULE.bazel.lock`, attributes of `ext_repo`).
#[test]
fn test_attribute_values_adapter_non_ascii() {
    let internal = |t: &str| blaze_util::string_encoding::latin1_decode(t.as_bytes()).into_owned();
    let e = internal("é");
    let pig = internal("🐷");
    let built = AttributeValues::create([
        ("s", s(&format!("{e}{pig}"))),
        (
            "l",
            AttributeValue::List(vec![s(&e), s(&pig), s(&format!("@@not_a_label_{e}"))]),
        ),
        ("d", AttributeValue::Dict(vec![(s(&e), s(&pig))])),
        ("x", s("\u{ff}")),
    ]);
    let mut writer = JsonWriter::new(false);
    AttributeValuesAdapter::write(&mut writer, &built);
    let json_string = writer.into_string();
    assert_eq!(
        json_string,
        "{\"s\":\"é🐷\",\"l\":[\"é\",\"🐷\",\"'@@not_a_label_é'\"],\"d\":{\"é\":\"🐷\"},\"x\":\"\u{fffd}\"}"
    );
    let read =
        AttributeValuesAdapter::read(&parse_lenient(&json_string).unwrap().unwrap()).unwrap();
    assert_eq!(read.get("s"), built.get("s"));
    assert_eq!(read.get("l"), built.get("l"));
    assert_eq!(read.get("d"), built.get("d"));
    // FF is not UTF-8: it was written as U+FFFD and reads back as that char's UTF-8 bytes.
    assert_eq!(read.get("x"), Some(&s("\u{ef}\u{bf}\u{bd}")));
}

// Review 2026-12-03-ports-52a TA-1: the oracle's crash text (case `mv4`, a tag int beyond 32
// bits): "Caused by: java.lang.IllegalArgumentException: Unable to parse StarlarkInt to Integer:
// got 99999999999999999999999 for serialization into the lockfile, want value in signed 32-bit
// range" (EvalException.toString is its message, EvalException.java:135).
#[test]
#[should_panic(
    expected = "IllegalArgumentException: Unable to parse StarlarkInt to Integer: got \
                99999999999999999999999 for serialization into the lockfile, want value in \
                signed 32-bit range"
)]
fn serialize_int_beyond_64_bits() {
    AttributeValuesAdapter::serialize_object(&AttributeValue::Other {
        repr: "99999999999999999999999".to_owned(),
        type_name: "int".to_owned(),
    });
}

#[test]
#[should_panic(
    expected = "IllegalArgumentException: Unable to parse StarlarkInt to Integer: got \
                2147483648 for serialization into the lockfile, want value in signed 32-bit range"
)]
fn serialize_int_beyond_32_bits() {
    AttributeValuesAdapter::serialize_object(&AttributeValue::Int(2147483648));
}

// TA-2: oracle `ext.tag(s = 1.5)`: "Caused by: java.lang.IllegalArgumentException: Unsupported
// type: class net.starlark.java.eval.StarlarkFloat" (AttributeValuesAdapter.java:105).
#[test]
#[should_panic(expected = "IllegalArgumentException: Unsupported type: class \
                net.starlark.java.eval.StarlarkFloat")]
fn serialize_float() {
    AttributeValuesAdapter::serialize_object(&AttributeValue::Other {
        repr: "1.5".to_owned(),
        type_name: "float".to_owned(),
    });
}

// Tag values that `AttributeValues.create(kwargs)` keeps as they are; the oracle's texts and
// results (~/.cache/blaze/work/server-5/tagtypes-oracle-primed.txt and tagtypes-oracle-keys.txt,
// usages hashed against an existing lockfile entry). No Java tests.

fn other(repr: &str, type_name: &str) -> AttributeValue {
    AttributeValue::Other {
        repr: repr.to_owned(),
        type_name: type_name.to_owned(),
    }
}

fn panic_message(f: impl FnOnce()) -> String {
    let p = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).expect_err("a panic");
    p.downcast_ref::<String>()
        .cloned()
        .or_else(|| p.downcast_ref::<&str>().map(|m| m.to_string()))
        .unwrap_or_default()
}

/// A RangeList is an Iterable: its ints, as an array (`ext.t(il = range(3))`).
#[test]
fn serialize_range() {
    let range = |start, stop, step| {
        AttributeValuesAdapter::serialize_object(&AttributeValue::Range { start, stop, step })
    };
    let ints =
        |v: &[i32]| JsonValue::Array(v.iter().map(|i| JsonValue::Number(i.to_string())).collect());
    assert_eq!(range(0, 3, 1), ints(&[0, 1, 2]));
    assert_eq!(range(5, 0, -2), ints(&[5, 3, 1]));
    assert_eq!(range(3, 3, 1), ints(&[]));
    assert_eq!(range(0, 10, 4), ints(&[0, 4, 8]));
    assert_eq!(
        range(i32::MIN, i32::MIN + 2, 1),
        ints(&[i32::MIN, i32::MIN + 1])
    );
}

/// A StarlarkSet is an Iterable: its elements in order (`ext.t(il = set([1, 2]))`).
#[test]
fn serialize_set() {
    assert_eq!(
        AttributeValuesAdapter::serialize_object(&AttributeValue::Set(vec![
            AttributeValue::Int(1),
            AttributeValue::Int(2)
        ])),
        JsonValue::Array(vec![
            JsonValue::Number("1".to_owned()),
            JsonValue::Number("2".to_owned())
        ])
    );
}

/// "Unsupported type: " + obj.getClass() for built-in functions (`len`, `module`, `"a".upper`),
/// extension proxies, tag callables, repo rule proxies and floats, also inside a dict
/// (`{"k": 1.5}`) or a list (`[1.5]`).
#[test]
fn serialize_unsupported_types() {
    let unsupported = |v: AttributeValue| {
        panic_message(move || {
            AttributeValuesAdapter::serialize_object(&v);
        })
    };
    let text = |class: &str| format!("IllegalArgumentException: Unsupported type: class {class}");
    assert_eq!(
        unsupported(other(
            "<built-in function len>",
            "builtin_function_or_method"
        )),
        text("net.starlark.java.eval.BuiltinFunction")
    );
    assert_eq!(
        unsupported(other("<unknown object ...>", "module_extension_proxy")),
        text("com.google.devtools.build.lib.bazel.bzlmod.ModuleFileGlobals$ModuleExtensionProxy")
    );
    assert_eq!(
        unsupported(other("<unknown object ...>", "TagCallable")),
        text(
            "com.google.devtools.build.lib.bazel.bzlmod.ModuleFileGlobals$ModuleExtensionProxy$TagCallable"
        )
    );
    assert_eq!(
        unsupported(other("<unknown object ...>", "repo_rule_proxy")),
        text("com.google.devtools.build.lib.bazel.bzlmod.ModuleFileGlobals$RepoRuleProxy")
    );
    assert_eq!(
        unsupported(AttributeValue::Dict(vec![(
            AttributeValue::String("k".to_owned()),
            other("1.5", "float")
        )])),
        text("net.starlark.java.eval.StarlarkFloat")
    );
    assert_eq!(
        unsupported(AttributeValue::List(vec![other("1.5", "float")])),
        text("net.starlark.java.eval.StarlarkFloat")
    );
}

/// `(String) obj` for a dict key that is neither a string nor a label: the JVM's
/// ClassCastException text for the key's class.
#[test]
fn serialize_dict_keys_that_are_not_strings() {
    let key = |k: AttributeValue| {
        panic_message(move || {
            AttributeValuesAdapter::serialize_object(&AttributeValue::Dict(vec![(
                k,
                AttributeValue::String("a".to_owned()),
            )]));
        })
    };
    let app = |class: &str| {
        format!(
            "ClassCastException: class {class} cannot be cast to class java.lang.String ({class} \
             is in unnamed module of loader 'app'; java.lang.String is in module java.base of \
             loader 'bootstrap')"
        )
    };
    assert_eq!(
        key(AttributeValue::Int(1)),
        app("net.starlark.java.eval.StarlarkInt$Int32")
    );
    assert_eq!(
        key(AttributeValue::Int(99999999999)),
        app("net.starlark.java.eval.StarlarkInt$Int64")
    );
    assert_eq!(
        key(other("999999999999999999999", "int")),
        app("net.starlark.java.eval.StarlarkInt$Big")
    );
    assert_eq!(
        key(AttributeValue::None),
        app("net.starlark.java.eval.NoneType")
    );
    assert_eq!(
        key(AttributeValue::Tuple(vec![AttributeValue::Int(1)])),
        app("net.starlark.java.eval.SingletonTuple")
    );
    assert_eq!(
        key(AttributeValue::Tuple(vec![
            AttributeValue::Int(1),
            AttributeValue::Int(2)
        ])),
        app("net.starlark.java.eval.RegularTuple")
    );
    assert_eq!(
        key(other("1.5", "float")),
        app("net.starlark.java.eval.StarlarkFloat")
    );
    assert_eq!(
        key(AttributeValue::Bool(true)),
        "ClassCastException: class java.lang.Boolean cannot be cast to class java.lang.String \
         (java.lang.Boolean and java.lang.String are in module java.base of loader 'bootstrap')"
    );
}
