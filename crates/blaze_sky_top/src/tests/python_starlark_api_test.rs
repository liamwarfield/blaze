//! Port of `src/test/java/com/google/devtools/build/lib/rules/python/PythonStarlarkApiTest.java`.

use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_starlark::depset::Depset;
use blaze_starlark::structs::StarlarkInfo;
use starlark::values::OwnedFrozenValue;

use crate::testing::BuildViewTestCase;
use crate::testing::mock_java_python_support::get_py_load;

/// `TestConstants.PYINFO_BZL`.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestConstants.java:136 TestConstants.PYINFO_BZL
const PYINFO_BZL: &str = "@@rules_python+//python/private:py_info.bzl";

/// `PyInfo.fromTarget(target)`: the rules_python `PyInfo` of the target.
// Java: src/test/java/com/google/devtools/build/lib/rules/python/PyInfo.java:44 PyInfo.fromTarget
fn py_info_from_target(target: &ConfiguredTarget) -> OwnedFrozenValue {
    BuildViewTestCase::get_starlark_provider(target, PYINFO_BZL, "PyInfo").unwrap_or_else(|| {
        panic!(
            "IllegalStateException: Unable to find PyInfo provider in {}",
            target.get_label()
        )
    })
}

/// A field of the `PyInfo` (`info.getValue(name)`), passed to `f`.
fn py_info_field<R>(
    info: &OwnedFrozenValue,
    name: &str,
    f: impl FnOnce(starlark::values::Value) -> R,
) -> R {
    let info = StarlarkInfo::from_value(info.value()).expect("ClassCastException: StarlarkInfo");
    f(info
        .get_field(name)
        .unwrap_or_else(|| panic!("no field {name}")))
}

/// `defineUserlibRule()`: `userlib` in `//pkg:rules.bzl`, a Starlark version of `py_library`.
// Java: src/test/java/com/google/devtools/build/lib/rules/python/PythonStarlarkApiTest.java:31 PythonStarlarkApiTest.defineUserlibRule
fn define_userlib_rule(t: &mut BuildViewTestCase) {
    let py_load = get_py_load("PyInfo");
    t.scratch.file(
        "pkg/rules.bzl",
        &[
            &py_load,
            "def _userlib_impl(ctx):",
            "    dep_infos = [dep[PyInfo] for dep in ctx.attr.deps]",
            "    transitive_sources = depset(",
            "        direct=ctx.files.srcs,",
            "        transitive=[py.transitive_sources for py in dep_infos],",
            "        order='postorder')",
            "    uses_shared_libraries = \\",
            "        any([py.uses_shared_libraries for py in dep_infos]) or \\",
            "        ctx.attr.uses_shared_libraries",
            "    imports = depset(",
            "        direct=ctx.attr.imports,",
            "        transitive=[py.imports for py in dep_infos])",
            "    has_py2_only_sources = \\",
            "        any([py.has_py2_only_sources for py in dep_infos]) or \\",
            "        ctx.attr.has_py2_only_sources",
            "    has_py3_only_sources = \\",
            "        any([py.has_py3_only_sources for py in dep_infos]) or \\",
            "        ctx.attr.has_py3_only_sources",
            "    info = PyInfo(",
            "        transitive_sources = transitive_sources,",
            "        uses_shared_libraries = uses_shared_libraries,",
            "        imports = imports,",
            "        has_py2_only_sources = has_py2_only_sources,",
            "        has_py3_only_sources = has_py3_only_sources)",
            "    return [info]",
            "",
            "userlib = rule(",
            "    implementation = _userlib_impl,",
            "    attrs = {",
            "        'srcs': attr.label_list(allow_files=True),",
            "        'deps': attr.label_list(providers=[PyInfo]),",
            "        'uses_shared_libraries': attr.bool(),",
            "        'imports': attr.string_list(),",
            "        'has_py2_only_sources': attr.bool(),",
            "        'has_py3_only_sources': attr.bool(),",
            "    },",
            ")",
        ],
    );
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

// Java: src/test/java/com/google/devtools/build/lib/rules/python/PythonStarlarkApiTest.java:75 PythonStarlarkApiTest.librarySandwich
#[test]
fn library_sandwich() {
    let mut t = BuildViewTestCase::new();
    define_userlib_rule(&mut t);
    let py_load = get_py_load("py_library");
    t.scratch.file(
        "pkg/BUILD",
        &[
            &py_load,
            "load(':rules.bzl', 'userlib')",
            "userlib(",
            "    name = 'loweruserlib',",
            "    srcs = ['loweruserlib.py'],",
            "    uses_shared_libraries = True,",
            "    imports = ['loweruserlib_path'],",
            ")",
            "py_library(",
            "    name = 'pylib',",
            "    srcs = ['pylib.py'],",
            "    deps = [':loweruserlib'],",
            // No imports attribute here because Google-internal Python rules don't have this
            // attribute.
            "    srcs_version = 'PY3ONLY'",
            ")",
            "userlib(",
            "    name = 'upperuserlib',",
            "    srcs = ['upperuserlib.py'],",
            "    deps = [':pylib'],",
            "    imports = ['upperuserlib_path'],",
            ")",
        ],
    );
    let target = t
        .get_configured_target("//pkg:upperuserlib")
        .expect("the configured target");

    let info = py_info_from_target(&target);
    let transitive_sources = py_info_field(&info, "transitive_sources", |v| {
        Depset::from_value(v)
            .expect("ClassCastException: Depset")
            .to_list()
            .unwrap()
            .into_iter()
            .map(|v| {
                blaze_actions::analysis::starlark::starlark_file::artifact_from_value(v)
                    .expect("ClassCastException: Artifact")
            })
            .collect::<Vec<_>>()
    });
    let expected = [
        t.get_source_artifact("pkg/loweruserlib.py"),
        t.get_source_artifact("pkg/pylib.py"),
        t.get_source_artifact("pkg/upperuserlib.py"),
    ];
    // containsExactly (any order).
    let mut remaining = transitive_sources.clone();
    for e in &expected {
        let pos = remaining
            .iter()
            .position(|a| a == e)
            .unwrap_or_else(|| panic!("missing {e:?}; got {transitive_sources:?}"));
        remaining.remove(pos);
    }
    assert!(
        remaining.is_empty(),
        "unexpected {remaining:?}; expected {expected:?}"
    );
    assert!(py_info_field(&info, "uses_shared_libraries", |v| v
        .unpack_bool()
        .expect("ClassCastException: Boolean")));
    let imports = py_info_field(&info, "imports", |v| {
        Depset::from_value(v)
            .expect("ClassCastException: Depset")
            .to_list()
            .unwrap()
            .into_iter()
            .map(|v| {
                v.unpack_str()
                    .expect("ClassCastException: String")
                    .to_string()
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(sorted(imports), ["loweruserlib_path", "upperuserlib_path"]);
    assert!(!py_info_field(&info, "has_py2_only_sources", |v| v
        .unpack_bool()
        .expect("ClassCastException: Boolean")));
}
