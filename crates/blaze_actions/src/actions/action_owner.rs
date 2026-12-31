//! Port of `lib/actions/ActionOwner.java`, with the parts of `BuildConfigurationInfo`,
//! `BuildConfigurationEvent` and `AspectDescriptor` it carries.

use std::any::Any;
use std::fmt;
use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_events::location::Location;
use blaze_protos::build_event_stream;
use blaze_util::build_arena;
use blaze_util::compact::{CompactArc, CompactBox, SmallArc, SmallDyn};
use blaze_util::shared_table::SharedTable;
use blaze_util::thin_str::ThinStr;
use blaze_vfs::RootedPath;
use indexmap::IndexMap;

use super::command_line_limits::CommandLineLimits;
use super::platform_info::{PlatformInfo, PlatformInfoRef};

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

/// The parts of a configuration that actions see. Implemented by `BuildConfigurationValue`
/// (blaze_build_config), the configuration of every rule's actions, and by
/// [`AutoBuildConfigurationInfo`].
// Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationInfo.java:31 BuildConfigurationInfo
pub trait BuildConfigurationInfo: Send + Sync + fmt::Debug {
    /// Returns the configuration-dependent string for this configuration (also the name of the
    /// configuration's base output directory).
    // Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationInfo.java:38 BuildConfigurationInfo.getMnemonic
    fn get_mnemonic(&self) -> &str;

    /// Returns the cache key of the build options used to create this configuration.
    // Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationInfo.java:41 BuildConfigurationInfo.checksum
    fn checksum(&self) -> &str;

    /// Returns the `BuildEvent` of the configuration (`@Nullable`: an
    /// `AutoBuildConfigurationInfo` may have none).
    // Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationInfo.java:47 BuildConfigurationInfo.toBuildEvent
    fn to_build_event(&self) -> Option<&BuildConfigurationEvent>;

    /// Returns true if this is a tool-related configuration.
    // Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationInfo.java:51 BuildConfigurationInfo.isToolConfiguration
    fn is_tool_configuration(&self) -> bool;

    // Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationInfo.java:53 BuildConfigurationInfo.getCommandLineLimits
    fn get_command_line_limits(&self) -> CommandLineLimits;

    /// The object itself, for a downcast to its class.
    // PORT: Java casts the interface to its class; the one cast at the pin is
    // TestActionBuilderTest.java:1142 (`(BuildConfigurationValue)
    // action.getOwner().getBuildConfigurationInfo()`); the main source has none.
    fn as_any(&self) -> &dyn Any;
}

/// An auto value class of [`BuildConfigurationInfo`]: a convenient way of creating one with only
/// the four fields given.
// Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationInfo.java:60 BuildConfigurationInfo.AutoBuildConfigurationInfo
#[derive(Clone, Debug, PartialEq)]
pub struct AutoBuildConfigurationInfo {
    mnemonic: String,
    checksum: String,
    build_configuration_event: Option<BuildConfigurationEvent>,
    is_tool_configuration: bool,
}

impl AutoBuildConfigurationInfo {
    // Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationInfo.java:61 AutoBuildConfigurationInfo.create
    pub fn create(
        mnemonic: impl Into<String>,
        checksum: impl Into<String>,
        build_configuration_event: Option<BuildConfigurationEvent>,
        is_tool_configuration: bool,
    ) -> AutoBuildConfigurationInfo {
        AutoBuildConfigurationInfo {
            mnemonic: mnemonic.into(),
            checksum: checksum.into(),
            build_configuration_event,
            is_tool_configuration,
        }
    }
}

impl BuildConfigurationInfo for AutoBuildConfigurationInfo {
    fn get_mnemonic(&self) -> &str {
        &self.mnemonic
    }

    fn checksum(&self) -> &str {
        &self.checksum
    }

    fn to_build_event(&self) -> Option<&BuildConfigurationEvent> {
        self.build_configuration_event.as_ref()
    }

    fn is_tool_configuration(&self) -> bool {
        self.is_tool_configuration
    }

    // Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationInfo.java:71 AutoBuildConfigurationInfo.getCommandLineLimits
    fn get_command_line_limits(&self) -> CommandLineLimits {
        CommandLineLimits::UNLIMITED
    }

