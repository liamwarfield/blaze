//! Port of `rules/android/AndroidCommon.java`: the helpers of `android_common`
//! ([`super::android_starlark_common`]).

use blaze_actions::Artifact;
use blaze_analysis::rule::RuleContext;
use blaze_build_config::fragments::android_configuration::AndroidConfiguration;
use blaze_vfs::PathFragment;

/// The directory types of Android resources (`res/<type>[-<qualifier>]/<file>`).
// Java: com/google/devtools/build/lib/rules/android/AndroidCommon.java:38 AndroidCommon.RESOURCE_DIRECTORY_TYPES
const RESOURCE_DIRECTORY_TYPES: &[&str] = &[
    "anim",
    "animator",
    "color",
    "drawable",
    "font",
    "interpolator",
    "layout",
    "menu",
    "mipmap",
    "navigation",
    "raw",
    "transition",
    "values",
    "xml",
];

/// Finds and validates the resource directory PathFragment from the artifact Path.
///
/// If the artifact is not a Fileset, the resource directory is presumed to be the second
/// directory from the end. Filesets are expect to have the last directory as the resource
/// directory.
// Java: com/google/devtools/build/lib/rules/android/AndroidCommon.java:62 AndroidCommon.findResourceDir
fn find_resource_dir(artifact: &Artifact) -> Option<PathFragment> {
    let fragment = artifact.get_exec_path();
    let segment_count = fragment.segment_count();
    if segment_count < 3 {
        return None;
    }
    // TODO(bazel-team): Expand Fileset to verify, or remove Fileset as an option for resources.
    if artifact.is_fileset() || artifact.is_tree_artifact() {
        return Some(fragment.sub_fragment_from(segment_count - 1));
    }

    // Check the resource folder type layout.
    // get the prefix of the parent folder of the fragment.
    let parent_directory = fragment.get_segment(segment_count - 2);
    let android_folder = match parent_directory.find('-') {
        None => parent_directory,
        Some(dash_index) => &parent_directory[..dash_index],
    };
    if !RESOURCE_DIRECTORY_TYPES.contains(&android_folder) {
        return None;
    }

    Some(fragment.sub_fragment(segment_count - 3, segment_count - 2))
}

// Java: com/google/devtools/build/lib/rules/android/AndroidCommon.java:87 AndroidCommon.getSourceDirectoryRelativePathFromResource
pub fn get_source_directory_relative_path_from_resource(
    resource: &Artifact,
) -> Option<PathFragment> {
    let resource_dir = find_resource_dir(resource)?;
    Some(trim_to(&resource.get_root_relative_path(), &resource_dir))
}

/// Finds the rightmost occurrence of the needle and returns subfragment of the haystack from
/// left to the end of the occurrence inclusive of the needle.
///
/// ```text
/// Example:
///   Given the haystack:
///     res/research/handwriting/res/values/strings.xml
///   And the needle:
///     res
///   Returns:
///     res/research/handwriting/res
/// ```
///
/// Panics (Java `IllegalArgumentException`) when the needle is not in the haystack.
// Java: com/google/devtools/build/lib/rules/android/AndroidCommon.java:110 AndroidCommon.trimTo
pub fn trim_to(haystack: &PathFragment, needle: &PathFragment) -> PathFragment {
    if needle.is_empty() {
        return haystack.clone();
    }
    let needle_segments: Vec<&str> = needle.segments().collect();
    // Compute the overlap offset for duplicated parts of the needle.
    let mut overlap: Vec<i64> = vec![0; needle_segments.len() + 1];
    // Start overlap at -1, as it will cancel out the increment in the search.
    // See http://en.wikipedia.org/wiki/Knuth%E2%80%93Morris%E2%80%93Pratt_algorithm for the
    // details.
    overlap[0] = -1;
    // for (int i = 0, j = -1; i < needleSegments.size(); j++, i++, overlap[i] = j)
    let mut i: usize = 0;
    let mut j: i64 = -1;
    while i < needle_segments.len() {
        while j >= 0 && needle_segments[i] != needle_segments[j as usize] {
            // Walk the overlap until the bound is found.
            j = overlap[j as usize];
        }
        j += 1;
        i += 1;
        overlap[i] = j;
    }
    // TODO(corysmith): reverse the search algorithm.
    // Keep the index of the found so that the rightmost index is taken.
    let haystack_segments: Vec<&str> = haystack.segments().collect();
    let mut found: i64 = -1;
    let mut j: i64 = 0;
    for (i, haystack_segment) in haystack_segments.iter().enumerate() {
        while j >= 0 && *haystack_segment != needle_segments[j as usize] {
            // Not matching, walk the needle index to attempt another match.
            j = overlap[j as usize];
        }
        j += 1;
        // Needle index is exhausted, so the needle must match.
        if j as usize == needle_segments.len() {
            // Record the found index + 1 to be inclusive of the end index.
            found = i as i64 + 1;
            // Subtract one from the needle index to restart the search process
            j -= 1;
        }
    }
    if found != -1 {
        // Return the subsection of the haystack.
        return haystack.sub_fragment(0, found as usize);
    }
    panic!("IllegalArgumentException: {needle} was not found in {haystack}");
}

