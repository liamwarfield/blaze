//! Port of `TypeCheckedTagTest` (src/test/java/com/google/devtools/build/lib/bazel/bzlmod).
//!
//! PORT: Java passes `labelConverter = null` where the tag has no label attribute (the converter
//! is then never read); `TypeCheckedTag::create` takes a reference, so those tests pass
//! [`unused_label_converter`], which none of them reaches either.

use std::sync::Arc;

use blaze_bzlmod_model::AttributeValue;
use blaze_bzlmod_model::AttributeValues;
use blaze_bzlmod_model::ModuleKey;
use blaze_bzlmod_model::Tag;
use blaze_bzlmod_model::Version;
use blaze_cmdline::Label;
use blaze_cmdline::PackageIdentifier;
use blaze_cmdline::RepositoryMapping;
use blaze_cmdline::RepositoryName;
use blaze_events::Location;
use blaze_packages::attribute::attribute::AllowedValueSet;
use blaze_packages::attribute::attribute::Attribute;
use blaze_packages::attribute::attribute::attr;
use blaze_packages::types::AttrValue;
use blaze_packages::types::FileTypeSet;
use blaze_packages::types::LabelConverter;
use blaze_packages::types::type_::Type;
use blaze_repo_rules::bzlmod::starlark_bazel_module::SortKey;
use blaze_repo_rules::bzlmod::starlark_bazel_module::TypeCheckedTag;
use blaze_repo_rules::bzlmod::tag_class::TagClass;
use blaze_starlark::label::LabelValue;
use indexmap::IndexMap;
use starlark::values::FrozenHeap;
use starlark::values::FrozenValue;
use starlark::values::Value;
use starlark::values::dict::AllocDict;

