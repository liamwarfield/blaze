//! Port of `lib/actions/AggregatedSpawnMetrics.java`.
//!
//! PORT: the class belongs to `lib/actions`; it lives next to its only user (the critical path,
//! `metrics::criticalpath`) because `SpawnMetrics` is `blaze_exec`'s and this crate already sees
//! it.

use blaze_exec::actions::spawn_metrics::{ExecKind, SpawnMetrics};
use indexmap::IndexMap;

/// All the `ExecKind` values in declaration order (Java `ExecKind.values()`).
const EXEC_KINDS: [ExecKind; 4] = [
    ExecKind::Remote,
    ExecKind::Local,
    ExecKind::Worker,
    ExecKind::Other,
];

/// Metrics aggregated per execution kind.
// Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:29 AggregatedSpawnMetrics
#[derive(Clone, Debug, PartialEq, Default)]
pub struct AggregatedSpawnMetrics {
    metrics_map: IndexMap<ExecKind, SpawnMetrics>,
}

impl AggregatedSpawnMetrics {
    /// `AggregatedSpawnMetrics.EMPTY`.
    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:33 AggregatedSpawnMetrics.EMPTY
    pub fn empty() -> AggregatedSpawnMetrics {
        AggregatedSpawnMetrics::default()
    }

    /// Returns all present `SpawnMetrics`.
    ///
    /// There will be at most one `SpawnMetrics` object per `ExecKind`.
    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:65 AggregatedSpawnMetrics.getAllMetrics
    pub fn get_all_metrics(&self) -> impl Iterator<Item = &SpawnMetrics> {
        self.metrics_map.values()
    }

    /// Returns `SpawnMetrics` for the provided execution kind.
    ///
    /// This will never return `null`, but the `SpawnMetrics` can be empty.
    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:74 AggregatedSpawnMetrics.getMetrics
    pub fn get_metrics(&self, kind: ExecKind) -> SpawnMetrics {
        match self.metrics_map.get(&kind) {
            Some(metrics) => metrics.clone(),
            // EmptyMetrics.INSTANCE.get(kind)
            None => SpawnMetrics::for_exec(kind),
        }
    }

    /// Returns `SpawnMetrics` for the remote execution.
    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:87 AggregatedSpawnMetrics.getRemoteMetrics
    pub fn get_remote_metrics(&self) -> SpawnMetrics {
        self.get_metrics(ExecKind::Remote)
    }

    /// Returns a new `AggregatedSpawnMetrics` that incorporates the provided metrics by summing
    /// the duration ones and taking the maximum for the non-duration ones.
    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:95 AggregatedSpawnMetrics.sumDurationsMaxOther
    pub fn sum_durations_max_other(&self, other: &SpawnMetrics) -> AggregatedSpawnMetrics {
        let existing = self.get_metrics(other.exec_kind());
        let mut builder = SpawnMetrics::for_exec(other.exec_kind());
        add_durations(&mut builder, &existing);
        add_durations(&mut builder, other);
        max_non_durations(&mut builder, &existing);
        max_non_durations(&mut builder, other);

        // ImmutableMap.builder().putAll(metricsMap).put(kind, ...).buildKeepingLast(): the key
        // keeps its first position, with the last value.
        let mut metrics_map = self.metrics_map.clone();
        metrics_map.insert(other.exec_kind(), builder);
        AggregatedSpawnMetrics { metrics_map }
    }

    /// Returns the total duration across all execution kinds.
    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:117 AggregatedSpawnMetrics.getTotalDuration
    pub fn get_total_duration(&self, extract: impl Fn(&SpawnMetrics) -> i32) -> i32 {
        let mut result: i32 = 0;
        for metric in self.metrics_map.values() {
            result = result.wrapping_add(extract(metric));
        }
        result
    }

    /// Returns the maximum value of a non-duration metric across all execution kinds.
    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:131 AggregatedSpawnMetrics.getMaxNonDuration
    pub fn get_max_non_duration(
        &self,
        initial_value: i64,
        extract: impl Fn(&SpawnMetrics) -> i64,
    ) -> i64 {
        let mut result = initial_value;
        for metric in self.metrics_map.values() {
            result = result.max(extract(metric));
        }
        result
    }

    /// `toString(Duration total, boolean summary)`; `total_millis` is `total.toMillis()`.
    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:139 AggregatedSpawnMetrics.toString
    pub fn to_string_with_total(&self, total_millis: i64, summary: bool) -> String {
        // For now keep compatibility with the old output and only report the remote execution.
        // TODO(michalt): Change this once the local and worker executions populate more metrics.
        format!(
            "{} {}",
            ExecKind::Remote,
            self.get_remote_metrics()
                .to_string_with_total(total_millis as i32, summary)
        )
    }
}

