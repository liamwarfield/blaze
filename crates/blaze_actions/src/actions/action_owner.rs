//! Port of `lib/actions/ActionOwner.java`, with the parts of `BuildConfigurationInfo`,
//! `BuildConfigurationEvent` and `AspectDescriptor` it carries.

use std::fmt;
use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_events::location::Location;
use blaze_protos::build_event_stream;
use indexmap::IndexMap;

use super::platform_info::PlatformInfoRef;

/// The `BuildConfigurationEvent` of a configuration: its event id (the configuration checksum) and
/// the BEP `Configuration` payload.
// Java: com/google/devtools/build/lib/actions/BuildConfigurationEvent.java:29 BuildConfigurationEvent
// PORT: Java stores the full `BuildEventId` and `BuildEvent` protos; the configuration event id is
// the checksum, and the payload is the `configuration` field.
#[derive(Clone, Debug, PartialEq)]
pub struct BuildConfigurationEvent {
    /// `getEventId().getConfiguration().getId()`.
    pub event_id: String,
    /// `asStreamProto(...).getConfiguration()`.
    pub configuration: build_event_stream::Configuration,
}

/// The parts of a configuration that actions see.
// Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationInfo.java:31 BuildConfigurationInfo
// PORT: Java's interface is implemented by `BuildConfigurationValue` (blaze_build_config) and by
// `AutoBuildConfigurationInfo`; a plain struct here, built by the analysis layer from its
// configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct BuildConfigurationInfo {
    pub mnemonic: String,
    pub checksum: String,
    pub build_configuration_event: Option<BuildConfigurationEvent>,
    pub is_tool_configuration: bool,
    /// `getCommandLineLimits().maxLength`.
    pub command_line_limits_max_length: i32,
}

impl BuildConfigurationInfo {
    // Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationInfo.java:61 AutoBuildConfigurationInfo.create
    pub fn create(
        mnemonic: impl Into<String>,
        checksum: impl Into<String>,
        build_configuration_event: Option<BuildConfigurationEvent>,
        is_tool_configuration: bool,
    ) -> BuildConfigurationInfo {
        BuildConfigurationInfo {
            mnemonic: mnemonic.into(),
            checksum: checksum.into(),
            build_configuration_event,
            is_tool_configuration,
            // Java: AutoBuildConfigurationInfo.getCommandLineLimits returns UNLIMITED.
            command_line_limits_max_length: i32::MAX,
        }
    }
}

/// The parts of `packages/AspectDescriptor` actions use: the aspect class name and the
/// parameters (attribute name to value, in multimap entry order).
// Java: com/google/devtools/build/lib/packages/AspectDescriptor.java:37 AspectDescriptor
// PORT: AspectDescriptor lives in blaze_packages; the analysis layer converts.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AspectDescriptor {
    /// `getAspectClass().getName()`.
    pub aspect_class_name: String,
    /// `getParameters().getAttributes().entries()`.
    pub parameters: Vec<(String, String)>,
    /// `getDescription()`.
    pub description: String,
}

/// Contains metadata used for reporting the progress and status of an action.
///
/// Morally an action's owner is the RuleConfiguredTarget instance responsible for creating it,
/// but to avoid storing heavyweight analysis objects in actions, and to avoid coupling between
/// the analysis and actions packages, the RuleConfiguredTarget provides an instance of this class.
// Java: com/google/devtools/build/lib/actions/ActionOwner.java:40 ActionOwner
// PORT: Java's `LiteActionOwner` and `FullActionOwner` (a memory optimization) are one struct
// shared behind an `Arc` so cloning an owner onto every action of a target is O(1) and shares
// the `BuildConfigurationInfo` across targets in the same configuration.
#[derive(Clone)]
pub struct ActionOwner(Arc<ActionOwnerInner>);

// PORT: no Java counterpart (performance, baab60e9). Strings equal by `equals` are
// indistinguishable, so sharing one copy changes no behaviour.
fn intern_target_kind(s: &str) -> Arc<str> {
    static INTERNED: std::sync::LazyLock<parking_lot::RwLock<std::collections::HashSet<Arc<str>>>> =
        std::sync::LazyLock::new(|| parking_lot::RwLock::new(std::collections::HashSet::new()));
    const MAX_INTERNED: usize = 512;
    if let Some(existing) = INTERNED.read().get(s) {
        return Arc::clone(existing);
    }
    let arc: Arc<str> = Arc::from(s);
    let mut guard = INTERNED.write();
    if let Some(existing) = guard.get(s) {
        return Arc::clone(existing);
    }
    if guard.len() < MAX_INTERNED {
        guard.insert(Arc::clone(&arc));
    }
    arc
}

/// Whether `a` and `b` hold the same entries in the same order. `IndexMap`'s `==` ignores order.
// PORT: no Java counterpart (performance, baab60e9). The interner below may share a map only
// with one that iterates identically, because the order reaches the action key.
fn same_entries_in_order(a: &IndexMap<String, String>, b: &IndexMap<String, String>) -> bool {
    a.len() == b.len() && a.iter().eq(b.iter())
}

