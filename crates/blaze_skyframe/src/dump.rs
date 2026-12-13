//! The graph dumps of `blaze dump --skyframe=...` (Java: the `dump*` methods of
//! `AbstractInMemoryMemoizingEvaluator`).
//!
//! PORT: Java iterates the graph's `ConcurrentHashMap` of node entries, whose order follows the
//! keys' `hashCode` (of `Label`, `PathFragment`, configuration checksums, ... and the map's
//! sizing history); that order is not reproduced. Every dump that lists nodes lists them sorted
//! by canonical name, and the function counts of `dumpCount` that are tied are sorted by
//! function name (Java: Guava `HashMultiset`, insertion order, i.e. the graph's order). For a
//! key's canonical name see [`canonical_name`].

use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::{LazyLock, Once};

use parking_lot::RwLock;

use crate::node_entry::NodeEntry as _;
use crate::{Evaluator, SkyFunctionName, SkyKey, SkyValue};

/// One node of the graph as the dumps read it.
struct DumpNode {
    key: SkyKey,
    canonical_name: String,
    done: bool,
    keeps_edges: bool,
    /// The direct dependencies of a done node that keeps edges, in groups.
    direct_dep_groups: Vec<Vec<SkyKey>>,
    /// The reverse dependencies of a done node that keeps edges.
    reverse_deps: Vec<SkyKey>,
    /// `entry.getValue()` of a done node (`null` for a node that holds only an error).
    value: Option<SkyValue>,
}

/// One value type's `SkyValue.debugPrint`: the text it writes to the stream, newlines included.
type DebugPrintFn = Box<dyn Fn(&(dyn Any + Send + Sync)) -> String + Send + Sync>;

/// `SkyValue.debugPrint` by value type. Java dispatches on the value's class; the Rust values are
/// `Arc<dyn Any>`, so each crate that defines a value type whose Java `toString` (or
/// `debugPrint` override) is deterministic registers it here with [`register_to_string`] or
/// [`register_debug_print`]. A value type that is not registered fails loudly in
/// [`dump_values`]: either its Java text is not ported yet, or it holds an identity hash code
/// (`Object.toString`), which no port can reproduce.
static DEBUG_PRINTS: LazyLock<RwLock<HashMap<TypeId, DebugPrintFn>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

/// Registers `debug_print` as the `SkyValue.debugPrint` override of `T`: the whole text the
/// override writes, its newlines included.
pub fn register_debug_print<T: Any + Send + Sync>(debug_print: fn(&T) -> String) {
    DEBUG_PRINTS.write().insert(
        TypeId::of::<T>(),
        Box::new(move |v| debug_print(v.downcast_ref::<T>().expect("registered by TypeId"))),
    );
}

/// Registers `to_string` as the Java `toString()` of `T`, printed by the default
/// `SkyValue.debugPrint` (`out.println(this)`).
// Java: com/google/devtools/build/skyframe/SkyValue.java:27 SkyValue.debugPrint
pub fn register_to_string<T: Any + Send + Sync>(to_string: fn(&T) -> String) {
    DEBUG_PRINTS.write().insert(
        TypeId::of::<T>(),
        Box::new(move |v| {
            let mut out = to_string(v.downcast_ref::<T>().expect("registered by TypeId"));
            out.push('\n');
            out
        }),
    );
}

