//! `CommandLineEvent.ToolCommandLineEvent` and its option converter, from
//! `com/google/devtools/build/lib/runtime/CommandLineEvent.java`.

use super::prelude::*;
use blaze_protos::JavaMessage;
use blaze_protos::command_line::CommandLine as ProtoCommandLine;
use blaze_protos::command_line::command_line_section::SectionType;
use blaze_protos::command_line::{ChunkList, CommandLineSection};
use blaze_protos::json::InvalidProtocolBufferException;
use blaze_protos::text_format::DynamicMessage;

/// The `command_line.CommandLine` message of the option value, as Java's converter holds it
/// (`CommandLine.parseFrom`: the parsed message, unknown fields kept).
// PORT: held in its Java encoding (`toByteArray()`: known fields in field order, then the unknown
// fields), so equality is the message's.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CommandLine {
    java_bytes: Vec<u8>,
}

impl CommandLine {
    /// The message built from `proto`.
    pub fn from_proto(proto: &ProtoCommandLine) -> CommandLine {
        CommandLine {
            java_bytes: proto.to_byte_array(),
        }
    }

    /// `CommandLine.parseFrom(bytes)` (empty extension registry).
    // Java: com/google/devtools/build/lib/runtime/CommandLineEvent.java:536 CommandLineEvent.ToolCommandLineEvent.Converter.convert
    fn parse_from(bytes: &[u8]) -> Result<CommandLine, InvalidProtocolBufferException> {
        let message = DynamicMessage::parse_from(descriptor(), bytes)?;
        Ok(CommandLine {
            java_bytes: message.to_byte_array(),
        })
    }

    fn dynamic(&self) -> DynamicMessage {
        DynamicMessage::parse_from(descriptor(), &self.java_bytes)
            .expect("the Java encoding of a parsed CommandLine")
    }

    /// The message's known fields (the generated message).
    pub fn to_proto(&self) -> ProtoCommandLine {
        <ProtoCommandLine as prost::Message>::decode(self.java_bytes.as_slice())
            .expect("the Java encoding of a parsed CommandLine")
    }

    /// Whether the message, or a message in it, holds fields its type does not declare (Java
    /// keeps them, and writes them in its binary form; so does [`CommandLine::to_proto`]).
    pub fn has_unknown_fields(&self) -> bool {
        self.dynamic().has_unknown_fields_anywhere()
    }

    /// `Message.toString()` (the TextFormat printer; unknown fields by number).
    // Java: com/google/protobuf/AbstractMessage.java:93 AbstractMessage.toString
    fn to_text_format(&self) -> String {
        blaze_protos::text_format::default_format_printer().print_dynamic_to_string(&self.dynamic())
    }
}

fn descriptor() -> &'static blaze_protos::descriptors::Descriptor {
    blaze_protos::descriptors::pool()
        .find_message_type_by_name(<ProtoCommandLine as JavaMessage>::FULL_NAME)
        .expect("the descriptor of command_line.CommandLine")
}

/// Guava `BaseEncoding.base64().decode` of an `input` it accepts ([`is_valid_base64`]): the
/// trailing padding trimmed, a last partial chunk of 2 or 3 characters, bits past the last byte
/// ignored.
// Java: com/google/common/io/BaseEncoding.java BaseEncoding.decode
fn base64_decode(input: &str) -> Vec<u8> {
    use base64::Engine as _;
    let engine = base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::RequireNone)
            .with_decode_allow_trailing_bits(true),
    );
    engine
        .decode(input.trim_end_matches('='))
        .expect("an input BaseEncoding.base64() can decode")
}

/// Guava `BaseEncoding.base64().decode` accepts `input` (standard alphabet, trailing padding).
fn is_valid_base64(input: &str) -> bool {
    let trimmed = input.trim_end_matches('=');
    // isValidPaddingStartPosition: a 4-char chunk may end after 0, 2 or 3 characters.
    if trimmed.len() % 4 == 1 {
        return false;
    }
    trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

// Java: com/google/devtools/build/lib/runtime/CommandLineEvent.java:496 CommandLineEvent.ToolCommandLineEvent
/// The command line of the tool that invoked Bazel (`--experimental_tool_command_line`).
// PORT: Java has no equals() (identity); structural equality is used here.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ToolCommandLineEvent {
    pub command_line: CommandLine,
}

// Java: com/google/devtools/build/lib/runtime/CommandLineEvent.java:497 CommandLineEvent.ToolCommandLineEvent.LABEL
pub const TOOL_COMMAND_LINE_EVENT_LABEL: &str = "tool";

// Java: com/google/devtools/build/lib/runtime/CommandLineEvent.java:561 CommandLineEvent.ToolCommandLineEvent.toString
impl OptionScalar for ToolCommandLineEvent {
    fn java_to_string(&self) -> String {
        format!(
            "ToolCommandLineEvent{{commandLine={}}}",
            self.command_line.to_text_format()
        )
    }
}
option_field_type!(
    ToolCommandLineEvent,
    "com.google.devtools.build.lib.runtime.CommandLineEvent$ToolCommandLineEvent"
);

