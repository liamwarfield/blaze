//! Port of `src/test/java/net/starlark/java/eval/PrinterTest.java` on starlark-rust's printing:
//! Java's `Starlark.str` and `Starlark.repr` are `Value::to_str` and `Value::to_repr`, and
//! `Starlark.format(fmt, args...)` / `Starlark.formatWithList(fmt, list)` are the `%` operator
//! with a tuple of the arguments (Java's format does not turn a lone argument into a tuple; the
//! tuple here keeps that).
//!
//! Java also passes raw Java objects to `Starlark.format`: an `Integer` (which `%d` and `%s` take
//! as a Starlark int) and a `Double` (a float), here a Starlark int and float; and `null`, which
//! has no Starlark counterpart (that one assertion is a comment at its place).
// Java: src/test/java/net/starlark/java/eval/PrinterTest.java:35 PrinterTest

use std::fmt;

use allocative::Allocative;
use starlark::any::ProvidesStaticType;
use starlark::starlark_simple_value;
use starlark::values::dict::AllocDict;
use starlark::values::list::AllocList;
use starlark::values::tuple::AllocTuple;
use starlark::values::{Heap, NoSerialize, StarlarkValue, Value, starlark_value};

/// The anonymous `StarlarkValue` whose `repr` and `str` differ.
// Java: src/test/java/net/starlark/java/eval/PrinterTest.java:146 PrinterTest.createObjWithStr
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
struct ObjWithStr;

impl fmt::Display for ObjWithStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<repr marker>")
    }
}

starlark_simple_value!(ObjWithStr);

#[starlark_value(type = "ObjWithStr")]
impl<'v> StarlarkValue<'v> for ObjWithStr {
    fn collect_repr(&self, collector: &mut String) {
        collector.push_str("<repr marker>");
    }

    fn collect_str(&self, collector: &mut String) {
        collector.push_str("<str marker>");
    }
}

// Java: src/test/java/net/starlark/java/eval/PrinterTest.java:37 PrinterTest.str
fn str(v: Value<'_>) -> String {
    v.to_str()
}

/// `Starlark.format(DEFAULT, fmt, args)`: the text, or the `IllegalFormatException` message.
// Java: src/test/java/net/starlark/java/eval/PrinterTest.java:77 PrinterTest.format
// Java: src/test/java/net/starlark/java/eval/PrinterTest.java:81 PrinterTest.formatWithList
fn format<'v>(heap: Heap<'v>, fmt: &str, args: &[Value<'v>]) -> Result<String, String> {
    let tuple = heap.alloc(AllocTuple(args.iter().copied()));
    heap.alloc(fmt)
        .percent(tuple, heap)
        .map(|v| v.unpack_str().expect("a string").to_owned())
        .map_err(|e| e.without_diagnostic().to_string())
}

// Java: src/test/java/net/starlark/java/eval/PrinterTest.java:85 PrinterTest.checkFormatPositionalFails
fn check_format_positional_fails<'v>(
    heap: Heap<'v>,
    error_message: &str,
    fmt: &str,
    args: &[Value<'v>],
) {
    match format(heap, fmt, args) {
        Ok(s) => panic!("expected IllegalFormatException, got {s:?}"),
        Err(e) => assert_eq!(e, error_message),
    }
}

// Java: src/test/java/net/starlark/java/eval/PrinterTest.java:42 PrinterTest.testPrinter
#[test]
fn test_printer() {
    Heap::temp(|heap| {
        let int = |i: i32| heap.alloc(i);
        let s = |x: &str| heap.alloc(x);
        // str and repr differ only for strings at top level.
        let obj = heap.alloc(ObjWithStr);
        assert_eq!(str(obj), "<str marker>");
        assert_eq!(obj.to_repr(), "<repr marker>");

        assert_eq!(str(s("foo\nbar")), "foo\nbar");
        assert_eq!(s("foo\nbar").to_repr(), "\"foo\\nbar\"");
        assert_eq!(str(s("'")), "'");
        assert_eq!(s("'").to_repr(), "\"'\"");
        assert_eq!(str(s("\"")), "\"");
        assert_eq!(s("\"").to_repr(), "\"\\\"\"");
        assert_eq!(str(int(3)), "3");
        assert_eq!(int(3).to_repr(), "3");
        assert_eq!(Value::new_none().to_repr(), "None");

        let list = heap.alloc(AllocList([s("foo"), s("bar")]));
        let tuple = heap.alloc(AllocTuple([s("foo"), s("bar")]));

        let t = heap.alloc(AllocTuple([int(1), list, int(3)]));
        assert_eq!(str(t), "(1, [\"foo\", \"bar\"], 3)");
        assert_eq!(t.to_repr(), "(1, [\"foo\", \"bar\"], 3)");
        let l = heap.alloc(AllocList([int(1), tuple, int(3)]));
        assert_eq!(str(l), "[1, (\"foo\", \"bar\"), 3]");
        assert_eq!(l.to_repr(), "[1, (\"foo\", \"bar\"), 3]");

        let empty_list = heap.alloc(AllocList::EMPTY);
        let dict = heap.alloc(AllocDict([
            (int(1), tuple),
            (int(2), list),
            (s("foo"), empty_list),
        ]));
        assert_eq!(
            str(dict),
            "{1: (\"foo\", \"bar\"), 2: [\"foo\", \"bar\"], \"foo\": []}"
        );
        assert_eq!(
            dict.to_repr(),
            "{1: (\"foo\", \"bar\"), 2: [\"foo\", \"bar\"], \"foo\": []}"
        );
    });
}

