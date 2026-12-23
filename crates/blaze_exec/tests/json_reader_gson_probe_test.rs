//! The worker protocol's JSON reader on the cases of `scripts/exec/gson-lenient-probe`: each
//! case's reader calls run on `JsonReader` over the case's bytes and print as the probe prints
//! them. The expected lines are the probe's output: Bazel's own Gson 2.11.0 (the oracle's
//! A-server.jar), lenient, over a UTF-8 `InputStreamReader` as JsonWorkerProtocol.java:45-46
//! builds it, run on the oracle's embedded JDK on 2026-12-23. `data/gson_lenient_probe/cases.txt`
//! (sha256 67caa999c5cd41651ae838bc2eebe3d62b4b37d3dee0bbcebe214db358e09907) is the probe's input
//! and `out.txt` (sha256 2ff8de389c6a1fa81c88a3a831d5485fd06d9b823786a46946428f7cc7b9012d) its
//! output, copied unchanged.

use blaze_exec::worker::json_reader::{JsonReader, JsonReaderError};
use blaze_exec::worker::recording_input_stream::ByteArrayInputStream;

const CASES: &str = include_str!("data/gson_lenient_probe/cases.txt");
const RESULTS: &str = include_str!("data/gson_lenient_probe/out.txt");

/// The probe's `show`: a Java string in quotes, each UTF-16 unit outside printable ASCII (and
/// each quote and backslash) as `\uXXXX`.
fn show(s: &str) -> String {
    let mut out = String::from("\"");
    for unit in s.encode_utf16() {
        if (0x20..0x7f).contains(&unit) && unit != u16::from(b'\\') && unit != u16::from(b'"') {
            out.push(char::from(unit as u8));
        } else {
            out.push_str(&format!("\\u{unit:04x}"));
        }
    }
    out.push('"');
    out
}

/// The probe's line for an exception: its class name and `show` of its message.
fn exception(e: &JsonReaderError) -> String {
    let java = e.to_java();
    format!(
        "{}: {}",
        java.class_name,
        show(java.message.as_deref().unwrap_or("null"))
    )
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect()
}

/// One case line of the probe's input, run on the port: the probe's output line.
fn run_case(line: &str) -> String {
    let mut parts = line.splitn(3, ' ');
    let name = parts.next().expect("name");
    let ops = parts.next().expect("ops");
    let bytes = parts.next().map(|h| hex(h.trim())).unwrap_or_default();
    let mut reader = JsonReader::new(Box::new(ByteArrayInputStream::new(bytes)));
    let mut out = name.to_string();
    for op in ops.split(',') {
        out.push_str(&format!(" | {op} -> "));
        let result: Result<String, JsonReaderError> = match op {
            "beginObject" => reader.begin_object().map(|_| "ok".to_string()),
            "endObject" => reader.end_object().map(|_| "ok".to_string()),
            "beginArray" => reader.begin_array().map(|_| "ok".to_string()),
            "endArray" => reader.end_array().map(|_| "ok".to_string()),
            "hasNext" => reader.has_next().map(|b| b.to_string()),
            "nextName" => reader.next_name().map(|s| show(&s)),
            "nextString" => reader.next_string().map(|s| show(&s)),
            "nextInt" => reader.next_int().map(|i| i.to_string()),
            "skipValue" => reader.skip_value().map(|_| "ok".to_string()),
            "getPath" => Ok(reader.get_path()),
            "outputBytes" => reader
                .next_string()
                .map(|s| s.bytes().map(|b| format!("{b:02x}")).collect()),
            _ => Ok("unknown op".to_string()),
        };
        match result {
            Ok(text) => out.push_str(&text),
            Err(e) => {
                out.push_str(&exception(&e));
                break;
            }
        }
    }
    out
}

#[test]
fn blaze_only_reader_matches_gson_on_the_probe_cases() {
    let cases: Vec<&str> = CASES
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    let expected: Vec<&str> = RESULTS.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(cases.len(), expected.len(), "one result line per case");
    let mismatches: Vec<String> = cases
        .iter()
        .zip(&expected)
        .filter_map(|(case, want)| {
            let got = run_case(case);
            (got != *want).then(|| format!("want: {want}\n got: {got}"))
        })
        .collect();
    assert!(
        mismatches.is_empty(),
        "{} of {} cases differ from Gson:\n{}",
        mismatches.len(),
        cases.len(),
        mismatches.join("\n")
    );
}
