//! Runtime descriptors: the parts of `com.google.protobuf.Descriptors` that the descriptor-driven
//! `TextFormat` printer and parser read (protobuf-java 33.4; paths in the `// Java:` markers are
//! relative to `java/core/src/main/java` of that release).
//!
//! PORT: Java builds a `FileDescriptor` per generated file from its embedded serialized
//! `FileDescriptorProto`. Here `build.rs` writes the `FileDescriptorSet` that `protox` compiled
//! (every `.proto` the crate generates types for, imports included) and [`pool`] decodes it once
//! into one table of messages and enums. Cross references are indices into that table, so every
//! descriptor is a `&'static` borrow of the pool.
//!
//! Features: every file, message, oneof, field, extension and enum carries its resolved
//! `FeatureSet`, computed as `GenericDescriptor.resolveFeatures` does: the Java edition defaults
//! of the file's edition (`JavaEditionDefaults`) for a file, the parent's features otherwise,
//! then the features inferred from proto2/proto3 syntax (`inferLegacyProtoFeatures`), then the
//! descriptor's own `options.features`. `hasPresence`, `isRequired`, `isPacked`,
//! `needsUtf8Check`, `legacyEnumFieldTreatedAsClosed`, `EnumDescriptor.isClosed` and the
//! delimited override of `getType` read them. PORT: `prost-types` 0.14 has no editions fields
//! (`FileDescriptorProto.edition`, the `features` of each options message); [`feature_protos`]
//! decodes them from the same descriptor set.
//!
//! Extensions: each message descriptor lists the extensions of it that the crate compiled
//! ([`Descriptor::extensions`], Java's `ExtensionRegistry` of the generated extensions). They
//! are not in [`Descriptor::fields`] (`getFields()` never holds extensions); a parse that
//! registers them ([`crate::dynamic_message::DynamicMessage::from_message`]) resolves their
//! numbers, any other parse treats them as unknown fields (an empty registry).

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use prost::Message as _;
use prost_types::field_descriptor_proto::{Label as ProtoLabel, Type as ProtoType};
use prost_types::{DescriptorProto, EnumDescriptorProto, FileDescriptorSet};

static DESCRIPTOR_SET: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/descriptor_set.bin"));

/// `DescriptorProtos.Edition`: the number of an edition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Edition(pub i32);

impl Edition {
    pub const UNKNOWN: Edition = Edition(0);
    pub const LEGACY: Edition = Edition(900);
    pub const PROTO2: Edition = Edition(998);
    pub const PROTO3: Edition = Edition(999);
    pub const EDITION_2023: Edition = Edition(1000);
    pub const EDITION_2024: Edition = Edition(1001);
    pub const UNSTABLE: Edition = Edition(9999);
    const NAMES: [(i32, &'static str); 12] = [
        (0, "EDITION_UNKNOWN"),
        (900, "EDITION_LEGACY"),
        (998, "EDITION_PROTO2"),
        (999, "EDITION_PROTO3"),
        (1000, "EDITION_2023"),
        (1001, "EDITION_2024"),
        (9999, "EDITION_UNSTABLE"),
        (1, "EDITION_1_TEST_ONLY"),
        (2, "EDITION_2_TEST_ONLY"),
        (99997, "EDITION_99997_TEST_ONLY"),
        (99998, "EDITION_99998_TEST_ONLY"),
        (99999, "EDITION_99999_TEST_ONLY"),
    ];

    /// The value a parse of the closed (proto2) enum field gives: an unknown number leaves the
    /// field unset, so `getEdition()` is `EDITION_UNKNOWN`.
    fn from_proto(number: Option<i32>) -> Edition {
        match number {
            Some(n) if n == i32::MAX || Self::NAMES.iter().any(|&(k, _)| k == n) => Edition(n),
            _ => Edition::UNKNOWN,
        }
    }

    /// The enum constant's name (`Edition.toString()`).
    fn name(self) -> &'static str {
        if self.0 == i32::MAX {
            return "EDITION_MAX";
        }
        Self::NAMES
            .iter()
            .find(|&&(k, _)| k == self.0)
            .map(|&(_, name)| name)
            .expect("a known edition")
    }
}

/// `FeatureSet.FieldPresence.EXPLICIT`, `IMPLICIT`, `LEGACY_REQUIRED`.
const FIELD_PRESENCE_IMPLICIT: i32 = 2;
const FIELD_PRESENCE_LEGACY_REQUIRED: i32 = 3;
/// `FeatureSet.EnumType.CLOSED`.
const ENUM_TYPE_CLOSED: i32 = 2;
/// `FeatureSet.RepeatedFieldEncoding.PACKED`, `EXPANDED`.
const REPEATED_FIELD_ENCODING_PACKED: i32 = 1;
const REPEATED_FIELD_ENCODING_EXPANDED: i32 = 2;
/// `FeatureSet.Utf8Validation.VERIFY` and `JavaFeatures.Utf8Validation.VERIFY`.
const UTF8_VALIDATION_VERIFY: i32 = 2;
/// `FeatureSet.MessageEncoding.DELIMITED`.
const MESSAGE_ENCODING_DELIMITED: i32 = 2;

/// `DescriptorProtos.FeatureSet` (descriptor.proto of protobuf 33.4): its fields and the Java
/// extension (`JavaFeaturesProto.java`, number 1001). PORT: other extensions and unknown fields
/// are dropped; nothing reads them, and equal to the default instance or not, a descriptor
/// resolves to the same values of these fields (the shortcut in `resolveFeatures` only reuses
/// the parent's set).
#[derive(Clone, PartialEq, prost::Message)]
pub struct FeatureSet {
    #[prost(int32, optional, tag = "1")]
    pub field_presence: Option<i32>,
    #[prost(int32, optional, tag = "2")]
    pub enum_type: Option<i32>,
    #[prost(int32, optional, tag = "3")]
    pub repeated_field_encoding: Option<i32>,
    #[prost(int32, optional, tag = "4")]
    pub utf8_validation: Option<i32>,
    #[prost(int32, optional, tag = "5")]
    pub message_encoding: Option<i32>,
    #[prost(int32, optional, tag = "6")]
    pub json_format: Option<i32>,
    #[prost(int32, optional, tag = "7")]
    pub enforce_naming_style: Option<i32>,
    #[prost(int32, optional, tag = "8")]
    pub default_symbol_visibility: Option<i32>,
    #[prost(message, optional, tag = "1001")]
    pub java: Option<JavaFeatures>,
}

/// `JavaFeaturesProto.JavaFeatures` (java_features.proto of protobuf 33.4).
#[derive(Clone, PartialEq, prost::Message)]
pub struct JavaFeatures {
    #[prost(bool, optional, tag = "1")]
    pub legacy_closed_enum: Option<bool>,
    #[prost(int32, optional, tag = "2")]
    pub utf8_validation: Option<i32>,
    #[prost(bool, optional, tag = "3")]
    pub large_enum: Option<bool>,
    #[prost(bool, optional, tag = "4")]
    pub use_old_outer_classname_default: Option<bool>,
    #[prost(int32, optional, tag = "5")]
    pub nest_in_file_class: Option<i32>,
}

impl FeatureSet {
    /// `Message.Builder.mergeFrom(other)`: every field set in `other` replaces this one's, the
    /// Java extension is merged field by field.
    fn merge_from(&mut self, other: &FeatureSet) {
        macro_rules! merge {
            ($($field:ident),*) => {
                $(if other.$field.is_some() {
                    self.$field = other.$field;
                })*
            };
        }
        merge!(
            field_presence,
            enum_type,
            repeated_field_encoding,
            utf8_validation,
            message_encoding,
            json_format,
            enforce_naming_style,
            default_symbol_visibility
        );
        if let Some(java) = &other.java {
            self.java
                .get_or_insert_with(Default::default)
                .merge_from(java);
        }
    }