/// The value types of the graph's own nodes.
fn register_skyframe_values() {
    // Java: com/google/devtools/build/skyframe/ErrorTransienceValue.java:64 ErrorTransienceValue.toString
    register_to_string::<crate::evaluator::ErrorTransienceValue>(|_| {
        "ErrorTransienceValue".to_owned()
    });
    // A record: `EnvironmentVariableValue[value=...]`, `null` for an unset variable. The value of
    // CLIENT_ENVIRONMENT_VARIABLE and REPOSITORY_ENVIRONMENT_VARIABLE.
    // Java: com/google/devtools/build/lib/skyframe/EnvironmentVariableValue.java:28 EnvironmentVariableValue
    register_to_string::<crate::precomputed::EnvironmentVariableValue>(|v| {
        format!(
            "EnvironmentVariableValue[value={}]",
            v.value().unwrap_or("null")
        )
    });
    // `"<BuildVariable " + value + ">"`, with the wrapped value's own `toString`.
    // Java: com/google/devtools/build/lib/skyframe/PrecomputedValue.java:136 PrecomputedValue.toString
    register_to_string::<crate::precomputed::PrecomputedValue>(|v| {
        let inner: &(dyn Any + Send + Sync) = v.get().as_ref();
        let prints = PRECOMPUTED_TO_STRINGS.read();
        let Some(to_string) = prints.get(&inner.type_id()) else {
            blaze_util::unported!(
                "PrecomputedValue.toString",
                "the Java toString of a precomputed value of a type without a printer"
            )
        };
        format!("<BuildVariable {}>", to_string(inner))
    });
    // The value types several crates' variables share: `Boolean`, `String` (and `UUID`), `List`
    // and `ImmutableSet` of strings, `Map<String, String>` with null values, `ImmutableMap<String,
    // ImmutableSet<String>>`, `Optional<Path>` and `Instant`.
    register_precomputed_to_string::<bool>(|b| b.to_string());
    register_precomputed_to_string::<String>(|s| s.clone());
    register_precomputed_to_string::<Vec<String>>(|l| format!("[{}]", l.join(", ")));
    register_precomputed_to_string::<indexmap::IndexSet<String>>(|l| {
        format!("[{}]", l.iter().cloned().collect::<Vec<_>>().join(", "))
    });
    register_precomputed_to_string::<indexmap::IndexMap<String, Option<String>>>(|m| {
        let entries: Vec<String> = m
            .iter()
            .map(|(k, v)| format!("{k}={}", v.as_deref().unwrap_or("null")))
            .collect();
        format!("{{{}}}", entries.join(", "))
    });
    register_precomputed_to_string::<indexmap::IndexMap<String, indexmap::IndexSet<String>>>(|m| {
        let entries: Vec<String> = m
            .iter()
            .map(|(k, v)| format!("{k}=[{}]", v.iter().cloned().collect::<Vec<_>>().join(", ")))
            .collect();
        format!("{{{}}}", entries.join(", "))
    });
    register_precomputed_to_string::<Option<std::path::PathBuf>>(|p| match p {
        Some(p) => format!("Optional[{}]", p.display()),
        None => "Optional.empty".to_owned(),
    });
    register_precomputed_to_string::<std::time::SystemTime>(java_instant_to_string);
}

/// The wrapped value's `toString` for [`crate::precomputed::PrecomputedValue`], by its type.
type PrecomputedToStringFn = Box<dyn Fn(&(dyn Any + Send + Sync)) -> String + Send + Sync>;

static PRECOMPUTED_TO_STRINGS: LazyLock<RwLock<HashMap<TypeId, PrecomputedToStringFn>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

/// Registers `to_string` as the Java `toString()` of a value of type `T` injected as a
/// precomputed variable (printed inside `<BuildVariable ...>`). One Rust type stands for one Java
/// type wherever it is injected.
pub fn register_precomputed_to_string<T: Any + Send + Sync>(to_string: fn(&T) -> String) {
    PRECOMPUTED_TO_STRINGS.write().insert(
        TypeId::of::<T>(),
        Box::new(move |v| to_string(v.downcast_ref::<T>().expect("registered by TypeId"))),
    );
}

