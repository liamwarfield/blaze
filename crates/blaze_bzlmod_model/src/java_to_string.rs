//! The Java `toString()` of the bzlmod model types, for `blaze dump --skyframe=value`
//! (`SkyValue.debugPrint` prints the value's `toString`).
//!
//! The Java types are records (`Name[a=.., b=..]`), AutoValue classes (`Name{a=.., b=..}`, the
//! properties in declaration order, `get`/`is` prefixes dropped, arrays as `Arrays.toString`) or
//! Starlark values (`Starlark.repr`). Collections print as `java.util` does: a list or set as
//! `[a, b]`, a map as `{k=v, ..}`, an `Optional` as `Optional[x]` or `Optional.empty`.
//!
//! A part whose Java text holds an identity hash code (an `IndexRegistry`, which has no
//! `toString`) or is not ported fails loudly.

use crate::facts::{FactValue, Facts};
use crate::lockfile::{
    BazelLockFileValue, LockFileModuleExtension, LockFileModuleExtensionWithFactors,
    LockfileModuleExtensionMetadata,
};
use crate::module::{AbridgedModule, InterimModule, Module, ModuleOverride};
use crate::module_extension::{ModuleExtensionUsage, ModuleExtensionUsageProxy, RepoOverride, Tag};
use crate::repo_spec::{AttributeValue, AttributeValues, RepoSpec};

/// `[a, b]` (`AbstractCollection.toString`).
pub fn java_list(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(", "))
}

/// `Starlark.repr` of a tuple of already printed items: `(a, b)`, and `(a,)` for one item.
// Java: net/starlark/java/eval/RegularTuple.java:108 RegularTuple.repr
// Java: net/starlark/java/eval/SingletonTuple.java:90 SingletonTuple.repr
pub fn starlark_tuple_repr(items: impl IntoIterator<Item = String>) -> String {
    let items: Vec<String> = items.into_iter().collect();
    if items.len() == 1 {
        format!("({},)", items[0])
    } else {
        format!("({})", items.join(", "))
    }
}

/// `{k=v, ..}` (`AbstractMap.toString`).
pub fn java_map(entries: impl IntoIterator<Item = (String, String)>) -> String {
    let entries: Vec<String> = entries
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    format!("{{{}}}", entries.join(", "))
}

/// `Optional.toString`.
pub fn java_optional(value: Option<String>) -> String {
    match value {
        Some(v) => format!("Optional[{v}]"),
        None => "Optional.empty".to_owned(),
    }
}

/// `Arrays.toString(byte[])`: signed bytes.
pub fn java_byte_array(bytes: &[u8]) -> String {
    java_list(bytes.iter().map(|b| (*b as i8).to_string()))
}