    /// `getExtension(JavaFeaturesProto.java_)`: the default instance when unset.
    fn java(&self) -> JavaFeatures {
        self.java.clone().unwrap_or_default()
    }
}

impl JavaFeatures {
    fn merge_from(&mut self, other: &JavaFeatures) {
        macro_rules! merge {
            ($($field:ident),*) => {
                $(if other.$field.is_some() {
                    self.$field = other.$field;
                })*
            };
        }
        merge!(
            legacy_closed_enum,
            utf8_validation,
            large_enum,
            use_old_outer_classname_default,
            nest_in_file_class
        );
    }
}

/// `DescriptorProtos.FeatureSetDefaults`.
#[derive(Clone, PartialEq, prost::Message)]
struct FeatureSetDefaults {
    #[prost(message, repeated, tag = "1")]
    defaults: Vec<FeatureSetEditionDefault>,
    #[prost(int32, optional, tag = "4")]
    minimum_edition: Option<i32>,
    #[prost(int32, optional, tag = "5")]
    maximum_edition: Option<i32>,
}

/// `DescriptorProtos.FeatureSetDefaults.FeatureSetEditionDefault`.
#[derive(Clone, PartialEq, prost::Message)]
struct FeatureSetEditionDefault {
    #[prost(int32, optional, tag = "3")]
    edition: Option<i32>,
    #[prost(message, optional, tag = "4")]
    overridable_features: Option<FeatureSet>,
    #[prost(message, optional, tag = "5")]
    fixed_features: Option<FeatureSet>,
}

/// `JavaEditionDefaults.PROTOBUF_INTERNAL_JAVA_EDITION_DEFAULTS`: the serialized
/// `FeatureSetDefaults` of the Java runtime (the Java string literal's ISO-8859-1 bytes).
// Java: com/google/protobuf/JavaEditionDefaults.java:7 JavaEditionDefaults.PROTOBUF_INTERNAL_JAVA_EDITION_DEFAULTS
static JAVA_EDITION_DEFAULTS: &[u8] = b"\x0a\x27\x18\x84\x07\x22\x03\xca\x3e\x00\x2a\x1d\x08\x01\x10\x02\x18\x02\x20\x03\x28\x01\x30\x02\
    \x38\x02\x40\x01\xca\x3e\x0a\x08\x01\x10\x01\x18\x00\x20\x01\x28\x03\x0a\x27\x18\xe7\x07\x22\x03\
    \xca\x3e\x00\x2a\x1d\x08\x02\x10\x01\x18\x01\x20\x02\x28\x01\x30\x01\x38\x02\x40\x01\xca\x3e\x0a\
    \x08\x00\x10\x01\x18\x00\x20\x01\x28\x03\x0a\x27\x18\xe8\x07\x22\x13\x08\x01\x10\x01\x18\x01\x20\
    \x02\x28\x01\x30\x01\xca\x3e\x04\x08\x00\x10\x01\x2a\x0d\x38\x02\x40\x01\xca\x3e\x06\x18\x00\x20\
    \x01\x28\x03\x0a\x27\x18\xe9\x07\x22\x1b\x08\x01\x10\x01\x18\x01\x20\x02\x28\x01\x30\x01\x38\x01\
    \x40\x02\xca\x3e\x08\x08\x00\x10\x01\x18\x00\x28\x01\x2a\x05\xca\x3e\x02\x20\x00\x20\xe6\x07\x28\
    \xe9\x07";

/// `Descriptors.getJavaEditionDefaults()`.
// Java: com/google/protobuf/Descriptors.java:85 Descriptors.getJavaEditionDefaults
fn java_edition_defaults() -> &'static FeatureSetDefaults {
    static DEFAULTS: OnceLock<FeatureSetDefaults> = OnceLock::new();
    DEFAULTS.get_or_init(|| {
        FeatureSetDefaults::decode(JAVA_EDITION_DEFAULTS).expect("the Java edition defaults")
    })
}

/// `Descriptors.getEditionDefaults(edition)`. Java throws `IllegalArgumentException` for an
/// edition without defaults, which fails the build of the descriptors.
// Java: com/google/protobuf/Descriptors.java:112 Descriptors.getEditionDefaults
fn get_edition_defaults(edition: Edition) -> FeatureSet {
    let defaults = java_edition_defaults();
    let minimum = Edition::from_proto(defaults.minimum_edition);
    let maximum = Edition::from_proto(defaults.maximum_edition);
    if edition.0 < minimum.0 {
        panic!(
            "Edition {} is lower than the minimum supported edition {}!",
            edition.name(),
            minimum.name()
        );
    }
    if edition.0 > maximum.0 && edition != Edition::UNSTABLE {
        panic!(
            "Edition {} is greater than the maximum supported edition {}!",
            edition.name(),
            maximum.name()
        );
    }
    let mut found = None;
    for edition_default in &defaults.defaults {
        if Edition::from_proto(edition_default.edition).0 > edition.0 {
            break;
        }
        found = Some(edition_default);
    }
    let Some(found) = found else {
        panic!(
            "Edition {} does not have a valid default FeatureSet!",
            edition.name()
        );
    };
    let mut features = found.fixed_features.clone().unwrap_or_default();
    features.merge_from(&found.overridable_features.clone().unwrap_or_default());
    features
}

/// `GenericDescriptor.resolveFeatures(unresolvedFeatures)` of a descriptor whose parent has
/// `parent` (`None` for a file), with its `inferLegacyProtoFeatures()`.
// Java: com/google/protobuf/Descriptors.java:3070 GenericDescriptor.resolveFeatures
fn resolve_features(
    parent: Option<&FeatureSet>,
    edition: Edition,
    inferred_legacy_features: FeatureSet,
    unresolved_features: &FeatureSet,
) -> FeatureSet {
    let default = FeatureSet::default();
    if let Some(parent) = parent
        && *unresolved_features == default
        && inferred_legacy_features == default
    {
        return parent.clone();
    }
    let mut features = match parent {
        None => get_edition_defaults(edition),
        Some(parent) => parent.clone(),
    };
    features.merge_from(&inferred_legacy_features);
    features.merge_from(unresolved_features);
    features
}

/// `FileDescriptor.inferLegacyProtoFeatures()`.
// Java: com/google/protobuf/Descriptors.java:763 FileDescriptor.inferLegacyProtoFeatures
fn infer_file_legacy_features(edition: Edition, java_string_check_utf8: bool) -> FeatureSet {
    if edition.0 >= Edition::EDITION_2023.0 {
        return FeatureSet::default();
    }
    let mut features = FeatureSet::default();
    if edition == Edition::PROTO2 && java_string_check_utf8 {
        features.java = Some(JavaFeatures {
            utf8_validation: Some(UTF8_VALIDATION_VERIFY),
            ..Default::default()
        });
    }
    features
}

/// `FieldDescriptor.inferLegacyProtoFeatures()`.
// Java: com/google/protobuf/Descriptors.java:2056 FieldDescriptor.inferLegacyProtoFeatures
fn infer_field_legacy_features(
    edition: Edition,
    f: &prost_types::FieldDescriptorProto,
) -> FeatureSet {
    let mut features = FeatureSet::default();
    if edition.0 >= Edition::EDITION_2023.0 {
        return features;
    }
    if f.label() == ProtoLabel::Required {
        features.field_presence = Some(FIELD_PRESENCE_LEGACY_REQUIRED);
    }
    if f.r#type() == ProtoType::Group {
        features.message_encoding = Some(MESSAGE_ENCODING_DELIMITED);
    }
    let packed = f.options.as_ref().and_then(|o| o.packed);
    if edition == Edition::PROTO2 && packed == Some(true) {
        features.repeated_field_encoding = Some(REPEATED_FIELD_ENCODING_PACKED);
    }
    if edition == Edition::PROTO3 && packed == Some(false) {
        features.repeated_field_encoding = Some(REPEATED_FIELD_ENCODING_EXPANDED);
    }
    features
}

