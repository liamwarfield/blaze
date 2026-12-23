//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/TargetCycleReporterTest.java`.

use blaze_analysis::aspect_key_creator::AspectKeyCreator;
use blaze_analysis::configured_target_key::ConfiguredTargetKey;
use blaze_cmdline::Label;
use blaze_packages::aspect::{
    AspectClass, AspectDescriptor, AspectParameters, StarlarkAspectClass,
};
use blaze_sky_loading::transitive_target::TransitiveTargetKey;
use blaze_skyframe::{CycleInfo, SkyKey};
use indexmap::IndexMap;

use crate::cycles_reporter::{AbstractLabelCycleReporter, TargetCycleReporter};
use crate::testing::BuildViewTestCase;

const VISIBILITY_EDGE: &str =
    "The cycle is caused by a visibility edge from //foo:b to the non-package_group target //foo:c";

/// Regression test for b/142966884: top-level keys that are not a `ConfiguredTargetKey` reach
/// `TargetCycleReporter.getAdditionalMessageAboutCycle`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/TargetCycleReporterTest.java:44 TargetCycleReporterTest.loadingPhaseCycleWithDifferentTopLevelKeyTypes
#[test]
fn loading_phase_cycle_with_different_top_level_key_types() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "foo/BUILD",
        &[
            "genrule(",
            "    name = \"a\",",
            "    srcs = [],",
            "    outs = [\"a.o\"],",
            "    cmd = \"echo uh > $@\",",
            ")",
            "",
            "genrule(",
            "    name = \"b\",",
            "    srcs = [],",
            "    outs = [\"b.o\"],",
            "    cmd = \"echo hi > $@\",",
            "    visibility = [\":c\"],",
            ")",
            "",
            "genrule(",
            "    name = \"c\",",
            "    srcs = [],",
            "    outs = [\"c.o\"],",
            "    cmd = \"echo hi > $@\",",
            ")",
        ],
    );
    let target_config = t.get_target_configuration();
    let cycle_reporter =
        TargetCycleReporter::new(t.skyframe_executor().get_package_manager().clone());
    let reporter = t.event_handler();
    let cycle = CycleInfo::create_cycle_info_without_path(vec![
        SkyKey::new(TransitiveTargetKey::of(Label::parse_canonical_unchecked(
            "//foo:b",
        ))),
        SkyKey::new(TransitiveTargetKey::of(Label::parse_canonical_unchecked(
            "//foo:c",
        ))),
    ]);

    // PORT: Java's StarlarkAspectClass takes `keyForBuild(//foo:b)`; the Rust class keeps the
    // label (starlark_aspect_class.rs, its PORT note).
    let starlark_aspect_class = StarlarkAspectClass::new(
        Label::parse_canonical_unchecked("//foo:b"),
        "my Starlark key",
    );

    let ct_key = ConfiguredTargetKey::builder()
        .set_label(Label::parse_canonical_unchecked("//foo:a"))
        .set_configuration(Some(&target_config))
        .build();
    let message = cycle_reporter.get_additional_message_about_cycle(
        &reporter,
        &SkyKey::new(ct_key.clone()),
        &cycle,
    );
    assert!(message.contains(VISIBILITY_EDGE), "{message}");

    // PORT: Java passes a null descriptor (TargetCycleReporterTest.java:87); AspectKey here has
    // no form without one, so the descriptor is built from the StarlarkAspectClass of the third
    // assertion with empty parameters. The path under test reads only the label: with no path to
    // the cycle the top-level key is not read at all (cycles_reporter.rs:641-643), and an aspect
    // key's label comes from its base key (cycles_reporter.rs:623).
    let aspect_key = AspectKeyCreator::create_aspect_key_no_base_keys(
        AspectDescriptor::of(
            AspectClass::Starlark(starlark_aspect_class.clone()),
            AspectParameters::empty(),
        ),
        ct_key.clone(),
    );
    let message = cycle_reporter.get_additional_message_about_cycle(
        &reporter,
        &SkyKey::new(aspect_key),
        &cycle,
    );
    assert!(message.contains(VISIBILITY_EDGE), "{message}");

    let starlark_aspect_key = AspectKeyCreator::create_top_level_aspects_key(
        vec![AspectClass::Starlark(starlark_aspect_class)],
        Label::parse_canonical_unchecked("//foo:a"),
        Some(&target_config),
        /* top_level_aspects_parameters= */ IndexMap::new(),
    );
    let message = cycle_reporter.get_additional_message_about_cycle(
        &reporter,
        &SkyKey::new(starlark_aspect_key),
        &cycle,
    );
    assert!(message.contains(VISIBILITY_EDGE), "{message}");
}
