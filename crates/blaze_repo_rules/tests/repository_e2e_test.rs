//! End-to-end tests: MODULE.bazel + .bzl files in a scratch workspace, fetched through the real
//! REPOSITORY_DIRECTORY / REPO_DEFINITION / SINGLE_EXTENSION_EVAL functions.
//!
//! Adapted from StarlarkRepositoryIntegrationTest and ModuleExtensionResolutionTest
//! (src/test/java/com/google/devtools/build/lib/bazel/repository/starlark and bazel/bzlmod):
//! Java builds configured targets from the fetched repos; these tests check the repos' files,
//! marker files and the lockfile instead, with expectations derived from the Java code.

mod common;

use blaze_cmdline::RepositoryName;
use blaze_sky_loading::repos::RepositoryMappingKey;
use blaze_skyframe::EvaluationContext;
use blaze_skyframe::SkyKey;
use common::Scratch;
use common::run;

/// The canonical name of `@apparent` as seen from the main repo.
fn canonical(s: &Scratch, ev: &blaze_repo_rules::setup::FetchEvaluator, apparent: &str) -> String {
    let key = RepositoryMappingKey::key(RepositoryName::create_unvalidated(""));
    let ctx = EvaluationContext {
        keep_going: true,
        event_handler: s.events.clone(),
        ..EvaluationContext::default()
    };
    let result = ev
        .evaluator
        .evaluate(&[SkyKey::new(key.clone())], &ctx)
        .unwrap();
    let v = result
        .get(&key)
        .unwrap_or_else(|| panic!("no main repo mapping: {:?}", s.events()));
    v.repository_mapping()
        .unwrap()
        .get(apparent)
        .get_name()
        .to_owned()
}

#[test]
fn starlark_repository_name_and_file() {
    // Java: StarlarkRepositoryIntegrationTest.testStarlarkRepositoryName (repository_ctx.name,
    // attr, file, template)
    run(|| {
        let s = Scratch::new();
        s.file(
            "MODULE.bazel",
            "my_rule = use_repo_rule('//:rule.bzl', 'my_rule')\n\
             my_rule(name = 'foo', greeting = 'hello')\n",
        );
        s.file("BUILD", "");
        s.file("tpl.txt", "%GREETING% from %NAME%\n");
        s.file(
            "rule.bzl",
            "def _impl(rctx):\n\
             \x20 rctx.file('BUILD', 'filegroup(name = \"bar\")\\n')\n\
             \x20 rctx.file('name.txt', rctx.name + '|' + rctx.original_name + '|' + rctx.attr.greeting)\n\
             \x20 rctx.template('t.txt', rctx.attr._tpl, {'%GREETING%': rctx.attr.greeting, '%NAME%': rctx.original_name}, executable = True)\n\
             my_rule = repository_rule(\n\
             \x20 implementation = _impl,\n\
             \x20 attrs = {'greeting': attr.string(), '_tpl': attr.label(default = Label('//:tpl.txt'))},\n\
             )\n",
        );
        let ev = s.evaluator(&[]);
        let name = canonical(&s, &ev, "foo");
        assert_eq!(name, "+my_rule+foo");
        let dir = s
            .fetch(&ev, &name)
            .unwrap_or_else(|e| panic!("{e}\n{:?}", s.events()));
        assert_eq!(s.read(&dir.join("name.txt")), "+my_rule+foo|foo|hello");
        assert_eq!(s.read(&dir.join("t.txt")), "hello from foo\n");
        assert!(dir.join("REPO.bazel").exists(), "boundary file is created");
        let marker = s.read(&s.output_base.join("external/@+my_rule+foo.marker"));
        let lines: Vec<&str> = marker.lines().collect();
        assert_eq!(lines[0].len(), 64, "predeclared input hash: {marker}");
        assert!(
            lines.iter().any(|l| l.starts_with("FILE:@@//tpl.txt ")),
            "template is watched: {marker}"
        );
    })
}

