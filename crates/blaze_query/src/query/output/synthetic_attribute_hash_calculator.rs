//! Port of `query2/query/output/SyntheticAttributeHashCalculator.java`.

use std::collections::HashMap;

use base64::Engine;
use blaze_packages::attribute::raw_attribute_mapper::RawAttributeMapper;
use blaze_packages::target::{LabelPrinter, Rule, RuleOrMacroInstance};
use blaze_packages::types::AttrValue;
use blaze_protos::JavaMessage;
use blaze_protos::blaze_query::Attribute as AttributePb;
use blaze_vfs::DigestHashFunction;

use crate::compat::attribute_formatter;

/// `CodedOutputStream.writeUInt32NoTag` (a varint).
fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        if value < 0x80 {
            out.push(value as u8);
            return;
        }
        out.push(((value & 0x7f) | 0x80) as u8);
        value >>= 7;
    }
}

/// `catch (IllegalArgumentException e)`: the `toString()` of `e` if a caught panic is one.
///
/// PORT: Blaze's ports throw a Java exception as a panic whose text is
/// `<SimpleClassName>: <message>` (or the bare class name without a message), so the text's
/// prefix stands for Java's class test. Subclasses of `IllegalArgumentException` that the port
/// writes under their own names (`NumberFormatException`, `PatternSyntaxException` and the like)
/// are not taken; no ported computed default reaches one.
fn illegal_argument_exception_text(payload: &(dyn std::any::Any + Send)) -> Option<String> {
    let text = payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())?;
    if text == "IllegalArgumentException" || text.starts_with("IllegalArgumentException: ") {
        Some(format!("java.lang.{text}"))
    } else {
        None
    }
}

/// Calculator for a synthetic attribute hash of a rule.
// Java: com/google/devtools/build/lib/query2/query/output/SyntheticAttributeHashCalculator.java:37 SyntheticAttributeHashCalculator
pub struct SyntheticAttributeHashCalculator;