// Java: com/google/devtools/build/lib/runtime/CommandLineEvent.java:523 CommandLineEvent.ToolCommandLineEvent.Converter
/// The converter for the option value. We accept the command line both in base64 encoded proto
/// form and as unstructured strings.
#[derive(Clone, Copy, Debug, Default)]
pub struct ToolCommandLineEventConverter;

impl Converter for ToolCommandLineEventConverter {
    // Java: com/google/devtools/build/lib/runtime/CommandLineEvent.java:527 CommandLineEvent.ToolCommandLineEvent.Converter.convert
    fn convert(&self, input: Option<&str>, _: Option<&ConversionContext>) -> ConvResult {
        let input = non_null(input);
        if input.is_empty() {
            return Ok(Some(Value::new(ToolCommandLineEvent::default())));
        }
        // Try decoding the input as a base64 encoded binary proto
        // (`BaseEncoding.base64().decode` throws IllegalArgumentException when it cannot).
        if is_valid_base64(input) {
            let bytes = base64_decode(input);
            return match CommandLine::parse_from(&bytes) {
                Ok(command_line) => Ok(Some(Value::new(ToolCommandLineEvent { command_line }))),
                Err(_) => Err(OptionsParsingException::new(format!(
                    "Malformed value of --experimental_tool_command_line: {input}"
                ))),
            };
        }
        // If the value was not recognized as a base64-encoded proto, store the flag value as a
        // single string chunk.
        let proto = ProtoCommandLine {
            command_line_label: TOOL_COMMAND_LINE_EVENT_LABEL.to_string(),
            sections: vec![CommandLineSection {
                section_label: String::new(),
                section_type: Some(SectionType::ChunkList(ChunkList {
                    chunk: vec![input.to_string()],
                    ..Default::default()
                })),
                ..Default::default()
            }],
            ..Default::default()
        };
        Ok(Some(Value::new(ToolCommandLineEvent {
            command_line: CommandLine::from_proto(&proto),
        })))
    }
    fn get_type_description(&self) -> String {
        "A command line, either as a simple string, or as a base64-encoded binary form of a CommandLine proto"
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_string_becomes_one_chunk() {
        let v = ToolCommandLineEventConverter
            .convert(Some("my tool --x"), None)
            .unwrap()
            .unwrap();
        assert_eq!(
            v.java_to_string(),
            "ToolCommandLineEvent{commandLine=command_line_label: \"tool\"\nsections {\n  chunk_list {\n    chunk: \"my tool --x\"\n  }\n}\n}"
        );
        let empty = ToolCommandLineEventConverter
            .convert(Some(""), None)
            .unwrap()
            .unwrap();
        assert_eq!(empty.java_to_string(), "ToolCommandLineEvent{commandLine=}");
        assert!(is_valid_base64("abcd"));
        assert!(is_valid_base64("ab=="));
        assert!(!is_valid_base64("a"));
        assert!(!is_valid_base64("a b"));
    }

    /// Java's converter: a value Guava decodes as base64 is parsed as a `CommandLine`; bytes that
    /// are not one fail "Malformed value of --experimental_tool_command_line: ..." (`abcdefgh`
    /// decodes to a fixed64 field 13 cut short).
    #[test]
    fn base64_value_is_parsed_or_malformed() {
        let err = ToolCommandLineEventConverter
            .convert(Some("abcdefgh"), None)
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "Malformed value of --experimental_tool_command_line: abcdefgh"
        );
        // label "x", one chunk list ["a"]: 0a 01 78 12 05 1a 03 0a 01 61
        let proto = ProtoCommandLine {
            command_line_label: "x".into(),
            sections: vec![CommandLineSection {
                section_label: String::new(),
                section_type: Some(SectionType::ChunkList(ChunkList {
                    chunk: vec!["a".into()],
                    ..Default::default()
                })),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut bytes = proto.to_byte_array();
        let encoded = |b: &[u8]| {
            use base64::Engine as _;
            base64::engine::general_purpose::STANDARD.encode(b)
        };
        let v = ToolCommandLineEventConverter
            .convert(Some(&encoded(&bytes)), None)
            .unwrap()
            .unwrap();
        let event = v.downcast_ref::<ToolCommandLineEvent>().unwrap();
        assert_eq!(event.command_line.to_proto(), proto);
        assert!(!event.command_line.has_unknown_fields());
        assert_eq!(
            v.java_to_string(),
            "ToolCommandLineEvent{commandLine=command_line_label: \"x\"\nsections {\n  chunk_list {\n    chunk: \"a\"\n  }\n}\n}"
        );
        // An unknown field (99, varint 1) is kept and printed by number, as Java's message does.
        bytes.extend_from_slice(&[0x98, 0x06, 0x01]);
        let v = ToolCommandLineEventConverter
            .convert(Some(&encoded(&bytes)), None)
            .unwrap()
            .unwrap();
        let event = v.downcast_ref::<ToolCommandLineEvent>().unwrap();
        assert!(event.command_line.has_unknown_fields());
        // The generated message keeps it and writes it back after the known fields.
        assert_eq!(event.command_line.to_proto().to_byte_array(), bytes);
        assert!(
            v.java_to_string().ends_with("99: 1\n}"),
            "{}",
            v.java_to_string()
        );
    }
}
