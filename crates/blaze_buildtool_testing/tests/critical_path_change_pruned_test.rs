//! Blaze's own test (no Java counterpart): the critical path of a build in which an action is
//! change pruned holds that action as the dependency of the action that ran after it.
//!
//! Guards the forwarding of `ActionChangePrunedEvent` to `CriticalPathComputer.actionChangePruned`
//! (`ExecutionEventCollector` in blaze_buildtool, CriticalPathComputer.java:318, with
//! `Actions.getAction` on the command's graph), and the evaluator's change-pruned callback reaching
//! `ExecutionProgressReceiver.changePruned` (SkyframeExecutor.java:3640). Java's
//! CriticalPathComputerTest.testChangePruning calls the computer directly; nothing in Java's tests
//! drives the event through a build.
//!
//! Oracle (`~/.cache/blaze/work/exec-6/cp-prune/probe.sh`, `out-oracle.txt`, 2026-12-13, two runs
//! alike): genrules `a` (`in.txt` → `a.out`, constant), `b` (`a.out` → `b.out`) and `c`
//! (`b.out`, `c.txt` → `c.out`, `sleep 1`); after `touch in.txt` and an edit of `c.txt`, `a` is an
//! action cache hit, `b` is change pruned and `c` runs; the BEP build tool log "critical path" is
//! `Critical Path: 1.01s, …` then `  1.01s action 'Executing genrule //:c'`,
//! `  0.00s action 'Executing genrule //:b'`, `  0.00s action 'Executing genrule //:a'`.
//! The test compares the components' action strings, not their times.

use blaze_buildtool_testing::BuildIntegrationTestCase;

/// The BUILD file of the oracle's workspace.
const BUILD: &[&str] = &[
    "genrule(",
    "    name = \"a\",",
    "    srcs = [\"in.txt\"],",
    "    outs = [\"a.out\"],",
    "    cmd = \"echo constant > $@\",",
    ")",
    "",
    "genrule(",
    "    name = \"b\",",
    "    srcs = [\":a.out\"],",
    "    outs = [\"b.out\"],",
    "    cmd = \"cat $< > $@\",",
    ")",
    "",
    "genrule(",
    "    name = \"c\",",
    "    srcs = [\":b.out\", \"c.txt\"],",
    "    outs = [\"c.out\"],",
    "    cmd = \"sleep 1; cat $(SRCS) > $@\",",
    ")",
];

/// Standard base64 (the JSON form of the proto's `bytes`), padding included.
fn base64_decode(s: &str) -> Vec<u8> {
    let value = |c: u8| -> u32 {
        match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a') as u32 + 26,
            b'0'..=b'9' => (c - b'0') as u32 + 52,
            b'+' => 62,
            b'/' => 63,
            _ => panic!("not base64: {c}"),
        }
    };
    let mut out = Vec::new();
    for chunk in s.as_bytes().chunks(4) {
        let n = chunk.iter().filter(|&&c| c != b'=').count();
        let mut v = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            v |= if c == b'=' { 0 } else { value(c) } << (18 - 6 * i);
        }
        out.extend_from_slice(&v.to_be_bytes()[1..n]);
    }
    out
}

/// The "critical path" build tool log of the BEP JSON file `path`.
fn critical_path_log(path: &std::path::Path) -> String {
    let text = std::fs::read_to_string(path).expect("the BEP JSON file");
    for line in text.lines() {
        let event: serde_json::Value = serde_json::from_str(line).unwrap();
        if let Some(logs) = event["buildToolLogs"]["log"].as_array() {
            for log in logs {
                if log["name"] == "critical path" {
                    let contents = log["contents"].as_str().expect("contents");
                    return String::from_utf8(base64_decode(contents)).unwrap();
                }
            }
        }
    }
    panic!("no critical path log in {}", path.display());
}

/// The action strings of the critical path's components (`CriticalPathComponent.toString()`
/// without its time).
fn component_actions(log: &str) -> Vec<String> {
    log.lines()
        .skip(1)
        .map(|line| {
            let line = line.trim_start();
            line.split_once(' ').expect("time and action").1.to_owned()
        })
        .collect()
}

#[test]
fn change_pruned_action_is_on_the_critical_path_of_the_action_that_ran() {
    let mut t = BuildIntegrationTestCase::new();
    t.write("BUILD", BUILD);
    t.write("in.txt", &["one"]);
    t.write("c.txt", &["c1"]);
    let bep = t.get_output_base().parent().unwrap().join("bep.json");
    t.add_options(&[&format!("--build_event_json_file={}", bep.display())]);
    let result = t.build_target(&["//:c"]).clone();
    assert!(result.is_success(), "{:?}", result.get_failure_detail());
    assert_eq!(
        component_actions(&critical_path_log(&bep)),
        [
            "action 'Executing genrule //:c'",
            "action 'Executing genrule //:b'",
            "action 'Executing genrule //:a'",
        ]
    );

    // touch in.txt (same contents) and edit c.txt.
    std::thread::sleep(std::time::Duration::from_secs(1));
    t.write("in.txt", &["one"]);
    t.write("c.txt", &["c2"]);
    let result = t.build_target(&["//:c"]).clone();
    assert!(result.is_success(), "{:?}", result.get_failure_detail());
    assert_eq!(
        component_actions(&critical_path_log(&bep)),
        [
            "action 'Executing genrule //:c'",
            "action 'Executing genrule //:b'",
            "action 'Executing genrule //:a'",
        ]
    );
}
