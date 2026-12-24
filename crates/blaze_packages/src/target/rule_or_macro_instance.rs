//! Port of `packages/RuleOrMacroInstance.java`: the attribute storage shared by rules and
//! symbolic macro instances ([`AttributeContainer`]) and the abstract base class as the trait
//! [`RuleOrMacroInstance`].

use std::sync::Arc;
use std::sync::OnceLock;

use blaze_cmdline::Label;
use blaze_events::EventHandler;

use crate::attribute::Attribute;
use crate::attribute::AttributeInfoProvider;
use crate::attribute::AttributeProvider;
use crate::macros::MacroInstance;
use crate::package::PackageArgs;
use crate::package::PackageDeclarations;
use crate::package::PackageMetadata;
use crate::package::RuleVisibility;
use crate::types::AttrValue;
use crate::types::BuildTypeSelectorList;
use crate::types::Type;

// Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:40 RuleOrMacroInstance.NAME
pub const NAME: &str = "name";
// Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:41 RuleOrMacroInstance.GENERATOR_NAME
pub const GENERATOR_NAME: &str = "generator_name";
// Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:43 RuleOrMacroInstance.GENERATOR_FUNCTION
pub const GENERATOR_FUNCTION: &str = "generator_function";
// Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:44 RuleOrMacroInstance.GENERATOR_LOCATION
pub const GENERATOR_LOCATION: &str = "generator_location";

/// A shared, later-populated label list stored in an attribute (Java: the `List<Label>`
/// reference `TestSuiteImplicitTestsAccumulator` hands out for `$implicit_tests`).
pub type ImplicitTestsRef = Arc<parking_lot::RwLock<Vec<Label>>>;

/// Compact inline bitset for per-attribute flags (`explicit` and `omitted`): avoids heap
/// allocation for rules/macros with <= 128 attributes (the vast majority of rule classes), while
/// keeping 8-byte alignment (avoiding 16-byte `u128` padding in `AttributeContainer` and `Rule`).
// PORT: no Java counterpart (performance, 43a077f9)
#[derive(Debug, Clone, PartialEq)]
enum SmallBitSet {
    Inline([u64; 2]),
    Heap(Box<[u64]>),
}

impl SmallBitSet {
    fn new(len: usize) -> Self {
        if len <= 128 {
            SmallBitSet::Inline([0, 0])
        } else {
            let words = len.div_ceil(64);
            SmallBitSet::Heap(vec![0u64; words].into_boxed_slice())
        }
    }

    #[inline]
    fn get(&self, idx: usize) -> bool {
        match self {
            SmallBitSet::Inline(words) => (words[idx / 64] >> (idx % 64)) & 1 != 0,
            SmallBitSet::Heap(words) => (words[idx / 64] >> (idx % 64)) & 1 != 0,
        }
    }

    #[inline]
    fn set(&mut self, idx: usize) {
        match self {
            SmallBitSet::Inline(words) => words[idx / 64] |= 1u64 << (idx % 64),
            SmallBitSet::Heap(words) => words[idx / 64] |= 1u64 << (idx % 64),
        }
    }
}

/// Compact frozen representation of one `(attr_index, AttrValue)` entry (24 bytes vs 64 bytes
/// for `(u16, AttrValue)`), shrinking `AttributeContainer`'s frozen attribute table by ~62% and
/// trimming `Vec`/`String` over-capacity on frozen rules.
// PORT: no Java counterpart (performance, baab60e9)
#[derive(Debug)]
enum FrozenAttr {
    Int(u16, i32),
    Bool(u16, bool),
    TriState(u16, crate::types::TriState),
    Label(u16, Label),
    String(u16, Box<str>),
    StringList(u16, Box<[String]>),
    IntList(u16, Box<[i32]>),
    LabelList(u16, Box<[Label]>),
    SelectorList(u16, Arc<BuildTypeSelectorList>),
    Other(u16, Box<AttrValue>),
}

const _: () = assert!(std::mem::size_of::<FrozenAttr>() == 24);