/// Builder for `AggregatedSpawnMetrics`.
// Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:146 AggregatedSpawnMetrics.Builder
#[derive(Default)]
pub struct AggregatedSpawnMetricsBuilder {
    /// PORT: Java's `EnumMap`; `build` emits the kinds in declaration order.
    builder_map: IndexMap<ExecKind, SpawnMetrics>,
}

impl AggregatedSpawnMetricsBuilder {
    pub fn new() -> AggregatedSpawnMetricsBuilder {
        AggregatedSpawnMetricsBuilder::default()
    }

    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:153 Builder.build
    pub fn build(&self) -> AggregatedSpawnMetrics {
        let mut metrics_map = IndexMap::new();
        for kind in EXEC_KINDS {
            if let Some(builder) = self.builder_map.get(&kind) {
                metrics_map.insert(kind, builder.clone());
            }
        }
        AggregatedSpawnMetrics { metrics_map }
    }

    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:161 Builder.addDurations
    pub fn add_durations(&mut self, metrics: &SpawnMetrics) -> &mut Self {
        add_durations(self.get_builder(metrics.exec_kind()), metrics);
        self
    }

    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:167 Builder.addDurations
    pub fn add_durations_aggregated(&mut self, aggregated: &AggregatedSpawnMetrics) -> &mut Self {
        for metrics in aggregated.get_all_metrics() {
            self.add_durations(metrics);
        }
        self
    }

    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:173 Builder.addNonDurations
    pub fn add_non_durations(&mut self, metrics: &SpawnMetrics) -> &mut Self {
        add_non_durations(self.get_builder(metrics.exec_kind()), metrics);
        self
    }

    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:179 Builder.addNonDurations
    pub fn add_non_durations_aggregated(
        &mut self,
        aggregated: &AggregatedSpawnMetrics,
    ) -> &mut Self {
        for metrics in aggregated.get_all_metrics() {
            self.add_non_durations(metrics);
        }
        self
    }

    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:185 Builder.maxNonDurations
    pub fn max_non_durations(&mut self, metrics: &SpawnMetrics) -> &mut Self {
        max_non_durations(self.get_builder(metrics.exec_kind()), metrics);
        self
    }

    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:191 Builder.maxNonDurations
    pub fn max_non_durations_aggregated(
        &mut self,
        aggregated: &AggregatedSpawnMetrics,
    ) -> &mut Self {
        for metrics in aggregated.get_all_metrics() {
            self.max_non_durations(metrics);
        }
        self
    }

    // Java: com/google/devtools/build/lib/actions/AggregatedSpawnMetrics.java:197 Builder.getBuilder
    fn get_builder(&mut self, kind: ExecKind) -> &mut SpawnMetrics {
        self.builder_map
            .entry(kind)
            .or_insert_with(|| SpawnMetrics::for_exec(kind))
    }
}

/// `SpawnMetrics.Builder.addDurations`.
// Java: com/google/devtools/build/lib/actions/SpawnMetrics.java:581 SpawnMetrics.Builder.addDurations
fn add_durations(builder: &mut SpawnMetrics, metric: &SpawnMetrics) {
    builder.total_time_in_ms = builder
        .total_time_in_ms
        .wrapping_add(metric.total_time_in_ms);
    builder.parse_time_in_ms = builder
        .parse_time_in_ms
        .wrapping_add(metric.parse_time_in_ms);
    builder.network_time_in_ms = builder
        .network_time_in_ms
        .wrapping_add(metric.network_time_in_ms);
    builder.fetch_time_in_ms = builder
        .fetch_time_in_ms
        .wrapping_add(metric.fetch_time_in_ms);
    builder.queue_time_in_ms = builder
        .queue_time_in_ms
        .wrapping_add(metric.queue_time_in_ms);
    builder.upload_time_in_ms = builder
        .upload_time_in_ms
        .wrapping_add(metric.upload_time_in_ms);
    builder.setup_time_in_ms = builder
        .setup_time_in_ms
        .wrapping_add(metric.setup_time_in_ms);
    builder.execution_wall_time_in_ms = builder
        .execution_wall_time_in_ms
        .wrapping_add(metric.execution_wall_time_in_ms);
    for (code, time) in &metric.retry_time_in_ms {
        // Builder.addRetryTimeInMs: merge with Integer::sum.
        let entry = builder.retry_time_in_ms.entry(*code).or_insert(0);
        *entry = entry.wrapping_add(*time);
    }
    builder.process_outputs_time_in_ms = builder
        .process_outputs_time_in_ms
        .wrapping_add(metric.process_outputs_time_in_ms);
}