/// The parts of the descriptor protos `prost-types` 0.14 does not decode: the edition of a
/// file and the `features` of each options message (descriptor.proto of protobuf 33.4), in the
/// same nesting, so that the descriptor set decodes into both in step.
mod feature_protos {
    use super::FeatureSet;

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct FileDescriptorSet {
        #[prost(message, repeated, tag = "1")]
        pub file: Vec<FileDescriptorProto>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct FileDescriptorProto {
        #[prost(message, repeated, tag = "4")]
        pub message_type: Vec<DescriptorProto>,
        #[prost(message, repeated, tag = "5")]
        pub enum_type: Vec<EnumDescriptorProto>,
        #[prost(message, repeated, tag = "7")]
        pub extension: Vec<FieldDescriptorProto>,
        #[prost(message, optional, tag = "8")]
        pub options: Option<FileOptions>,
        #[prost(int32, optional, tag = "14")]
        pub edition: Option<i32>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct DescriptorProto {
        #[prost(message, repeated, tag = "2")]
        pub field: Vec<FieldDescriptorProto>,
        #[prost(message, repeated, tag = "6")]
        pub extension: Vec<FieldDescriptorProto>,
        #[prost(message, repeated, tag = "3")]
        pub nested_type: Vec<DescriptorProto>,
        #[prost(message, repeated, tag = "4")]
        pub enum_type: Vec<EnumDescriptorProto>,
        #[prost(message, optional, tag = "7")]
        pub options: Option<MessageOptions>,
        #[prost(message, repeated, tag = "8")]
        pub oneof_decl: Vec<OneofDescriptorProto>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct FieldDescriptorProto {
        #[prost(message, optional, tag = "8")]
        pub options: Option<FieldOptions>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct OneofDescriptorProto {
        #[prost(message, optional, tag = "2")]
        pub options: Option<OneofOptions>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct EnumDescriptorProto {
        #[prost(message, optional, tag = "3")]
        pub options: Option<EnumOptions>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct FileOptions {
        #[prost(message, optional, tag = "50")]
        pub features: Option<FeatureSet>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct MessageOptions {
        #[prost(message, optional, tag = "12")]
        pub features: Option<FeatureSet>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct FieldOptions {
        #[prost(message, optional, tag = "21")]
        pub features: Option<FeatureSet>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct OneofOptions {
        #[prost(message, optional, tag = "1")]
        pub features: Option<FeatureSet>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct EnumOptions {
        #[prost(message, optional, tag = "7")]
        pub features: Option<FeatureSet>,
    }

    /// `proto.getOptions().getFeatures()`: the default instance when unset.
    pub fn features(features: Option<&FeatureSet>) -> FeatureSet {
        features.cloned().unwrap_or_default()
    }
}

/// `Descriptors.FieldDescriptor.Type`.
// Java: com/google/protobuf/Descriptors.java FieldDescriptor.Type
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    Double,
    Float,
    Int64,
    Uint64,
    Int32,
    Fixed64,
    Fixed32,
    Bool,
    String,
    Group,
    Message,
    Bytes,
    Uint32,
    Enum,
    Sfixed32,
    Sfixed64,
    Sint32,
    Sint64,
}

/// `Descriptors.FieldDescriptor.JavaType`.
// Java: com/google/protobuf/Descriptors.java FieldDescriptor.JavaType
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JavaType {
    Int,
    Long,
    Float,
    Double,
    Boolean,
    String,
    ByteString,
    Enum,
    Message,
}

impl Type {
    fn from_proto(t: ProtoType) -> Type {
        match t {
            ProtoType::Double => Type::Double,
            ProtoType::Float => Type::Float,
            ProtoType::Int64 => Type::Int64,
            ProtoType::Uint64 => Type::Uint64,
            ProtoType::Int32 => Type::Int32,
            ProtoType::Fixed64 => Type::Fixed64,
            ProtoType::Fixed32 => Type::Fixed32,
            ProtoType::Bool => Type::Bool,
            ProtoType::String => Type::String,
            ProtoType::Group => Type::Group,
            ProtoType::Message => Type::Message,
            ProtoType::Bytes => Type::Bytes,
            ProtoType::Uint32 => Type::Uint32,
            ProtoType::Enum => Type::Enum,
            ProtoType::Sfixed32 => Type::Sfixed32,
            ProtoType::Sfixed64 => Type::Sfixed64,
            ProtoType::Sint32 => Type::Sint32,
            ProtoType::Sint64 => Type::Sint64,
        }
    }

    /// `Type.getJavaType()`.
    pub fn get_java_type(self) -> JavaType {
        match self {
            Type::Double => JavaType::Double,
            Type::Float => JavaType::Float,
            Type::Int64 | Type::Uint64 | Type::Fixed64 | Type::Sfixed64 | Type::Sint64 => {
                JavaType::Long
            }
            Type::Int32 | Type::Fixed32 | Type::Uint32 | Type::Sfixed32 | Type::Sint32 => {
                JavaType::Int
            }
            Type::Bool => JavaType::Boolean,
            Type::String => JavaType::String,
            Type::Bytes => JavaType::ByteString,
            Type::Enum => JavaType::Enum,
            Type::Group | Type::Message => JavaType::Message,
        }
    }

    /// `WireFormat.FieldType.getWireType()`.
    pub fn wire_type(self) -> u32 {
        match self {
            Type::Double | Type::Fixed64 | Type::Sfixed64 => 1,
            Type::Float | Type::Fixed32 | Type::Sfixed32 => 5,
            Type::String | Type::Message | Type::Bytes => 2,
            Type::Group => 3,
            _ => 0,
        }
    }

    /// `WireFormat.FieldType.isPackable()`.
    pub fn is_packable(self) -> bool {
        !matches!(
            self,
            Type::String | Type::Group | Type::Message | Type::Bytes
        )
    }
}

/// `Descriptors.FileDescriptor`.
#[derive(Debug)]
pub struct FileDescriptor {
    /// `getName()`.
    pub name: String,
    /// `getPackage()`.
    pub package: String,
    /// `getEdition()`.
    pub edition: Edition,
    /// `getFeatures()`.
    features: FeatureSet,
    /// `getDependencies()` (names).
    pub dependencies: Vec<String>,
    /// `getMessageTypes()` (pool indices).
    message_types: Vec<usize>,
    /// The pool (see [`pool_at`]).
    pool: usize,
}

impl FileDescriptor {
    /// `getDependencies()`: the files of the pool this file imports.
    // Java: com/google/protobuf/Descriptors.java:272 FileDescriptor.getDependencies
    pub fn get_dependencies(&self) -> impl Iterator<Item = &'static FileDescriptor> + '_ {
        let pool = pool_at(self.pool);
        self.dependencies.iter().map(move |name| {
            pool.find_file_by_name(name)
                .unwrap_or_else(|| panic!("dependency {name} of {} not in its pool", self.name))
        })
    }

    /// `getMessageTypes()`.
    pub fn get_message_types(&self) -> impl Iterator<Item = &'static Descriptor> + '_ {
        self.message_types
            .iter()
            .map(|&i| &pool_at(self.pool).messages[i])
    }
}

/// `Descriptors.OneofDescriptor`.
#[derive(Debug)]
pub struct OneofDescriptor {
    /// `getName()`.
    pub name: String,
    /// `getIndex()`.
    pub index: usize,
    /// `isSynthetic()`: the oneof of a proto3 `optional` field.
    pub synthetic: bool,
}

/// `Descriptors.Descriptor`.
#[derive(Debug)]
pub struct Descriptor {
    /// `getName()`.
    pub name: String,
    /// `getFullName()`.
    pub full_name: String,
    /// `getFile()` (pool index).
    file: usize,
    /// `getContainingType()` (pool index).
    containing_type: Option<usize>,
    /// `getFields()`, in declaration order.
    pub fields: Vec<FieldDescriptor>,
    /// The extensions of this type the crate compiled, in pool order (Java: those of the
    /// generated code's `ExtensionRegistry`). Their `index` follows the fields' indices.
    pub extensions: Vec<FieldDescriptor>,
    /// `getOneofs()`.
    pub oneofs: Vec<OneofDescriptor>,
    /// `getNestedTypes()` (pool indices).
    nested_types: Vec<usize>,
    /// `getOptions().getMapEntry()`.
    pub map_entry: bool,
    /// `getOptions().getMessageSetWireFormat()`.
    pub message_set_wire_format: bool,
    /// `getFeatures()`.
    features: FeatureSet,
    /// The index in the pool.
    index: usize,
    /// The pool (see [`pool_at`]).
    pool: usize,
}

/// Descriptors are singletons: equal iff the same descriptor.
impl PartialEq for Descriptor {
    fn eq(&self, other: &Descriptor) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for Descriptor {}

impl Descriptor {
    /// `getFile()`.
    pub fn get_file(&self) -> &'static FileDescriptor {
        &pool_at(self.pool).files[self.file]
    }

    /// `getContainingType()`.
    pub fn get_containing_type(&self) -> Option<&'static Descriptor> {
        self.containing_type
            .map(|i| &pool_at(self.pool).messages[i])
    }

    /// `getNestedTypes()`.
    pub fn get_nested_types(&self) -> impl Iterator<Item = &'static Descriptor> + '_ {
        self.nested_types
            .iter()
            .map(|&i| &pool_at(self.pool).messages[i])
    }

    /// `findFieldByName(name)`.
    pub fn find_field_by_name(&self, name: &str) -> Option<&FieldDescriptor> {
        self.fields.iter().find(|f| f.name == name)
    }

    /// `findFieldByNumber(number)`.
    pub fn find_field_by_number(&self, number: i32) -> Option<&FieldDescriptor> {
        self.fields.iter().find(|f| f.number == number)
    }

    /// `ExtensionRegistry.findExtensionByNumber(this, number)` over the compiled extensions.
    // Java: com/google/protobuf/ExtensionRegistry.java ExtensionRegistry.findExtensionByNumber
    pub fn find_extension_by_number(&self, number: i32) -> Option<&FieldDescriptor> {
        self.extensions.iter().find(|f| f.number == number)
    }

    /// Whether `other` is this descriptor.
    pub fn same(&self, other: &Descriptor) -> bool {
        self.pool == other.pool && self.index == other.index
    }
}

/// `Descriptors.FieldDescriptor`.
#[derive(Debug)]
pub struct FieldDescriptor {
    /// `getName()`.
    pub name: String,
    /// `getFullName()`.
    pub full_name: String,
    /// `getNumber()`.
    pub number: i32,
    /// `getType()`: the declared type, `Group` for a delimited message field (see
    /// [`DescriptorPool::delimited_type`]).
    pub type_: Type,
    repeated: bool,
    /// `proto.getLabel() == LABEL_OPTIONAL`.
    optional_label: bool,
    /// `getIndex()`: the position in the containing type's `getFields()`.
    pub index: usize,
    containing_type: usize,
    message_type: Option<usize>,
    enum_type: Option<usize>,
    /// `getContainingOneof()` (index into the containing type's oneofs, synthetic included).
    oneof_index: Option<usize>,
    /// `isProto3Optional`.
    proto3_optional: bool,
    /// `getFeatures()`.
    features: FeatureSet,
    /// `getFile()` (pool index): the file that declares the field or extension.
    file: usize,
    /// `isExtension()`.
    extension: bool,
    /// `getExtensionScope()` (pool index; `None` for a file-level extension or a field).
    extension_scope: Option<usize>,
    /// The pool (see [`pool_at`]).
    pool: usize,
}

impl FieldDescriptor {
    /// `getJavaType()`.
    pub fn get_java_type(&self) -> JavaType {
        self.type_.get_java_type()
    }

    /// `isRepeated()`.
    pub fn is_repeated(&self) -> bool {
        self.repeated
    }

    /// `isRequired()`.
    // Java: com/google/protobuf/Descriptors.java:1500 FieldDescriptor.isRequired
    pub fn is_required(&self) -> bool {
        self.features.field_presence == Some(FIELD_PRESENCE_LEGACY_REQUIRED)
    }

    /// `isOptional()`.
    // Java: com/google/protobuf/Descriptors.java:1511 FieldDescriptor.isOptional
    pub fn is_optional(&self) -> bool {
        self.optional_label && self.features.field_presence != Some(FIELD_PRESENCE_LEGACY_REQUIRED)
    }

    /// `getFile()`.
    fn get_file(&self) -> &'static FileDescriptor {
        &pool_at(self.pool).files[self.file]
    }

    /// `isExtension()`.
    pub fn is_extension(&self) -> bool {
        self.extension
    }

    /// `getExtensionScope()`: the message an extension is declared in (`None` at file level).
    // Java: com/google/protobuf/Descriptors.java FieldDescriptor.getExtensionScope
    // Record: crates/blaze_protos/tests/data/protobuf_descriptor_errors/expected.txt
    // (scripts/protobuf-descriptor-errors/record).
    pub fn get_extension_scope(&self) -> Option<&'static Descriptor> {
        if !self.extension {
            panic!(
                "UnsupportedOperationException: This field is not an extension. ({})",
                self.full_name
            );
        }
        self.extension_scope
            .map(|i| &pool_at(self.pool).messages[i])
    }

    /// `getContainingType()`.
    pub fn get_containing_type(&self) -> &'static Descriptor {
        &pool_at(self.pool).messages[self.containing_type]
    }

    /// `getMessageType()`.
    // Java: com/google/protobuf/Descriptors.java FieldDescriptor.getMessageType
    // Record: crates/blaze_protos/tests/data/protobuf_descriptor_errors/expected.txt
    // (scripts/protobuf-descriptor-errors/record).
    pub fn get_message_type(&self) -> &'static Descriptor {
        match self.message_type {
            Some(i) => &pool_at(self.pool).messages[i],
            None => panic!(
                "UnsupportedOperationException: This field is not of message type. ({})",
                self.full_name
            ),
        }
    }

    /// `getEnumType()`.
    // Java: com/google/protobuf/Descriptors.java FieldDescriptor.getEnumType
    // Record: crates/blaze_protos/tests/data/protobuf_descriptor_errors/expected.txt
    // (scripts/protobuf-descriptor-errors/record).
    pub fn get_enum_type(&self) -> &'static EnumDescriptor {
        match self.enum_type {
            Some(i) => &pool_at(self.pool).enums[i],
            None => panic!(
                "UnsupportedOperationException: This field is not of enum type. ({})",
                self.full_name
            ),
        }
    }

    /// `getContainingOneof()`.
    pub fn get_containing_oneof(&self) -> Option<&'static OneofDescriptor> {
        self.oneof_index
            .map(|i| &self.get_containing_type().oneofs[i])
    }

    /// `getRealContainingOneof()`.
    pub fn get_real_containing_oneof(&self) -> Option<&'static OneofDescriptor> {
        self.get_containing_oneof().filter(|o| !o.synthetic)
    }

    /// `isMapField()`.
    // Java: com/google/protobuf/Descriptors.java FieldDescriptor.isMapField
    pub fn is_map_field(&self) -> bool {
        self.type_ == Type::Message && self.repeated && self.get_message_type().map_entry
    }

    /// `isPacked()`.
    // Java: com/google/protobuf/Descriptors.java:1528 FieldDescriptor.isPacked
    pub fn is_packed(&self) -> bool {
        if !self.is_packable() {
            return false;
        }
        self.features.repeated_field_encoding == Some(REPEATED_FIELD_ENCODING_PACKED)
    }

    /// `needsUtf8Check()`.
    // Java: com/google/protobuf/Descriptors.java:1471 FieldDescriptor.needsUtf8Check
    pub fn needs_utf8_check(&self) -> bool {
        if self.type_ != Type::String {
            return false;
        }
        if self.get_containing_type().map_entry {
            // Always enforce strict UTF-8 checking for map fields.
            return true;
        }
        if self.features.java().utf8_validation == Some(UTF8_VALIDATION_VERIFY) {
            return true;
        }
        self.features.utf8_validation == Some(UTF8_VALIDATION_VERIFY)
    }

    /// `isPackable()`.
    pub fn is_packable(&self) -> bool {
        self.repeated && self.type_.is_packable()
    }

    /// `hasPresence()`.
    // Java: com/google/protobuf/Descriptors.java:1624 FieldDescriptor.hasPresence
    pub fn has_presence(&self) -> bool {
        if self.repeated {
            return false;
        }
        self.proto3_optional
            || self.type_ == Type::Message
            || self.type_ == Type::Group
            || self.extension
            || self.oneof_index.is_some()
            || self.features.field_presence != Some(FIELD_PRESENCE_IMPLICIT)
    }

    /// `hasOptionalKeyword()`: whether the field was written with `optional` in the `.proto`
    /// file (a proto3 `optional` field, or a singular non-oneof proto2 field not `required`).
    // Java: com/google/protobuf/Descriptors.java:1606 FieldDescriptor.hasOptionalKeyword
    pub fn has_optional_keyword(&self) -> bool {
        self.proto3_optional
            || (self.get_file().edition == Edition::PROTO2
                && !self.is_required()
                && !self.repeated
                && self.oneof_index.is_none())
    }

    /// `isGroupLike()`.
    // Java: com/google/protobuf/Descriptors.java:1641 FieldDescriptor.isGroupLike
    pub fn is_group_like(&self) -> bool {
        if self.type_ != Type::Group {
            // Groups are always tag-delimited.
            return false;
        }

        let message_type = self.get_message_type();
        // PORT: `toLowerCase()` of an identifier (ASCII).
        if message_type.name.to_ascii_lowercase() != self.name {
            // Group fields always are always the lowercase type name.
            return false;
        }

        if message_type.file != self.get_containing_type().file {
            // Groups could only be defined in the same file they're used.
            return false;
        }

        // Group messages are always defined in the same scope as the field.
        if self.extension {
            message_type.containing_type == self.extension_scope
        } else {
            message_type.containing_type == Some(self.containing_type)
        }
    }

    /// `legacyEnumFieldTreatedAsClosed()`: whether unknown values of this enum field go to the
    /// unknown fields when parsed.
    // Java: com/google/protobuf/Descriptors.java:1733 FieldDescriptor.legacyEnumFieldTreatedAsClosed
    pub fn enum_is_closed(&self) -> bool {
        // Don't check JavaFeaturesProto extension for files without dependencies.
        if self.get_file().dependencies.is_empty() {
            return self.type_ == Type::Enum && self.get_enum_type().is_closed();
        }
        self.type_ == Type::Enum
            && (self.features.java().legacy_closed_enum == Some(true)
                || self.get_enum_type().is_closed())
    }
}

/// `Descriptors.EnumDescriptor`.
#[derive(Debug)]
pub struct EnumDescriptor {
    /// `getName()`.
    pub name: String,
    /// `getFullName()`.
    pub full_name: String,
    /// `getValues()`, in declaration order.
    pub values: Vec<EnumValueDescriptor>,
    /// `getFeatures()`.
    features: FeatureSet,
}

/// `Descriptors.EnumValueDescriptor`.
#[derive(Debug)]
pub struct EnumValueDescriptor {
    /// `getName()`.
    pub name: String,
    /// `getNumber()`.
    pub number: i32,
    /// `getIndex()`.
    pub index: usize,
}

impl EnumDescriptor {
    /// `isClosed()`.
    // Java: com/google/protobuf/Descriptors.java:2382 EnumDescriptor.isClosed
    pub fn is_closed(&self) -> bool {
        self.features.enum_type == Some(ENUM_TYPE_CLOSED)
    }