/// Returns `AndroidConfiguration` in given context.
// Java: com/google/devtools/build/lib/rules/android/AndroidCommon.java:154 AndroidCommon.getAndroidConfig
fn get_android_config(context: &RuleContext) -> &AndroidConfiguration {
    context
        .get_configuration()
        .get_fragment::<AndroidConfiguration>()
        .expect("NullPointerException: AndroidConfiguration")
}

/// Whether `input` contains one of `matching`.
// Java: com/google/devtools/build/lib/rules/android/AndroidCommon.java:158 AndroidCommon.FlagMatcher
// Java: com/google/devtools/build/lib/rules/android/AndroidCommon.java:161 AndroidCommon.FlagMatcher.<init>
// Java: com/google/devtools/build/lib/rules/android/AndroidCommon.java:165 AndroidCommon.FlagMatcher.apply
fn flag_matcher_apply(matching: &[String], input: &str) -> bool {
    matching.iter().any(|m| input.contains(m.as_str()))
}

/// `FlagConverter.DX_TO_DEXBUILDER`.
// Java: com/google/devtools/build/lib/rules/android/AndroidCommon.java:176 AndroidCommon.FlagConverter
// Java: com/google/devtools/build/lib/rules/android/AndroidCommon.java:179 AndroidCommon.FlagConverter.apply
fn flag_converter_apply(input: &str) -> String {
    input.replace("--no-", "--no")
}

/// Sorted and deduplicated (an `ImmutableSet` of the sorted stream).
// Java: com/google/devtools/build/lib/rules/android/AndroidCommon.java:185 AndroidCommon.normalizeDexopts
fn normalize_dexopts<'a>(tokenized_dexopts: impl Iterator<Item = &'a str>) -> Vec<String> {
    // Sort and use ImmutableSet to drop duplicates and get fixed (sorted) order. Fixed order is
    // important so we generate one dex archive per set of flag in create() method, regardless of
    // how those flags are listed in all the top-level targets being built.
    // PORT: Java sorts Strings by UTF-16 code units; dexopts are internal strings (chars up to
    // U+00FF), where that order is the char order.
    let mut converted: Vec<String> = tokenized_dexopts.map(flag_converter_apply).collect();
    converted.sort();
    converted.dedup();
    converted
}

/// Derives options to use in DexFileMerger actions from the given context and dx flags, where
/// the latter typically come from a `dexopts` attribute on a top-level target.
// Java: com/google/devtools/build/lib/rules/android/AndroidCommon.java:199 AndroidCommon.mergerDexopts
pub fn merger_dexopts<'a>(
    rule_context: &RuleContext,
    tokenized_dexopts: impl Iterator<Item = &'a str>,
) -> Vec<String> {
    // We don't need an ordered set but might as well. Note we don't need to worry about
    // coverage builds since the merger doesn't use --no-locals.
    let supported = get_android_config(rule_context).get_dexopts_supported_in_dex_merger();
    normalize_dexopts(tokenized_dexopts.filter(|d| flag_matcher_apply(supported, d)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pf(s: &str) -> PathFragment {
        PathFragment::create(s)
    }

    // Blaze's own (Java has no AndroidCommonTest): the example of trimTo's Java documentation,
    // repeated needles (the KMP overlap), the empty needle and the not-found exception.
    #[test]
    fn trim_to_takes_the_rightmost_occurrence() {
        assert_eq!(
            trim_to(
                &pf("res/research/handwriting/res/values/strings.xml"),
                &pf("res")
            ),
            pf("res/research/handwriting/res")
        );
        assert_eq!(trim_to(&pf("a/b/a/b/c"), &pf("a/b")), pf("a/b/a/b"));
        assert_eq!(trim_to(&pf("a/a/a/b"), &pf("a/a/b")), pf("a/a/a/b"));
        assert_eq!(
            trim_to(&pf("x/y"), &PathFragment::empty_fragment()),
            pf("x/y")
        );
    }

    #[test]
    #[should_panic(expected = "IllegalArgumentException: q was not found in a/b")]
    fn trim_to_fails_when_the_needle_is_missing() {
        trim_to(&pf("a/b"), &pf("q"));
    }

    #[test]
    fn normalize_dexopts_sorts_converts_and_dedups() {
        assert_eq!(
            normalize_dexopts(["--no-optimize", "--a", "--nooptimize", "--a"].into_iter()),
            vec!["--a", "--nooptimize"]
        );
    }
}
