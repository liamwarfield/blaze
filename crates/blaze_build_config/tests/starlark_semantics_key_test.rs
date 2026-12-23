//! Not a Java test. Java has one `PrecomputedValue.STARLARK_SEMANTICS` (PrecomputedValue.java:85);
//! Blaze declares it in three crates (blaze_sky_loading precomputed.rs, blaze_bzlmod
//! skyframe/precomputed.rs, blaze_build_config skyframe.rs). They must name one graph node, so that
//! a value injected through one is the value every reader depends on.

use blaze_skyframe::precomputed::Precomputed;
use blaze_skyframe::{EvaluationContext, EvaluatorBuilder, SkyKey};
use blaze_starlark::StarlarkSemantics;

fn statics() -> [(&'static str, &'static Precomputed<StarlarkSemantics>); 3] {
    [
        (
            "blaze_sky_loading",
            &blaze_sky_loading::precomputed::STARLARK_SEMANTICS,
        ),
        (
            "blaze_bzlmod",
            &blaze_bzlmod::skyframe::precomputed::STARLARK_SEMANTICS,
        ),
        (
            "blaze_build_config",
            &blaze_build_config::skyframe::STARLARK_SEMANTICS,
        ),
    ]
}

#[test]
fn the_three_starlark_semantics_statics_are_one_key() {
    let [(_, first), ..] = statics();
    for (name, p) in statics() {
        assert_eq!(p.get_key(), first.get_key(), "{name}");
        assert_eq!(
            SkyKey::new(p.get_key()),
            SkyKey::new(first.get_key()),
            "{name}"
        );
    }
}

#[test]
fn a_value_injected_through_one_static_is_read_through_the_others() {
    for (injecting, injector) in statics() {
        let semantics = StarlarkSemantics {
            experimental_sibling_repository_layout: true,
            ..StarlarkSemantics::default()
        };
        let evaluator = injector
            .set(EvaluatorBuilder::new(), semantics.clone())
            .build();
        for (reading, reader) in statics() {
            let result = evaluator
                .evaluate(
                    &[SkyKey::new(reader.get_key())],
                    &EvaluationContext::default(),
                )
                .expect("not interrupted");
            let value = result
                .get(&reader.get_key())
                .unwrap_or_else(|| panic!("{reading} reads what {injecting} injected"));
            assert_eq!(
                *reader.downcast(&value),
                semantics,
                "{injecting} -> {reading}"
            );
        }
    }
}