impl FrozenAttr {
    #[inline]
    fn index(&self) -> u16 {
        match self {
            FrozenAttr::Int(i, _)
            | FrozenAttr::Bool(i, _)
            | FrozenAttr::TriState(i, _)
            | FrozenAttr::Label(i, _)
            | FrozenAttr::String(i, _)
            | FrozenAttr::StringList(i, _)
            | FrozenAttr::IntList(i, _)
            | FrozenAttr::LabelList(i, _)
            | FrozenAttr::SelectorList(i, _)
            | FrozenAttr::Other(i, _) => *i,
        }
    }

    fn from_pair(idx: u16, value: AttrValue) -> Self {
        match value {
            AttrValue::Int(v) => FrozenAttr::Int(idx, v),
            AttrValue::Bool(v) => FrozenAttr::Bool(idx, v),
            AttrValue::TriState(v) => FrozenAttr::TriState(idx, v),
            AttrValue::Label(v) => FrozenAttr::Label(idx, v),
            AttrValue::String(v) => FrozenAttr::String(idx, v.into_boxed_str()),
            AttrValue::StringList(v) => FrozenAttr::StringList(idx, v.into_boxed_slice()),
            AttrValue::IntList(v) => FrozenAttr::IntList(idx, v.into_boxed_slice()),
            AttrValue::LabelList(v) => FrozenAttr::LabelList(idx, v.into_boxed_slice()),
            AttrValue::SelectorList(v) => FrozenAttr::SelectorList(idx, v),
            other => FrozenAttr::Other(idx, Box::new(other)),
        }
    }

    fn to_attr_value(&self) -> AttrValue {
        match self {
            FrozenAttr::Int(_, v) => AttrValue::Int(*v),
            FrozenAttr::Bool(_, v) => AttrValue::Bool(*v),
            FrozenAttr::TriState(_, v) => AttrValue::TriState(*v),
            FrozenAttr::Label(_, v) => AttrValue::Label(v.clone()),
            FrozenAttr::String(_, v) => AttrValue::String(v.to_string()),
            FrozenAttr::StringList(_, v) => AttrValue::StringList(v.to_vec()),
            FrozenAttr::IntList(_, v) => AttrValue::IntList(v.to_vec()),
            FrozenAttr::LabelList(_, v) => AttrValue::LabelList(v.to_vec()),
            FrozenAttr::SelectorList(_, v) => AttrValue::SelectorList(v.clone()),
            FrozenAttr::Other(_, v) => (**v).clone(),
        }
    }
}

// PORT: skipped (rust-idiom): one sorted (index, value) slice replaces the small and large packed layouts and their byte-index search: RuleOrMacroInstance.freezeSmall, RuleOrMacroInstance.freezeLarge, RuleOrMacroInstance.binarySearchAttrBytes
// PORT: skipped (dead-at-pin): no caller at the pin: RuleOrMacroInstance.copyAttributesFrom
/// The compact (frozen) state of an [`AttributeContainer`] (Java `AttrState.FROZEN_*`).
// PORT: Java compacts `attrValues`/`attrBytes` on freeze, omitting non-explicit values equal to
// the attribute default. We drop omitted entries and shrink `stored` to an exact-sized boxed slice.
#[derive(Debug)]
struct FrozenAttrState {
    stored: Box<[FrozenAttr]>,
}

/// The attribute values of a rule or macro instance: sparse sorted storage of populated slots
/// with explicit-set bits (Java fields `attrValues`, `attrBytes`, `label`,
/// `generatorNamePrefixLength` of `RuleOrMacroInstance`).
// Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:96 RuleOrMacroInstance.attrValues
#[derive(Debug)]
pub struct AttributeContainer {
    pub(crate) label: Label,
    /// Length in bytes of the generator name when it is a prefix of the name.
    pub(crate) generator_name_prefix_length: i32,
    attr_count: u16,
    /// Sparse sorted `(attr_index, value)` pairs while unfrozen; boxed and freed on `freeze()`.
    mutable_stored: parking_lot::Mutex<Option<Box<Vec<(u16, AttrValue)>>>>,
    explicit: SmallBitSet,
    /// Index and shared list of a `test_suite`'s `$implicit_tests` value (boxed: rare).
    pub(crate) implicit_tests: Option<Box<(usize, ImplicitTestsRef)>>,
    /// Populated once on `freeze()`; all post-freeze reads hit this lock-free.
    frozen_state: OnceLock<FrozenAttrState>,
}