    /// `findValueByNumber(number)`: the first value declared with that number.
    pub fn find_value_by_number(&self, number: i32) -> Option<&EnumValueDescriptor> {
        self.values.iter().find(|v| v.number == number)
    }

    /// `findValueByName(name)`.
    pub fn find_value_by_name(&self, name: &str) -> Option<&EnumValueDescriptor> {
        self.values.iter().find(|v| v.name == name)
    }
}

/// All descriptors of the crate's generated types ([`pool`]), or of the files of one
/// descriptor set ([`build_from_descriptor_set`]).
#[derive(Debug)]
pub struct DescriptorPool {
    /// Its number for [`pool_at`].
    id: usize,
    files: Vec<FileDescriptor>,
    messages: Vec<Descriptor>,
    enums: Vec<EnumDescriptor>,
    message_by_name: HashMap<String, usize>,
    enum_by_name: HashMap<String, usize>,
    file_by_name: HashMap<String, usize>,
}

/// The pool, decoded on first use.
pub fn pool() -> &'static DescriptorPool {
    static POOL: OnceLock<DescriptorPool> = OnceLock::new();
    POOL.get_or_init(|| {
        let fds = FileDescriptorSet::decode(DESCRIPTOR_SET).expect("embedded descriptor set");
        let features = feature_protos::FileDescriptorSet::decode(DESCRIPTOR_SET)
            .expect("embedded descriptor set");
        DescriptorPool::build(&fds, &features, 0)
    })
}