/// `Instant.toString()` (`DateTimeFormatter.ISO_INSTANT`): the date and time in UTC
/// (`LocalDateTime.toString`, seconds always printed), the nanoseconds as 0, 3, 6 or 9 digits, as
/// needed, and `Z`. A year beyond 9999 is printed with `+`; a year before 0 with `-`.
// Java (JDK): java/time/Instant.java Instant.toString
// Java (JDK): java/time/format/DateTimeFormatterBuilder.java InstantPrinterParser.format
fn java_instant_to_string(t: &std::time::SystemTime) -> String {
    // getEpochSecond / getNano: the seconds floor, the nanoseconds of the second (0 to 999,999,999).
    let (in_secs, in_nano): (i64, u32) = match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
        Err(e) => {
            let d = e.duration();
            if d.subsec_nanos() == 0 {
                (-(d.as_secs() as i64), 0)
            } else {
                (-(d.as_secs() as i64) - 1, 1_000_000_000 - d.subsec_nanos())
            }
        }
    };
    const SECONDS_PER_10000_YEARS: i64 = 146_097 * 25 * 86_400;
    const SECONDS_0000_TO_1970: i64 = ((146_097 * 5) - (30 * 365 + 7)) * 86_400;
    let mut buf = String::new();
    if in_secs >= -SECONDS_0000_TO_1970 {
        // current era
        let zero_secs = in_secs - SECONDS_PER_10000_YEARS + SECONDS_0000_TO_1970;
        let hi = zero_secs.div_euclid(SECONDS_PER_10000_YEARS) + 1;
        let lo = zero_secs.rem_euclid(SECONDS_PER_10000_YEARS);
        let (ldt, second, _) = local_date_time_to_string(lo - SECONDS_0000_TO_1970);
        if hi > 0 {
            buf.push('+');
            buf.push_str(&hi.to_string());
        }
        buf.push_str(&ldt);
        if second == 0 {
            buf.push_str(":00");
        }
    } else {
        // before current era
        let zero_secs = in_secs + SECONDS_0000_TO_1970;
        let hi = zero_secs / SECONDS_PER_10000_YEARS;
        let lo = zero_secs % SECONDS_PER_10000_YEARS;
        let (ldt, second, year) = local_date_time_to_string(lo - SECONDS_0000_TO_1970);
        let pos = buf.len();
        buf.push_str(&ldt);
        if second == 0 {
            buf.push_str(":00");
        }
        if hi < 0 {
            if year == -10_000 {
                buf.replace_range(pos..pos + 2, &(hi - 1).to_string());
            } else if lo == 0 {
                buf.insert_str(pos, &hi.to_string());
            } else {
                buf.insert_str(pos + 1, &hi.abs().to_string());
            }
        }
    }
    // fractionalDigits -2 (ISO_INSTANT): as many digits as needed, in groups of three.
    if in_nano > 0 {
        buf.push('.');
        if in_nano % 1_000_000 == 0 {
            buf.push_str(&format!("{:03}", in_nano / 1_000_000));
        } else if in_nano % 1_000 == 0 {
            buf.push_str(&format!("{:06}", in_nano / 1_000));
        } else {
            buf.push_str(&format!("{in_nano:09}"));
        }
    }
    buf.push('Z');
    buf
}

/// `LocalDateTime.ofEpochSecond(epochSecond, 0, ZoneOffset.UTC).toString()`, with the second and
/// the year (which `InstantPrinterParser.format` reads). `LocalTime.toString` omits the seconds
/// when they and the nanoseconds are zero.
// Java (JDK): java/time/LocalDateTime.java LocalDateTime.ofEpochSecond
// Java (JDK): java/time/LocalDate.java LocalDate.toString
// Java (JDK): java/time/LocalTime.java LocalTime.toString
fn local_date_time_to_string(epoch_second: i64) -> (String, i64, i64) {
    let days = epoch_second.div_euclid(86_400);
    let sod = epoch_second.rem_euclid(86_400);
    // Days to the proleptic Gregorian date (Howard Hinnant's civil_from_days, as
    // LocalDate.ofEpochDay).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    let mut buf = String::new();
    if year.abs() < 1000 {
        if year < 0 {
            // buf.append(yearValue - 10000).deleteCharAt(1)
            let s = (year - 10_000).to_string();
            buf.push('-');
            buf.push_str(&s[2..]);
        } else {
            // buf.append(yearValue + 10000).deleteCharAt(0)
            buf.push_str(&(year + 10_000).to_string()[1..]);
        }
    } else {
        if year > 9999 {
            buf.push('+');
        }
        buf.push_str(&year.to_string());
    }
    let (hour, minute, second) = (sod / 3600, (sod / 60) % 60, sod % 60);
    buf.push_str(&format!("-{month:02}-{day:02}T{hour:02}:{minute:02}"));
    if second > 0 {
        buf.push_str(&format!(":{second:02}"));
    }
    (buf, second, year)
}