#[test]
fn starlark_repository_cannot_override_built_in_attribute() {
    // Java: StarlarkRepositoryIntegrationTest.testStarlarkRepositoryCannotOverrideBuiltInAttribute
    run(|| {
        let s = Scratch::new();
        s.file(
            "MODULE.bazel",
            "my_rule = use_repo_rule('//:rule.bzl', 'my_rule')\nmy_rule(name = 'foo')\n",
        );
        s.file("BUILD", "");
        s.file(
            "rule.bzl",
            "def _impl(rctx):\n  pass\n\
             my_rule = repository_rule(implementation = _impl, attrs = {'name': attr.string()})\n",
        );
        let ev = s.evaluator(&[]);
        let key = RepositoryMappingKey::key(RepositoryName::create_unvalidated(""));
        let ctx = EvaluationContext {
            keep_going: true,
            event_handler: s.events.clone(),
            ..EvaluationContext::default()
        };
        let _ = ev.evaluator.evaluate(&[SkyKey::new(key)], &ctx);
        let _ = s.fetch(&ev, "+my_rule+foo");
        let events = s.events().join("\n");
        assert!(
            events.contains(
                "There is already a built-in attribute 'name' which cannot be overridden"
            ),
            "{events}"
        );
    })
}

#[test]
fn module_extension_generates_repos_and_lockfile_entry() {
    // Java: ModuleExtensionResolutionTest.simpleExtension (adapted: checks the generated repo's
    // files and the lockfile instead of building a target).
    run(|| {
        let s = Scratch::new();
        s.file(
            "MODULE.bazel",
            "ext = use_extension('//:defs.bzl', 'ext')\n\
             ext.tag(name = 'foo', data = 'fu')\n\
             ext.tag(name = 'bar', data = 'ba')\n\
             use_repo(ext, 'foo', 'bar')\n",
        );
        s.file("BUILD", "");
        s.file(
            "defs.bzl",
            "def _data_repo_impl(rctx):\n\
             \x20 rctx.file('BUILD', 'filegroup(name = \"x\")')\n\
             \x20 rctx.file('data', rctx.attr.data)\n\
             data_repo = repository_rule(implementation = _data_repo_impl, attrs = {'data': attr.string()})\n\
             def _ext_impl(mctx):\n\
             \x20 for mod in mctx.modules:\n\
             \x20   for tag in mod.tags.tag:\n\
             \x20     data_repo(name = tag.name, data = tag.data)\n\
             tag = tag_class(attrs = {'name': attr.string(), 'data': attr.string()})\n\
             ext = module_extension(implementation = _ext_impl, tag_classes = {'tag': tag})\n",
        );
        let ev = s.evaluator(&[]);
        let foo = canonical(&s, &ev, "foo");
        assert_eq!(foo, "+ext+foo");
        let dir = s
            .fetch(&ev, &foo)
            .unwrap_or_else(|e| panic!("{e}\n{:?}", s.events()));
        assert_eq!(s.read(&dir.join("data")), "fu");
        let bar = s.fetch(&ev, "+ext+bar").unwrap();
        assert_eq!(s.read(&bar.join("data")), "ba");
        s.write_lockfile(&ev);
        let lock = s.read(&s.workspace.join("MODULE.bazel.lock"));
        assert!(lock.contains("\"//:defs.bzl%ext\""), "{lock}");
        assert!(lock.contains("\"generatedRepoSpecs\""), "{lock}");
        assert!(lock.contains("\"data\": \"fu\""), "{lock}");
    })
}