/// The pools [`build_from_descriptor_set`] made; pool `n` is element `n - 1`.
static BUILT_POOLS: RwLock<Vec<&'static DescriptorPool>> = RwLock::new(Vec::new());

/// The pool with this number: 0 is [`pool`] (the crate's generated types), the others are those
/// of [`build_from_descriptor_set`].
fn pool_at(id: usize) -> &'static DescriptorPool {
    if id == 0 {
        pool()
    } else {
        BUILT_POOLS.read().unwrap()[id - 1]
    }
}

/// The descriptors of the files of the `FileDescriptorSet` `data`, each file built against the
/// files it imports, which come earlier in the set (`protoc --include_imports` order). The pool
/// lives as long as the process.
///
/// PORT: Java builds one `FileDescriptor` at a time from its proto and its dependencies'
/// descriptors; here the files of one set are built together into a pool of their own, which
/// shares no descriptor with [`pool`] (a file of both, such as `google/protobuf/any.proto`, is
/// built again). Java's descriptors are garbage-collected; this pool is leaked and stays
/// registered for the life of the process, so every call costs its memory until exit. Only
/// tests call it (protobuf's own test schemas, once per test binary); a product caller would
/// have to build each set once. Descriptors are compared by identity as in Java: two builds of
/// the same set give descriptors that are not [`Descriptor::same`] (pinned by
/// `tests::two_builds_of_one_set_are_not_the_same_descriptors`).
// Java: com/google/protobuf/Descriptors.java:409 FileDescriptor.buildFrom
pub fn build_from_descriptor_set(data: &[u8]) -> &'static DescriptorPool {
    let fds = FileDescriptorSet::decode(data).expect("a FileDescriptorSet");
    let features = feature_protos::FileDescriptorSet::decode(data).expect("a FileDescriptorSet");
    let mut pools = BUILT_POOLS.write().unwrap();
    let id = pools.len() + 1;
    let built: &'static DescriptorPool =
        Box::leak(Box::new(DescriptorPool::build(&fds, &features, id)));
    pools.push(built);
    built
}

