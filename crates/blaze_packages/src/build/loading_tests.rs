//! The BUILD-loading JUnit tests of `packages/` that do not need a package load.
//!
//! The tests of `PackageFactoryTest`, `ExportsFilesTest`, `NativeGlobTest`, `SelectTest`,
//! `NativeExistingRulesTest` and `NativeSubpackagesTest` that load BUILD files run on the PACKAGE
//! harness of blaze_sky_loading (this crate cannot depend on it): see
//! `crates/blaze_sky_loading/src/tests/{package_factory_test, exports_files_test,
//! native_glob_test, select_test, native_existing_rules_test, native_subpackages_test}.rs`. What
//! is here asserts on a `GlobCache` or on a directly evaluated `select()` value.

// Java: src/test/java/com/google/devtools/build/lib/packages/PackageFactoryTest.java
// The other tests of this class, the symbolic macro and declaration visibility tests included,
// moved to crates/blaze_sky_loading/src/tests/package_factory_test.rs.
mod package_factory_test {
    use std::io::Write;
    use std::sync::Arc;

    use blaze_cmdline::PackageIdentifier;
    use blaze_vfs::DigestHashFunction;
    use blaze_vfs::FileSystemRef;
    use blaze_vfs::InMemoryFileSystem;
    use blaze_vfs::Path;
    use blaze_vfs::PathFragment;

    use crate::build::glob_cache::CachingPackageLocator;
    use crate::build::glob_cache::GlobCache;
    use crate::build::glob_cache::IgnoredSubdirectoriesMatcher;
    use crate::package::GlobberOperation;

    /// `IgnoredSubdirectories.EMPTY`.
    struct NoIgnoredSubdirectories;

    impl IgnoredSubdirectoriesMatcher for NoIgnoredSubdirectories {
        fn matching_entry(&self, _directory: &PathFragment) -> Option<String> {
            None
        }
    }

    /// The test's anonymous `CachingPackageLocator`: a package locator that finds no packages.
    struct NoPackages;

    impl CachingPackageLocator for NoPackages {
        fn get_build_file_for_package(&self, _package_name: &PackageIdentifier) -> Option<Path> {
            None
        }
    }

    /// `scratch.file(path, lines...)` on the test's file system, under `/workspace`.
    fn scratch_file(fs: &FileSystemRef, path: &str, content: &str) -> Path {
        let file = Path::create_from_str(&format!("/workspace/{path}"), fs);
        file.get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        let mut out = file.get_output_stream().unwrap();
        out.write_all(content.as_bytes()).unwrap();
        out.flush().unwrap();
        file
    }

    /// `assertGlob(pkg, expected, include, exclude)`: a `GlobCache` on the package's directory,
    /// with no ignored subdirectories and a package locator that finds no packages;
    /// `globUnsorted(include, exclude, FILES_AND_DIRS, true)` holds exactly `expected`, in any
    /// order.
    // Java: src/test/java/com/google/devtools/build/lib/packages/PackageFactoryTest.java:2082 PackageFactoryTest.assertGlob
    // Java: src/test/java/com/google/devtools/build/lib/packages/PackageFactoryTest.java:2087 PackageFactoryTest.assertGlob
    fn assert_glob(
        package_directory: &Path,
        package_id: &PackageIdentifier,
        expected: &[&str],
        include: &[&str],
        exclude: &[&str],
    ) {
        let glob_cache = Arc::new(GlobCache::new(
            package_directory.clone(),
            package_id.clone(),
            Arc::new(NoIgnoredSubdirectories),
            Arc::new(NoPackages),
        ));
        let strings =
            |items: &[&str]| -> Vec<String> { items.iter().map(|s| (*s).to_owned()).collect() };
        let mut actual = glob_cache
            .glob_unsorted(
                &strings(include),
                &strings(exclude),
                GlobberOperation::FilesAndDirs,
                true,
            )
            .unwrap();
        actual.sort();
        let mut expected = strings(expected);
        expected.sort();
        assert_eq!(actual, expected, "include {include:?}, exclude {exclude:?}");
    }