/// Java `equalsHelper`: the generator name prefix length, the stored values and explicit bits
/// (`attrValues` and `attrBytes`) and the label.
///
/// PORT: Java compares its two arrays, whose layout differs between the mutable and the frozen
/// state; here the containers compare equal only in the same state, then by attribute count,
/// explicit bits, the `$implicit_tests` list (part of `attrValues` in Java) and the stored
/// `(index, value)` pairs in index order.
// Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:116 RuleOrMacroInstance.equalsHelper
impl PartialEq for AttributeContainer {
    fn eq(&self, other: &Self) -> bool {
        self.generator_name_prefix_length == other.generator_name_prefix_length
            && self.is_frozen() == other.is_frozen()
            && self.attr_count == other.attr_count
            && self.explicit == other.explicit
            && match (&self.implicit_tests, &other.implicit_tests) {
                (None, None) => true,
                (Some(a), Some(b)) => a.0 == b.0 && *a.1.read() == *b.1.read(),
                _ => false,
            }
            && self.stored_pairs() == other.stored_pairs()
            && self.label == other.label
    }
}

impl AttributeContainer {
    /// The stored `(index, value)` pairs in index order, from the frozen or the mutable state.
    fn stored_pairs(&self) -> Vec<(u16, AttrValue)> {
        match self.frozen_state.get() {
            Some(frozen) => frozen
                .stored
                .iter()
                .map(|a| (a.index(), a.to_attr_value()))
                .collect(),
            None => self
                .mutable_stored
                .lock()
                .as_ref()
                .map(|stored| (**stored).clone())
                .unwrap_or_default(),
        }
    }
}

impl AttributeContainer {
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:90 RuleOrMacroInstance.<init>
    pub fn new(label: Label, attr_count: usize) -> Self {
        debug_assert!(attr_count <= u16::MAX as usize);
        AttributeContainer {
            label,
            generator_name_prefix_length: 0,
            attr_count: attr_count as u16,
            mutable_stored: parking_lot::Mutex::new(None),
            explicit: SmallBitSet::new(attr_count),
            implicit_tests: None,
            frozen_state: OnceLock::new(),
        }
    }

    pub fn get_label(&self) -> &Label {
        &self.label
    }

    pub fn generator_name_prefix_length(&self) -> i32 {
        self.generator_name_prefix_length
    }

    /// Java `isFrozen()`.
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:405 RuleOrMacroInstance.isFrozen
    pub fn is_frozen(&self) -> bool {
        self.frozen_state.get().is_some()
    }

    // PORT: no Java counterpart (performance, 43a077f9)
    pub(crate) fn set_attr(&mut self, attr_index: usize, value: Option<AttrValue>) {
        let key = attr_index as u16;
        let slot = self.mutable_stored.get_mut();
        let Some(stored) = slot.as_deref_mut() else {
            if let Some(v) = value {
                *slot = Some(Box::new(vec![(key, v)]));
            }
            return;
        };
        match stored.binary_search_by_key(&key, |&(idx, _)| idx) {
            Ok(pos) => match value {
                Some(v) => stored[pos].1 = v,
                None => {
                    stored.remove(pos);
                }
            },
            Err(pos) => {
                if let Some(v) = value {
                    stored.insert(pos, (key, v));
                }
            }
        }
    }

    /// Java `freeze()`: omits non-explicit values that match the attribute's default and shrinks
    /// the stored slice to exact length.
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:410 RuleOrMacroInstance.freeze
    pub fn freeze(&self, attribute_provider: &AttributeProvider) {
        if self.is_frozen() {
            return;
        }
        let mut guard = self.mutable_stored.lock();
        if self.is_frozen() {
            return;
        }
        let raw = guard.take().map(|b| *b).unwrap_or_default();
        let implicit_idx = self.implicit_tests.as_deref().map(|(idx, _)| *idx as u16);
        let mut compacted: Vec<(u16, AttrValue)> = Vec::with_capacity(raw.len());
        for (idx, value) in raw {
            if Some(idx) == implicit_idx {
                continue;
            }
            let i = idx as usize;
            if !self.explicit.get(i) {
                let attr = attribute_provider.get_attribute(i);
                if Some(&value) == attr.get_default_value_unchecked() {
                    // Non-explicit value matches the attribute's default. Save space by omitting
                    // storage.
                    continue;
                }
            }
            compacted.push((idx, value));
        }
        if let Some((index, list)) = self.implicit_tests.as_deref() {
            let key = *index as u16;
            let value = AttrValue::LabelList(list.read().clone());
            match compacted.binary_search_by_key(&key, |&(idx, _)| idx) {
                Ok(pos) => compacted[pos].1 = value,
                Err(pos) => compacted.insert(pos, (key, value)),
            }
        }
        let _ = self.frozen_state.set(FrozenAttrState {
            stored: compacted
                .into_iter()
                .map(|(idx, val)| FrozenAttr::from_pair(idx, val))
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        });
    }