/// `include()` in the root MODULE.bazel resolves its package through the real PACKAGE_LOOKUP
/// (review 2026-11-18, S2-15): a `.bazelignore` in the workspace is honoured rather than refused,
/// and an included file under an ignored directory is not in a package.
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleFileFunction.java:466 ModuleFileFunction.advanceHorizon
#[test]
fn include_uses_package_lookup_with_bazelignore() {
    fn workspace(s: &Scratch, include: &str) {
        s.file(
            "MODULE.bazel",
            &format!(
                "module(name = 'root')\n\
                 include('{include}')\n"
            ),
        );
        s.file("BUILD", "");
        s.file(".bazelignore", "ignored\n");
        s.file("sub/BUILD", "");
        s.file(
            "sub/extra.MODULE.bazel",
            "my_rule = use_repo_rule('//:rule.bzl', 'my_rule')\n\
             my_rule(name = 'foo')\n",
        );
        s.file("ignored/BUILD", "");
        s.file("ignored/extra.MODULE.bazel", "");
        s.file(
            "rule.bzl",
            "def _impl(rctx):\n\
             \x20 rctx.file('BUILD', '')\n\
             my_rule = repository_rule(implementation = _impl)\n",
        );
    }
    run(|| {
        let s = Scratch::new();
        workspace(&s, "//sub:extra.MODULE.bazel");
        let ev = s.evaluator(&[]);
        assert_eq!(canonical(&s, &ev, "foo"), "+my_rule+foo");
    });
    run(|| {
        let s = Scratch::new();
        workspace(&s, "//ignored:extra.MODULE.bazel");
        let ev = s.evaluator(&[]);
        let key = SkyKey::new(RepositoryMappingKey::key(
            RepositoryName::create_unvalidated(""),
        ));
        let ctx = EvaluationContext {
            keep_going: true,
            event_handler: s.events.clone(),
            ..EvaluationContext::default()
        };
        let result = ev
            .evaluator
            .evaluate(std::slice::from_ref(&key), &ctx)
            .unwrap();
        let error = result
            .get_error(&key)
            .unwrap_or_else(|| panic!("expected an error: {:?}", s.events()));
        let message = error
            .get_exception()
            .map(|x| x.to_string())
            .unwrap_or_else(|| format!("{error:?}"));
        // errorf(Code.BAD_MODULE, "unable to load package for '%s' included at %s: %s", ...)
        // with PackageLookupValue.DELETED_PACKAGE_VALUE.getErrorMsg().
        assert!(
            message
                .contains("unable to load package for '//ignored:extra.MODULE.bazel' included at ")
                && message.ends_with(": Package is considered deleted due to --deleted_packages"),
            "{message}"
        );
    });
}

/// The `.bzl` of the tag-value tests: tag class `t` with an `int_list` and a `string`
/// attribute; repo `r` holds `repr` of every tag's `il` in its file `data`.
const TAG_VALUES_BZL: &str = "def _data_repo_impl(rctx):\n\
     \x20 rctx.file('BUILD', '')\n\
     \x20 rctx.file('data', rctx.attr.data)\n\
     data_repo = repository_rule(implementation = _data_repo_impl, attrs = {'data': attr.string()})\n\
     def _ext_impl(mctx):\n\
     \x20 data_repo(name = 'r', data = ' '.join([repr(t.il) for m in mctx.modules for t in m.tags.t]))\n\
     ext = module_extension(implementation = _ext_impl, tag_classes = {'t': tag_class(attrs = {'il': attr.int_list(), 's': attr.string()})})\n";

/// A MODULE.bazel with the given tag calls.
fn tag_values_module(tags: &str) -> String {
    format!("ext = use_extension('//:defs.bzl', 'ext')\n{tags}use_repo(ext, 'r')\n")
}

/// A range and a set are Java `Iterable`s: an `int_list` type check takes their elements, and
/// the lockfile writes them as arrays, so a later evaluation that hashes the usages first
/// (SingleExtensionEvalFunction.java:360) passes too. No Java test; the expectation is the
/// oracle's (`ext.t(il = range(3))` gives `il=[0, 1, 2]`, `ext.t(il = set([1, 2]))` gives
/// `il=[1, 2]`; ~/.cache/blaze/work/server-5/tagtypes-oracle.txt and tagtypes-oracle-primed.txt,
/// scripts in ~/.cache/blaze/work/server-5/probe-tagtypes.sh).
// Java: com/google/devtools/build/lib/packages/Type.java:730 ListType.convert
// Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:96 AttributeValuesAdapter.serializeObject
#[test]
fn tag_range_and_set_pass_an_int_list_type_check() {
    run(|| {
        let s = Scratch::new();
        s.file(
            "MODULE.bazel",
            &tag_values_module("ext.t(il = range(3))\next.t(il = set([1, 2]))\n"),
        );
        s.file("BUILD", "");
        s.file("defs.bzl", TAG_VALUES_BZL);
        // No lockfile entry: the extension runs and type-checks its tags.
        let ev = s.evaluator(&[]);
        let dir = s
            .fetch(&ev, "+ext+r")
            .unwrap_or_else(|e| panic!("{e}\n{:?}", s.events()));
        assert_eq!(s.read(&dir.join("data")), "[0, 1, 2] [1, 2]");
        s.write_lockfile(&ev);
        // An entry: the usages are hashed against it first.
        let ev = s.evaluator(&[]);
        let dir = s
            .fetch(&ev, "+ext+r")
            .unwrap_or_else(|e| panic!("{e}\n{:?}", s.events()));
        assert_eq!(s.read(&dir.join("data")), "[0, 1, 2] [1, 2]");
    })
}