impl DescriptorPool {
    /// The message type with this full name.
    pub fn find_message_type_by_name(&self, full_name: &str) -> Option<&Descriptor> {
        self.message_by_name
            .get(full_name)
            .map(|&i| &self.messages[i])
    }

    /// The enum type with this full name.
    pub fn find_enum_type_by_name(&self, full_name: &str) -> Option<&EnumDescriptor> {
        self.enum_by_name.get(full_name).map(|&i| &self.enums[i])
    }

    /// The file with this name.
    pub fn find_file_by_name(&self, name: &str) -> Option<&FileDescriptor> {
        self.file_by_name.get(name).map(|&i| &self.files[i])
    }

    fn build(
        fds: &FileDescriptorSet,
        ffds: &feature_protos::FileDescriptorSet,
        id: usize,
    ) -> DescriptorPool {
        // Pass 1: names and indices.
        let mut message_by_name = HashMap::new();
        let mut enum_by_name = HashMap::new();
        let mut message_count = 0;
        let mut enum_count = 0;
        fn walk_names(
            prefix: &str,
            msgs: &[DescriptorProto],
            enums: &[EnumDescriptorProto],
            message_by_name: &mut HashMap<String, usize>,
            enum_by_name: &mut HashMap<String, usize>,
            message_count: &mut usize,
            enum_count: &mut usize,
        ) {
            for e in enums {
                enum_by_name.insert(join(prefix, e.name()), *enum_count);
                *enum_count += 1;
            }
            for m in msgs {
                let full = join(prefix, m.name());
                message_by_name.insert(full.clone(), *message_count);
                *message_count += 1;
                walk_names(
                    &full,
                    &m.nested_type,
                    &m.enum_type,
                    message_by_name,
                    enum_by_name,
                    message_count,
                    enum_count,
                );
            }
        }
        for file in &fds.file {
            walk_names(
                file.package(),
                &file.message_type,
                &file.enum_type,
                &mut message_by_name,
                &mut enum_by_name,
                &mut message_count,
                &mut enum_count,
            );
        }

        // Pass 2: the descriptors, in the same walk order.
        let mut pool = DescriptorPool {
            id,
            files: Vec::new(),
            messages: Vec::with_capacity(message_count),
            enums: Vec::with_capacity(enum_count),
            message_by_name,
            enum_by_name,
            file_by_name: HashMap::new(),
        };
        let mut editions = Vec::new();
        for (file_index, (file, ffile)) in fds.file.iter().zip(&ffds.file).enumerate() {
            // Java: com/google/protobuf/Descriptors.java:282 FileDescriptor.getEdition
            let edition = match file.syntax() {
                "editions" => Edition::from_proto(ffile.edition),
                "proto3" => Edition::PROTO3,
                _ => Edition::PROTO2,
            };
            editions.push(edition);
            let java_string_check_utf8 = file
                .options
                .as_ref()
                .and_then(|o| o.java_string_check_utf8)
                .unwrap_or(false);
            let file_features = resolve_features(
                None,
                edition,
                infer_file_legacy_features(edition, java_string_check_utf8),
                &feature_protos::features(ffile.options.as_ref().and_then(|o| o.features.as_ref())),
            );
            let mut top = Vec::new();
            pool.add_types(
                file_index,
                edition,
                &file_features,
                file.package(),
                None,
                (&file.message_type, &ffile.message_type),
                (&file.enum_type, &ffile.enum_type),
                &mut top,
            );
            pool.file_by_name
                .insert(file.name().to_string(), file_index);
            pool.files.push(FileDescriptor {
                name: file.name().to_string(),
                package: file.package().to_string(),
                edition,
                features: file_features,
                dependencies: file.dependency.clone(),
                message_types: top,
                pool: id,
            });
        }
        // `getType()` of the fields, now that every type exists.
        for m in 0..pool.messages.len() {
            for f in 0..pool.messages[m].fields.len() {
                let field = &pool.messages[m].fields[f];
                let type_ = pool.delimited_type(field);
                pool.messages[m].fields[f].type_ = type_;
            }
        }
        // Pass 3: the extensions, now that every type has its index.
        for (file_index, (file, ffile)) in fds.file.iter().zip(&ffds.file).enumerate() {
            let file_features = pool.files[file_index].features.clone();
            pool.add_extensions(
                file_index,
                editions[file_index],
                &file_features,
                file.package(),
                None,
                (&file.extension, &ffile.extension),
                (&file.message_type, &ffile.message_type),
            );
        }
        pool
    }

    /// `getType()` of `field`: `Group` for a message field encoded delimited (not a map field,
    /// not a field of a map entry), the declared type otherwise.
    // Java: com/google/protobuf/Descriptors.java:1449 FieldDescriptor.getType
    fn delimited_type(&self, field: &FieldDescriptor) -> Type {
        if field.type_ == Type::Message
            && !field
                .message_type
                .is_some_and(|t| self.messages[t].map_entry)
            && !self.messages[field.containing_type].map_entry
            && field.features.message_encoding == Some(MESSAGE_ENCODING_DELIMITED)
        {
            return Type::Group;
        }
        field.type_
    }