    /// Returns the stored `SelectorList` at `attr_index`, if any, without cloning other values.
    // PORT: no Java counterpart (performance, baab60e9)
    pub fn get_selector_list_if_stored(
        &self,
        attr_index: usize,
    ) -> Option<Arc<BuildTypeSelectorList>> {
        let attr_count = self.attr_count as usize;
        blaze_util::check_argument!(
            attr_index < attr_count,
            "index ({}) must not be greater than size ({})",
            attr_index,
            attr_count as i64 - 1
        );
        let key = attr_index as u16;
        if let Some(frozen) = self.frozen_state.get() {
            return frozen
                .stored
                .binary_search_by_key(&key, FrozenAttr::index)
                .ok()
                .and_then(|pos| match &frozen.stored[pos] {
                    FrozenAttr::SelectorList(_, sl) => Some(sl.clone()),
                    _ => None,
                });
        }
        let guard = self.mutable_stored.lock();
        if let Some(frozen) = self.frozen_state.get() {
            drop(guard);
            return frozen
                .stored
                .binary_search_by_key(&key, FrozenAttr::index)
                .ok()
                .and_then(|pos| match &frozen.stored[pos] {
                    FrozenAttr::SelectorList(_, sl) => Some(sl.clone()),
                    _ => None,
                });
        }
        guard.as_deref().and_then(|v| {
            v.binary_search_by_key(&key, |&(idx, _)| idx)
                .ok()
                .and_then(|pos| match &v[pos].1 {
                    AttrValue::SelectorList(sl) => Some(sl.clone()),
                    _ => None,
                })
        })
    }

    /// The stored value at `attr_index`, if any (Java `getAttrIfStored`).
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:280 RuleOrMacroInstance.getAttrIfStored
    pub fn get_attr_if_stored(&self, attr_index: usize) -> Option<AttrValue> {
        let attr_count = self.attr_count as usize;
        blaze_util::check_argument!(
            attr_index < attr_count,
            "index ({}) must not be greater than size ({})",
            attr_index,
            attr_count as i64 - 1
        );
        let key = attr_index as u16;
        if let Some(frozen) = self.frozen_state.get() {
            return frozen
                .stored
                .binary_search_by_key(&key, FrozenAttr::index)
                .ok()
                .map(|pos| frozen.stored[pos].to_attr_value());
        }
        let guard = self.mutable_stored.lock();
        if let Some(frozen) = self.frozen_state.get() {
            drop(guard);
            return frozen
                .stored
                .binary_search_by_key(&key, FrozenAttr::index)
                .ok()
                .map(|pos| frozen.stored[pos].to_attr_value());
        }
        guard.as_deref().and_then(|v| {
            v.binary_search_by_key(&key, |&(idx, _)| idx)
                .ok()
                .map(|pos| v[pos].1.clone())
        })
    }

    /// Java `getRawAttrValues()`.
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:310 RuleOrMacroInstance.getRawAttrValues
    pub fn get_raw_attr_values(&self) -> Vec<Option<AttrValue>> {
        (0..self.attr_count as usize)
            .map(|i| self.get_attr_if_stored(i))
            .collect()
    }

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:501 RuleOrMacroInstance.getExplicitBit
    pub fn get_explicit_bit(&self, attr_index: usize) -> bool {
        self.explicit.get(attr_index)
    }

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:508 RuleOrMacroInstance.setExplicitBit
    pub fn set_explicit_bit(&mut self, attr_index: usize) {
        self.explicit.set(attr_index);
    }
}