/// Java builds a `LinkedHashMap` and converts it with `Starlark.fromJava`; the dict here is made
/// in the same insertion order.
// Java: src/test/java/net/starlark/java/eval/PrinterTest.java:92 PrinterTest.testOutputOrderOfMap
#[test]
fn test_output_order_of_map() {
    Heap::temp(|heap| {
        let int = |i: i32| heap.alloc(i);
        let map = heap.alloc(AllocDict([
            (int(5), int(5)),
            (int(3), int(3)),
            (heap.alloc("foo"), int(42)),
            (int(7), heap.alloc("bar")),
        ]));
        assert_eq!(str(map), "{5: 5, 3: 3, \"foo\": 42, 7: \"bar\"}");
    });
}

/// `format(fmt, args)` that must succeed.
fn ok<'v>(heap: Heap<'v>, fmt: &str, args: &[Value<'v>]) -> String {
    format(heap, fmt, args).expect("formats")
}

// Java: src/test/java/net/starlark/java/eval/PrinterTest.java:103 PrinterTest.testFormatPositional
#[test]
fn test_format_positional() {
    Heap::temp(|heap| {
        let int = |i: i32| heap.alloc(i);
        let s = |x: &str| heap.alloc(x);
        // formatWithList("%s %d", Tuple.of("foo", StarlarkInt.of(3)))
        assert_eq!(ok(heap, "%s %d", &[s("foo"), int(3)]), "foo 3");
        assert_eq!(ok(heap, "%s %d", &[s("foo"), int(3)]), "foo 3");

        // %d allows Integer or StarlarkInt
        assert_eq!(ok(heap, "%d %d", &[int(123), int(456)]), "123 456");

        // Java: format("%s %s %s", StarlarkInt.of(1), null, StarlarkInt.of(3)) is "1 null 3"; a
        // Java null has no Starlark value to pass here.

        // The format does not turn a scalar x into (x); the %-operator does that.
        assert_eq!(ok(heap, "", &[]), "");
        assert_eq!(ok(heap, "%s", &[s("foo")]), "foo");
        assert_eq!(ok(heap, "%s", &[heap.alloc(3.14159f64)]), "3.14159");
        check_format_positional_fails(
            heap,
            "not all arguments converted during string formatting",
            "%s",
            &[int(1), int(2), int(3)],
        );
        assert_eq!(ok(heap, "%%%s", &[s("foo")]), "%foo");
        check_format_positional_fails(
            heap,
            "not all arguments converted during string formatting",
            "%%s",
            &[s("foo")],
        );
        check_format_positional_fails(
            heap,
            "unsupported format character \" \" at index 1 in \"% %s\"",
            "% %s",
            &[s("foo")],
        );
        let list123 = heap.alloc(AllocList([int(1), int(2), int(3)]));
        assert_eq!(ok(heap, "%s", &[list123]), "[1, 2, 3]");
        let tuple123 = heap.alloc(AllocTuple([int(1), int(2), int(3)]));
        assert_eq!(ok(heap, "%s", &[tuple123]), "(1, 2, 3)");
        assert_eq!(ok(heap, "%s", &[heap.alloc(AllocList::EMPTY)]), "[]");
        assert_eq!(ok(heap, "%s", &[heap.alloc(AllocTuple::EMPTY)]), "()");
        assert_eq!(
            ok(heap, "%% %d %r %s", &[int(1), s("2"), s("3")]),
            "% 1 \"2\" 3"
        );

        check_format_positional_fails(
            heap,
            "got string for '%d' format, want int or float",
            "%d",
            &[s("1")],
        );
        check_format_positional_fails(
            heap,
            "unsupported format character \".\" at index 1 in \"%.3g\"",
            "%.3g",
            &[int(1)],
        );
        check_format_positional_fails(
            heap,
            "unsupported format character \".\" at index 1 in \"%.3g\"",
            "%.3g",
            &[int(1), int(2)],
        );
        check_format_positional_fails(
            heap,
            "unsupported format character \".\" at index 1 in \"%.s\"",
            "%.s",
            &[int(1)],
        );
        check_format_positional_fails(
            heap,
            "not enough arguments for format pattern \"%.s\": ()",
            "%.s",
            &[],
        );
    });
}
