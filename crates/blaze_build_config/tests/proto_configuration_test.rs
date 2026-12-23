//! Port of `src/test/java/com/google/devtools/build/lib/rules/proto/ProtoConfigurationTest.java`.
//!
//! The test parses `ProtoConfiguration.Options` (blaze_optdefs
//! `fragment::proto_configuration::ProtoConfigurationOptions`) through its base class
//! `OptionsTestCase`, whose helpers are written out below.

use blaze_optdefs::fragment::FragmentOptions;
use blaze_optdefs::fragment::proto_configuration::ProtoConfigurationOptions;
use blaze_options::{OptionsBase, OptionsParser};

type Options = ProtoConfigurationOptions;

const HDR_SUFFIXES_PREFIX: &str = "--cc_proto_library_header_suffixes=";
const SRC_SUFFIXES_PREFIX: &str = "--cc_proto_library_source_suffixes=";

/// `OptionsTestCase.create(args)`: the options of `args`, parsed for the options class alone.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/OptionsTestCase.java:30 OptionsTestCase.create
fn create(args: &[String]) -> Options {
    let mut parser = OptionsParser::builder()
        .options_classes(&[<Options as blaze_options::OptionsClass>::class()])
        .build()
        .unwrap_or_else(|e| panic!("ConstructionException: {e:?}"));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    parser
        .parse(&args)
        .unwrap_or_else(|e| panic!("OptionsParsingException: {e}"));
    parser.get_options::<Options>().expect("the options class")
}

/// `createWithPrefix(prefix, args...)`: `create(prefix + arg, ...)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/OptionsTestCase.java:42 OptionsTestCase.createWithPrefix
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/OptionsTestCase.java:49 OptionsTestCase.createWithPrefix
fn create_with_prefix(prefix: &str, args: &[&str]) -> Options {
    let args: Vec<String> = args.iter().map(|a| format!("{prefix}{a}")).collect();
    create(&args)
}

/// The normalized options' `cacheKey()` and `toString()`.
fn normalized_keys(o: &Options) -> (String, String) {
    let n = o.get_normalized();
    let n: &dyn OptionsBase = &n;
    (n.cache_key(), n.java_to_string())
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/OptionsTestCase.java:57 OptionsTestCase.assertSame
fn assert_same(one: &Options, two: &Options) {
    // Normalized first, as BuildOptions.checkSum() does.
    let (k1, s1) = normalized_keys(one);
    let (k2, s2) = normalized_keys(two);
    assert_eq!(k1, k2);
    // toString() also counts: it goes into the ST-hash.
    assert_eq!(s1, s2);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/proto/ProtoConfigurationTest.java:35 ProtoConfigurationTest.testHdrSuffixes_ordering
#[test]
fn test_hdr_suffixes_ordering() {
    let one = create_with_prefix(HDR_SUFFIXES_PREFIX, &[".one.h,.two.h"]);
    let two = create_with_prefix(HDR_SUFFIXES_PREFIX, &[".two.h,.one.h"]);
    assert_same(&one, &two);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/proto/ProtoConfigurationTest.java:42 ProtoConfigurationTest.testHdrSuffixes_duplicates
#[test]
fn test_hdr_suffixes_duplicates() {
    let one = create_with_prefix(HDR_SUFFIXES_PREFIX, &[".one.h,.one.h"]);
    let two = create_with_prefix(HDR_SUFFIXES_PREFIX, &[".one.h"]);
    assert_same(&one, &two);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/proto/ProtoConfigurationTest.java:49 ProtoConfigurationTest.testSrcSuffixes_ordering
#[test]
fn test_src_suffixes_ordering() {
    let one = create_with_prefix(SRC_SUFFIXES_PREFIX, &[".one.cc,.two.cc"]);
    let two = create_with_prefix(SRC_SUFFIXES_PREFIX, &[".two.cc,.one.cc"]);
    assert_same(&one, &two);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/proto/ProtoConfigurationTest.java:56 ProtoConfigurationTest.testSrcSuffixes_duplicates
#[test]
fn test_src_suffixes_duplicates() {
    let one = create_with_prefix(SRC_SUFFIXES_PREFIX, &[".one.cc,.one.cc"]);
    let two = create_with_prefix(SRC_SUFFIXES_PREFIX, &[".one.cc"]);
    assert_same(&one, &two);
}