/// A rule or symbolic macro instance (Java abstract class `RuleOrMacroInstance`).
/// Implemented by [`crate::target::Rule`] and [`MacroInstance`].
// Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:38 RuleOrMacroInstance
pub trait RuleOrMacroInstance: Send + Sync {
    /// The attribute storage.
    fn attribute_container(&self) -> &AttributeContainer;

    fn attribute_container_mut(&mut self) -> &mut AttributeContainer;

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:145 RuleOrMacroInstance.getAttributeProvider
    fn get_attribute_provider(&self) -> &AttributeProvider;

    /// True for rules, false for macro instances.
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:350 RuleOrMacroInstance.isRuleInstance
    fn is_rule_instance(&self) -> bool;

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:356 RuleOrMacroInstance.isRuleCreatedInMacro
    fn is_rule_created_in_macro(&self) -> bool;

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:548 RuleOrMacroInstance.getDefaultVisibility
    fn get_default_visibility(&self) -> RuleVisibility;

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:573 RuleOrMacroInstance.getPackageMetadata
    fn get_package_metadata(&self) -> &Arc<PackageMetadata>;

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:575 RuleOrMacroInstance.getPackageDeclarations
    fn get_package_declarations(&self) -> &Arc<PackageDeclarations>;

    /// The innermost symbolic macro that declared this instance, if any.
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:583 RuleOrMacroInstance.getDeclaringMacro
    fn get_declaring_macro(&self) -> Option<&Arc<MacroInstance>>;

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:590 RuleOrMacroInstance.reportError
    fn report_error(&self, message: &str, event_handler: &dyn EventHandler);

    /// The value at `attr_index`: the stored value, else the attribute's raw default (Rule
    /// overrides this).
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:264 RuleOrMacroInstance.getAttrWithIndex
    fn get_attr_with_index(&self, attr_index: usize) -> Option<AttrValue> {
        if let Some(value) = self.attribute_container().get_attr_if_stored(attr_index) {
            return Some(value);
        }
        let attr = self.get_attribute_provider().get_attribute(attr_index);
        attr.get_default_value_unchecked().cloned()
    }

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:140 RuleOrMacroInstance.getLabel
    fn get_label(&self) -> &Label {
        &self.attribute_container().label
    }

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:152 RuleOrMacroInstance.getName
    fn get_name(&self) -> &str {
        self.get_label().get_name()
    }

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:161 RuleOrMacroInstance.getAttributes
    fn get_attributes(&self) -> &[Attribute] {
        self.get_attribute_provider().get_attributes()
    }

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:171 RuleOrMacroInstance.isAttrDefined
    fn is_attr_defined(&self, attr_name: &str, type_: Type) -> bool {
        self.get_attribute_provider().has_attr(attr_name, type_)
    }

    /// Sets an attribute value (`None` is Java null), marking it explicit if requested.
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:191 RuleOrMacroInstance.setAttributeValue
    fn set_attribute_value(
        &mut self,
        attribute: &Attribute,
        value: Option<AttrValue>,
        explicit: bool,
    ) {
        blaze_util::check_state!(!self.is_frozen(), "Already frozen: {}", self.get_label());
        let attr_name = attribute.get_name();
        if attr_name == NAME {
            // Avoid unnecessarily storing the name in attrValues - it's stored in the label.
            return;
        }
        if attr_name == GENERATOR_NAME {
            let generator_name = value
                .as_ref()
                .and_then(AttrValue::as_str)
                .expect("ClassCastException: generator_name is not a string");
            if self.get_name().starts_with(generator_name) {
                let len = generator_name.len() as i32;
                self.attribute_container_mut().generator_name_prefix_length = len;
                return;
            }
        }
        let attr_index = self.get_attribute_provider().get_attribute_index(attr_name);
        let is_rule = self.is_rule_instance();
        let Some(attr_index) = attr_index else {
            panic!(
                "IllegalArgumentException: Attribute {} is not valid for this {}",
                attr_name,
                if is_rule { "rule" } else { "macro" }
            );
        };
        if explicit {
            blaze_util::check_state!(
                !self.attribute_container().get_explicit_bit(attr_index),
                "Attribute {} already explicitly set",
                attr_name
            );
            self.attribute_container_mut().set_explicit_bit(attr_index);
        }
        self.attribute_container_mut().set_attr(attr_index, value);
    }

