//! Java's FileTypeTest. Where Java branches on `OS.getCurrent()`, the Linux branch is the one
//! here.
// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:33 FileTypeTest

use blaze_packages::types::file_type::{FileType, FileTypeSet, HasFileType};
use blaze_vfs::{DigestHashFunction, FileSystemRef, InMemoryFileSystem, Path, PathFragment};
use std::sync::{Arc, LazyLock};

static CFG: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".cfg"]));
static HTML: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".html"]));
static TEXT: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".txt"]));
static CPP_SOURCE: LazyLock<FileType> =
    LazyLock::new(|| FileType::of(&[".cc", ".cpp", ".cxx", ".C"]));
static JAVA_SOURCE: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".java"]));
static PYTHON_SOURCE: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".py"]));

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:41 FileTypeTest.HasFileTypeImpl
// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:44 FileTypeTest.HasFileTypeImpl.<init>
#[derive(Debug, PartialEq)]
struct HasFileTypeImpl {
    path: String,
}

impl HasFileType for HasFileTypeImpl {
    fn file_path_for_file_type_matcher(&self) -> &str {
        &self.path
    }
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:54 FileTypeTest.HasFileTypeImpl.toString
impl std::fmt::Display for HasFileTypeImpl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.path)
    }
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:158 FileTypeTest.filename
fn filename(name: &str) -> HasFileTypeImpl {
    HasFileTypeImpl {
        path: name.to_owned(),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:59 FileTypeTest.assertTrueOnWindows
fn assert_true_on_windows(condition: bool) {
    // `OS.getCurrent()` is never WINDOWS on Linux.
    assert!(!condition);
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:68 FileTypeTest.simpleDotMatch
#[test]
fn simple_dot_match() {
    assert!(TEXT.apply("readme.txt"));
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:73 FileTypeTest.doubleDotMatches
#[test]
fn double_dot_matches() {
    assert!(TEXT.apply("read.me.txt"));
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:78 FileTypeTest.noExtensionMatches
#[test]
fn no_extension_matches() {
    assert!(FileType::NO_EXTENSION.apply("hello"));
    assert!(FileType::NO_EXTENSION.apply("/path/to/hello"));
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:84 FileTypeTest.picksLastExtension
#[test]
fn picks_last_extension() {
    assert!(TEXT.apply("server.cfg.txt"));
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:89 FileTypeTest.onlyExtensionStillMatches
#[test]
fn only_extension_still_matches() {
    assert!(TEXT.apply(".txt"));
    assert_true_on_windows(TEXT.apply(".TXT"));
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:95 FileTypeTest.handlesPathObjects
#[test]
fn handles_path_objects() {
    let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
    let readme = Path::create_from_str("/readme.txt", &fs);
    let fs_uppercase: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
    let readme_uppercase = Path::create_from_str("/readme.TXT", &fs_uppercase);

    assert!(TEXT.matches_item(&readme));
    assert_true_on_windows(TEXT.matches_item(&readme_uppercase));
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:104 FileTypeTest.handlesPathFragmentObjects
#[test]
fn handles_path_fragment_objects() {
    let readme = PathFragment::create("some/where/readme.txt");
    let readme_uppercase = PathFragment::create("some/where/readme.TXT");

    assert!(TEXT.matches_item(&readme));
    assert_true_on_windows(TEXT.matches_item(&readme_uppercase));
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:113 FileTypeTest.fileTypeSetContains
#[test]
fn file_type_set_contains() {
    let allowed_types = FileTypeSet::of(vec![TEXT.clone(), HTML.clone()]);

    assert!(allowed_types.apply("readme.txt"));
    assert!(!allowed_types.apply("style.css"));
    assert_true_on_windows(allowed_types.apply("readme.TXT"));
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:121 FileTypeTest.getArtifacts
fn get_artifacts() -> Vec<HasFileTypeImpl> {
    vec![
        filename("Foo.java"),
        filename("bar.cc"),
        filename("baz.py"),
        filename("Foobar.CC"),
    ]
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:129 FileTypeTest.filterAll
fn filter_all(file_types: &[FileType]) -> String {
    FileType::filter_types(get_artifacts(), file_types)
        .iter()
        .map(|a| a.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:134 FileTypeTest.justJava
#[test]
fn just_java() {
    assert_eq!(filter_all(&[JAVA_SOURCE.clone()]), "Foo.java");
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:139 FileTypeTest.javaAndCpp
#[test]
fn java_and_cpp() {
    assert_eq!(
        filter_all(&[JAVA_SOURCE.clone(), CPP_SOURCE.clone()]),
        "Foo.java bar.cc"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:148 FileTypeTest.allThree
#[test]
fn all_three() {
    assert_eq!(
        filter_all(&[
            JAVA_SOURCE.clone(),
            CPP_SOURCE.clone(),
            PYTHON_SOURCE.clone()
        ]),
        "Foo.java bar.cc baz.py"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:163 FileTypeTest.checkingSingleWithTypePredicate
#[test]
fn checking_single_with_type_predicate() {
    let item = filename("config.txt");
    let item_uppercase = filename("config.TXT");

    assert!(FileType::contains_item(&item, &[TEXT.clone()]));
    assert!(!FileType::contains_item(&item, &[CFG.clone()]));
    assert_true_on_windows(FileType::contains_item(&item_uppercase, &[TEXT.clone()]));
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:173 FileTypeTest.checkingListWithTypePredicate
#[test]
fn checking_list_with_type_predicate() {
    let unfiltered = vec![
        filename("config.txt"),
        filename("index.HTML"),
        filename("README.txt"),
    ];

    assert!(FileType::contains(&unfiltered, &[TEXT.clone()]));
    assert!(!FileType::contains(&unfiltered, &[CFG.clone()]));
    assert_true_on_windows(FileType::contains(&unfiltered, &[HTML.clone()]));
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:183 FileTypeTest.filteringWithTypePredicate
#[test]
fn filtering_with_type_predicate() {
    let unfiltered = vec![
        filename("config.txt"),
        filename("index.html"),
        filename("README.txt"),
        filename("archive.zip"),
        filename("INFO.TXT"),
    ];

    assert_eq!(
        FileType::filter_type(&unfiltered, &TEXT),
        vec![&unfiltered[0], &unfiltered[2]]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:204 FileTypeTest.filteringWithMatcherPredicate
#[test]
fn filtering_with_matcher_predicate() {
    let unfiltered = vec![
        filename("config.txt"),
        filename("index.html"),
        filename("README.txt"),
        filename("archive.zip"),
        filename("INFO.TXT"),
    ];

    assert_eq!(
        FileType::filter(&unfiltered, |path| TEXT.apply(path)),
        vec![&unfiltered[0], &unfiltered[2]]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:225 FileTypeTest.filteringWithAlwaysFalse
#[test]
fn filtering_with_always_false() {
    let unfiltered = vec![
        filename("config.txt"),
        filename("index.html"),
        filename("binary"),
        filename("archive.zip"),
        filename("INFO.TXT"),
    ];

    assert!(FileType::filter_set(&unfiltered, &FileTypeSet::NoFile).is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:238 FileTypeTest.filteringWithAlwaysTrue
#[test]
fn filtering_with_always_true() {
    let unfiltered = vec![
        filename("config.txt"),
        filename("index.html"),
        filename("binary"),
        filename("archive.zip"),
        filename("INFO.TXT"),
    ];

    assert_eq!(
        FileType::filter_set(&unfiltered, &FileTypeSet::AnyFile),
        vec![
            &unfiltered[0],
            &unfiltered[1],
            &unfiltered[2],
            &unfiltered[3],
            &unfiltered[4]
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:258 FileTypeTest.exclusionWithTypePredicate
#[test]
fn exclusion_with_type_predicate() {
    let unfiltered = vec![
        filename("config.txt"),
        filename("index.html"),
        filename("README.txt"),
        filename("server.cfg"),
        filename("INFO.TXT"),
    ];

    assert_eq!(
        FileType::except(&unfiltered, &TEXT),
        vec![&unfiltered[1], &unfiltered[3], &unfiltered[4]]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/FileTypeTest.java:279 FileTypeTest.listFiltering
#[test]
fn list_filtering() {
    let unfiltered = vec![
        filename("config.txt"),
        filename("index.html"),
        filename("README.txt"),
        filename("server.cfg"),
        filename("CLIENT.CFG"),
    ];
    let filter = FileTypeSet::of(vec![HTML.clone(), CFG.clone()]);

    assert_eq!(
        FileType::filter_list_set(&unfiltered, &filter),
        vec![&unfiltered[1], &unfiltered[3]]
    );
}