// PORT: no Java counterpart (performance, baab60e9). Java keeps each owner's own `ImmutableMap`
// (ActionOwner.java:189 getExecProperties, built in insertion order at
// analysis/ExecGroupCollection.java:175-180); its order reaches the action key
// (ActionKeyComputer.java:56 `fp.addStringMap(getExecProperties())`). A map is therefore shared
// only with one holding the same entries in the same order.
fn intern_exec_properties(map: IndexMap<String, String>) -> Arc<IndexMap<String, String>> {
    static EMPTY: std::sync::LazyLock<Arc<IndexMap<String, String>>> =
        std::sync::LazyLock::new(|| Arc::new(IndexMap::new()));
    if map.is_empty() {
        return Arc::clone(&EMPTY);
    }
    static INTERNED: std::sync::LazyLock<parking_lot::RwLock<Vec<Arc<IndexMap<String, String>>>>> =
        std::sync::LazyLock::new(|| parking_lot::RwLock::new(Vec::new()));
    const MAX_INTERNED: usize = 128;
    {
        let guard = INTERNED.read();
        for existing in guard.iter() {
            if same_entries_in_order(existing, &map) {
                return Arc::clone(existing);
            }
        }
    }
    let arc = Arc::new(map);
    let mut guard = INTERNED.write();
    for existing in guard.iter() {
        if same_entries_in_order(existing, &arc) {
            return Arc::clone(existing);
        }
    }
    if guard.len() < MAX_INTERNED {
        guard.push(Arc::clone(&arc));
    }
    arc
}

struct ActionOwnerInner {
    label: Option<Label>,
    location: Location,
    target_kind: Arc<str>,
    build_configuration_info: Arc<BuildConfigurationInfo>,
    execution_platform: Option<PlatformInfoRef>,
    aspect_descriptors: Option<Box<Vec<AspectDescriptor>>>,
    exec_properties: Arc<IndexMap<String, String>>,
}

impl ActionOwner {
    /// Creates a new `ActionOwner`.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:56 ActionOwner.create
    pub fn create(
        label: Option<Label>,
        location: Location,
        target_kind: impl Into<String>,
        build_configuration_info: BuildConfigurationInfo,
        execution_platform: Option<PlatformInfoRef>,
        aspect_descriptors: Vec<AspectDescriptor>,
        exec_properties: IndexMap<String, String>,
    ) -> ActionOwner {
        Self::create_shared(
            label,
            location,
            target_kind,
            Arc::new(build_configuration_info),
            execution_platform,
            aspect_descriptors,
            exec_properties,
        )
    }

    /// Creates a new `ActionOwner` sharing a cached [`BuildConfigurationInfo`].
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:56 ActionOwner.create
    // PORT: no Java counterpart for the shared `Arc<BuildConfigurationInfo>` parameter
    // (performance, 43a077f9); otherwise `create`.
    pub fn create_shared(
        label: Option<Label>,
        location: Location,
        target_kind: impl Into<String>,
        build_configuration_info: Arc<BuildConfigurationInfo>,
        execution_platform: Option<PlatformInfoRef>,
        aspect_descriptors: Vec<AspectDescriptor>,
        exec_properties: IndexMap<String, String>,
    ) -> ActionOwner {
        let target_kind = intern_target_kind(&target_kind.into());
        let aspect_descriptors = if aspect_descriptors.is_empty() {
            None
        } else {
            Some(Box::new(aspect_descriptors))
        };
        let exec_properties = intern_exec_properties(exec_properties);
        ActionOwner(Arc::new(ActionOwnerInner {
            label,
            location,
            target_kind,
            build_configuration_info,
            execution_platform,
            aspect_descriptors,
            exec_properties,
        }))
    }

    /// Creates a dummy `ActionOwner` for testing and for `SYSTEM_ACTION_OWNER`.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:44 ActionOwner.createDummy
    pub fn create_dummy(
        label: Option<Label>,
        location: Location,
        target_kind: impl Into<String>,
        build_configuration_mnemonic: impl Into<String>,
        configuration_checksum: impl Into<String>,
        build_configuration_event: Option<BuildConfigurationEvent>,
        is_tool_configuration: bool,
        execution_platform: Option<PlatformInfoRef>,
        aspect_descriptors: Vec<AspectDescriptor>,
        exec_properties: IndexMap<String, String>,
    ) -> ActionOwner {
        ActionOwner::create(
            label,
            location,
            target_kind,
            BuildConfigurationInfo::create(
                build_configuration_mnemonic,
                configuration_checksum,
                build_configuration_event,
                is_tool_configuration,
            ),
            execution_platform,
            aspect_descriptors,
            exec_properties,
        )
    }

