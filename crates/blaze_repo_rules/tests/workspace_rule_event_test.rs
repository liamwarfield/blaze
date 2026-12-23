//! Tests handling of `WorkspaceRuleEvent`.
// Java test: src/test/java/com/google/devtools/build/lib/bazel/debug/WorkspaceRuleEventTest.java

use std::collections::BTreeMap;

use blaze_events::Location;
use blaze_protos::workspace_log::workspace_event::Event;
use blaze_repo_rules::workspace_rule_event::WorkspaceRuleEvent;

// Java: src/test/java/com/google/devtools/build/lib/bazel/debug/WorkspaceRuleEventTest.java:38 WorkspaceRuleEventTest.newExecuteEvent_expectedResult
#[test]
fn new_execute_event_expected_result() {
    // Set up arguments, as a combination of String and StarlarkPath
    let arguments = vec!["argument 1".to_string(), "dummy string".to_string()];

    let common_env = vec![
        ("key1".to_string(), "val1".to_string()),
        ("key3".to_string(), "val3".to_string()),
    ];
    let custom_env = vec![
        ("key2".to_string(), "val2!".to_string()),
        ("key3".to_string(), "val3!".to_string()),
    ];

    let event = WorkspaceRuleEvent::new_execute_event(
        arguments,
        2042,
        Some(common_env),
        Some(custom_env),
        "outputDir",
        true,
        Some("my_rule"),
        Some(&Location::from_file_line_column("foo", 10, 20)),
    )
    .get_log_event()
    .clone();

    let expected_args = vec!["argument 1".to_string(), "dummy string".to_string()];

    let expected_env: BTreeMap<String, String> =
        [("key1", "val1"), ("key2", "val2!"), ("key3", "val3!")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();

    assert_eq!(event.context, "my_rule");
    assert_eq!(event.location, "foo:10:20");

    let Some(Event::ExecuteEvent(execute_event)) = event.event else {
        panic!("expected an execute event, got {:?}", event.event);
    };
    assert_eq!(execute_event.timeout_seconds, 2042);
    assert!(execute_event.quiet);
    assert_eq!(execute_event.output_directory, "outputDir");
    assert_eq!(execute_event.arguments, expected_args);
    // `getEnvironmentMap()`: a map, compared without order.
    let environment: BTreeMap<String, String> = execute_event
        .environment
        .into_iter()
        .map(|entry| (entry.key, entry.value))
        .collect();
    assert_eq!(environment, expected_env);
}