    /// Registers the extensions declared at `prefix` (scope `scope`, whose features are
    /// `parent_features`) and in the nested types of `msgs` on the messages they extend.
    #[allow(clippy::too_many_arguments)]
    fn add_extensions(
        &mut self,
        file: usize,
        edition: Edition,
        parent_features: &FeatureSet,
        prefix: &str,
        scope: Option<usize>,
        (extensions, fextensions): (
            &[prost_types::FieldDescriptorProto],
            &[feature_protos::FieldDescriptorProto],
        ),
        (msgs, fmsgs): (&[DescriptorProto], &[feature_protos::DescriptorProto]),
    ) {
        for (f, ff) in extensions.iter().zip(fextensions) {
            let extendee_name = f.extendee().trim_start_matches('.');
            let extendee = *self
                .message_by_name
                .get(extendee_name)
                .unwrap_or_else(|| panic!("unresolved extendee {extendee_name}"));
            let type_ = Type::from_proto(f.r#type());
            let resolve = |map: &HashMap<String, usize>| {
                let name = f.type_name().trim_start_matches('.');
                *map.get(name)
                    .unwrap_or_else(|| panic!("unresolved type {name}"))
            };
            let index =
                self.messages[extendee].fields.len() + self.messages[extendee].extensions.len();
            let features = resolve_features(
                Some(parent_features),
                edition,
                infer_field_legacy_features(edition, f),
                &feature_protos::features(ff.options.as_ref().and_then(|o| o.features.as_ref())),
            );
            let mut descriptor = FieldDescriptor {
                name: f.name().to_string(),
                full_name: join(prefix, f.name()),
                number: f.number(),
                type_,
                repeated: f.label() == ProtoLabel::Repeated,
                optional_label: f.label() == ProtoLabel::Optional,
                index,
                containing_type: extendee,
                message_type: matches!(type_, Type::Message | Type::Group)
                    .then(|| resolve(&self.message_by_name)),
                enum_type: (type_ == Type::Enum).then(|| resolve(&self.enum_by_name)),
                oneof_index: None,
                proto3_optional: f.proto3_optional(),
                features,
                file,
                extension: true,
                extension_scope: scope,
                pool: self.id,
            };
            descriptor.type_ = self.delimited_type(&descriptor);
            // Java: com/google/protobuf/Descriptors.java:2096 FieldDescriptor.validateFeatures
            if self.messages[extendee].message_set_wire_format
                && (descriptor.is_required()
                    || descriptor.repeated
                    || descriptor.type_ != Type::Message)
            {
                panic!(
                    "{}: Extensions of MessageSets may not be required or repeated messages.",
                    descriptor.full_name
                );
            }
            self.messages[extendee].extensions.push(descriptor);
        }
        for (m, fm) in msgs.iter().zip(fmsgs) {
            let full_name = join(prefix, m.name());
            let index = self.message_by_name[&full_name];
            let features = self.messages[index].features.clone();
            self.add_extensions(
                file,
                edition,
                &features,
                &full_name,
                Some(index),
                (&m.extension, &fm.extension),
                (&m.nested_type, &fm.nested_type),
            );
        }
    }

    /// Adds the enums and messages declared at `prefix` (in the file `file` of `edition`, under
    /// a parent whose features are `parent_features`), each with its resolved features.
    #[allow(clippy::too_many_arguments)]
    fn add_types(
        &mut self,
        file: usize,
        edition: Edition,
        parent_features: &FeatureSet,
        prefix: &str,
        containing_type: Option<usize>,
        (msgs, fmsgs): (&[DescriptorProto], &[feature_protos::DescriptorProto]),
        (enums, fenums): (
            &[EnumDescriptorProto],
            &[feature_protos::EnumDescriptorProto],
        ),
        out: &mut Vec<usize>,
    ) {
        for (e, fe) in enums.iter().zip(fenums) {
            self.enums.push(EnumDescriptor {
                name: e.name().to_string(),
                full_name: join(prefix, e.name()),
                values: e
                    .value
                    .iter()
                    .enumerate()
                    .map(|(index, v)| EnumValueDescriptor {
                        name: v.name().to_string(),
                        number: v.number(),
                        index,
                    })
                    .collect(),
                features: resolve_features(
                    Some(parent_features),
                    edition,
                    FeatureSet::default(),
                    &feature_protos::features(
                        fe.options.as_ref().and_then(|o| o.features.as_ref()),
                    ),
                ),
            });
        }
        for (m, fm) in msgs.iter().zip(fmsgs) {
            let full_name = join(prefix, m.name());
            let index = self.messages.len();
            debug_assert_eq!(self.message_by_name[&full_name], index);
            let message_features = resolve_features(
                Some(parent_features),
                edition,
                FeatureSet::default(),
                &feature_protos::features(fm.options.as_ref().and_then(|o| o.features.as_ref())),
            );
            // Oneofs are resolved before the fields in them.
            let oneof_features: Vec<FeatureSet> = fm
                .oneof_decl
                .iter()
                .map(|o| {
                    resolve_features(
                        Some(&message_features),
                        edition,
                        FeatureSet::default(),
                        &feature_protos::features(
                            o.options.as_ref().and_then(|o| o.features.as_ref()),
                        ),
                    )
                })
                .collect();
            let fields = m
                .field
                .iter()
                .zip(&fm.field)
                .enumerate()
                .map(|(field_index, (f, ff))| {
                    let type_ = Type::from_proto(f.r#type());
                    let resolve = |map: &HashMap<String, usize>| {
                        let name = f.type_name().trim_start_matches('.');
                        *map.get(name)
                            .unwrap_or_else(|| panic!("unresolved type {name}"))
                    };
                    let oneof_index = f.oneof_index.map(|i| i as usize);
                    // The parent of a field in a oneof is the oneof.
                    let parent = match oneof_index {
                        Some(i) => &oneof_features[i],
                        None => &message_features,
                    };
                    FieldDescriptor {
                        name: f.name().to_string(),
                        full_name: join(&full_name, f.name()),
                        number: f.number(),
                        type_,
                        repeated: f.label() == ProtoLabel::Repeated,
                        optional_label: f.label() == ProtoLabel::Optional,
                        index: field_index,
                        containing_type: index,
                        message_type: matches!(type_, Type::Message | Type::Group)
                            .then(|| resolve(&self.message_by_name)),
                        enum_type: (type_ == Type::Enum).then(|| resolve(&self.enum_by_name)),
                        oneof_index,
                        proto3_optional: f.proto3_optional(),
                        features: resolve_features(
                            Some(parent),
                            edition,
                            infer_field_legacy_features(edition, f),
                            &feature_protos::features(
                                ff.options.as_ref().and_then(|o| o.features.as_ref()),
                            ),
                        ),
                        file,
                        extension: false,
                        extension_scope: None,
                        pool: self.id,
                    }
                })
                .collect::<Vec<_>>();
            let oneofs = m
                .oneof_decl
                .iter()
                .enumerate()
                .map(|(i, o)| OneofDescriptor {
                    name: o.name().to_string(),
                    index: i,
                    synthetic: fields
                        .iter()
                        .any(|f| f.oneof_index == Some(i) && f.proto3_optional),
                })
                .collect();
            let options = m.options.as_ref();
            self.messages.push(Descriptor {
                name: m.name().to_string(),
                full_name: full_name.clone(),
                file,
                containing_type,
                fields,
                extensions: Vec::new(),
                oneofs,
                nested_types: Vec::new(),
                map_entry: options.and_then(|o| o.map_entry).unwrap_or(false),
                message_set_wire_format: options
                    .and_then(|o| o.message_set_wire_format)
                    .unwrap_or(false),
                features: message_features.clone(),
                index,
                pool: self.id,
            });
            out.push(index);
            let mut nested = Vec::new();
            self.add_types(
                file,
                edition,
                &message_features,
                &full_name,
                Some(index),
                (&m.nested_type, &fm.nested_type),
                (&m.enum_type, &fm.enum_type),
                &mut nested,
            );
            self.messages[index].nested_types = nested;
        }
    }
}

fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}.{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeSet, HashSet};

    /// The full names of the messages, enums and extensions declared in `file`.
    fn declared_in(file: &prost_types::FileDescriptorProto, names: &mut HashSet<String>) {
        fn walk(
            prefix: &str,
            msgs: &[DescriptorProto],
            enums: &[EnumDescriptorProto],
            extensions: &[prost_types::FieldDescriptorProto],
            names: &mut HashSet<String>,
        ) {
            names.extend(enums.iter().map(|e| join(prefix, e.name())));
            names.extend(extensions.iter().map(|x| join(prefix, x.name())));
            for m in msgs {
                let full = join(prefix, m.name());
                walk(&full, &m.nested_type, &m.enum_type, &m.extension, names);
                names.insert(full);
            }
        }
        walk(
            file.package(),
            &file.message_type,
            &file.enum_type,
            &file.extension,
            names,
        );
    }

    /// One line of `descriptor_features.txt` for a field or an extension.
    fn field_line(kind: &str, f: &FieldDescriptor) -> String {
        let closed = if f.type_ == Type::Enum {
            f.enum_is_closed().to_string()
        } else {
            "-".to_string()
        };
        format!(
            "{kind}\t{}\tpresence={}\trequired={}\tpacked={}\tclosed={closed}",
            f.full_name,
            f.has_presence(),
            f.is_required(),
            f.is_packed(),
        )
    }

