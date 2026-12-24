//! What `FieldDescriptor.getExtensionScope`, `getMessageType` and `getEnumType` throw on a field
//! that is not an extension, not of message type and not of enum type. Expected results:
//! `data/protobuf_descriptor_errors/expected.txt`, what protobuf-java in the oracle's server jar
//! on the oracle's embedded JDK gives, recorded by `scripts/protobuf-descriptor-errors/record`.

use blaze_protos::descriptors::{FieldDescriptor, pool};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn read_expected() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/protobuf_descriptor_errors/expected.txt"
    );
    std::fs::read_to_string(path).unwrap()
}

/// The field named by a `# field` line's full name, from the crate's descriptor pool.
fn field(full_name: &str) -> &'static FieldDescriptor {
    let (message, name) = full_name.rsplit_once('.').unwrap();
    pool()
        .find_message_type_by_name(message)
        .unwrap_or_else(|| panic!("no message {message} in the pool"))
        .find_field_by_name(name)
        .unwrap_or_else(|| panic!("no field {name} in {message}"))
}

/// The panic text of one accessor call, or `returned` when it does not panic.
fn call(field: &'static FieldDescriptor, accessor: &str) -> String {
    let result = catch_unwind(AssertUnwindSafe(|| match accessor {
        "getExtensionScope" => {
            field.get_extension_scope();
        }
        "getMessageType" => {
            field.get_message_type();
        }
        "getEnumType" => {
            field.get_enum_type();
        }
        other => panic!("unknown accessor {other}"),
    }));
    match result {
        Ok(()) => "returned".to_owned(),
        Err(payload) => payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap(),
    }
}

#[test]
fn blaze_only_field_descriptor_accessors_throw_the_recorded_texts() {
    let expected = read_expected();
    let mut current: Option<&'static FieldDescriptor> = None;
    let mut checked = 0;
    for line in expected.lines() {
        let cells: Vec<&str> = line.split('\t').collect();
        if cells[0] == "# field" {
            current = Some(field(cells[1]));
            continue;
        }
        let [accessor, class, message] = cells[..] else {
            panic!("bad record line {line:?}");
        };
        let simple_class = class.rsplit('.').next().unwrap();
        assert_eq!(
            call(current.unwrap(), accessor),
            format!("{simple_class}: {message}"),
            "{line}"
        );
        checked += 1;
    }
    assert_eq!(checked, 6);
}
