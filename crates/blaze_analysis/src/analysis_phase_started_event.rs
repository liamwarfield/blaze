//! Port of `analysis/AnalysisPhaseStartedEvent.java`.

use blaze_cmdline::Label;
use blaze_events::Postable;
use blaze_packages::target::Target;

/// This event is fired before the analysis phase is started.
// Java: com/google/devtools/build/lib/analysis/AnalysisPhaseStartedEvent.java:28 AnalysisPhaseStartedEvent
#[derive(Debug)]
pub struct AnalysisPhaseStartedEvent {
    targets: Vec<Target>,
}

impl AnalysisPhaseStartedEvent {
    /// Construct the event. `targets`: the set of active targets that remain.
    // Java: com/google/devtools/build/lib/analysis/AnalysisPhaseStartedEvent.java:35 AnalysisPhaseStartedEvent.<init>
    pub fn new(targets: impl IntoIterator<Item = Target>) -> AnalysisPhaseStartedEvent {
        // ImmutableSet.copyOf(targets): the values of a label-keyed map, already distinct.
        AnalysisPhaseStartedEvent {
            targets: targets.into_iter().collect(),
        }
    }

    /// The set of active targets remaining, which is a subset of the targets we attempted to
    /// load.
    // Java: com/google/devtools/build/lib/analysis/AnalysisPhaseStartedEvent.java:43 AnalysisPhaseStartedEvent.getLabels
    pub fn get_labels(&self) -> impl Iterator<Item = Label> + '_ {
        self.targets.iter().map(|t| t.get_label().clone())
    }
}

impl Postable for AnalysisPhaseStartedEvent {}