    /// The features every field, extension and enum of the pool resolves to (`hasPresence`,
    /// `isRequired`, `isPacked`, `legacyEnumFieldTreatedAsClosed`, `EnumDescriptor.isClosed`)
    /// are those protobuf-java's `Descriptors` gives the same files in the oracle's server jar
    /// (`scripts/descriptor-features/record`). Files the jar lacks are listed as `MISSING` and
    /// left out. Blaze-only test: the dump that guards the port of the feature resolution
    /// (Descriptors.java:3070 GenericDescriptor.resolveFeatures).
    /// Java compares descriptors by identity: a type of one build of a set is not the same
    /// type of another build, nor of [`pool`].
    #[test]
    fn two_builds_of_one_set_are_not_the_same_descriptors() {
        let name = "google.protobuf.Any";
        let first = build_from_descriptor_set(DESCRIPTOR_SET)
            .find_message_type_by_name(name)
            .unwrap();
        let second = build_from_descriptor_set(DESCRIPTOR_SET)
            .find_message_type_by_name(name)
            .unwrap();
        let embedded = pool().find_message_type_by_name(name).unwrap();
        assert!(first.same(first));
        assert!(!first.same(second));
        assert!(!first.same(embedded));
        assert!(first != second);
        assert_eq!(first.full_name, second.full_name);
    }

    #[test]
    fn resolved_features_match_the_oracle_jdk() {
        let data = include_str!("../tests/data/descriptor_features.txt");
        let missing: Vec<&str> = data
            .lines()
            .filter_map(|l| l.strip_prefix("MISSING\t"))
            .collect();
        let fds = FileDescriptorSet::decode(DESCRIPTOR_SET).unwrap();
        let mut excluded = HashSet::new();
        for file in &fds.file {
            if missing.contains(&file.name()) {
                declared_in(file, &mut excluded);
            }
        }
        assert_eq!(
            missing.len(),
            fds.file
                .iter()
                .filter(|f| missing.contains(&f.name()))
                .count(),
            "every MISSING file is in the pool"
        );

        let pool = pool();
        let mut got = BTreeSet::new();
        for m in &pool.messages {
            if excluded.contains(&m.full_name) {
                continue;
            }
            for f in &m.fields {
                got.insert(field_line("F", f));
            }
            for x in &m.extensions {
                if !excluded.contains(&x.full_name) {
                    got.insert(field_line("X", x));
                }
            }
        }
        for e in &pool.enums {
            if !excluded.contains(&e.full_name) {
                got.insert(format!("E\t{}\tclosed={}", e.full_name, e.is_closed()));
            }
        }
        let want: BTreeSet<String> = data
            .lines()
            .filter(|l| !l.starts_with("MISSING\t"))
            .map(str::to_string)
            .collect();
        // The kind and full name of a line.
        let key = |l: &String| l.splitn(3, '\t').take(2).collect::<Vec<_>>().join("\t");
        let want_keys: BTreeSet<String> = want.iter().map(key).collect();
        let got_keys: BTreeSet<String> = got.iter().map(key).collect();
        let only_java: Vec<&String> = want_keys.difference(&got_keys).collect();
        let only_blaze: Vec<&String> = got_keys.difference(&want_keys).collect();
        assert_eq!(only_java, SKEW_JAVA_ONLY.to_vec(), "names only the jar has");
        assert_eq!(only_blaze, SKEW_BLAZE_ONLY.to_vec(), "names only Blaze has");
        let mismatched: Vec<(&String, Option<&String>)> = want
            .iter()
            .filter(|l| got_keys.contains(&key(l)) && !got.contains(*l))
            .map(|l| (l, got.iter().find(|g| key(g) == key(l))))
            .collect();
        assert!(mismatched.is_empty(), "java, blaze: {mismatched:#?}");
        assert_eq!(want.len() - only_java.len(), 2089, "the lines compared");
    }

    /// Names (kind, full name) the server jar's descriptors have and the pool lacks: the jar's
    /// `descriptor.proto` is protobuf 33.4's, the pool's is the one `protox` 0.10 bundles
    /// (`build.rs`), which is older. Version skew of the input files, not of the resolution
    /// (finding F14, S2). Not reachable from an output: no crate outside `blaze_protos` uses a
    /// `descriptor.proto` type (only `Any`, `Timestamp`, `Empty`, `Duration` of
    /// `google.protobuf`); no Blaze output message holds a descriptor message, so the pool's
    /// descriptor types are never printed, serialised or parsed for an output; the extension
    /// `failure_details.proto` declares on `EnumValueOptions` is not read through descriptors;
    /// and the Java edition defaults are decoded with this module's own `FeatureSetDefaults`
    /// and `FeatureSet`, which carry protobuf 33.4's field numbers (`edition` 3,
    /// `overridable_features` 4, `fixed_features` 5), not with the pool's schema, so none of
    /// the 170 bytes is lost.
    const SKEW_JAVA_ONLY: &[&str] = &[
        "E\tgoogle.protobuf.FeatureSet.EnforceNamingStyle",
        "E\tgoogle.protobuf.FeatureSet.VisibilityFeature.DefaultSymbolVisibility",
        "E\tgoogle.protobuf.SymbolVisibility",
        "F\tgoogle.protobuf.DescriptorProto.visibility",
        "F\tgoogle.protobuf.EnumDescriptorProto.visibility",
        "F\tgoogle.protobuf.EnumValueOptions.feature_support",
        "F\tgoogle.protobuf.FeatureSet.default_symbol_visibility",
        "F\tgoogle.protobuf.FeatureSet.enforce_naming_style",
        "F\tgoogle.protobuf.FeatureSetDefaults.FeatureSetEditionDefault.fixed_features",
        "F\tgoogle.protobuf.FeatureSetDefaults.FeatureSetEditionDefault.overridable_features",
        "F\tgoogle.protobuf.FieldOptions.FeatureSupport.deprecation_warning",
        "F\tgoogle.protobuf.FieldOptions.FeatureSupport.edition_deprecated",
        "F\tgoogle.protobuf.FieldOptions.FeatureSupport.edition_introduced",
        "F\tgoogle.protobuf.FieldOptions.FeatureSupport.edition_removed",
        "F\tgoogle.protobuf.FieldOptions.feature_support",
        "F\tgoogle.protobuf.FileDescriptorProto.option_dependency",
    ];

    /// Names the pool has and the server jar's descriptors lack: two of the older
    /// `descriptor.proto` (see [`SKEW_JAVA_ONLY`]).
    ///
    /// `google/rpc/error_details.proto` is the one of Maven `proto-google-common-protos` 2.51.0
    /// (finding F15, see the crate documentation), the version the server jar's `google.rpc`
    /// classes come from, so its `QuotaFailure.Violation` agrees. The other vendored googleapis
    /// files were compared with the `.proto` resources in the server jar (2026-12-13): the
    /// pin's googleapis `client.proto` has two fields the jar's resource lacks
    /// (`PythonSettings.ExperimentalFeatures.unversioned_package_disabled`,
    /// `SelectiveGapicGeneration.generate_omitted_as_internal`), but the jar's compiled
    /// `ClientProto` has them too (no line here); `annotations.proto`, `http.proto`,
    /// `field_behavior.proto`, `launch_stage.proto`, `longrunning/operations.proto` and
    /// `rpc/status.proto` differ in their copyright year only (and `http.proto` in
    /// `option cc_enable_arenas`), which changes no descriptor field; `bytestream.proto`, the
    /// three `devtools/build/v1` files and the remote-apis files are not resources of the jar
    /// and are the pin's sources byte for byte.
    const SKEW_BLAZE_ONLY: &[&str] = &[
        "F\tgoogle.protobuf.FeatureSetDefaults.FeatureSetEditionDefault.features",
        "F\tgoogle.protobuf.FileOptions.php_generic_services",
    ];
}