    /// Sets `$implicit_tests` to a shared list populated when the package is built (Java
    /// `setAttributeValue(implicitTests, testSuiteImplicitTestsRef, explicit)`).
    // Java: com/google/devtools/build/lib/packages/AttributeProvider.java:394 AttributeProvider.populateRuleAttributeValues
    fn set_implicit_tests_ref(
        &mut self,
        attribute: &Attribute,
        tests: ImplicitTestsRef,
        explicit: bool,
    ) {
        let initial = AttrValue::LabelList(tests.read().clone());
        self.set_attribute_value(attribute, Some(initial), explicit);
        let attr_index = self
            .get_attribute_provider()
            .get_attribute_index(attribute.get_name())
            .expect("attribute index");
        self.attribute_container_mut().implicit_tests = Some(Box::new((attr_index, tests)));
    }

    /// The raw value of the named attribute (may be a select or a computed default); `None` if
    /// there is no such attribute or the value is Java null.
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:225 RuleOrMacroInstance.getAttr
    fn get_attr(&self, attr_name: &str) -> Option<AttrValue> {
        if attr_name == NAME {
            return Some(AttrValue::String(self.get_name().to_owned()));
        }
        let attr_index = self
            .get_attribute_provider()
            .get_attribute_index(attr_name)?;
        self.get_attr_with_index(attr_index)
    }

    /// Like [`RuleOrMacroInstance::get_attr`], checking the attribute's type; panics (Java
    /// IllegalArgumentException) if there is no such attribute.
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:239 RuleOrMacroInstance.getAttr
    fn get_attr_typed(&self, attr_name: &str, type_: Type) -> Option<AttrValue> {
        if attr_name == NAME {
            self.check_attr_type(attr_name, type_, &crate::rule_class::NAME_ATTRIBUTE);
            return Some(AttrValue::String(self.get_name().to_owned()));
        }
        let Some(index) = self.get_attribute_provider().get_attribute_index(attr_name) else {
            panic!(
                "IllegalArgumentException: No such attribute {} in {}{}{}",
                attr_name,
                self.get_attribute_provider(),
                if self.is_rule_instance() {
                    " rule "
                } else {
                    " macro "
                },
                self.get_label()
            );
        };
        self.check_attr_type(
            attr_name,
            type_,
            self.get_attribute_provider().get_attribute(index),
        );
        self.get_attr_with_index(index)
    }

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:379 RuleOrMacroInstance.checkAttrType
    fn check_attr_type(&self, attr_name: &str, requested_type: Type, attr: &Attribute) {
        if requested_type != attr.get_type() {
            panic!(
                "IllegalArgumentException: Attribute {} is of type {} and not of type {} in {}{}{}",
                attr_name,
                attr.get_type(),
                requested_type,
                self.get_attribute_provider(),
                if self.is_rule_instance() {
                    " rule "
                } else {
                    " macro "
                },
                self.get_label()
            );
        }
    }

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:326 RuleOrMacroInstance.isAttributeValueExplicitlySpecified
    fn is_attribute_value_explicitly_specified(&self, attr_name: &str) -> bool {
        if attr_name == NAME {
            return true;
        }
        if (attr_name == GENERATOR_FUNCTION
            || attr_name == GENERATOR_LOCATION
            || attr_name == GENERATOR_NAME)
            && self.is_rule_instance()
        {
            return self.is_rule_created_in_macro();
        }
        let Some(attr_index) = self.get_attribute_provider().get_attribute_index(attr_name) else {
            return false;
        };
        // PORT: Java's FROZEN_SMALL form keeps the explicit bit only for stored values; explicit
        // values are always stored, so the bit is the same in every state.
        self.attribute_container().get_explicit_bit(attr_index)
    }

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:405 RuleOrMacroInstance.isFrozen
    fn is_frozen(&self) -> bool {
        self.attribute_container().is_frozen()
    }

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:410 RuleOrMacroInstance.freeze
    fn freeze(&self) {
        self.attribute_container()
            .freeze(self.get_attribute_provider())
    }