// Java: com/google/devtools/build/lib/bazel/bzlmod/BzlmodTestUtil.java:41 BzlmodTestUtil.createModuleKey
fn create_module_key(name: &str, version: &str) -> ModuleKey {
    ModuleKey::new(name, Version::parse(version).unwrap())
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/BzlmodTestUtil.java:322 BzlmodTestUtil.createRepositoryMapping
fn create_repository_mapping(key: &ModuleKey, names: &[&str]) -> RepositoryMapping {
    let mut entries = Vec::new();
    for pair in names.chunks(2) {
        entries.push((pair[0], RepositoryName::create_unvalidated(pair[1])));
    }
    RepositoryMapping::create(entries, key.get_canonical_repo_name_without_version())
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/BzlmodTestUtil.java:331 BzlmodTestUtil.createTagClass
fn create_tag_class(attrs: Vec<Attribute>) -> Arc<TagClass> {
    Arc::new(TagClass::create(attrs, Some("doc".to_owned())))
}

/// A builder for [`Tag`] for testing purposes.
// Java: com/google/devtools/build/lib/bazel/bzlmod/BzlmodTestUtil.java:336 BzlmodTestUtil.TestTagBuilder
struct TestTagBuilder {
    attr_values: Vec<(String, AttributeValue)>,
    location: Location,
    tag_name: String,
    dev_dependency: bool,
}

impl TestTagBuilder {
    // Java: com/google/devtools/build/lib/bazel/bzlmod/BzlmodTestUtil.java:347 BzlmodTestUtil.TestTagBuilder.addAttr
    fn add_attr(mut self, attr_name: &str, attr_value: AttributeValue) -> Self {
        self.attr_values.push((attr_name.to_owned(), attr_value));
        self
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/BzlmodTestUtil.java:353 BzlmodTestUtil.TestTagBuilder.setDevDependency
    fn set_dev_dependency(mut self) -> Self {
        self.dev_dependency = true;
        self
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/BzlmodTestUtil.java:358 BzlmodTestUtil.TestTagBuilder.build
    fn build(self) -> Tag {
        Tag {
            tag_name: self.tag_name,
            location: self.location,
            attribute_values: AttributeValues::create(self.attr_values),
            dev_dependency: self.dev_dependency,
        }
    }
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/BzlmodTestUtil.java:368 BzlmodTestUtil.buildTag
fn build_tag(tag_name: &str) -> TestTagBuilder {
    TestTagBuilder {
        attr_values: Vec::new(),
        location: Location::builtin().clone(),
        tag_name: tag_name.to_owned(),
        dev_dependency: false,
    }
}

/// Stands in for Java's `null` label converter (see the PORT note above).
fn unused_label_converter() -> LabelConverter {
    LabelConverter::new(
        &blaze_cmdline::package_identifier::EMPTY_PACKAGE_ID,
        blaze_cmdline::repository_mapping::EMPTY.clone(),
    )
}

fn string_list(items: &[&str]) -> AttributeValue {
    AttributeValue::List(
        items
            .iter()
            .map(|s| AttributeValue::String((*s).to_owned()))
            .collect(),
    )
}

fn frozen_string_list(heap: &FrozenHeap, items: &[&str]) -> FrozenValue {
    heap.alloc(
        items
            .iter()
            .map(|s| heap.alloc(*s))
            .collect::<Vec<FrozenValue>>(),
    )
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/TypeCheckedTagTest.java:51 TypeCheckedTagTest.getattr
fn getattr<'v>(structure: &TypeCheckedTag, field_name: &str) -> Value<'v> {
    structure.get_value(field_name).unwrap()
}

fn key(module_index: i32, tag_index: i32) -> SortKey {
    SortKey {
        module_index,
        tag_index,
    }
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/TypeCheckedTagTest.java:61 TypeCheckedTagTest.basic
#[test]
fn basic() {
    let heap = FrozenHeap::new();
    let type_checked_tag = TypeCheckedTag::create(
        &create_tag_class(vec![attr("foo", Type::Integer).build()]),
        &build_tag("tag_name")
            .add_attr("foo", AttributeValue::Int(3))
            .set_dev_dependency()
            .build(),
        /* labelConverter= */ &unused_label_converter(),
        "root module",
        /* moduleIndex= */ 0,
        /* tagIndex= */ 0,
        &heap,
    )
    .unwrap();
    assert_eq!(type_checked_tag.get_field_names(), vec!["foo"]);
    assert_eq!(getattr(&type_checked_tag, "foo").unpack_i32(), Some(3));
    assert!(type_checked_tag.is_dev_dependency());
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/TypeCheckedTagTest.java:76 TypeCheckedTagTest.label
#[test]
fn label() {
    let heap = FrozenHeap::new();
    let type_checked_tag = TypeCheckedTag::create(
        &create_tag_class(vec![
            attr("foo", Type::LabelList)
                .allowed_file_types(FileTypeSet::AnyFile)
                .build(),
        ]),
        &build_tag("tag_name")
            .add_attr(
                "foo",
                string_list(&[":thing1", "//pkg:thing2", "@repo//pkg:thing3"]),
            )
            .build(),
        &LabelConverter::new(
            &PackageIdentifier::parse("@myrepo//mypkg").unwrap(),
            create_repository_mapping(&create_module_key("test", "1.0"), &["repo", "other_repo"]),
        ),
        "root module",
        /* moduleIndex= */ 0,
        /* tagIndex= */ 0,
        &heap,
    )
    .unwrap();
    assert_eq!(type_checked_tag.get_field_names(), vec!["foo"]);
    let expected = heap.alloc(
        [
            "@myrepo//mypkg:thing1",
            "@myrepo//pkg:thing2",
            "@other_repo//pkg:thing3",
        ]
        .iter()
        .map(|l| heap.alloc(LabelValue(Label::parse_canonical_unchecked(l))))
        .collect::<Vec<FrozenValue>>(),
    );
    assert!(
        getattr(&type_checked_tag, "foo")
            .equals(expected.to_value())
            .unwrap(),
        "{}",
        getattr(&type_checked_tag, "foo")
    );
    assert!(!type_checked_tag.is_dev_dependency());
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/TypeCheckedTagTest.java:102 TypeCheckedTagTest.label_withoutDefaultValue
#[test]
fn label_without_default_value() {
    let heap = FrozenHeap::new();
    let type_checked_tag = TypeCheckedTag::create(
        &create_tag_class(vec![
            attr("foo", Type::Label)
                .allowed_file_types(FileTypeSet::AnyFile)
                .build(),
        ]),
        &build_tag("tag_name").set_dev_dependency().build(),
        &LabelConverter::new(
            &PackageIdentifier::parse("@myrepo//mypkg").unwrap(),
            create_repository_mapping(&create_module_key("test", "1.0"), &["repo", "other_repo"]),
        ),
        "root module",
        /* moduleIndex= */ 0,
        /* tagIndex= */ 0,
        &heap,
    )
    .unwrap();
    assert_eq!(type_checked_tag.get_field_names(), vec!["foo"]);
    assert!(getattr(&type_checked_tag, "foo").is_none());
    assert!(type_checked_tag.is_dev_dependency());
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/TypeCheckedTagTest.java:120 TypeCheckedTagTest.stringListDict_default
#[test]
fn string_list_dict_default() {
    let heap = FrozenHeap::new();
    let mut default = IndexMap::new();
    default.insert(
        "key".to_owned(),
        vec!["value1".to_owned(), "value2".to_owned()],
    );
    let type_checked_tag = TypeCheckedTag::create(
        &create_tag_class(vec![
            attr("foo", Type::StringListDict)
                .value(Some(AttrValue::StringListDict(default)))
                .build(),
        ]),
        &build_tag("tag_name").build(),
        &unused_label_converter(),
        "root module",
        /* moduleIndex= */ 0,
        /* tagIndex= */ 0,
        &heap,
    )
    .unwrap();
    assert_eq!(type_checked_tag.get_field_names(), vec!["foo"]);
    let expected = heap.alloc(AllocDict(vec![(
        heap.alloc("key"),
        frozen_string_list(&heap, &["value1", "value2"]),
    )]));
    assert!(
        getattr(&type_checked_tag, "foo")
            .equals(expected.to_value())
            .unwrap(),
        "{}",
        getattr(&type_checked_tag, "foo")
    );
    assert!(!type_checked_tag.is_dev_dependency());
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/TypeCheckedTagTest.java:142 TypeCheckedTagTest.multipleAttributesAndDefaults
#[test]
fn multiple_attributes_and_defaults() {
    let heap = FrozenHeap::new();
    let type_checked_tag = TypeCheckedTag::create(
        &create_tag_class(vec![
            attr("foo", Type::String).mandatory().build(),
            attr("bar", Type::Integer)
                .value(Some(AttrValue::Int(3)))
                .build(),
            attr("quux", Type::StringList).build(),
        ]),
        &build_tag("tag_name")
            .add_attr("foo", AttributeValue::String("fooValue".to_owned()))
            .add_attr("quux", string_list(&["quuxValue1", "quuxValue2"]))
            .build(),
        /* labelConverter= */ &unused_label_converter(),
        "root module",
        /* moduleIndex= */ 0,
        /* tagIndex= */ 0,
        &heap,
    )
    .unwrap();
    assert_eq!(
        type_checked_tag.get_field_names(),
        vec!["foo", "bar", "quux"]
    );
    assert_eq!(
        getattr(&type_checked_tag, "foo").unpack_str(),
        Some("fooValue")
    );
    assert_eq!(getattr(&type_checked_tag, "bar").unpack_i32(), Some(3));
    let expected = frozen_string_list(&heap, &["quuxValue1", "quuxValue2"]);
    assert!(
        getattr(&type_checked_tag, "quux")
            .equals(expected.to_value())
            .unwrap(),
        "{}",
        getattr(&type_checked_tag, "quux")
    );
    assert!(!type_checked_tag.is_dev_dependency());
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/TypeCheckedTagTest.java:166 TypeCheckedTagTest.mandatory
#[test]
fn mandatory() {
    let heap = FrozenHeap::new();
    let e = TypeCheckedTag::create(
        &create_tag_class(vec![attr("foo", Type::String).mandatory().build()]),
        &build_tag("tag_name").build(),
        /* labelConverter= */ &unused_label_converter(),
        "root module",
        /* moduleIndex= */ 0,
        /* tagIndex= */ 0,
        &heap,
    )
    .unwrap_err();
    assert!(
        e.get_message()
            .contains("mandatory attribute 'foo' isn't being specified"),
        "{}",
        e.get_message()
    );
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/TypeCheckedTagTest.java:182 TypeCheckedTagTest.allowedValues
#[test]
fn allowed_values() {
    let heap = FrozenHeap::new();
    let e = TypeCheckedTag::create(
        &create_tag_class(vec![
            attr("foo", Type::String)
                .allowed_values(Arc::new(AllowedValueSet::new(vec![
                    AttrValue::String("yes".to_owned()),
                    AttrValue::String("no".to_owned()),
                ])))
                .build(),
        ]),
        &build_tag("tag_name")
            .add_attr("foo", AttributeValue::String("maybe".to_owned()))
            .build(),
        /* labelConverter= */ &unused_label_converter(),
        "root module",
        /* moduleIndex= */ 0,
        /* tagIndex= */ 0,
        &heap,
    )
    .unwrap_err();
    assert!(
        e.get_message().contains(
            "the value for attribute 'foo' has to be one of 'yes' or 'no' instead of 'maybe'"
        ),
        "{}",
        e.get_message()
    );
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/TypeCheckedTagTest.java:204 TypeCheckedTagTest.unknownAttr
#[test]
fn unknown_attr() {
    let heap = FrozenHeap::new();
    let e = TypeCheckedTag::create(
        &create_tag_class(vec![attr("foo", Type::String).build()]),
        &build_tag("tag_name")
            .add_attr("bar", AttributeValue::String("maybe".to_owned()))
            .build(),
        /* labelConverter= */ &unused_label_converter(),
        "root module",
        /* moduleIndex= */ 0,
        /* tagIndex= */ 0,
        &heap,
    )
    .unwrap_err();
    assert!(
        e.get_message().contains("unknown attribute 'bar' provided"),
        "{}",
        e.get_message()
    );
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/TypeCheckedTagTest.java:220 TypeCheckedTagTest.sortKey
#[test]
fn sort_key() {
    let key_m1_t1 = key(1, 1);
    let key_m2_t1 = key(2, 1);
    let key_m1_t2 = key(1, 2);
    let key_m2_t2 = key(2, 2);

    assert!(key_m1_t1 < key_m2_t1);
    assert!(key_m2_t1 > key_m1_t1);
    assert!(key_m1_t1 < key_m1_t2);
    assert!(key_m1_t2 > key_m1_t1);
    assert!(key_m2_t1 < key_m2_t2);
    assert!(key_m2_t2 > key_m2_t1);
}