    fn as_any(&self) -> &dyn Any {
        self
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
// shared by count so cloning an owner onto every action of a target is O(1).
#[derive(Clone)]
pub struct ActionOwner(CompactArc<ActionOwnerInner>);

// PORT: no Java counterpart (performance, baab60e9). Strings equal by `equals` are
// indistinguishable, so sharing one copy changes no behaviour.
fn intern_target_kind(s: &str) -> ThinStr {
    static INTERNED: std::sync::LazyLock<parking_lot::RwLock<std::collections::HashSet<ThinStr>>> =
        std::sync::LazyLock::new(|| parking_lot::RwLock::new(std::collections::HashSet::new()));
    const MAX_INTERNED: usize = 512;
    if let Some(existing) = INTERNED.read().get(s) {
        return existing.clone();
    }
    let shared = ThinStr::new(s);
    let mut guard = INTERNED.write();
    if let Some(existing) = guard.get(s) {
        return existing.clone();
    }
    if guard.len() < MAX_INTERNED {
        guard.insert(shared.clone());
    }
    shared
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

/// The location of an [`ActionOwner`].
///
/// PORT: no Java counterpart (memory). Java's locations share the parser's string of the file's
/// path; most owners are the targets of a BUILD file, whose [`RootedPath`] others hold anyway, so
/// the string is made when the location is asked for.
#[derive(Clone, Debug)]
pub enum OwnerLocation {
    At(Location),
    InFile {
        file: RootedPath,
        line: i32,
        column: i32,
    },
}

impl From<Location> for OwnerLocation {
    fn from(location: Location) -> OwnerLocation {
        OwnerLocation::At(location)
    }
}

impl OwnerLocation {
    fn get(&self) -> Location {
        match self {
            OwnerLocation::At(location) => location.clone(),
            OwnerLocation::InFile { file, line, column } => {
                Location::new(file.as_path().get_path_string(), *line, *column)
            }
        }
    }
}

/// The parts of an [`ActionOwner`] that a build has few different ones of.
///
/// PORT: no Java counterpart (memory): Java's owner has a field for each.
struct OwnerContext {
    target_kind: ThinStr,
    build_configuration_info: SmallDyn<dyn BuildConfigurationInfo>,
    execution_platform: Option<SmallDyn<dyn PlatformInfo>>,
    exec_properties: SmallArc<IndexMap<String, String>>,
}

/// The contexts of the running command: they hold configurations, which must not outlive it here.
struct OwnerContexts(SharedTable<CompactArc<OwnerContext>, 16, 64>);

impl Default for OwnerContexts {
    fn default() -> Self {
        OwnerContexts(SharedTable::new())
    }
}

impl build_arena::ArenaSlot for OwnerContexts {
    const RELEASE_ORDER: build_arena::ReleaseOrder = build_arena::ReleaseOrder::State;
    const PER_COMMAND: bool = true;
}

impl OwnerContext {
    /// The context of these parts; one with the same objects if it is still known.
    fn shared(
        target_kind: ThinStr,
        configuration: Arc<dyn BuildConfigurationInfo>,
        platform: Option<PlatformInfoRef>,
        exec_properties: Arc<IndexMap<String, String>>,
    ) -> CompactArc<OwnerContext> {
        let platform_address = |p: Option<&dyn PlatformInfo>| p.map(|p| (&raw const *p).addr());
        let configuration_address = (&raw const *configuration).addr();
        let key = (
            target_kind.as_str(),
            configuration_address,
            platform_address(platform.as_deref()),
            Arc::as_ptr(&exec_properties).addr(),
        );
        let hash = blaze_util::fast_hash_one(&key);
        // The objects of a context in the table are alive, so an address is the object's own.
        let is = |c: &CompactArc<OwnerContext>| {
            let c_key = (
                c.target_kind.as_str(),
                (&raw const *c.build_configuration_info).addr(),
                platform_address(c.execution_platform.as_deref()),
                (&raw const *c.exec_properties).addr(),
            );
            c_key == key
        };
        build_arena::slot::<OwnerContexts>().0.get_or_insert(
            hash,
            is,
            CompactArc::strong_count,
            || {
                CompactArc::new(OwnerContext {
                    target_kind: target_kind.clone(),
                    build_configuration_info: configuration.clone().into(),
                    execution_platform: platform.clone().map(SmallDyn::from),
                    exec_properties: exec_properties.clone().into(),
                })
            },
        )
    }
}

struct ActionOwnerInner {
    label: Option<Label>,
    location: OwnerLocation,
    context: CompactArc<OwnerContext>,
    aspect_descriptors: Option<CompactBox<Vec<AspectDescriptor>>>,
}

// One for each configured target with actions; with its count of holders, a size class of the
// allocator.
const _: () = assert!(std::mem::size_of::<ActionOwnerInner>() == 28);

impl ActionOwner {
    /// Creates a new `ActionOwner`.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:56 ActionOwner.create
    pub fn create(
        label: Option<Label>,
        location: impl Into<OwnerLocation>,
        target_kind: impl Into<String>,
        build_configuration_info: Arc<dyn BuildConfigurationInfo>,
        execution_platform: Option<PlatformInfoRef>,
        aspect_descriptors: Vec<AspectDescriptor>,
        exec_properties: IndexMap<String, String>,
    ) -> ActionOwner {
        let target_kind = intern_target_kind(&target_kind.into());
        let aspect_descriptors = if aspect_descriptors.is_empty() {
            None
        } else {
            Some(CompactBox::new(aspect_descriptors))
        };
        let context = OwnerContext::shared(
            target_kind,
            build_configuration_info,
            execution_platform,
            intern_exec_properties(exec_properties),
        );
        ActionOwner(CompactArc::new(ActionOwnerInner {
            label,
            location: location.into(),
            context,
            aspect_descriptors,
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
            Arc::new(AutoBuildConfigurationInfo::create(
                build_configuration_mnemonic,
                configuration_checksum,
                build_configuration_event,
                is_tool_configuration,
            )),
            execution_platform,
            aspect_descriptors,
            exec_properties,
        )
    }

    /// Returns a user-friendly description of the owner, or `None`.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:106 ActionOwner.getDescription
    pub fn get_description(&self) -> Option<String> {
        let label = self.0.label.as_ref()?;
        let target_description = format!("{} target {}", self.0.context.target_kind, label);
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
    pub fn get_location(&self) -> Location {
        self.0.location.get()
    }

    /// Returns the target kind (rule class name) for this `ActionOwner`.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:111 ActionOwner.getTargetKind
    pub fn get_target_kind(&self) -> &str {
        &self.0.context.target_kind
    }

    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:139 ActionOwner.getBuildConfigurationInfo
    pub fn get_build_configuration_info(&self) -> &dyn BuildConfigurationInfo {
        &*self.0.context.build_configuration_info
    }

    /// Returns the mnemonic for the configuration for this `ActionOwner`.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:142 ActionOwner.getBuildConfigurationMnemonic
    pub fn get_build_configuration_mnemonic(&self) -> &str {
        self.0.context.build_configuration_info.get_mnemonic()
    }

    /// Returns the short cache key for the configuration of this `ActionOwner`.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:152 ActionOwner.getConfigurationChecksum
    pub fn get_configuration_checksum(&self) -> &str {
        self.0.context.build_configuration_info.checksum()
    }

    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:161 ActionOwner.getBuildConfigurationEvent
    pub fn get_build_configuration_event(&self) -> Option<&BuildConfigurationEvent> {
        self.0.context.build_configuration_info.to_build_event()
    }

    /// Returns whether the configuration for this `ActionOwner` is a tool configuration.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:169 ActionOwner.isBuildConfigurationForTool
    pub fn is_build_configuration_for_tool(&self) -> bool {
        self.0
            .context
            .build_configuration_info
            .is_tool_configuration()
    }

    /// Returns the execution platform for this `ActionOwner`, if any.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:178 ActionOwner.getExecutionPlatform
    pub fn get_execution_platform(&self) -> Option<PlatformInfoRef> {
        self.0
            .context
            .execution_platform
            .as_ref()
            .map(SmallDyn::to_arc)
    }

    /// Returns the aspect descriptors, outermost first.
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:113 ActionOwner.getAspectDescriptors
    pub fn get_aspect_descriptors(&self) -> &[AspectDescriptor] {
        self.0
            .aspect_descriptors
            .as_ref()
            .map_or(&[], |descriptors| descriptors.as_slice())
    }

    /// Returns the execution properties of this owner (from the exec group / target).
    // Java: com/google/devtools/build/lib/actions/ActionOwner.java:189 ActionOwner.getExecProperties
    pub fn get_exec_properties(&self) -> &IndexMap<String, String> {
        &self.0.context.exec_properties
    }
}

impl fmt::Debug for ActionOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ActionOwner")
            .field("label", &self.0.label)
            .field("location", &self.0.location)
            .field("target_kind", &self.0.context.target_kind)
            .field(
                "build_configuration_info",
                &self.0.context.build_configuration_info,
            )
            .field(
                "execution_platform",
                &self
                    .0
                    .context
                    .execution_platform
                    .as_ref()
                    .map(|p| p.label().clone()),
            )
            .field("aspect_descriptors", &self.0.aspect_descriptors)
            .field("exec_properties", &self.0.context.exec_properties)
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
        assert!(SmallArc::ptr_eq(
            &first.0.context.exec_properties,
            &third.0.context.exec_properties
        ));
    }
}