    /// PORT: Java loads the package `rg` first (`getPackage("rg")`, `assertNoEvents()`) to get
    /// its directory and identifier; this crate cannot load packages (the PACKAGE harness is in
    /// blaze_sky_loading), so the test takes them from the files it writes. Every assertion is
    /// on the `GlobCache`. The file system is in memory, as the scratch file system of Java's
    /// `PackageLoadingTestCase`.
    // Java: src/test/java/com/google/devtools/build/lib/packages/PackageFactoryTest.java:595 PackageFactoryTest.testRecursiveGlob
    #[test]
    fn test_recursive_glob() {
        let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        // emptyFile(path)
        for path in [
            "rg/a.cc",
            "rg/foo/bar.cc",
            "rg/foo/foo.cc",
            "rg/foo/wiz/bam.cc",
            "rg/foo/wiz/bum.cc",
            "rg/foo/wiz/quid/gav.cc",
        ] {
            scratch_file(&fs, path, "");
        }
        let build_file = scratch_file(
            &fs,
            "rg/BUILD",
            "fake_cc_library(name = 'ri', srcs = glob(['**/*.cc']))\n\
             fake_cc_library(name = 're', srcs = glob(['*.cc'], exclude=['**/*.c']))\n",
        );
        let pkg_directory = build_file.get_parent_directory().unwrap();
        let pkg_id = PackageIdentifier::create_in_main_repo_str("rg");
        let assert_glob = |expected: &[&str], include: &[&str], exclude: &[&str]| {
            assert_glob(&pkg_directory, &pkg_id, expected, include, exclude)
        };

        assert_glob(
            &[
                "BUILD",
                "a.cc",
                "foo",
                "foo/bar.cc",
                "foo/foo.cc",
                "foo/wiz",
                "foo/wiz/bam.cc",
                "foo/wiz/bum.cc",
                "foo/wiz/quid",
                "foo/wiz/quid/gav.cc",
            ],
            &["**"],
            &[],
        );

        assert_glob(
            &[
                "a.cc",
                "foo/bar.cc",
                "foo/foo.cc",
                "foo/wiz/bam.cc",
                "foo/wiz/bum.cc",
                "foo/wiz/quid/gav.cc",
            ],
            &["**/*.cc"],
            &[],
        );
        assert_glob(
            &["foo/bar.cc", "foo/wiz/bam.cc", "foo/wiz/bum.cc"],
            &["**/b*.cc"],
            &[],
        );
        assert_glob(
            &[
                "foo/bar.cc",
                "foo/foo.cc",
                "foo/wiz/bam.cc",
                "foo/wiz/bum.cc",
                "foo/wiz/quid/gav.cc",
            ],
            &["**/*/*.cc"],
            &[],
        );
        assert_glob(&["foo/wiz/quid/gav.cc"], &["foo/**/quid/*.cc"], &[]);

        assert_glob(&[], &["*.cc", "*/*.cc", "*/*/*.cc"], &["**/*.cc"]);
        assert_glob(&[], &["**/*.cc"], &["**/*.cc"]);
        assert_glob(
            &[],
            &["**/*.cc"],
            &["*.cc", "*/*.cc", "*/*/*.cc", "*/*/*/*.cc"],
        );
        assert_glob(&[], &["**"], &["*", "*/*", "*/*/*", "*/*/*/*"]);
        assert_glob(
            &[
                "foo/bar.cc",
                "foo/foo.cc",
                "foo/wiz/bam.cc",
                "foo/wiz/bum.cc",
                "foo/wiz/quid/gav.cc",
            ],
            &["**/*.cc"],
            &["*.cc"],
        );
        assert_glob(
            &[
                "a.cc",
                "foo/wiz/bam.cc",
                "foo/wiz/bum.cc",
                "foo/wiz/quid/gav.cc",
            ],
            &["**/*.cc"],
            &["*/*.cc"],
        );
        assert_glob(
            &["a.cc", "foo/bar.cc", "foo/foo.cc", "foo/wiz/quid/gav.cc"],
            &["**/*.cc"],
            &["**/wiz/*.cc"],
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/PackageFactoryTest.java:1981 PackageFactoryTest.testGlobPatternExtractor
    // Runs as `test_glob_pattern_extractor` in crates/blaze_starlark/tests/syntax_test.rs
    // (checkBuildSyntax's glob extraction is ported in blaze_starlark syntax/dot_bazel.rs).
}

// Java: src/test/java/com/google/devtools/build/lib/packages/ExportsFilesTest.java
// Moved to crates/blaze_sky_loading/src/tests/exports_files_test.rs.

// Java: src/test/java/com/google/devtools/build/lib/packages/NativeGlobTest.java
// Moved to crates/blaze_sky_loading/src/tests/native_glob_test.rs.

// Java: src/test/java/com/google/devtools/build/lib/packages/SelectTest.java
// testPlusIncompatibleType, testUnionIncompatibleType and testRepr moved to
// crates/blaze_sky_loading/src/tests/select_test.rs.
mod select_test {
    use std::sync::Arc;

    use blaze_cmdline::Label;
    use blaze_cmdline::RepositoryMapping;
    use blaze_cmdline::RepositoryName;
    use blaze_starlark::EvalError;
    use blaze_starlark::FileKind;
    use blaze_starlark::Phase;
    use blaze_starlark::StarlarkSemantics;
    use blaze_starlark::ThreadContext;
    use blaze_starlark::env::NativeRegistry;
    use blaze_starlark::eval;
    use blaze_starlark::label::LabelValue;
    use blaze_starlark::loader::LoadMap;
    use blaze_starlark::thread::CollectingEvents;
    use starlark::environment::FrozenModule;
    use starlark::values::OwnedFrozenValue;
    use starlark::values::Value;
    use starlark::values::ValueLike;

    use crate::bzl_context::BazelModuleContext;
    use crate::bzl_context::BazelModuleContextValue;
    use crate::types::SelectorList;
    use crate::types::SelectorValue;

    /// `eval(expr, semantics, bazelModuleContext)`: evaluates `expr` in a module whose
    /// predeclared names are the util toplevels and whose client data is `bazel_module_context`;
    /// the value is the global `result` of the returned module.
    ///
    /// PORT: Java's module holds `StarlarkGlobalsImpl.getUtilToplevels()` (the common util
    /// toplevels and `select`); here it is blaze_starlark's builtins and `select`, which is all
    /// these tests call. Java's transient thread carries no Blaze state; `select` here reads its
    /// semantics from the thread's `ThreadContext`, which these tests create in the .bzl phase.
    // Java: src/test/java/com/google/devtools/build/lib/packages/SelectTest.java:50 SelectTest.eval
    fn eval_with(
        expr: &str,
        semantics: StarlarkSemantics,
        bazel_module_context: Option<BazelModuleContext>,
    ) -> Result<FrozenModule, EvalError> {
        let src = format!("result = {expr}\n");
        eval::run_on_evaluation_thread(move || {
            let ctx = ThreadContext::new(
                Phase::BzlLoad,
                Arc::new(semantics.clone()),
                Arc::new(CollectingEvents::default()),
            );
            let mut registry = NativeRegistry::with_blaze_starlark_builtins();
            registry.register(&[FileKind::Bzl], crate::build::register_select);
            let globals = registry.build(FileKind::Bzl, &semantics);
            let compiled = eval::compile(FileKind::Bzl, "", src)?;
            match bazel_module_context {
                None => eval::exec_module(
                    compiled,
                    &globals,
                    &LoadMap::new(),
                    &ctx,
                    &Default::default(),
                ),
                Some(module_context) => {
                    let module_context = Arc::new(module_context);
                    eval::exec_module_with_extra_value(
                        compiled,
                        &globals,
                        &LoadMap::new(),
                        &ctx,
                        &Default::default(),
                        |module| module.heap().alloc(BazelModuleContextValue(module_context)),
                    )
                }
            }
        })
    }

    /// `eval(expr)`: `StarlarkSemantics.DEFAULT`, no `BazelModuleContext`.
    // Java: src/test/java/com/google/devtools/build/lib/packages/SelectTest.java:63 SelectTest.eval
    fn eval(expr: &str) -> FrozenModule {
        eval_with(expr, StarlarkSemantics::java_default(), None)
            .unwrap_or_else(|e| panic!("{expr}: {}", e.message))
    }

    /// The `SelectorList` value of the global `result`.
    fn result(m: &FrozenModule) -> OwnedFrozenValue {
        m.get("result").unwrap()
    }

    /// `(SelectorList) value`.
    fn selector_list<'v>(value: &'v OwnedFrozenValue) -> &'v SelectorList<'v> {
        SelectorList::from_value(value.value()).expect("ClassCastException: not a SelectorList")
    }

    /// `((SelectorValue) Iterables.getOnlyElement(result.getElements())).getDictionary()`.
    fn only_selector_dictionary<'v>(list: &'v SelectorList<'v>) -> Vec<(Value<'v>, Value<'v>)> {
        let elements: Vec<Value<'v>> = list.get_elements().collect();
        assert_eq!(elements.len(), 1, "getOnlyElement");
        let selector = SelectorValue::from_value(elements[0])
            .expect("ClassCastException: not a SelectorValue");
        selector.get_dictionary().collect()
    }

