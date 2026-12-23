//! The `CppFileTypes` matchers the C++ natives use, as `util/FileType` values (blaze_packages
//! `FileType`; on Linux `hasExtension(path, ext)` is `path.endsWith(ext)`).

use blaze_actions::Artifact;
use blaze_packages::types::{FileType, FileTypeSet};
use std::sync::LazyLock;

/// Java `FileType.hasExtension(path, ext)` (non-Windows).
// Java: com/google/devtools/build/lib/util/FileType.java:115 FileType.hasExtension
// PORT: skipped, Windows only (case-insensitive branch).
fn has_extension(path: &str, ext: &str) -> bool {
    path.ends_with(ext)
}

// Java: com/google/devtools/build/lib/util/FileType.java:131 FileType.hasAnyExtension
fn has_any_extension(path: &str, extensions: &[&str]) -> bool {
    extensions.iter().any(|e| has_extension(path, e))
}

// The anonymous subclasses below are `FileType::custom` values named after their field. Their
// `getExtensions` overrides are not carried: FileType::custom has no extension list, and at the
// pin only FileType.toString and FileTypeSet.getExtensions read one, which no CppFileTypes
// type or Link set reaches (callers use `matches` only).
// PORT: skipped (dead-at-pin): the getExtensions overrides at CppFileTypes.java:47, :63, :106, :121, :137, :153, :169, :190, :207, :224: FileType.getExtensions

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:31 CppFileTypes.CPP_SOURCE
pub static CPP_SOURCE: FileType = FileType::custom("CppFileTypes.CPP_SOURCE", |p| {
    [".cc", ".cpp", ".cxx", ".c++", ".C", ".cu", ".cl"]
        .iter()
        .any(|e| p.ends_with(e))
});

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:53 CppFileTypes.C_SOURCE
pub static C_SOURCE: FileType = FileType::custom("CppFileTypes.C_SOURCE", |p| p.ends_with(".c"));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:68 CppFileTypes.OBJC_SOURCE
pub static OBJC_SOURCE: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".m"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:69 CppFileTypes.OBJCPP_SOURCE
pub static OBJCPP_SOURCE: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".mm"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:70 CppFileTypes.CLIF_INPUT_PROTO
pub static CLIF_INPUT_PROTO: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".ipb"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:86 CppFileTypes.CPP_HEADER
pub static CPP_HEADER: LazyLock<FileType> = LazyLock::new(|| {
    FileType::of(&[
        ".h", ".hh", ".hpp", ".ipp", ".hxx", ".h++", ".inc", ".inl", ".tlh", ".tli", ".H", ".tcc",
    ])
});

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:93 CppFileTypes.CPP_TEXTUAL_INCLUDE
pub static CPP_TEXTUAL_INCLUDE: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".inc"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:127 CppFileTypes.ASSEMBLER_WITH_C_PREPROCESSOR
pub static ASSEMBLER_WITH_C_PREPROCESSOR: FileType =
    FileType::custom("CppFileTypes.ASSEMBLER_WITH_C_PREPROCESSOR", |p| {
        p.ends_with(".S")
    });

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:143 CppFileTypes.PIC_ASSEMBLER
pub static PIC_ASSEMBLER: FileType = FileType::custom("CppFileTypes.PIC_ASSEMBLER", |p| {
    has_extension(p, ".pic.s") && p.ends_with(".s")
});

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:159 CppFileTypes.ASSEMBLER
pub static ASSEMBLER: FileType = FileType::custom("CppFileTypes.ASSEMBLER", |p| {
    (p.ends_with(".s") && !PIC_ASSEMBLER.apply(p)) || has_extension(p, ".asm")
});

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:279 CppFileTypes.CPP_MODULE_MAP
pub static CPP_MODULE_MAP: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".cppmap"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:280 CppFileTypes.CPP_MODULE
pub static CPP_MODULE: LazyLock<FileType> =
    LazyLock::new(|| FileType::of(&[".pcm", ".gcm", ".ifc"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:272 CppFileTypes.COVERAGE_NOTES
pub static COVERAGE_NOTES: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".gcno"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:281 CppFileTypes.OBJC_MODULE_MAP
pub static OBJC_MODULE_MAP: LazyLock<FileType> =
    LazyLock::new(|| FileType::of(&["module.modulemap"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:71 CppFileTypes.CLIF_OUTPUT_PROTO
pub static CLIF_OUTPUT_PROTO: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".opb"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:72 CppFileTypes.BC_SOURCE
pub static BC_SOURCE: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".bc"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:90 CppFileTypes.PCH
pub static PCH: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".pch"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:95 CppFileTypes.PIC_PREPROCESSED_C
pub static PIC_PREPROCESSED_C: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".pic.i"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:96 CppFileTypes.PREPROCESSED_C
pub static PREPROCESSED_C: FileType = FileType::custom("CppFileTypes.PREPROCESSED_C", |p| {
    has_extension(p, ".i") && !PIC_PREPROCESSED_C.apply(p)
});

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:110 CppFileTypes.PIC_PREPROCESSED_CPP
pub static PIC_PREPROCESSED_CPP: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".pic.ii"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:111 CppFileTypes.PREPROCESSED_CPP
pub static PREPROCESSED_CPP: FileType = FileType::custom("CppFileTypes.PREPROCESSED_CPP", |p| {
    has_extension(p, ".ii") && !PIC_PREPROCESSED_CPP.apply(p)
});

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:174 CppFileTypes.PIC_ARCHIVE
pub static PIC_ARCHIVE: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".pic.a"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:175 CppFileTypes.ARCHIVE
pub static ARCHIVE: FileType = FileType::custom("CppFileTypes.ARCHIVE", |p| {
    if PIC_ARCHIVE.apply(p) || ALWAYS_LINK_LIBRARY.apply(p) || has_extension(p, ".if.lib") {
        return false;
    }
    has_any_extension(p, &[".a", ".lib"])
});

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:195 CppFileTypes.ALWAYS_LINK_PIC_LIBRARY
pub static ALWAYS_LINK_PIC_LIBRARY: LazyLock<FileType> =
    LazyLock::new(|| FileType::of(&[".pic.lo"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:196 CppFileTypes.ALWAYS_LINK_LIBRARY
pub static ALWAYS_LINK_LIBRARY: FileType =
    FileType::custom("CppFileTypes.ALWAYS_LINK_LIBRARY", |p| {
        (has_extension(p, ".lo") && !ALWAYS_LINK_PIC_LIBRARY.apply(p))
            || has_extension(p, ".lo.lib")
    });

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:212 CppFileTypes.PIC_OBJECT_FILE
pub static PIC_OBJECT_FILE: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".pic.o"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:213 CppFileTypes.OBJECT_FILE
pub static OBJECT_FILE: FileType = FileType::custom("CppFileTypes.OBJECT_FILE", |p| {
    (has_extension(p, ".o") && !PIC_OBJECT_FILE.apply(p)) || has_extension(p, ".obj")
});

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:229 CppFileTypes.RUST_RLIB
pub static RUST_RLIB: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".rlib"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:232 CppFileTypes.LTO_INDEXING_OBJECT_FILE
pub static LTO_INDEXING_OBJECT_FILE: LazyLock<FileType> =
    LazyLock::new(|| FileType::of(&[".indexing.o"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:235 CppFileTypes.LTO_IMPORTS_FILE
pub static LTO_IMPORTS_FILE: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".imports"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:239 CppFileTypes.LTO_INDEXING_ANALYSIS_FILE
pub static LTO_INDEXING_ANALYSIS_FILE: LazyLock<FileType> =
    LazyLock::new(|| FileType::of(&[".thinlto.bc"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:243 CppFileTypes.SHARED_LIBRARY
pub static SHARED_LIBRARY: LazyLock<FileType> =
    LazyLock::new(|| FileType::of(&[".so", ".dylib", ".dll", ".pyd", ".wasm", ".tgt", ".vpi"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:246 CppFileTypes.UNIX_SHARED_LIBRARY
pub static UNIX_SHARED_LIBRARY: LazyLock<FileType> =
    LazyLock::new(|| FileType::of(&[".so", ".dylib"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:247 CppFileTypes.INTERFACE_SHARED_LIBRARY
pub static INTERFACE_SHARED_LIBRARY: LazyLock<FileType> =
    LazyLock::new(|| FileType::of(&[".ifso", ".tbd", ".lib", ".dll.a"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:249 CppFileTypes.LINKER_SCRIPT
pub static LINKER_SCRIPT: LazyLock<FileType> =
    LazyLock::new(|| FileType::of(&[".ld", ".lds", ".ldscript"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:252 CppFileTypes.WINDOWS_DEF_FILE
pub static WINDOWS_DEF_FILE: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".def"]));

// Shared libraries whose extension carries a version: libmylib.so.2, libmylib.so.2.10,
// libmylib.so.1a_b35.
// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:256 CppFileTypes.VERSIONED_SHARED_LIBRARY_PATTERN
static VERSIONED_SHARED_LIBRARY_PATTERN: LazyLock<regex::Regex> = LazyLock::new(|| {
    // Java's \d and \w are ASCII-only without UNICODE_CHARACTER_CLASS; `.` excludes line
    // terminators, as the regex crate's `.` excludes `\n`.
    regex::Regex::new(r"^.+\.((so)|(dylib))(\.[0-9][0-9A-Za-z_]*)+$").expect("a valid pattern")
});

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:258 CppFileTypes.VERSIONED_SHARED_LIBRARY
pub static VERSIONED_SHARED_LIBRARY: FileType =
    FileType::custom("CppFileTypes.VERSIONED_SHARED_LIBRARY", |p| {
        // A substring test for ".so." and ".dylib." first, so that the regex runs only on
        // paths that can match.
        if !p.contains(".so.") && !p.contains(".dylib.") {
            return false;
        }
        VERSIONED_SHARED_LIBRARY_PATTERN.is_match(p)
    });

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:273 CppFileTypes.GCC_AUTO_PROFILE
pub static GCC_AUTO_PROFILE: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".afdo"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:274 CppFileTypes.XBINARY_PROFILE
pub static XBINARY_PROFILE: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".xfdo"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:275 CppFileTypes.LLVM_PROFILE
pub static LLVM_PROFILE: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".profdata"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:276 CppFileTypes.LLVM_PROFILE_RAW
pub static LLVM_PROFILE_RAW: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".profraw"]));

// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:277 CppFileTypes.LLVM_PROFILE_ZIP
pub static LLVM_PROFILE_ZIP: LazyLock<FileType> = LazyLock::new(|| FileType::of(&[".zip"]));

/// These file are supposed to be added using `addLibrary()` calls to `CppLinkAction` but will
/// never be expanded to their constituent `.o` files.
// Java: com/google/devtools/build/lib/rules/cpp/Link.java:39 Link.SHARED_LIBRARY_FILETYPES
pub static SHARED_LIBRARY_FILETYPES: LazyLock<FileTypeSet> = LazyLock::new(|| {
    FileTypeSet::of(vec![
        SHARED_LIBRARY.clone(),
        VERSIONED_SHARED_LIBRARY.clone(),
        INTERFACE_SHARED_LIBRARY.clone(),
        FileType::NO_EXTENSION,
    ])
});

// Java: com/google/devtools/build/lib/rules/cpp/Link.java:46 Link.ONLY_SHARED_LIBRARY_FILETYPES
pub static ONLY_SHARED_LIBRARY_FILETYPES: LazyLock<FileTypeSet> = LazyLock::new(|| {
    FileTypeSet::of(vec![
        SHARED_LIBRARY.clone(),
        VERSIONED_SHARED_LIBRARY.clone(),
        FileType::NO_EXTENSION,
    ])
});

// Java: com/google/devtools/build/lib/rules/cpp/Link.java:52 Link.ONLY_INTERFACE_LIBRARY_FILETYPES
pub static ONLY_INTERFACE_LIBRARY_FILETYPES: LazyLock<FileTypeSet> =
    LazyLock::new(|| FileTypeSet::of(vec![INTERFACE_SHARED_LIBRARY.clone()]));

// Java: com/google/devtools/build/lib/rules/cpp/Link.java:55 Link.ARCHIVE_LIBRARY_FILETYPES
pub static ARCHIVE_LIBRARY_FILETYPES: LazyLock<FileTypeSet> = LazyLock::new(|| {
    FileTypeSet::of(vec![
        ARCHIVE.clone(),
        PIC_ARCHIVE.clone(),
        ALWAYS_LINK_LIBRARY.clone(),
        ALWAYS_LINK_PIC_LIBRARY.clone(),
        RUST_RLIB.clone(),
        FileType::NO_EXTENSION,
    ])
});

// Java: com/google/devtools/build/lib/rules/cpp/Link.java:64 Link.ARCHIVE_FILETYPES
pub static ARCHIVE_FILETYPES: LazyLock<FileTypeSet> = LazyLock::new(|| {
    FileTypeSet::of(vec![
        ARCHIVE.clone(),
        PIC_ARCHIVE.clone(),
        RUST_RLIB.clone(),
        FileType::NO_EXTENSION,
    ])
});

/// The set of object files.
// Java: com/google/devtools/build/lib/rules/cpp/Link.java:72 Link.OBJECT_FILETYPES
pub static OBJECT_FILETYPES: LazyLock<FileTypeSet> = LazyLock::new(|| {
    FileTypeSet::of(vec![
        OBJECT_FILE.clone(),
        PIC_OBJECT_FILE.clone(),
        CLIF_OUTPUT_PROTO.clone(),
        BC_SOURCE.clone(),
    ])
});

// PORT: skipped, a module of constants and free functions has no instance: CppFileTypes.<init>

/// Java `CppFileTypes.headerDiscoveryRequired(source)`.
// Java: com/google/devtools/build/lib/rules/cpp/CppFileTypes.java:299 CppFileTypes.headerDiscoveryRequired
pub fn header_discovery_required(source: &Artifact) -> bool {
    let file_name = source.get_filename();
    !ASSEMBLER.apply(file_name) && !PIC_ASSEMBLER.apply(file_name) && !CPP_MODULE.apply(file_name)
}

#[cfg(test)]
mod tests {
    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CppFileTypesTest.java
    use super::*;

    #[test]
    fn test_two_dot_extensions() {
        assert!(OBJECT_FILE.apply("test.o"));
        assert!(PIC_OBJECT_FILE.apply("test.pic.o"));
        assert!(!OBJECT_FILE.apply("test.pic.o"));
    }

    #[test]
    fn test_rlib() {
        assert!(!RUST_RLIB.apply("foo.a"));
        assert!(RUST_RLIB.apply("foo.rlib"));
    }

    #[test]
    fn test_versioned_shared_libraries() {
        assert!(SHARED_LIBRARY.apply("somelibrary.so"));
        assert!(VERSIONED_SHARED_LIBRARY.apply("somelibrary.so.2"));
        assert!(VERSIONED_SHARED_LIBRARY.apply("somelibrary.so.20"));
        assert!(VERSIONED_SHARED_LIBRARY.apply("somelibrary.so.20.2"));
        assert!(VERSIONED_SHARED_LIBRARY.apply("a/somelibrary.so.2"));
        assert!(!VERSIONED_SHARED_LIBRARY.apply("somelibrary.so.e"));
        assert!(VERSIONED_SHARED_LIBRARY.apply("somelibrary.so.2e"));
        assert!(!VERSIONED_SHARED_LIBRARY.apply("somelibrary.so.e2"));
        assert!(!VERSIONED_SHARED_LIBRARY.apply("somelibrary.so.20.e2"));
        assert!(!VERSIONED_SHARED_LIBRARY.apply("somelibrary.a.2"));
        assert!(!VERSIONED_SHARED_LIBRARY.apply("somelibrary.so.2$"));
        assert!(VERSIONED_SHARED_LIBRARY.apply("somelibrary.so.1a_b2"));
        assert!(!VERSIONED_SHARED_LIBRARY.apply("libA.so.gen.empty.def"));
        assert!(!VERSIONED_SHARED_LIBRARY.apply("libA.so.if.exp"));
        assert!(!VERSIONED_SHARED_LIBRARY.apply("libA.so.if.lib"));
    }

    #[test]
    fn test_case_sensitive_assembly_files() {
        assert!(ASSEMBLER_WITH_C_PREPROCESSOR.apply("foo.S"));
        assert!(!ASSEMBLER_WITH_C_PREPROCESSOR.apply("foo.s"));
        assert!(PIC_ASSEMBLER.apply("foo.pic.s"));
        assert!(!PIC_ASSEMBLER.apply("foo.pic.S"));
        assert!(ASSEMBLER.apply("foo.s"));
        assert!(ASSEMBLER.apply("foo.asm"));
        assert!(!ASSEMBLER.apply("foo.pic.s"));
        assert!(!ASSEMBLER.apply("foo.S"));
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CppFileTypesTest.java:74 CppFileTypesTest.testNoExtensionLibraries
    #[test]
    fn test_no_extension_libraries() {
        assert!(SHARED_LIBRARY_FILETYPES.apply("someframework"));
        assert!(ONLY_SHARED_LIBRARY_FILETYPES.apply("someframework"));
        assert!(ARCHIVE_LIBRARY_FILETYPES.apply("someframework"));
        assert!(ARCHIVE_FILETYPES.apply("someframework"));
    }

    /// Not a Java test: the versioned shared library pattern and the archive exclusions.
    #[test]
    fn versioned_shared_libraries_and_archives() {
        assert!(VERSIONED_SHARED_LIBRARY.apply("libmylib.so.2"));
        assert!(VERSIONED_SHARED_LIBRARY.apply("libmylib.so.2.10"));
        assert!(VERSIONED_SHARED_LIBRARY.apply("libmylib.so.1a_b35"));
        assert!(!VERSIONED_SHARED_LIBRARY.apply("libmylib.so"));
        assert!(!VERSIONED_SHARED_LIBRARY.apply("libmylib.so.a"));
        assert!(ARCHIVE.apply("libx.a"));
        assert!(!ARCHIVE.apply("libx.pic.a"));
        assert!(!ARCHIVE.apply("libx.lo.lib"));
        assert!(OBJECT_FILE.apply("x.o"));
        assert!(!OBJECT_FILE.apply("x.pic.o"));
        assert!(!SHARED_LIBRARY_FILETYPES.apply("x.a"));
    }

    #[test]
    fn test_case_sensitive_c_files() {
        assert!(C_SOURCE.apply("foo.c"));
        assert!(!CPP_SOURCE.apply("foo.c"));
        assert!(!C_SOURCE.apply("foo.C"));
        assert!(CPP_SOURCE.apply("foo.C"));
    }

    #[test]
    fn source_and_header_types() {
        assert!(CPP_SOURCE.apply("re2/re2.cc"));
        assert!(C_SOURCE.apply("c/common/constants.c"));
        assert!(CPP_HEADER.apply("re2/re2.h"));
        assert!(CPP_TEXTUAL_INCLUDE.apply("x.inc"));
        assert!(CPP_MODULE_MAP.apply("bazel-out/k8-fastbuild/bin/re2.cppmap"));
        assert!(CPP_MODULE.apply("a.pcm"));
    }
}
