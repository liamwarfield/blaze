//! `JsonFormat.parser()` on values where Java reaches Gson's `JsonElement.getAsString()` with
//! something other than a primitive, and `ParserImpl.parseFieldValue`'s JSON-object check.
//! Inputs: `data/json_parse_errors/cases.txt`. Expected results: `expected.txt`, what the
//! oracle's JDK and server jar (protobuf-java-util and Gson) give, recorded by
//! `scripts/json-parse-errors/record`.

use std::panic::{AssertUnwindSafe, catch_unwind};

use blaze_protos::JavaMessage;
use blaze_protos::build_event_stream::{ActionExecuted, File, TestSummary};
use blaze_protos::google::protobuf::{
    Any, BoolValue, BytesValue, DoubleValue, FieldMask, FloatValue, Int32Value, StringValue,
    Timestamp,
};
use blaze_protos::json::JsonFormat;

/// What `JsonParseErrors.java` prints for one case: `ok <printed message>` or `err <message>`.
fn run<M: JavaMessage>(json: &str, ignoring: bool) -> String {
    let mut parser = JsonFormat::parser();
    if ignoring {
        parser = parser.ignoring_unknown_fields();
    }
    let mut m = M::default();
    match parser.merge(json, &mut m) {
        Ok(()) => {
            let printed = JsonFormat::printer()
                .omitting_insignificant_whitespace()
                .print(&m)
                .unwrap();
            format!("ok\t{}", escape(&printed))
        }
        Err(e) => format!("err\t{}", escape(e.get_message())),
    }
}

/// `JsonParseErrors.esc`.
fn escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}

fn run_type(ty: &str, json: &str, ignoring: bool) -> String {
    match ty {
        "TestSummary" => run::<TestSummary>(json, ignoring),
        "ActionExecuted" => run::<ActionExecuted>(json, ignoring),
        "File" => run::<File>(json, ignoring),
        "FieldMask" => run::<FieldMask>(json, ignoring),
        "Any" => run::<Any>(json, ignoring),
        "Int32Value" => run::<Int32Value>(json, ignoring),
        "BoolValue" => run::<BoolValue>(json, ignoring),
        "StringValue" => run::<StringValue>(json, ignoring),
        "BytesValue" => run::<BytesValue>(json, ignoring),
        "FloatValue" => run::<FloatValue>(json, ignoring),
        "DoubleValue" => run::<DoubleValue>(json, ignoring),
        "Timestamp" => run::<Timestamp>(json, ignoring),
        _ => panic!("no message type {ty} in this test"),
    }
}

/// (type, JSON, Blaze's result) of the cases where only F9 makes Blaze differ: Java writes the
/// number as it stands in the input (`1e39`).
const F9_NUMBER_TEXT: &[(&str, &str, &str)] =
    &[("FloatValue", "1e39", "err\tOut of range float value: 1e+39")];

#[test]
fn parse_results_match_the_oracle_jdk() {
    let expected = include_str!("data/json_parse_errors/expected.txt");
    let cases = include_str!("data/json_parse_errors/cases.txt");
    let case_count = cases
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .count();
    let mut checked = 0;
    let mut unported = 0;
    let mut known_f9 = 0;
    let mut failures = Vec::new();
    for line in expected.lines() {
        let fields: Vec<&str> = line.splitn(4, '\t').collect();
        let [ty, json, ignoring, want] = fields[..] else {
            panic!("malformed line: {line}");
        };
        let ignoring = ignoring == "1";
        // The kind of line Blaze fails loudly on: a wrapper merged from `null` (Java's
        // `setField(field, null)` throws a NullPointerException whose text the JVM makes up).
        let unported_site = want
            .starts_with("err\tjava.lang.NullPointerException: ")
            .then_some("JsonFormat.ParserImpl.mergeWrapper");
        if let Some(site) = unported_site {
            let panic = catch_unwind(AssertUnwindSafe(|| run_type(ty, json, ignoring)))
                .expect_err("not ported");
            // A `String`, or a `&'static str` when the formatted text is constant.
            let text = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            assert!(
                text.starts_with(&format!("blaze: not ported yet: {site}")),
                "{ty} {json}: {text}"
            );
            unported += 1;
            continue;
        }
        let got = run_type(ty, json, ignoring);
        // F9 (a PORT line at `json.rs` `gson_get_as_string`, root's ruling 2026-12-13): a JSON
        // number in an error text is serde_json's rendering, not Gson's source text. Listed
        // with Blaze's present text, so that the line fails once F9 is repaired.
        if let Some((_, _, blaze_text)) = F9_NUMBER_TEXT
            .iter()
            .find(|(t, j, _)| *t == ty && *j == json)
        {
            assert_eq!(got, *blaze_text, "{ty} {json}: the F9 rendering changed");
            assert_ne!(got, want);
            known_f9 += 1;
            continue;
        }
        if got != want {
            failures.push(format!(
                "{ty} {json} (ignoring={ignoring})\n  java:  {want}\n  blaze: {got}"
            ));
        }
        checked += 1;
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert_eq!(
        checked + unported + known_f9,
        2 * case_count,
        "every case runs twice"
    );
    assert_eq!(known_f9, 2 * F9_NUMBER_TEXT.len());
    // Int32Value from null, run twice.
    assert_eq!(unported, 2, "the unported lines");
}
