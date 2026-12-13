//! Port of Bazel's analysis phase core (`com.google.devtools.build.lib.analysis` and the analysis
//! keys and values of `lib/skyframe`): configured targets and their providers, `RuleContext`,
//! the Starlark rule context (`ctx`) and action factory, platform and toolchain providers,
//! configured attribute mapping and transitions, and test actions.
//!
//! Design, shared representations and file ownership: `crates/blaze_analysis/DESIGN.md`.

#![allow(clippy::too_many_arguments, clippy::new_without_default)]
// Ported signatures and Java's control flow win (PORTING.md "Style"): maps keyed by `Artifact`
// (Java `Map<Artifact, ...>`), exceptions carried by value, Java method names (`from_*`), Java's
// branch structure.
#![allow(
    clippy::mutable_key_type,
    clippy::result_large_err,
    clippy::large_enum_variant,
    clippy::type_complexity,
    clippy::wrong_self_convention,
    clippy::collapsible_if,
    clippy::collapsible_match,
    clippy::if_same_then_else
)]

// Lead-owned contract files.
pub mod actions;
pub mod analysis_phase_started_event;
pub mod analysis_services;
pub mod base_target_prerequisites_supplier;
pub mod configured_rule_class_provider;
pub mod configured_target;
pub mod configured_target_and_data;
pub mod configured_target_key;
pub mod configured_target_value;
pub mod coverage_report_value;
pub mod dependency_kind;
pub mod dormant_dependency;
pub mod info;
pub mod provider_map;
pub mod required_fragments_util;
pub mod skyframe_env;

// Shared test helpers (ActionsTestUtil parts that need SpawnActionTemplate); exec-6, root's
// grant of 2026-12-13.
#[cfg(any(test, feature = "testing"))]
pub mod testing;

// Aspects wave, W3 (DESIGN.md "Ownership (aspects wave)").
pub mod aspect_aware_attribute_mapper;
pub mod aspect_collection;
pub mod aspect_key_creator;
pub mod aspect_resolution_helpers;
pub mod aspect_value;
pub mod configured_aspect;
pub mod configured_aspect_factory;
pub mod inconsistent_aspect_order_exception;

// Aspects wave, W4.
pub mod aspect_context;

// Agent-owned areas (DESIGN.md "Ownership").
pub mod bazel;
pub mod config;
pub mod configuredtargets;
pub mod constraints;
pub mod extra;
pub mod java_hash_codes;
pub mod platform;
pub mod providers;
pub mod rule;
pub mod starlark;
pub mod test;
pub mod toolchains;

// Classes of `lib/analysis` with no caller or subscriber at the pin:
// `TestProgress` is constructed by no Bazel code (its `BuildEventIdUtil.testProgressId` is reached
// only through it).
// PORT: skipped, no caller at the pin: TestProgress.<init>, TestProgress.getEventId, TestProgress.getChildrenEvents, TestProgress.asStreamProto
// PORT: skipped, no caller at the pin: TestProgress.hashCode, TestProgress.equals, TestProgress.toString, TestProgress.asTestResult
// `StarlarkErrorReporter` is used by no Bazel code (only named in a comment of
// `EventHandlingErrorReporter`).
// PORT: skipped, no caller at the pin: StarlarkErrorReporter.from, StarlarkErrorReporter.<init>, StarlarkErrorReporter.close, StarlarkErrorReporter.ruleWarning
// PORT: skipped, no caller at the pin: StarlarkErrorReporter.ruleError, StarlarkErrorReporter.attributeWarning, StarlarkErrorReporter.attributeError, StarlarkErrorReporter.hasErrors
// `BuildView.update` posts `MakeEnvironmentEvent` and `SkyframeExecutor.clearAnalysisCache`
// posts `AnalysisCacheClearEvent`; no module of Bazel subscribes to either.
// PORT: skipped, no subscriber at the pin: MakeEnvironmentEvent.<init>, MakeEnvironmentEvent.getMakeEnvMap
// PORT: skipped, no subscriber at the pin: AnalysisCacheClearEvent.<init>, AnalysisCacheClearEvent.getClearTime
// Helpers of `lib/analysis` with no caller in Bazel at the pin.
// PORT: skipped, no caller at the pin: Util.getWorkspaceRelativePath, Util.containsHyphen
// PORT: skipped, no caller at the pin (GenRuleBase has its own): AnalysisUtils.isStampingEnabled
// PORT: skipped, no caller at the pin (the overload keyed by an Info provider, line 136): AnalysisUtils.filterByProvider
// PORT: skipped, private constructors of static-only classes: Util.<init>, AnalysisUtils.<init>
// PORT: skipped, serialization (remote analysis caching is not ported): DormantDependency.Codec.getEncodedClass, DormantDependency.Codec.serialize, DormantDependency.Codec.deserialize
// PORT: skipped, test-only: CommandHelper.setMaxCommandLengthForTesting
// PORT: skipped, no caller at the pin: Allowlist.hasAllowlist
// PORT: skipped, private constructor of a static-only class: Allowlist.<init>
// PORT: skipped, private constructor of a static-only class: StarlarkRuleConfiguredTargetUtil.<init>
