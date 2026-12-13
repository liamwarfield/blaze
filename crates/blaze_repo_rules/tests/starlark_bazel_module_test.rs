//! Port of `StarlarkBazelModuleTest` (src/test/java/com/google/devtools/build/lib/bazel/bzlmod).
//!
//! PORT: Java's extension implementation is the lambda `() -> "maven"`, never called by
//! `StarlarkBazelModule.create`; here it is the frozen string "maven". The getters Java calls on
//! the returned objects (`getName`, `getVersion`, `getTags().getFieldNames()/getValue`) are read
//! through the Starlark attributes they back.

use std::sync::Arc;

use blaze_bzlmod_model::AbridgedModule;
use blaze_bzlmod_model::AttributeValue;
use blaze_bzlmod_model::AttributeValues;
use blaze_bzlmod_model::Module;
use blaze_bzlmod_model::ModuleExtensionUsage;
use blaze_bzlmod_model::ModuleKey;
use blaze_bzlmod_model::Tag;
use blaze_bzlmod_model::Version;
use blaze_cmdline::Label;
use blaze_cmdline::LabelSimpleRepoMappingRecorder;
use blaze_cmdline::RepositoryName;
use blaze_packages::attribute::attribute::Attribute;
use blaze_packages::attribute::attribute::attr;
use blaze_packages::types::FileTypeSet;
use blaze_packages::types::label_converter::SharedRepoMappingRecorder;
use blaze_packages::types::type_::Type;
use blaze_repo_rules::bzlmod::module_extension::ModuleExtension;
use blaze_repo_rules::bzlmod::starlark_bazel_module;
use blaze_repo_rules::bzlmod::starlark_bazel_module::TypeCheckedTag;
use blaze_repo_rules::bzlmod::tag_class::TagClass;
use blaze_starlark::label::LabelValue;
use indexmap::IndexMap;
use parking_lot::Mutex;
use starlark::environment::Module as StarlarkModule;
use starlark::values::FrozenHeap;
use starlark::values::FrozenValue;
use starlark::values::OwnedFrozenValue;
use starlark::values::Value;
use starlark::values::ValueLike;
use starlark::values::list::ListRef;