    /// Returns a user-friendly description of the owner, or `None`.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:106 ActionOwner.getDescription
    pub fn get_description(&self) -> Option<String> {
        let label = self.0.label.as_ref()?;
        let target_description = format!("{} target {}", self.0.target_kind, label);
        let aspects = self.get_aspect_descriptors();
        if aspects.is_empty() {
            return Some(target_description);
        }
        let aspect_names: Vec<&str> = aspects.iter().map(|a| a.description.as_str()).collect();
        Some(format!(
            "aspect{} [{}] on {}",
            if !aspects.is_empty() { "s" } else { "" },
            aspect_names.join(", "),
            target_description
        ))
    }

    /// Returns the label for this `ActionOwner`, if any; `None` otherwise.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:107 ActionOwner.getLabel
    pub fn get_label(&self) -> Option<&Label> {
        self.0.label.as_ref()
    }

    /// Returns the location for this `ActionOwner`.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:133 ActionOwner.getLocation
    pub fn get_location(&self) -> &Location {
        &self.0.location
    }

    /// Returns the target kind (rule class name) for this `ActionOwner`.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:111 ActionOwner.getTargetKind
    pub fn get_target_kind(&self) -> &str {
        &self.0.target_kind
    }

    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:139 ActionOwner.getBuildConfigurationInfo
    pub fn get_build_configuration_info(&self) -> &BuildConfigurationInfo {
        &self.0.build_configuration_info
    }

    /// Returns the mnemonic for the configuration for this `ActionOwner`.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:142 ActionOwner.getBuildConfigurationMnemonic
    pub fn get_build_configuration_mnemonic(&self) -> &str {
        &self.0.build_configuration_info.mnemonic
    }

    /// Returns the short cache key for the configuration of this `ActionOwner`.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:152 ActionOwner.getConfigurationChecksum
    pub fn get_configuration_checksum(&self) -> &str {
        &self.0.build_configuration_info.checksum
    }

    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:161 ActionOwner.getBuildConfigurationEvent
    pub fn get_build_configuration_event(&self) -> Option<&BuildConfigurationEvent> {
        self.0
            .build_configuration_info
            .build_configuration_event
            .as_ref()
    }

    /// Returns whether the configuration for this `ActionOwner` is a tool configuration.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:169 ActionOwner.isBuildConfigurationForTool
    pub fn is_build_configuration_for_tool(&self) -> bool {
        self.0.build_configuration_info.is_tool_configuration
    }

    /// Returns the execution platform for this `ActionOwner`, if any.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:178 ActionOwner.getExecutionPlatform
    pub fn get_execution_platform(&self) -> Option<&PlatformInfoRef> {
        self.0.execution_platform.as_ref()
    }

    /// Returns the aspect descriptors, outermost first.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:113 ActionOwner.getAspectDescriptors
    pub fn get_aspect_descriptors(&self) -> &[AspectDescriptor] {
        self.0
            .aspect_descriptors
            .as_deref()
            .map_or(&[], Vec::as_slice)
    }

    /// Returns the execution properties of this owner (from the exec group / target).
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:189 ActionOwner.getExecProperties
    pub fn get_exec_properties(&self) -> &IndexMap<String, String> {
        &self.0.exec_properties
    }
}

impl fmt::Debug for ActionOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ActionOwner")
            .field("label", &self.0.label)
            .field("location", &self.0.location)
            .field("target_kind", &self.0.target_kind)
            .field("build_configuration_info", &self.0.build_configuration_info)
            .field(
                "execution_platform",
                &self
                    .0
                    .execution_platform
                    .as_ref()
                    .map(|p| p.label().clone()),
            )
            .field("aspect_descriptors", &self.0.aspect_descriptors)
            .field("exec_properties", &self.0.exec_properties)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(entries: &[(&str, &str)]) -> IndexMap<String, String> {
        entries
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn owner(exec_properties: IndexMap<String, String>) -> ActionOwner {
        ActionOwner::create_dummy(
            None,
            Location::builtin().clone(),
            "dummy_kind",
            "k8-fastbuild",
            "checksum",
            None,
            false,
            None,
            Vec::new(),
            exec_properties,
        )
    }

    fn keys(owner: &ActionOwner) -> Vec<&str> {
        owner
            .get_exec_properties()
            .keys()
            .map(String::as_str)
            .collect()
    }

    // Review 2026-12-12-performance-rest R-1: two owners whose exec properties hold the same
    // entries in opposite order each keep their own order (Java keeps each owner's own map).
    #[test]
    fn intern_exec_properties_keeps_each_order() {
        let first = owner(props(&[("r1_zed_7f3a", "1"), ("r1_alpha_7f3a", "2")]));
        let second = owner(props(&[("r1_alpha_7f3a", "2"), ("r1_zed_7f3a", "1")]));
        assert_eq!(keys(&first), vec!["r1_zed_7f3a", "r1_alpha_7f3a"]);
        assert_eq!(keys(&second), vec!["r1_alpha_7f3a", "r1_zed_7f3a"]);
        // The same entries in the same order are still shared.
        let third = owner(props(&[("r1_zed_7f3a", "1"), ("r1_alpha_7f3a", "2")]));
        assert!(Arc::ptr_eq(
            &first.0.exec_properties,
            &third.0.exec_properties
        ));
    }
}