/// `SpawnMetrics.Builder.addNonDurations`.
// Java: com/google/devtools/build/lib/actions/SpawnMetrics.java:598 SpawnMetrics.Builder.addNonDurations
fn add_non_durations(builder: &mut SpawnMetrics, metric: &SpawnMetrics) {
    builder.input_files = builder.input_files.wrapping_add(metric.input_files);
    builder.input_bytes = builder.input_bytes.wrapping_add(metric.input_bytes);
    builder.memory_estimate_bytes = builder
        .memory_estimate_bytes
        .wrapping_add(metric.memory_estimate_bytes);
    builder.measured_memory_peak_bytes = builder
        .measured_memory_peak_bytes
        .wrapping_add(metric.measured_memory_peak_bytes);
    // The limit getters read the limit fields: `Builder.build()` (SpawnMetrics.java:363) makes a
    // FullSpawnMetrics, whose getters return the limits (FullSpawnMetrics.java:40-70), whenever
    // one limit is set, and SpawnMetrics' own getters (SpawnMetrics.java:286-311) return 0 only
    // when every limit is 0.
    builder.input_files_limit = builder
        .input_files_limit
        .wrapping_add(metric.input_files_limit);
    builder.input_bytes_limit = builder
        .input_bytes_limit
        .wrapping_add(metric.input_bytes_limit);
    builder.output_files_limit = builder
        .output_files_limit
        .wrapping_add(metric.output_files_limit);
    builder.output_bytes_limit = builder
        .output_bytes_limit
        .wrapping_add(metric.output_bytes_limit);
    builder.memory_bytes_limit = builder
        .memory_bytes_limit
        .wrapping_add(metric.memory_bytes_limit);
    builder.time_limit_in_ms = builder
        .time_limit_in_ms
        .wrapping_add(metric.time_limit_in_ms);
}

/// `SpawnMetrics.Builder.maxNonDurations`.
// Java: com/google/devtools/build/lib/actions/SpawnMetrics.java:613 SpawnMetrics.Builder.maxNonDurations
fn max_non_durations(builder: &mut SpawnMetrics, metric: &SpawnMetrics) {
    builder.input_files = builder.input_files.max(metric.input_files);
    builder.input_bytes = builder.input_bytes.max(metric.input_bytes);
    builder.memory_estimate_bytes = builder
        .memory_estimate_bytes
        .max(metric.memory_estimate_bytes);
    builder.measured_memory_peak_bytes = builder
        .measured_memory_peak_bytes
        .max(metric.measured_memory_peak_bytes);
    // The limit getters read the limit fields (see add_non_durations).
    builder.input_files_limit = builder.input_files_limit.max(metric.input_files_limit);
    builder.input_bytes_limit = builder.input_bytes_limit.max(metric.input_bytes_limit);
    builder.output_files_limit = builder.output_files_limit.max(metric.output_files_limit);
    builder.output_bytes_limit = builder.output_bytes_limit.max(metric.output_bytes_limit);
    builder.memory_bytes_limit = builder.memory_bytes_limit.max(metric.memory_bytes_limit);
    builder.time_limit_in_ms = builder.time_limit_in_ms.max(metric.time_limit_in_ms);
}

#[cfg(test)]
mod tests {
    // Port of the JUnit class AggregatedSpawnMetricsTest. `SpawnMetrics.Builder.forRemoteExec()`
    // and its setters are struct-update syntax on `SpawnMetrics::for_exec(ExecKind::Remote)`.
    use super::*;