    fn label(canonical: &str) -> Label {
        Label::parse_canonical(canonical).unwrap()
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/SelectTest.java:74 SelectTest.testSelect
    #[test]
    fn test_select() {
        let m = eval("select({'a': 1})");
        let r = result(&m);
        let dictionary = only_selector_dictionary(selector_list(&r));
        assert_eq!(dictionary.len(), 1);
        assert_eq!(dictionary[0].0.unpack_str(), Some("a"));
        assert_eq!(dictionary[0].1.unpack_i32(), Some(1));
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/SelectTest.java:81 SelectTest.testPlus
    #[test]
    fn test_plus() {
        let m = eval("select({'foo': ['FOO'], 'bar': ['BAR']}) + []");
        let r = result(&m);
        let elements: Vec<Value> = selector_list(&r).get_elements().collect();
        assert_eq!(elements.len(), 2);
        assert!(SelectorValue::from_value(elements[0]).is_some());
        assert_eq!(elements[1].length().unwrap(), 0);
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/SelectTest.java:159 SelectTest.testKeyResolution
    #[test]
    fn test_key_resolution() {
        // @TestParameter boolean resolveSelectKeysEagerly
        for resolve_select_keys_eagerly in [false, true] {
            let ctx = BazelModuleContext {
                // BazelModuleKey.createFakeModuleKeyForTesting(//other/pkg:def.bzl)
                label: label("//other/pkg:def.bzl"),
                is_builtins: false,
                repo_mapping: RepositoryMapping::create(
                    [
                        ("", blaze_cmdline::repository_name::MAIN.clone()),
                        (
                            "other_repo",
                            RepositoryName::create_unvalidated("other_repo+"),
                        ),
                    ],
                    blaze_cmdline::repository_name::MAIN.clone(),
                ),
                filename: "other/pkg/def.bzl".to_owned(),
                loads: Vec::new(),
                bzl_transitive_digest: Vec::new(),
            };
            // StarlarkSemantics.builder().setBool(INCOMPATIBLE_RESOLVE_SELECT_KEYS_EAGERLY, b)
            let semantics = StarlarkSemantics {
                incompatible_resolve_select_keys_eagerly: resolve_select_keys_eagerly,
                ..StarlarkSemantics::java_default()
            };
            let m = eval_with(
                "select({'a': 1, '//pkg:b': 2, '@other_repo//:file': 3})",
                semantics,
                Some(ctx),
            )
            .unwrap_or_else(|e| panic!("{}", e.message));
            let r = result(&m);
            let select_dict = only_selector_dictionary(selector_list(&r));
            let values: Vec<Option<i32>> =
                select_dict.iter().map(|(_, v)| v.unpack_i32()).collect();
            assert_eq!(
                values,
                [Some(1), Some(2), Some(3)],
                "eagerly={resolve_select_keys_eagerly}"
            );
            if resolve_select_keys_eagerly {
                let keys: Vec<Label> = select_dict
                    .iter()
                    .map(|(k, _)| {
                        k.downcast_ref::<LabelValue>()
                            .unwrap_or_else(|| panic!("key {k} is not a Label"))
                            .0
                            .clone()
                    })
                    .collect();
                assert_eq!(
                    keys,
                    [
                        label("//other/pkg:a"),
                        label("//pkg:b"),
                        label("@@other_repo+//:file"),
                    ]
                );
            } else {
                let keys: Vec<Option<&str>> =
                    select_dict.iter().map(|(k, _)| k.unpack_str()).collect();
                assert_eq!(
                    keys,
                    [Some("a"), Some("//pkg:b"), Some("@other_repo//:file")]
                );
            }
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/packages/NativeExistingRulesTest.java
// Moved to crates/blaze_sky_loading/src/tests/native_existing_rules_test.rs.

// Java: src/test/java/com/google/devtools/build/lib/packages/NativeSubpackagesTest.java
// Moved to crates/blaze_sky_loading/src/tests/native_subpackages_test.rs.