/// `SkyKey.getCanonicalName()`: `functionName() + ":" + argument()`.
///
/// PORT: a key's `Debug` is Java's `toString()`. For an `AbstractSkyKey` that is already
/// `functionName + ":" + arg`; a key that is its own argument (`argument()` is `this`:
/// `GlobsValue.Key`, `TargetPatternKey`, ...) prints only itself, and gets the function name
/// prepended.
pub fn canonical_name(key: &SkyKey) -> String {
    let debug = format!("{key:?}");
    let prefix = format!("{}:", key.function_name().0);
    if debug.starts_with(&prefix) {
        debug
    } else {
        format!("{prefix}{debug}")
    }
}

/// `getInMemoryGraph().getAllNodeEntries()`, sorted by canonical name (see the module
/// documentation).
fn all_node_entries(evaluator: &Evaluator) -> Vec<DumpNode> {
    let mut nodes: Vec<DumpNode> = evaluator
        .graph
        .get_all_node_entries()
        .into_iter()
        .map(|(key, node)| {
            let mut state = node.lock();
            let entry = &mut state.entry;
            let done = entry.is_done();
            let keeps_edges = entry.keeps_edges();
            let (direct_dep_groups, reverse_deps) = if done && keeps_edges {
                (
                    entry.get_compressed_direct_deps_for_done_entry().groups(),
                    entry.get_reverse_deps_for_done_entry(),
                )
            } else {
                (Vec::new(), Vec::new())
            };
            let value = if done { entry.get_value() } else { None };
            DumpNode {
                value,
                canonical_name: canonical_name(&key),
                key,
                done,
                keeps_edges,
                direct_dep_groups,
                reverse_deps,
            }
        })
        .collect();
    nodes.sort_by(|a, b| a.canonical_name.cmp(&b.canonical_name));
    nodes
}

// Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:293 AbstractInMemoryMemoizingEvaluator.dumpSummary
pub fn dump_summary(evaluator: &Evaluator) -> String {
    let mut nodes: i64 = 0;
    let mut edges: i64 = 0;
    for entry in all_node_entries(evaluator) {
        nodes += 1;
        if entry.done && entry.keeps_edges {
            edges += entry
                .direct_dep_groups
                .iter()
                .map(|g| g.len() as i64)
                .sum::<i64>();
        }
    }
    let mut out = String::new();
    writeln!(out, "Node count: {nodes}").unwrap();
    writeln!(out, "Edge count: {edges}").unwrap();
    out
}

// Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:307 AbstractInMemoryMemoizingEvaluator.dumpCount
pub fn dump_count(evaluator: &Evaluator) -> String {
    let mut counter: BTreeMap<String, i64> = BTreeMap::new();
    for entry in all_node_entries(evaluator) {
        *counter
            .entry(entry.key.function_name().0.to_owned())
            .or_insert(0) += 1;
    }
    // Multisets.copyHighestCountFirst: by count, highest first (ties by name, see the module
    // documentation).
    let mut entries: Vec<(String, i64)> = counter.into_iter().collect();
    entries.sort_by(|a, b| b.1.cmp(&a.1));
    let mut out = String::new();
    for (element, count) in entries {
        // \t is spreadsheet-friendly.
        writeln!(out, "{element}\t{count}").unwrap();
    }
    out
}

/// `processGraphForDumpCommand`: the done entries whose canonical name passes `filter`.
// Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:317 AbstractInMemoryMemoizingEvaluator.processGraphForDumpCommand
fn process_graph_for_dump_command(
    evaluator: &Evaluator,
    filter: &dyn Fn(&str) -> bool,
) -> Vec<DumpNode> {
    // PORT: Java checks Thread.interrupted() per entry and prints "aborting"; the dump here runs
    // over a snapshot of the graph.
    all_node_entries(evaluator)
        .into_iter()
        .filter(|entry| filter(&entry.canonical_name) && entry.done)
        .collect()
}