/// `Printer.repr` of a string: double quotes; `"`, `\`, `\r`, `\n`, `\t` backslashed, other
/// chars below 32 as `\xNN`, everything else as is.
// Java: net/starlark/java/eval/Printer.java:225 Printer.appendQuoted
// Java: net/starlark/java/eval/Printer.java:239 Printer.escapeCharacter
pub fn starlark_repr_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 32 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `Starlark.repr` of an attribute value (`Dict` entries as `k: v`, `Label` as
/// `Label("<canonical form>")`).
// Java: net/starlark/java/eval/Printer.java Printer.repr
// Java: com/google/devtools/build/lib/cmdline/Label.java:718 Label.repr
fn repr_attribute_value(v: &AttributeValue) -> String {
    match v {
        AttributeValue::None => "None".to_owned(),
        AttributeValue::Bool(b) => if *b { "True" } else { "False" }.to_owned(),
        AttributeValue::Int(i) => i.to_string(),
        AttributeValue::String(s) => starlark_repr_string(s),
        AttributeValue::Label(l) => format!("Label({})", starlark_repr_string(&l.to_string())),
        AttributeValue::List(items) => java_list(items.iter().map(repr_attribute_value)),
        AttributeValue::Tuple(items) => starlark_tuple_repr(items.iter().map(repr_attribute_value)),
        AttributeValue::Dict(entries) => {
            let entries: Vec<String> = entries
                .iter()
                .map(|(k, v)| format!("{}: {}", repr_attribute_value(k), repr_attribute_value(v)))
                .collect();
            format!("{{{}}}", entries.join(", "))
        }
        AttributeValue::Range { start, stop, step } => range_repr(*start, *stop, *step),
        AttributeValue::Set(items) => set_repr(items.iter().map(repr_attribute_value)),
        AttributeValue::Other { repr, .. } => repr.clone(),
    }
}

/// `RangeList.repr`.
// Java: net/starlark/java/eval/RangeList.java:207 RangeList.repr
pub fn range_repr(start: i32, stop: i32, step: i32) -> String {
    if step == 1 {
        format!("range({start}, {stop})")
    } else {
        format!("range({start}, {stop}, {step})")
    }
}

/// `StarlarkSet.repr` of the elements' reprs.
// Java: net/starlark/java/eval/StarlarkSet.java:216 StarlarkSet.repr
pub fn set_repr(items: impl Iterator<Item = String>) -> String {
    let items: Vec<String> = items.collect();
    if items.is_empty() {
        "set()".to_owned()
    } else {
        format!("set([{}])", items.join(", "))
    }
}

/// `AttributeValues{attributes=<Dict repr>}`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValues.java:31 AttributeValues
pub fn attribute_values(values: &AttributeValues) -> String {
    let entries: Vec<String> = values
        .attributes()
        .iter()
        .map(|(k, v)| format!("{}: {}", starlark_repr_string(k), repr_attribute_value(v)))
        .collect();
    format!("AttributeValues{{attributes={{{}}}}}", entries.join(", "))
}

/// `RepoSpec[repoRuleId=.., attributes=..]`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/RepoSpec.java:29 RepoSpec
pub fn repo_spec(spec: &RepoSpec) -> String {
    format!(
        "RepoSpec[repoRuleId={}, attributes={}]",
        spec.repo_rule_id()
            .map(|id| id.to_string())
            .unwrap_or_else(|| "null".to_owned()),
        attribute_values(spec.attributes())
    )
}

/// `Starlark.repr` of a fact value.
fn repr_fact_value(v: &FactValue) -> String {
    match v {
        FactValue::None => "None".to_owned(),
        FactValue::Bool(b) => if *b { "True" } else { "False" }.to_owned(),
        FactValue::Int(i) => i.to_string(),
        // Starlark.repr of a StarlarkFloat: StarlarkFloat.repr is format('g').
        // Java: net/starlark/java/eval/StarlarkFloat.java:56 StarlarkFloat.repr
        FactValue::Float(f) => crate::facts::starlark_float_repr(*f),
        FactValue::String(s) => starlark_repr_string(s),
        FactValue::List(items) => java_list(items.iter().map(repr_fact_value)),
        FactValue::Dict(entries) => {
            let entries: Vec<String> = entries
                .iter()
                .map(|(k, v)| format!("{}: {}", starlark_repr_string(k), repr_fact_value(v)))
                .collect();
            format!("{{{}}}", entries.join(", "))
        }
    }
}

/// `Facts{value=<Dict repr>}`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/Facts.java:45 Facts
pub fn facts(f: &Facts) -> String {
    let entries: Vec<String> = f
        .value()
        .iter()
        .map(|(k, v)| format!("{}: {}", starlark_repr_string(k), repr_fact_value(v)))
        .collect();
    format!("Facts{{value={{{}}}}}", entries.join(", "))
}

/// `LockfileModuleExtensionMetadata{explicitRootModuleDirectDeps=.., explicitRootModuleDirectDevDeps=..,
/// useAllRepos=.., reproducible=..}`; the two sets are `null` when absent.
// Java: com/google/devtools/build/lib/bazel/bzlmod/LockfileModuleExtensionMetadata.java:52 LockfileModuleExtensionMetadata
pub fn lockfile_module_extension_metadata(m: &LockfileModuleExtensionMetadata) -> String {
    let set = |s: &Option<Vec<String>>| match s {
        Some(items) => java_list(items.iter().cloned()),
        None => "null".to_owned(),
    };
    format!(
        "LockfileModuleExtensionMetadata{{explicitRootModuleDirectDeps={}, \
         explicitRootModuleDirectDevDeps={}, useAllRepos={}, reproducible={}}}",
        set(&m.explicit_root_module_direct_deps),
        set(&m.explicit_root_module_direct_dev_deps),
        m.use_all_repos.name(),
        m.reproducible
    )
}

/// `LockFileModuleExtension{bzlTransitiveDigest=[..], usagesDigest=[..], recordedInputs=[..],
/// generatedRepoSpecs={..}, moduleExtensionMetadata=Optional..}`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/LockFileModuleExtension.java:30 LockFileModuleExtension
pub fn lockfile_module_extension(e: &LockFileModuleExtension) -> String {
    format!(
        "LockFileModuleExtension{{bzlTransitiveDigest={}, usagesDigest={}, recordedInputs={}, \
         generatedRepoSpecs={}, moduleExtensionMetadata={}}}",
        java_byte_array(&e.bzl_transitive_digest),
        java_byte_array(&e.usages_digest),
        // `WithValue.toString()`: `input + " " + escape(value)`, the string the lockfile holds
        // (GsonTypeAdapterUtil writes `toString()` and reads it back with `WithValue.parse`).
        // PORT: Blaze keeps that string; a value read from a lockfile prints as written, where
        // Java prints the parsed input's own `toString()` (the same text for a lockfile Bazel
        // wrote).
        // Java: com/google/devtools/build/lib/rules/repository/RepoRecordedInput.java:154 RepoRecordedInput.WithValue.toString
        java_list(e.recorded_inputs.iter().map(|input| input.0.clone())),
        java_map(
            e.generated_repo_specs
                .iter()
                .map(|(k, v)| (k.clone(), repo_spec(v)))
        ),
        java_optional(
            e.module_extension_metadata
                .as_ref()
                .map(lockfile_module_extension_metadata)
        )
    )
}

/// `WithFactors[extensionFactors=.., moduleExtension=..]`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/LockFileModuleExtension.java:80 LockFileModuleExtension.WithFactors
pub fn with_factors(w: &LockFileModuleExtensionWithFactors) -> String {
    format!(
        "WithFactors[extensionFactors={}, moduleExtension={}]",
        w.extension_factors,
        lockfile_module_extension(&w.module_extension)
    )
}

/// `BazelLockFileValue{lockFileVersion=.., registryFileHashes={..}, selectedYankedVersions={..},
/// moduleExtensions={..}, facts={..}, factsVersions={..}}`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/BazelLockFileValue.java BazelLockFileValue
pub fn bazel_lock_file_value(v: &BazelLockFileValue) -> String {
    format!(
        "BazelLockFileValue{{lockFileVersion={}, registryFileHashes={}, \
         selectedYankedVersions={}, moduleExtensions={}, facts={}, factsVersions={}}}",
        v.lock_file_version,
        java_map(
            v.registry_file_hashes
                .iter()
                .map(|(k, c)| (k.clone(), java_optional(c.as_ref().map(|c| c.to_string()))))
        ),
        java_map(
            v.selected_yanked_versions
                .iter()
                .map(|(k, s)| (k.to_string(), s.clone()))
        ),
        java_map(v.module_extensions.iter().map(|(id, by_factors)| {
            (
                id.to_string(),
                java_map(
                    by_factors
                        .iter()
                        .map(|(f, e)| (f.to_string(), lockfile_module_extension(e))),
                ),
            )
        })),
        java_map(v.facts.iter().map(|(id, f)| (id.to_string(), facts(f)))),
        java_map(
            v.facts_versions
                .iter()
                .map(|(id, n)| (id.to_string(), n.to_string()))
        )
    )
}

/// `Tag{tagName=.., attributeValues=.., devDependency=.., location=..}`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/Tag.java:28 Tag
fn tag(t: &Tag) -> String {
    format!(
        "Tag{{tagName={}, attributeValues={}, devDependency={}, location={}}}",
        t.tag_name,
        attribute_values(&t.attribute_values),
        t.dev_dependency,
        t.location
    )
}

/// `Proxy{location=.., proxyName=.., containingModuleFilePath=.., devDependency=.., imports={..}}`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleExtensionUsage.java:55 ModuleExtensionUsage.Proxy
fn proxy(p: &ModuleExtensionUsageProxy) -> String {
    format!(
        "Proxy{{location={}, proxyName={}, containingModuleFilePath={}, devDependency={}, \
         imports={}}}",
        p.location,
        p.proxy_name,
        p.containing_module_file_path,
        p.dev_dependency,
        java_map(p.imports.iter().map(|(k, v)| (k.clone(), v.clone())))
    )
}

/// `RepoOverride[overridingRepoName=.., mustExist=.., location=..]`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleExtensionUsage.java:144 ModuleExtensionUsage.RepoOverride
fn repo_override(o: &RepoOverride) -> String {
    format!(
        "RepoOverride[overridingRepoName={}, mustExist={}, location={}]",
        o.overriding_repo_name, o.must_exist, o.location
    )
}

/// `ModuleExtensionUsage{extensionBzlFile=.., extensionName=.., isolationKey=.., proxies=[..],
/// tags=[..], repoOverrides={..}}`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleExtensionUsage.java:37 ModuleExtensionUsage
pub fn module_extension_usage(u: &ModuleExtensionUsage) -> String {
    format!(
        "ModuleExtensionUsage{{extensionBzlFile={}, extensionName={}, isolationKey={}, \
         proxies={}, tags={}, repoOverrides={}}}",
        u.extension_bzl_file,
        u.extension_name,
        java_optional(u.isolation_key.as_ref().map(|k| k.to_string())),
        java_list(u.proxies.iter().map(proxy)),
        java_list(u.tags.iter().map(tag)),
        java_map(
            u.repo_overrides
                .iter()
                .map(|(k, o)| (k.clone(), repo_override(o)))
        )
    )
}

/// `InterimModule{name=.., version=.., key=.., repoName=.., executionPlatformsToRegister=[..],
/// toolchainsToRegister=[..], extensionUsages=[..], flagAliases={..}, compatibilityLevel=..,
/// bazelCompatibility=[..], deps={..}, originalDeps={..}, nodepDeps=[..], registry=..}`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/InterimModule.java:47 InterimModule
pub fn interim_module(m: &InterimModule) -> String {
    // IndexRegistry does not override toString: `Object.toString`, the class name and the
    // identity hash code. Java assigns the identity hash per object and per run; Blaze derives
    // it from the registry's address (one registry object per URL, as Java's RegistryFactory
    // cache), as blaze_analysis' `AliasConfiguredTarget` port does.
    // Java (JDK): java/lang/Object.java Object.toString
    let registry = match &m.registry {
        None => "null".to_owned(),
        Some(r) => {
            let address = std::sync::Arc::as_ptr(r) as *const () as usize as u64;
            let identity_hash = ((address >> 4) ^ (address >> 36)) as u32 & 0x7fff_ffff;
            format!("com.google.devtools.build.lib.bazel.bzlmod.IndexRegistry@{identity_hash:x}")
        }
    };
    let deps = |deps: &indexmap::IndexMap<String, crate::module::DepSpec>| {
        java_map(deps.iter().map(|(k, d)| (k.clone(), d.to_string())))
    };
    format!(
        "InterimModule{{name={}, version={}, key={}, repoName={}, \
         executionPlatformsToRegister={}, toolchainsToRegister={}, extensionUsages={}, \
         flagAliases={}, compatibilityLevel={}, bazelCompatibility={}, deps={}, \
         originalDeps={}, nodepDeps={}, registry={}}}",
        m.name,
        m.version,
        m.key,
        m.repo_name,
        java_list(m.execution_platforms_to_register.iter().cloned()),
        java_list(m.toolchains_to_register.iter().cloned()),
        java_list(m.extension_usages.iter().map(module_extension_usage)),
        java_map(m.flag_aliases.iter().map(|(k, v)| (k.clone(), v.clone()))),
        m.compatibility_level,
        java_list(m.bazel_compatibility.iter().cloned()),
        deps(&m.deps),
        deps(&m.original_deps),
        java_list(m.nodep_deps.iter().map(|d| d.to_string())),
        registry
    )
}

/// The record `toString` of a module override.
// Java: com/google/devtools/build/lib/bazel/bzlmod/SingleVersionOverride.java:41 SingleVersionOverride
// Java: com/google/devtools/build/lib/bazel/bzlmod/MultipleVersionOverride.java:30 MultipleVersionOverride
// Java: com/google/devtools/build/lib/bazel/bzlmod/NonRegistryOverride.java:28 NonRegistryOverride
pub fn module_override(o: &ModuleOverride) -> String {
    match o {
        ModuleOverride::SingleVersion(o) => format!(
            "SingleVersionOverride[version={}, registry={}, patches={}, patchCmds={}, \
             patchStrip={}]",
            o.version,
            o.registry,
            java_list(o.patches.iter().map(|l| l.to_string())),
            java_list(o.patch_cmds.iter().cloned()),
            o.patch_strip
        ),
        ModuleOverride::MultipleVersion(o) => format!(
            "MultipleVersionOverride[versions={}, registry={}]",
            java_list(o.versions.iter().map(|v| v.to_string())),
            o.registry
        ),
        ModuleOverride::NonRegistry(o) => format!(
            "NonRegistryOverride[repoSpec={}]",
            o.repo_spec_or_null()
                .map(repo_spec)
                .unwrap_or_else(|| "null".to_owned())
        ),
    }
}

/// `AbridgedModule{name=.., version=.., key=..}`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/AbridgedModule.java:25 AbridgedModule
pub fn abridged_module(m: &AbridgedModule) -> String {
    format!(
        "AbridgedModule{{name={}, version={}, key={}}}",
        m.name, m.version, m.key
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // Expectations: the oracle's `dump --skyframe=value` (value-oracle-1.out of sweep-2).
    #[test]
    fn starlark_repr_string_escapes_as_java() {
        assert_eq!(
            starlark_repr_string("a\"b\\c\n\t\r\u{1}"),
            "\"a\\\"b\\\\c\\n\\t\\r\\x01\""
        );
    }

    #[test]
    fn byte_arrays_print_signed() {
        assert_eq!(java_byte_array(&[87, 0xfe, 0xad]), "[87, -2, -83]");
    }
}

/// `Module{name=.., version=.., key=.., repoName=.., executionPlatformsToRegister=[..],
/// toolchainsToRegister=[..], extensionUsages=[..], flagAliases={..}, deps={..},
/// repoSpec=..}` (AutoValue: `ModuleBase`'s properties, then `Module`'s).
// Java: com/google/devtools/build/lib/bazel/bzlmod/Module.java:37 Module
pub fn module(m: &Module) -> String {
    format!(
        "Module{{name={}, version={}, key={}, repoName={}, executionPlatformsToRegister={}, \
         toolchainsToRegister={}, extensionUsages={}, flagAliases={}, deps={}, repoSpec={}}}",
        m.name,
        m.version,
        m.key,
        m.repo_name,
        java_list(m.execution_platforms_to_register.iter().cloned()),
        java_list(m.toolchains_to_register.iter().cloned()),
        java_list(m.extension_usages.iter().map(module_extension_usage)),
        java_map(m.flag_aliases.iter().map(|(k, v)| (k.clone(), v.clone()))),
        java_map(m.deps.iter().map(|(k, d)| (k.clone(), d.to_string()))),
        m.repo_spec
            .as_ref()
            .map_or_else(|| "null".to_owned(), repo_spec)
    )
}

/// Guava `Table.toString()`: `rowMap().toString()`.
fn java_table<
    R: std::hash::Hash + Eq + Clone + std::fmt::Debug,
    C: std::hash::Hash + Eq + Clone + std::fmt::Debug,
    V: Clone,
>(
    table: &crate::dep_graph::Table<R, C, V>,
    row: impl Fn(&R) -> String,
    column: impl Fn(&C) -> String,
    value: impl Fn(&V) -> String,
) -> String {
    java_map(table.row_key_set().map(|r| {
        let cells = table.row(r).expect("a row key has a row");
        (
            row(r),
            java_map(cells.iter().map(|(c, v)| (column(c), value(v)))),
        )
    }))
}

/// `BazelDepGraphValue{depGraph={..}, canonicalRepoNameLookup={..}, abridgedModules=[..],
/// extensionUsagesTable={..}, extensionUniqueNames={..}, repoOverrides={..}}`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/BazelDepGraphValue.java:36 BazelDepGraphValue
pub fn bazel_dep_graph_value(v: &crate::dep_graph::BazelDepGraphValue) -> String {
    format!(
        "BazelDepGraphValue{{depGraph={}, canonicalRepoNameLookup={}, abridgedModules={}, \
         extensionUsagesTable={}, extensionUniqueNames={}, repoOverrides={}}}",
        java_map(v.dep_graph.iter().map(|(k, m)| (k.to_string(), module(m)))),
        java_map(
            v.canonical_repo_name_lookup
                .iter()
                .map(|(r, k)| (r.to_string(), k.to_string()))
        ),
        java_list(v.abridged_modules.iter().map(abridged_module)),
        java_table(
            &v.extension_usages_table,
            |id| id.to_string(),
            |k| k.to_string(),
            module_extension_usage
        ),
        java_map(
            v.extension_unique_names
                .iter()
                .map(|(id, n)| (id.to_string(), n.clone()))
        ),
        java_table(
            &v.repo_overrides,
            |id| id.to_string(),
            |n| n.clone(),
            |r| r.to_string()
        ),
    )
}

/// `BazelModuleResolutionValue{resolvedDepGraph={..}, unprunedDepGraph={..},
/// registryFileHashes={..}, selectedYankedVersions={..}}`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/BazelModuleResolutionValue.java:32 BazelModuleResolutionValue
pub fn bazel_module_resolution_value(v: &crate::resolution::BazelModuleResolutionValue) -> String {
    format!(
        "BazelModuleResolutionValue{{resolvedDepGraph={}, unprunedDepGraph={}, \
         registryFileHashes={}, selectedYankedVersions={}}}",
        java_map(
            v.resolved_dep_graph
                .iter()
                .map(|(k, m)| (k.to_string(), module(m)))
        ),
        java_map(
            v.unpruned_dep_graph
                .iter()
                .map(|(k, m)| (k.to_string(), interim_module(m)))
        ),
        java_map(
            v.registry_file_hashes
                .iter()
                .map(|(k, c)| (k.clone(), java_optional(c.as_ref().map(|c| c.to_string()))))
        ),
        java_map(
            v.selected_yanked_versions
                .iter()
                .map(|(k, s)| (k.to_string(), s.clone()))
        ),
    )
}