/// A tag value the lockfile cannot hold (a built-in function). With no lockfile entry for the
/// extension the tags are type-checked first, and the type check fails; with an entry (from an
/// earlier evaluation with valid tags) the usages are hashed first
/// (SingleExtensionEvalFunction.java:360) and Bazel crashes in
/// `AttributeValuesAdapter.serializeObject` (exit 37). No Java test; the expectations are the
/// oracle's (~/.cache/blaze/work/server-5/tagtypes-oracle.txt, case `s = len`, and
/// tagtypes-oracle-primed.txt: "Caused by: java.lang.IllegalArgumentException: Unsupported
/// type: class net.starlark.java.eval.BuiltinFunction").
// Java: com/google/devtools/build/lib/bazel/bzlmod/SingleExtensionEvalFunction.java:360 SingleExtensionEvalFunction.tryGettingValueFromLockFile
// Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:105 AttributeValuesAdapter.serializeObject
#[test]
fn tag_value_the_lockfile_cannot_hold_with_and_without_a_lockfile_entry() {
    run(|| {
        let s = Scratch::new();
        s.file("BUILD", "");
        s.file("defs.bzl", TAG_VALUES_BZL);
        // Without an entry: the type check's error.
        s.file("MODULE.bazel", &tag_values_module("ext.t(s = len)\n"));
        let ev = s.evaluator(&[]);
        let err = s.fetch(&ev, "+ext+r").unwrap_err();
        assert!(
            err.contains(
                "in 't' tag, expected value of type 'string' for attribute 's', but got \
                 <built-in function len> (builtin_function_or_method)"
            ),
            "{err}\n{:?}",
            s.events()
        );
        // An entry from valid tags, then the same value: the crash.
        s.file("MODULE.bazel", &tag_values_module("ext.t(s = 'a')\n"));
        let ev = s.evaluator(&[]);
        s.fetch(&ev, "+ext+r")
            .unwrap_or_else(|e| panic!("{e}\n{:?}", s.events()));
        s.write_lockfile(&ev);
        s.file("MODULE.bazel", &tag_values_module("ext.t(s = len)\n"));
        let ev = s.evaluator(&[]);
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = s.fetch(&ev, "+ext+r");
        }))
        .expect_err("the usages of the extension are hashed before its tags are type-checked");
        let message = panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|m| m.to_string()))
            .unwrap_or_default();
        // The oracle: "java.lang.RuntimeException: Unrecoverable error while evaluating node
        // 'SINGLE_EXTENSION_EVAL:@@//:ext.bzl%ext' (requested by nodes
        // 'SINGLE_EXTENSION:@@//:ext.bzl%ext')\nCaused by: java.lang.IllegalArgumentException:
        // Unsupported type: class net.starlark.java.eval.BuiltinFunction" (its .bzl is ext.bzl).
        assert_eq!(
            message,
            "Unrecoverable error while evaluating node 'SINGLE_EXTENSION_EVAL:@@//:defs.bzl%ext' \
             (requested by nodes 'SINGLE_EXTENSION:@@//:defs.bzl%ext')\n\
             Caused by: IllegalArgumentException: Unsupported type: class \
             net.starlark.java.eval.BuiltinFunction"
        );
    })
}