    // Java: src/test/java/com/google/devtools/build/lib/actions/AggregatedSpawnMetricsTest.java:28 AggregatedSpawnMetricsTest.sumDurationMetricsMaxOther
    #[test]
    fn sum_duration_metrics_max_other() {
        let metrics1 = SpawnMetrics {
            total_time_in_ms: 1000,
            execution_wall_time_in_ms: 2 * 1000,
            input_bytes: 10,
            input_files: 20,
            memory_estimate_bytes: 30,
            ..SpawnMetrics::for_exec(ExecKind::Remote)
        };
        let metrics2 = SpawnMetrics {
            total_time_in_ms: 10 * 1000,
            execution_wall_time_in_ms: 20 * 1000,
            input_bytes: 100,
            input_files: 200,
            memory_estimate_bytes: 300,
            ..SpawnMetrics::for_exec(ExecKind::Remote)
        };

        let mut aggregated = AggregatedSpawnMetrics::empty();
        aggregated = aggregated.sum_durations_max_other(&metrics1);
        aggregated = aggregated.sum_durations_max_other(&metrics2);

        assert_eq!(aggregated.get_remote_metrics().total_time_in_ms, 11 * 1000);
        assert_eq!(
            aggregated.get_remote_metrics().execution_wall_time_in_ms,
            22 * 1000
        );
        assert_eq!(aggregated.get_remote_metrics().input_bytes, 100);
        assert_eq!(aggregated.get_remote_metrics().input_files, 200);
        assert_eq!(aggregated.get_remote_metrics().memory_estimate_bytes, 300);
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/AggregatedSpawnMetricsTest.java:58 AggregatedSpawnMetricsTest.aggregatingMetrics_preservesExecKind
    #[test]
    fn aggregating_metrics_preserves_exec_kind() {
        let metrics1 = SpawnMetrics {
            total_time_in_ms: 1000,
            ..SpawnMetrics::for_exec(ExecKind::Local)
        };
        let metrics2 = SpawnMetrics {
            total_time_in_ms: 2 * 1000,
            ..SpawnMetrics::for_exec(ExecKind::Remote)
        };
        let metrics3 = SpawnMetrics {
            total_time_in_ms: 3 * 1000,
            ..SpawnMetrics::for_exec(ExecKind::Worker)
        };

        let mut aggregated = AggregatedSpawnMetrics::empty();
        aggregated = aggregated.sum_durations_max_other(&metrics1);
        aggregated = aggregated.sum_durations_max_other(&metrics2);
        aggregated = aggregated.sum_durations_max_other(&metrics3);

        assert_eq!(
            aggregated.get_metrics(ExecKind::Local).total_time_in_ms,
            1000
        );
        assert_eq!(
            aggregated.get_metrics(ExecKind::Remote).total_time_in_ms,
            2 * 1000
        );
        assert_eq!(
            aggregated.get_metrics(ExecKind::Worker).total_time_in_ms,
            3 * 1000
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/AggregatedSpawnMetricsTest.java:77 AggregatedSpawnMetricsTest.toString_printsOnlyRemote
    #[test]
    fn to_string_prints_only_remote() {
        let metrics1 = SpawnMetrics {
            total_time_in_ms: 1000,
            execution_wall_time_in_ms: 1000,
            ..SpawnMetrics::for_exec(ExecKind::Local)
        };
        let metrics2 = SpawnMetrics {
            total_time_in_ms: 2 * 1000,
            network_time_in_ms: 1000,
            execution_wall_time_in_ms: 1000,
            ..SpawnMetrics::for_exec(ExecKind::Remote)
        };
        let metrics3 = SpawnMetrics {
            total_time_in_ms: 3 * 1000,
            queue_time_in_ms: 1000,
            execution_wall_time_in_ms: 2 * 1000,
            ..SpawnMetrics::for_exec(ExecKind::Worker)
        };

        let aggregated = AggregatedSpawnMetricsBuilder::new()
            .add_durations(&metrics1)
            .add_non_durations(&metrics1)
            .add_durations(&metrics2)
            .add_non_durations(&metrics2)
            .add_durations(&metrics3)
            .add_non_durations(&metrics3)
            .build();

        // `toString(Duration.ofSeconds(6), true)`
        assert_eq!(
            aggregated.to_string_with_total(6 * 1000, true),
            "Remote (33.33% of the time): \
             [queue: 0.00%, network: 16.67%, setup: 0.00%, process: 16.67%]"
        );
    }
}

#[cfg(test)]
mod spawn_metrics_test {
    // Port of the JUnit class SpawnMetricsTest. The class tests `SpawnMetrics.Builder`'s
    // addDurations, addNonDurations and maxNonDurations, whose ports are this file's private
    // functions; `Builder.forRemoteExec()` and its setters are struct-update syntax on
    // `SpawnMetrics::for_exec(ExecKind::Remote)`, as in `tests` above, and the getters are the
    // fields (FullSpawnMetrics, since every metric here sets its limits).
    use super::*;

    // Java: src/test/java/com/google/devtools/build/lib/actions/SpawnMetricsTest.java:27 SpawnMetricsTest.builder_addDurationsNonDurations
    #[test]
    fn builder_add_durations_non_durations() {
        let metrics1 = SpawnMetrics {
            total_time_in_ms: 1000,
            execution_wall_time_in_ms: 2 * 1000,
            input_bytes: 10,
            input_files: 20,
            memory_estimate_bytes: 30,
            measured_memory_peak_bytes: 35,
            input_bytes_limit: 20,
            input_files_limit: 40,
            output_bytes_limit: 50,
            output_files_limit: 60,
            memory_bytes_limit: 70,
            time_limit_in_ms: 80 * 1000,
            ..SpawnMetrics::for_exec(ExecKind::Remote)
        };
        let metrics2 = SpawnMetrics {
            total_time_in_ms: 10 * 1000,
            execution_wall_time_in_ms: 20 * 1000,
            input_bytes: 100,
            input_files: 200,
            memory_estimate_bytes: 300,
            measured_memory_peak_bytes: 300,
            input_bytes_limit: 200,
            input_files_limit: 400,
            output_bytes_limit: 500,
            output_files_limit: 600,
            memory_bytes_limit: 700,
            time_limit_in_ms: 800 * 1000,
            ..SpawnMetrics::for_exec(ExecKind::Remote)
        };

        let mut result = SpawnMetrics::for_exec(ExecKind::Remote);
        add_durations(&mut result, &metrics1);
        add_durations(&mut result, &metrics2);
        add_non_durations(&mut result, &metrics1);
        add_non_durations(&mut result, &metrics2);

        assert_eq!(result.total_time_in_ms, 11 * 1000);
        assert_eq!(result.execution_wall_time_in_ms, 22 * 1000);
        assert_eq!(result.input_bytes, 110);
        assert_eq!(result.input_files, 220);
        assert_eq!(result.memory_estimate_bytes, 330);
        assert_eq!(result.measured_memory_peak_bytes, 335);
        assert_eq!(result.input_bytes_limit, 220);
        assert_eq!(result.input_files_limit, 440);
        assert_eq!(result.output_bytes_limit, 550);
        assert_eq!(result.output_files_limit, 660);
        assert_eq!(result.memory_bytes_limit, 770);
        assert_eq!(result.time_limit_in_ms, 880 * 1000);
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/SpawnMetricsTest.java:82 SpawnMetricsTest.builder_addDurationsMaxNonDurations
    #[test]
    fn builder_add_durations_max_non_durations() {
        let metrics1 = SpawnMetrics {
            total_time_in_ms: 1000,
            execution_wall_time_in_ms: 2 * 1000,
            input_bytes: 10,
            input_files: 20,
            memory_estimate_bytes: 30,
            measured_memory_peak_bytes: 35,
            input_bytes_limit: 20,
            input_files_limit: 40,
            output_bytes_limit: 50,
            output_files_limit: 60,
            memory_bytes_limit: 70,
            time_limit_in_ms: 80 * 1000,
            ..SpawnMetrics::for_exec(ExecKind::Remote)
        };
        let metrics2 = SpawnMetrics {
            total_time_in_ms: 10 * 1000,
            execution_wall_time_in_ms: 20 * 1000,
            input_bytes: 100,
            input_files: 200,
            memory_estimate_bytes: 300,
            measured_memory_peak_bytes: 300,
            input_bytes_limit: 200,
            input_files_limit: 400,
            output_bytes_limit: 500,
            output_files_limit: 600,
            memory_bytes_limit: 700,
            time_limit_in_ms: 800 * 1000,
            ..SpawnMetrics::for_exec(ExecKind::Remote)
        };

        let mut result = SpawnMetrics::for_exec(ExecKind::Remote);
        add_durations(&mut result, &metrics1);
        add_durations(&mut result, &metrics2);
        max_non_durations(&mut result, &metrics1);
        max_non_durations(&mut result, &metrics2);

        assert_eq!(result.total_time_in_ms, 11 * 1000);
        assert_eq!(result.execution_wall_time_in_ms, 22 * 1000);
        assert_eq!(result.input_bytes, 100);
        assert_eq!(result.input_files, 200);
        assert_eq!(result.memory_estimate_bytes, 300);
        assert_eq!(result.measured_memory_peak_bytes, 300);
        assert_eq!(result.input_bytes_limit, 200);
        assert_eq!(result.input_files_limit, 400);
        assert_eq!(result.output_bytes_limit, 500);
        assert_eq!(result.output_files_limit, 600);
        assert_eq!(result.memory_bytes_limit, 700);
        assert_eq!(result.time_limit_in_ms, 800 * 1000);
    }
}