    /// The select of a configurable attribute, or `None`; panics if the attribute is missing or
    /// has another type.
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:521 RuleOrMacroInstance.getSelectorList
    fn get_selector_list(
        &self,
        attribute_name: &str,
        type_: Type,
    ) -> Option<Arc<BuildTypeSelectorList>> {
        let index = self
            .get_attribute_provider()
            .get_attribute_index(attribute_name)?;
        let Some(selector_list) = self
            .attribute_container()
            .get_selector_list_if_stored(index)
        else {
            return None;
        };
        if selector_list.get_original_type() != type_ {
            panic!(
                "IllegalArgumentException: Attribute {} is not of type {} in {} rule {}",
                attribute_name,
                type_,
                self.get_attribute_provider(),
                self.get_label()
            );
        }
        Some(selector_list.clone())
    }

    /// The stored `visibility` labels, or `None` (Java `getRawVisibilityLabels`).
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:554 RuleOrMacroInstance.getRawVisibilityLabels
    fn get_raw_visibility_labels(&self) -> Option<Vec<Label>> {
        let visibility_index = self
            .get_attribute_provider()
            .get_attribute_index("visibility")?;
        match self
            .attribute_container()
            .get_attr_if_stored(visibility_index)
        {
            None => None,
            Some(AttrValue::LabelList(labels)) => Some(labels),
            Some(other) => panic!("ClassCastException: visibility value {other:?}"),
        }
    }

    /// The labels of the `visibility` attribute as declared (default visibility if unset).
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:567 RuleOrMacroInstance.getVisibilityDeclaredLabels
    fn get_visibility_declared_labels(&self) -> Vec<Label> {
        match self.get_raw_visibility_labels() {
            Some(raw_labels) => raw_labels,
            None => self.get_default_visibility().get_declared_labels(),
        }
    }

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:586 RuleOrMacroInstance.getPackageArgs
    fn get_package_args(&self) -> PackageArgs {
        self.get_package_declarations().get_package_args()
    }
}

impl<T: RuleOrMacroInstance + ?Sized> AttributeInfoProvider for T {
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:316 RuleOrMacroInstance.isAttributeValueExplicitlySpecified
    fn is_attribute_value_explicitly_specified_for(&self, attribute: &Attribute) -> bool {
        RuleOrMacroInstance::is_attribute_value_explicitly_specified(self, attribute.get_name())
    }
}

#[cfg(test)]
mod equals_tests {
    // PORT: no Java test covers `equalsHelper` directly; these check the cases of its port.
    use super::*;

    fn label(name: &str) -> Label {
        Label::parse_canonical_unchecked(name)
    }

    #[test]
    fn equal_containers_compare_equal() {
        let mut a = AttributeContainer::new(label("//p:a"), 3);
        let mut b = AttributeContainer::new(label("//p:a"), 3);
        a.set_attr(1, Some(AttrValue::String("x".to_owned())));
        b.set_attr(1, Some(AttrValue::String("x".to_owned())));
        a.set_explicit_bit(1);
        b.set_explicit_bit(1);
        assert!(a == b);
    }

    #[test]
    fn a_different_value_label_or_explicit_bit_compares_unequal() {
        let mut a = AttributeContainer::new(label("//p:a"), 3);
        a.set_attr(1, Some(AttrValue::String("x".to_owned())));
        let mut value = AttributeContainer::new(label("//p:a"), 3);
        value.set_attr(1, Some(AttrValue::String("y".to_owned())));
        assert!(a != value);
        let mut name = AttributeContainer::new(label("//p:b"), 3);
        name.set_attr(1, Some(AttrValue::String("x".to_owned())));
        assert!(a != name);
        let mut explicit = AttributeContainer::new(label("//p:a"), 3);
        explicit.set_attr(1, Some(AttrValue::String("x".to_owned())));
        explicit.set_explicit_bit(1);
        assert!(a != explicit);
        let mut prefix = AttributeContainer::new(label("//p:a"), 3);
        prefix.set_attr(1, Some(AttrValue::String("x".to_owned())));
        prefix.generator_name_prefix_length = 1;
        assert!(a != prefix);
    }
}