/// An explicitly given private attribute of a repo rule is accepted, type-checked and stored, so
/// it is part of the predeclared input hash of the marker file (oracle and Blaze at 084c8c4,
/// ~/.cache/blaze/work/server-5/lbrepo-{oracle,blaze}-s{n,a}.txt: marker hash bce1c31d... without
/// it, a91f5300... with `_x = "//:BUILD"`). A `configuration_field` default is not stored at all
/// (RepoRule.java:108). No Java test.
// Java: com/google/devtools/build/lib/bazel/repository/RepoRule.java:87 RepoRule.instantiate
// Java: com/google/devtools/build/lib/bazel/repository/DigestWriter.java:170 DigestWriter.computePredeclaredInputHash
#[test]
fn explicit_private_repo_rule_attribute_is_hashed() {
    run(|| {
        let s = Scratch::new();
        s.file("BUILD", "");
        s.file(
            "r.bzl",
            "def _r_impl(rctx):\n\
             \x20 rctx.file('BUILD', '')\n\
             r = repository_rule(_r_impl, attrs = {'_x': attr.label(default = configuration_field('coverage', 'output_generator')), 'y': attr.label()})\n",
        );
        let marker_hash = |module: &str| {
            s.file("MODULE.bazel", module);
            let ev = s.evaluator(&[]);
            s.fetch(&ev, "+r+r")
                .unwrap_or_else(|e| panic!("{e}\n{:?}", s.events()));
            let marker = s.read(&s.output_base.join("external").join("@+r+r.marker"));
            marker.lines().next().unwrap_or_default().to_owned()
        };
        let without = marker_hash("r = use_repo_rule('//:r.bzl', 'r')\nr(name = 'r')\n");
        let with =
            marker_hash("r = use_repo_rule('//:r.bzl', 'r')\nr(name = 'r', _x = '//:BUILD')\n");
        assert_ne!(without, with);
    })
}

/// `ctx.facts[key]` for a key not in the facts. Bazel yields a raw Java null
/// (Facts.java:132); Blaze does not port it (docs/not-ported.md, 2026-12-13) and fails the index
/// expression with an evaluation error instead. The seven cases of the oracle
/// (~/.cache/blaze/work/server-5/staged/facts-null/ORACLE.txt): case 1 matches the oracle
/// ("False"); cases 2 to 7 (the null printed, in a list, through repr, held by a local, compared,
/// passed to type) are the error.
// Java: com/google/devtools/build/lib/bazel/bzlmod/Facts.java:132 Facts.getIndex
#[test]
fn facts_index_of_a_missing_key_is_an_error_not_a_null() {
    run(|| {
        let ext = |body: &str| {
            format!(
                "def _r_impl(rctx):\n\
                 \x20 rctx.file('BUILD', '')\n\
                 _r = repository_rule(implementation = _r_impl)\n\
                 def _impl(ctx):\n\
                 \x20 {body}\n\
                 \x20 _r(name = 'r')\n\
                 ext = module_extension(implementation = _impl)\n"
            )
        };
        let s = Scratch::new();
        s.file("BUILD", "");
        s.file(
            "MODULE.bazel",
            "ext = use_extension('//:ext.bzl', 'ext')\nuse_repo(ext, 'r')\n",
        );
        // Case 1: the oracle's "DEBUG: <WS>/ext.bzl:5:10: False".
        s.file("ext.bzl", &ext("print('b' in ctx.facts)"));
        let ev = s.evaluator(&[]);
        s.fetch(&ev, "+ext+r")
            .unwrap_or_else(|e| panic!("{e}\n{:?}", s.events()));
        assert!(
            format!("{:?}", s.events()).contains("False"),
            "{:?}",
            s.events()
        );
        let expected = "key \"b\" not found in facts: Bazel 9.3.2 yields a raw Java null here, \
                        which Blaze does not reproduce (docs/not-ported.md, Facts.getIndex); use \
                        '\"b\" in ctx.facts' or 'ctx.facts.get(\"b\", default)'";
        for body in [
            "print(ctx.facts['b'])",
            "print([ctx.facts['b']])",
            "print(repr(ctx.facts['b']))",
            "x = ctx.facts['b']; print(x)",
            "print(ctx.facts['b'] == None)",
            "print(type(ctx.facts['b']))",
        ] {
            s.file("ext.bzl", &ext(body));
            let ev = s.evaluator(&[]);
            let err = s.fetch(&ev, "+ext+r").unwrap_err();
            let all = format!("{err}\n{}", s.events().join("\n"));
            assert!(all.contains(expected), "{body}: {all}");
        }
    })
}