/// `dumpValues`: each done node's canonical name, its value's `debugPrint`, and an empty line.
///
/// PORT: a value type without a registered `debugPrint` (see [`register_to_string`]) fails
/// loudly, naming every such type among the selected nodes; Java prints them with their own
/// `toString`, which for the types not registered is either not ported yet or
/// `Object.toString` (class name and identity hash code).
// Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:336 AbstractInMemoryMemoizingEvaluator.dumpValues
pub fn dump_values(evaluator: &Evaluator, filter: &dyn Fn(&str) -> bool) -> String {
    static SKYFRAME_VALUES: Once = Once::new();
    SKYFRAME_VALUES.call_once(register_skyframe_values);
    let entries = process_graph_for_dump_command(evaluator, filter);
    let prints = DEBUG_PRINTS.read();
    let mut missing: BTreeMap<String, (String, usize)> = BTreeMap::new();
    for entry in &entries {
        if let Some(value) = &entry.value {
            let value: &(dyn Any + Send + Sync) = value.as_ref();
            if !prints.contains_key(&value.type_id()) {
                let function = entry.key.function_name().0.to_owned();
                missing
                    .entry(function)
                    .or_insert_with(|| (entry.canonical_name.clone(), 0))
                    .1 += 1;
            }
        }
    }
    if !missing.is_empty() {
        let list: Vec<String> = missing
            .iter()
            .map(|(function, (first, n))| format!("{function} ({n} nodes, first {first})"))
            .collect();
        blaze_util::unported!(
            "SkyValue.debugPrint",
            "the Java toString of the values of {}",
            list.join(", ")
        );
    }
    let mut out = String::new();
    for entry in &entries {
        out.push_str(&entry.canonical_name);
        out.push('\n');
        // Java: entry.getValue().debugPrint(out); a node holding only an error has a null value.
        let Some(value) = &entry.value else {
            panic!(
                "java.lang.NullPointerException: the value of {} (an error) in dumpValues",
                entry.canonical_name
            );
        };
        let value: &(dyn Any + Send + Sync) = value.as_ref();
        out.push_str(&prints[&value.type_id()](value));
        out.push('\n');
    }
    out
}

// Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:349 AbstractInMemoryMemoizingEvaluator.dumpDeps
pub fn dump_deps(evaluator: &Evaluator, filter: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::new();
    for entry in process_graph_for_dump_command(evaluator, filter) {
        out.push_str(&entry.canonical_name);
        out.push('\n');
        if entry.keeps_edges {
            for (i, group) in entry.direct_dep_groups.iter().enumerate() {
                writeln!(out, "  Group {}:", i + 1).unwrap();
                for dep in group {
                    out.push_str("    ");
                    out.push_str(&canonical_name(dep));
                    out.push('\n');
                    out.push('\n'); // newline for readability
                }
            }
        } else {
            out.push_str("  (direct deps not stored)\n");
        }
        out.push('\n');
    }
    out
}

// Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:375 AbstractInMemoryMemoizingEvaluator.dumpFunctionGraph
pub fn dump_function_graph(evaluator: &Evaluator, filter: &dyn Fn(&str) -> bool) -> String {
    let mut seen: HashSet<(SkyFunctionName, SkyFunctionName)> = HashSet::new();
    let mut out = String::from("digraph {\n");
    for entry in process_graph_for_dump_command(evaluator, filter) {
        if entry.keeps_edges {
            let source = entry.key.function_name();
            // entry.getDirectDeps(): the groups flattened.
            for dep in entry.direct_dep_groups.iter().flatten() {
                let dest = dep.function_name();
                if !seen.insert((source, dest)) {
                    continue;
                }
                writeln!(out, "  \"{}\" -> \"{}\"", source.0, dest.0).unwrap();
            }
        }
    }
    out.push_str("}\n");
    out
}

// Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:398 AbstractInMemoryMemoizingEvaluator.dumpRdeps
pub fn dump_rdeps(evaluator: &Evaluator, filter: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::new();
    for entry in process_graph_for_dump_command(evaluator, filter) {
        out.push_str(&entry.canonical_name);
        out.push('\n');
        if entry.keeps_edges {
            // PORT: Java's order of the reverse deps is the entry's (insertion order of the
            // parents that registered); they are sorted by canonical name here.
            let mut rdeps: Vec<String> = entry.reverse_deps.iter().map(canonical_name).collect();
            rdeps.sort();
            for rdep in rdeps {
                out.push_str("    ");
                out.push_str(&rdep);
                out.push('\n');
                out.push('\n');
            }
        } else {
            out.push_str("  (rdeps not stored)\n");
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EvaluationContext, EvaluatorBuilder, FunctionHermeticity, Key};

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct Printed(u32);
    struct PrintedValue(u32);
    impl Key for Printed {
        type Value = PrintedValue;
        const FUNCTION: SkyFunctionName = SkyFunctionName("PRINTED");
        const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    }

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct Unprinted(u32);
    struct UnprintedValue;
    impl Key for Unprinted {
        type Value = UnprintedValue;
        const FUNCTION: SkyFunctionName = SkyFunctionName("UNPRINTED");
        const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    }

    fn evaluator() -> Evaluator {
        register_to_string::<PrintedValue>(|v| format!("printed {}", v.0));
        let ev = EvaluatorBuilder::new()
            .typed_function::<Printed, _>(|k: &Printed, _env| Ok(Some(PrintedValue(k.0 * 10))))
            .typed_function::<Unprinted, _>(|_: &Unprinted, _env| Ok(Some(UnprintedValue)))
            .build();
        ev.evaluate(
            &[
                SkyKey::new(Printed(2)),
                SkyKey::new(Printed(1)),
                SkyKey::new(Unprinted(1)),
            ],
            &EvaluationContext {
                parallelism: 2,
                thread_stack_size: 16 << 20,
                ..EvaluationContext::default()
            },
        )
        .expect("not interrupted");
        ev
    }

    #[test]
    fn dump_values_prints_name_value_and_empty_line() {
        let ev = evaluator();
        assert_eq!(
            dump_values(&ev, &|name| name.starts_with("PRINTED:")),
            "PRINTED:Printed(1)\nprinted 10\n\nPRINTED:Printed(2)\nprinted 20\n\n"
        );
        assert_eq!(
            dump_values(&ev, &|name| name.starts_with("NONE:")),
            "",
            "no node selected"
        );
    }

    // Expectation: the oracle's `last_registry_invalidation` (`2026-11-27T08:25:00.995Z`) and
    // `Instant.toString`'s digit groups.
    #[test]
    fn instants_print_as_java_iso_instant() {
        let t = |s: u64, n: u32| std::time::UNIX_EPOCH + std::time::Duration::new(s, n);
        assert_eq!(
            java_instant_to_string(&t(1_795_768_300, 995_000_000)),
            "2026-11-27T08:31:40.995Z"
        );
        assert_eq!(java_instant_to_string(&t(0, 0)), "1970-01-01T00:00:00Z");
        assert_eq!(
            java_instant_to_string(&t(0, 1_000)),
            "1970-01-01T00:00:00.000001Z"
        );
        assert_eq!(
            java_instant_to_string(&t(0, 1)),
            "1970-01-01T00:00:00.000000001Z"
        );
        // Before 1970, before year 0, after 9999: `Instant.toString` of the JDK
        // (`Instant.MAX`/`MIN` are its documented `+1000000000-12-31T23:59:59.999999999Z` and
        // `-1000000000-01-01T00:00:00Z`).
        let before = |s: u64, n: u32| std::time::UNIX_EPOCH - std::time::Duration::new(s, n);
        assert_eq!(
            java_instant_to_string(&before(1, 0)),
            "1969-12-31T23:59:59Z"
        );
        assert_eq!(
            java_instant_to_string(&before(0, 500_000_000)),
            "1969-12-31T23:59:59.500Z"
        );
        assert_eq!(
            java_instant_to_string(&before(62_167_219_200, 0)),
            "0000-01-01T00:00:00Z"
        );
        assert_eq!(
            java_instant_to_string(&before(62_198_755_200, 0)),
            "-0001-01-01T00:00:00Z"
        );
        assert_eq!(
            java_instant_to_string(&t(253_402_300_800, 0)),
            "+10000-01-01T00:00:00Z"
        );
        assert_eq!(
            java_instant_to_string(&t(31_556_889_864_403_199, 999_999_999)),
            "+1000000000-12-31T23:59:59.999999999Z"
        );
        assert_eq!(
            java_instant_to_string(&before(31_557_014_167_219_200, 0)),
            "-1000000000-01-01T00:00:00Z"
        );
    }

    #[test]
    #[should_panic(expected = "SkyValue.debugPrint")]
    fn dump_values_of_an_unregistered_type_fails_loudly() {
        let ev = evaluator();
        dump_values(&ev, &|_| true);
    }
}