impl SyntheticAttributeHashCalculator {
    /// Returns a hash of various properties of a rule which might contribute to the rule's
    /// "affectedness". This includes, but is not limited to, attribute values and error-state.
    ///
    /// - `rule`: The rule instance to calculate the hash for.
    /// - `serialized_attributes`: Any available attribute which have already been serialized
    ///   (by attribute name). This is an optimization to avoid re-serializing attributes
    ///   internally.
    /// - `extra_data_for_attr_hash`: Extra data to add to the hash.
    // Java: com/google/devtools/build/lib/query2/query/output/SyntheticAttributeHashCalculator.java:53 SyntheticAttributeHashCalculator.compute
    pub fn compute(
        rule: &Rule,
        serialized_attributes: &HashMap<String, AttributePb>,
        extra_data_for_attr_hash: &str,
        hash_function: DigestHashFunction,
        include_attribute_source_aspects: bool,
        include_starlark_rule_env: bool,
    ) -> String {
        // HashingOutputStream(hashFunction, nullOutputStream) behind a CodedOutputStream: the
        // bytes written, hashed at the end.
        let mut coded_out: Vec<u8> = Vec::new();

        let rule_class = rule.get_rule_class_object();
        if rule_class.is_starlark() && include_starlark_rule_env {
            let digest = rule_class
                .get_rule_definition_environment_digest()
                .unwrap_or_else(|| panic!("NullPointerException: {rule}"));
            // writeByteArrayNoTag
            write_varint(&mut coded_out, digest.len() as u64);
            coded_out.extend_from_slice(digest);
        }

        let raw_attribute_mapper = RawAttributeMapper::of(rule);
        for attr in rule.get_attributes() {
            let attr_name = attr.get_name();

            if attr_name == "generator_location" {
                // generator_location can be ignored for the purpose of telling if a rule has
                // changed.
                continue;
            }

            let mut value_to_hash = raw_attribute_mapper.get_raw_attribute_value_of(rule, attr);

            if let Some(AttrValue::ComputedDefault(computed_default)) = &value_to_hash {
                // ConfiguredDefaults need special handling to detect changes in evaluated values.
                if !computed_default.dependencies().is_empty() {
                    // TODO(b/29038463): We're skipping computed defaults that depend on other
                    // configurable attributes because there currently isn't a way to evaluate
                    // such a computed default; there isn't *one* value it evaluates to.
                    continue;
                }

                // Java: com/google/devtools/build/lib/query2/query/output/SyntheticAttributeHashCalculator.java:97 SyntheticAttributeHashCalculator.compute
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    computed_default.get_default(&raw_attribute_mapper)
                })) {
                    Ok(value) => value_to_hash = value,
                    Err(payload) => match illegal_argument_exception_text(&*payload) {
                        // TODO(mschaller): Catching IllegalArgumentException isn't ideal. It's
                        // thrown by AbstractAttributeMapper#get if the attribute's type doesn't
                        // match its value, which would happen if a ComputedDefault function
                        // accessed an attribute whose value was configurable. We check whether the
                        // ComputedDefault declared any configurable attribute dependencies above,
                        // but someone could make a mistake and fail to declare something. There's
                        // no mechanism that enforces correct declaration right now. This allows us
                        // to recover from such an error by skipping an attribute, as opposed to
                        // crashing.
                        Some(e) => {
                            // Java: com/google/devtools/build/lib/query2/query/output/SyntheticAttributeHashCalculator.java:108 SyntheticAttributeHashCalculator.compute
                            blaze_util::server_logger::warning(
                                "com.google.devtools.build.lib.query2.query.output.SyntheticAttributeHashCalculator",
                                "compute",
                                &format!(
                                    "Recovering from failed evaluation of ComputedDefault attribute value: {e}"
                                ),
                                None,
                            );
                            continue;
                        }
                        None => std::panic::resume_unwind(payload),
                    },
                }
            }

            let attr_pb = match (&value_to_hash, serialized_attributes.get(attr_name)) {
                (Some(AttrValue::SelectorList(_)), _) | (_, None) => {
                    // We didn't already serialize the attribute or it's a SelectorList. Latter may
                    // have been flattened while we want the full representation, so we start
                    // from scratch.
                    attribute_formatter::get_attribute_proto(
                        attr.get_name(),
                        attr.get_type(),
                        value_to_hash.as_ref(),
                        /* explicitly_specified= */
                        false, // We care about value, not how it was set.
                        /* encode_boolean_and_tri_state_as_integer_and_string= */ false,
                        /* source_aspect= */ None,
                        include_attribute_source_aspects,
                        &LabelPrinter::legacy(),
                    )
                }
                (_, Some(serialized)) => serialized.clone(),
            };

            coded_out.extend_from_slice(&attr_pb.to_byte_array());
        }

        // Rules can be considered changed when the containing package goes in/out of error.
        // writeBoolNoTag
        coded_out.push(u8::from(rule.get_package_declarations().contains_errors()));

        // Include a summary of any package-wide data that applies to this target (e.g. custom
        // make variables aka `vardef`). writeStringNoTag: the UTF-8 bytes of the Java string.
        write_varint(&mut coded_out, extra_data_for_attr_hash.len() as u64);
        coded_out.extend_from_slice(extra_data_for_attr_hash.as_bytes());

        let hash = hash_function
            .hash_reader(&mut &coded_out[..])
            .expect("hashing an in-memory buffer");
        base64::engine::general_purpose::STANDARD.encode(hash)
    }
}

#[cfg(test)]
mod tests {
    // Java: src/test/java/com/google/devtools/build/lib/query2/query/output/SyntheticAttributeHashCalculatorTest.java
    // runs in crates/blaze_query_testing/tests/synthetic_attribute_hash_calculator_test.rs (it
    // needs a package-loading harness).

    #[test]
    fn varint_encoding() {
        let mut out = Vec::new();
        super::write_varint(&mut out, 300);
        assert_eq!(out, vec![0xac, 0x02]);
    }
}