// Java: com/google/devtools/build/lib/bazel/bzlmod/BzlmodTestUtil.java:41 BzlmodTestUtil.createModuleKey
fn create_module_key(name: &str, version: &str) -> ModuleKey {
    ModuleKey::new(name, Version::parse(version).unwrap())
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/BzlmodTestUtil.java:57 BzlmodTestUtil.buildModule
fn build_module(name: &str, version: &str) -> Module {
    Module::new(
        name,
        Version::parse(version).unwrap(),
        create_module_key(name, version),
    )
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/BzlmodTestUtil.java:331 BzlmodTestUtil.createTagClass
fn create_tag_class(attrs: Vec<Attribute>) -> Arc<TagClass> {
    Arc::new(TagClass::create(attrs, Some("doc".to_owned())))
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/BzlmodTestUtil.java:336 BzlmodTestUtil.TestTagBuilder
// Java: com/google/devtools/build/lib/bazel/bzlmod/BzlmodTestUtil.java:368 BzlmodTestUtil.buildTag
fn build_tag(tag_name: &str, attrs: Vec<(&str, AttributeValue)>) -> Tag {
    Tag {
        tag_name: tag_name.to_owned(),
        location: blaze_events::Location::builtin().clone(),
        attribute_values: AttributeValues::create(attrs),
        dev_dependency: false,
    }
}

/// A builder for ModuleExtensionUsage that sets all the mandatory but irrelevant fields.
// Java: com/google/devtools/build/lib/bazel/bzlmod/StarlarkBazelModuleTest.java:46 StarlarkBazelModuleTest.getBaseUsageBuilder
fn base_usage(tags: Vec<Tag>) -> ModuleExtensionUsage {
    ModuleExtensionUsage {
        extension_bzl_file: "//:rje.bzl".to_owned(),
        extension_name: "maven".to_owned(),
        isolation_key: None,
        proxies: Vec::new(),
        tags,
        repo_overrides: IndexMap::new(),
    }
}

/// Java's `() -> "maven"` (see the PORT note above).
fn implementation() -> OwnedFrozenValue {
    StarlarkModule::with_temp_heap(|module| {
        module.set("maven", module.heap().alloc("maven"));
        module.freeze().unwrap().get("maven").unwrap()
    })
}

/// A builder for ModuleExtension that sets all the mandatory but irrelevant fields.
// Java: com/google/devtools/build/lib/bazel/bzlmod/StarlarkBazelModuleTest.java:55 StarlarkBazelModuleTest.getBaseExtensionBuilder
fn base_extension(tag_classes: Vec<(&str, Arc<TagClass>)>) -> ModuleExtension {
    ModuleExtension {
        implementation: implementation(),
        tag_classes: tag_classes
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
        doc: None,
        defining_bzl_file_label: Label::parse_canonical_unchecked("//:rje.bzl"),
        location: blaze_starlark::Location::builtin(),
        env_variables: Vec::new(),
        os_dependent: false,
        arch_dependent: false,
        facts_version: 0,
        module_context: None,
    }
}

fn repository_names(keys: &[&ModuleKey]) -> IndexMap<ModuleKey, RepositoryName> {
    keys.iter()
        .map(|k| ((*k).clone(), k.get_canonical_repo_name_without_version()))
        .collect()
}

/// Reads a Starlark attribute of a frozen value.
fn attr_of(value: FrozenValue, name: &str) -> FrozenValue {
    StarlarkModule::with_temp_heap(|module| {
        let v = value
            .to_value()
            .get_attr(name, module.heap())
            .unwrap()
            .unwrap();
        v.unpack_frozen().unwrap()
    })
}

/// Reads a string-valued Starlark attribute (allocated on a temporary heap) of a frozen value.
fn str_attr_of(value: FrozenValue, name: &str) -> String {
    StarlarkModule::with_temp_heap(|module| {
        let v = value
            .to_value()
            .get_attr(name, module.heap())
            .unwrap()
            .unwrap();
        v.unpack_str().unwrap().to_owned()
    })
}

fn tag_value(tags: FrozenValue, name: &str) -> Vec<FrozenValue> {
    ListRef::from_value(attr_of(tags, name).to_value())
        .unwrap()
        .iter()
        .map(|v| v.unpack_frozen().unwrap())
        .collect()
}

fn get_tag_value<'v>(tag: FrozenValue, name: &str) -> Value<'v> {
    tag.to_value()
        .downcast_ref::<TypeCheckedTag>()
        .unwrap()
        .get_value(name)
        .unwrap()
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/StarlarkBazelModuleTest.java:68 StarlarkBazelModuleTest.basic
#[test]
fn basic() {
    let usage = base_usage(vec![
        build_tag(
            "dep",
            vec![("coord", AttributeValue::String("junit".to_owned()))],
        ),
        build_tag(
            "dep",
            vec![("coord", AttributeValue::String("guava".to_owned()))],
        ),
        build_tag(
            "pom",
            vec![(
                "pom_xmls",
                AttributeValue::List(vec![
                    AttributeValue::String("//:pom.xml".to_owned()),
                    AttributeValue::String("@bar//:pom.xml".to_owned()),
                ]),
            )],
        ),
    ]);
    let extension = base_extension(vec![
        (
            "dep",
            create_tag_class(vec![attr("coord", Type::String).build()]),
        ),
        (
            "repos",
            create_tag_class(vec![attr("repos", Type::StringList).build()]),
        ),
        (
            "pom",
            create_tag_class(vec![
                attr("pom_xmls", Type::LabelList)
                    .allowed_file_types(FileTypeSet::AnyFile)
                    .build(),
            ]),
        ),
    ]);
    let foo_key = create_module_key("foo", "");
    let bar_key = create_module_key("bar", "2.0");
    let mut module = build_module("foo", "1.0");
    module.key = foo_key.clone();
    module.deps.insert("bar".to_owned(), bar_key.clone());
    module.flag_aliases = IndexMap::new();
    let abridged_module = AbridgedModule::from(&module);

    let repo_mapping_recorder = Arc::new(Mutex::new(LabelSimpleRepoMappingRecorder::new()));
    let heap = FrozenHeap::new();
    let module_proxy = starlark_bazel_module::create(
        &abridged_module,
        &extension,
        &module.get_repo_mapping_with_bazel_deps_only(&repository_names(&[&foo_key, &bar_key])),
        Some(&usage),
        repo_mapping_recorder.clone() as SharedRepoMappingRecorder,
        /* moduleIndex= */ 0,
        &heap,
    )
    .unwrap();

    assert_eq!(str_attr_of(module_proxy, "name"), "foo");
    assert_eq!(str_attr_of(module_proxy, "version"), "1.0");
    let tags = attr_of(module_proxy, "tags");
    let mut field_names = tags.to_value().dir_attr();
    field_names.sort();
    assert_eq!(field_names, vec!["dep", "pom", "repos"]);

    // We have 2 "dep" tags...
    let dep_tags = tag_value(tags, "dep");
    assert_eq!(dep_tags.len(), 2);
    assert_eq!(
        get_tag_value(dep_tags[0], "coord").unpack_str(),
        Some("junit")
    );
    assert_eq!(
        get_tag_value(dep_tags[1], "coord").unpack_str(),
        Some("guava")
    );

    // ... zero "repos" tags...
    assert!(tag_value(tags, "repos").is_empty());

    // ... and 1 "pom" tag.
    let pom_tags = tag_value(tags, "pom");
    assert_eq!(pom_tags.len(), 1);
    let expected = heap.alloc(vec![
        heap.alloc(LabelValue(
            Label::parse_canonical("@@foo+//:pom.xml").unwrap(),
        )),
        heap.alloc(LabelValue(
            Label::parse_canonical("@@bar+//:pom.xml").unwrap(),
        )),
    ]);
    let pom_xmls = get_tag_value(pom_tags[0], "pom_xmls");
    assert!(pom_xmls.equals(expected.to_value()).unwrap(), "{pom_xmls}");

    assert!(repo_mapping_recorder.lock().recorded_entries().contains(&(
        RepositoryName::create("foo+").unwrap(),
        "bar".to_owned(),
        RepositoryName::create("bar+").unwrap()
    )));
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/StarlarkBazelModuleTest.java:144 StarlarkBazelModuleTest.unknownTagClass
#[test]
fn unknown_tag_class() {
    let usage = base_usage(vec![build_tag("blep", vec![])]);
    let extension = base_extension(vec![("dep", create_tag_class(vec![]))]);
    let foo_key = create_module_key("foo", "");
    let mut module = build_module("foo", "1.0");
    module.key = foo_key.clone();
    module.flag_aliases = IndexMap::new();
    let abridged_module = AbridgedModule::from(&module);

    let heap = FrozenHeap::new();
    let e = starlark_bazel_module::create(
        &abridged_module,
        &extension,
        &module.get_repo_mapping_with_bazel_deps_only(&repository_names(&[&foo_key])),
        Some(&usage),
        Arc::new(Mutex::new(LabelSimpleRepoMappingRecorder::new())),
        /* moduleIndex= */ 0,
        &heap,
    )
    .unwrap_err();
    assert!(
        e.get_message()
            .contains("does not have a tag class named blep"),
        "{}",
        e.get_message()
    );
}

// Java: com/google/devtools/build/lib/bazel/bzlmod/StarlarkBazelModuleTest.java:169 StarlarkBazelModuleTest.flagAliases
#[test]
fn flag_aliases() {
    let foo_key = create_module_key("foo", "");
    let mut module = build_module("foo", "1.0");
    module.key = foo_key.clone();
    module.flag_aliases =
        IndexMap::from([("custom_flag".to_owned(), "//my:starlark_flag".to_owned())]);
    let abridged_module = AbridgedModule::from(&module);

    let heap = FrozenHeap::new();
    let module_proxy = starlark_bazel_module::create(
        &abridged_module,
        &base_extension(vec![]),
        &module.get_repo_mapping_with_bazel_deps_only(&repository_names(&[&foo_key])),
        /* usage= */ None,
        Arc::new(Mutex::new(LabelSimpleRepoMappingRecorder::new())),
        /* moduleIndex= */ 0,
        &heap,
    )
    .unwrap();

    assert_eq!(str_attr_of(module_proxy, "name"), "foo");
    assert_eq!(str_attr_of(module_proxy, "version"), "1.0");
}
