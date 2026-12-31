//! Port of `packages/RuleOrMacroInstance.java`: the attribute storage shared by rules and
//! symbolic macro instances ([`AttributeContainer`]) and the abstract base class as the trait
//! [`RuleOrMacroInstance`].

use std::hash::{BuildHasher, Hash, Hasher};
use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_events::EventHandler;
use blaze_util::compact::CompactBox;
use blaze_util::compact::CompactOnce;
use blaze_util::compact::SmallArc;
use blaze_util::shared_table::SharedTable;
use blaze_util::thin_slice::ThinSlice;
use blaze_util::thin_str::ThinStr;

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

/// One attribute slot of an unfrozen container: a slot exists if it has a value or was set
/// explicitly.
// PORT: no Java counterpart (performance): Java's `attrValues` and `attrBytes` entries.
#[derive(Debug, Clone, PartialEq)]
struct Slot {
    index: u16,
    explicit: bool,
    /// `None` is Java null.
    value: Option<AttrValue>,
}

/// The index of an attribute, and in the highest bit whether it was set explicitly.
#[derive(Debug, Clone, Copy)]
struct AttrKey(u16);

const EXPLICIT: u16 = 1 << 15;

/// Compact frozen representation of a [`Slot`] (8 bytes).
// PORT: no Java counterpart (performance, baab60e9)
#[derive(Debug)]
enum FrozenAttr {
    /// An attribute explicitly set to Java null.
    Null(AttrKey),
    Int(AttrKey, i32),
    Bool(AttrKey, bool),
    TriState(AttrKey, crate::types::TriState),
    Label(AttrKey, Label),
    String(AttrKey, ThinStr),
    StringList(AttrKey, ThinSlice<ThinStr>),
    IntList(AttrKey, ThinSlice<i32>),
    LabelList(AttrKey, ThinSlice<Label>),
    SelectorList(AttrKey, SmallArc<BuildTypeSelectorList>),
    Other(AttrKey, CompactBox<AttrValue>),
}

const _: () = assert!(std::mem::size_of::<FrozenAttr>() == 8);

/// The attribute values that several targets have in common, which they share.
///
/// PORT: no Java counterpart (memory): Java's `Interner`s share labels and strings only.
type SharedValues<T> = SharedTable<T, 64, 256>;

fn shared_list<T: PartialEq + Hash>(
    values: &SharedValues<ThinSlice<T>>,
    list: ThinSlice<T>,
) -> ThinSlice<T> {
    values.get_or_insert(
        blaze_util::FastFixedState::default().hash_one(&list),
        |other| *other == list,
        ThinSlice::holders,
        || list.clone(),
    )
}

fn shared_selectors(list: Arc<BuildTypeSelectorList>) -> SmallArc<BuildTypeSelectorList> {
    static LISTS: SharedValues<SmallArc<BuildTypeSelectorList>> = SharedTable::new();
    let mut hasher = blaze_util::FastFixedState::default().build_hasher();
    list.hash_same(&mut hasher);
    LISTS.get_or_insert(
        hasher.finish(),
        |other| other.is_same(&list),
        |held| Arc::strong_count(&held.as_arc()),
        || Arc::clone(&list).into(),
    )
}

impl FrozenAttr {
    #[inline]
    fn key(&self) -> AttrKey {
        match self {
            FrozenAttr::Null(k)
            | FrozenAttr::Int(k, _)
            | FrozenAttr::Bool(k, _)
            | FrozenAttr::TriState(k, _)
            | FrozenAttr::Label(k, _)
            | FrozenAttr::String(k, _)
            | FrozenAttr::StringList(k, _)
            | FrozenAttr::IntList(k, _)
            | FrozenAttr::LabelList(k, _)
            | FrozenAttr::SelectorList(k, _)
            | FrozenAttr::Other(k, _) => *k,
        }
    }

    #[inline]
    fn index(&self) -> u16 {
        self.key().0 & !EXPLICIT
    }

    #[inline]
    fn is_explicit(&self) -> bool {
        self.key().0 & EXPLICIT != 0
    }

    fn from_slot(slot: Slot) -> Self {
        static STRING_LISTS: SharedValues<ThinSlice<ThinStr>> = SharedTable::new();
        static LABEL_LISTS: SharedValues<ThinSlice<Label>> = SharedTable::new();
        let key = AttrKey(slot.index | if slot.explicit { EXPLICIT } else { 0 });
        let Some(value) = slot.value else {
            return FrozenAttr::Null(key);
        };
        match value {
            AttrValue::Int(v) => FrozenAttr::Int(key, v),
            AttrValue::Bool(v) => FrozenAttr::Bool(key, v),
            AttrValue::TriState(v) => FrozenAttr::TriState(key, v),
            AttrValue::Label(v) => FrozenAttr::Label(key, v),
            AttrValue::String(v) => FrozenAttr::String(key, ThinStr::shared(&v)),
            AttrValue::StringList(v) => {
                let list = v.iter().map(|s| ThinStr::shared(s)).collect();
                FrozenAttr::StringList(key, shared_list(&STRING_LISTS, list))
            }
            AttrValue::IntList(v) => FrozenAttr::IntList(key, ThinSlice::new(v)),
            AttrValue::LabelList(v) => {
                FrozenAttr::LabelList(key, shared_list(&LABEL_LISTS, ThinSlice::new(v)))
            }
            AttrValue::SelectorList(v) => FrozenAttr::SelectorList(key, shared_selectors(v)),
            other => FrozenAttr::Other(key, CompactBox::new(other)),
        }
    }

    fn to_attr_value(&self) -> Option<AttrValue> {
        Some(match self {
            FrozenAttr::Null(_) => return None,
            FrozenAttr::Int(_, v) => AttrValue::Int(*v),
            FrozenAttr::Bool(_, v) => AttrValue::Bool(*v),
            FrozenAttr::TriState(_, v) => AttrValue::TriState(*v),
            FrozenAttr::Label(_, v) => AttrValue::Label(v.clone()),
            FrozenAttr::String(_, v) => AttrValue::String(v.as_str().to_owned()),
            FrozenAttr::StringList(_, v) => {
                AttrValue::StringList(v.iter().map(|s| s.as_str().to_owned()).collect())
            }
            FrozenAttr::IntList(_, v) => AttrValue::IntList(v.to_vec()),
            FrozenAttr::LabelList(_, v) => AttrValue::LabelList(v.to_vec()),
            FrozenAttr::SelectorList(_, v) => AttrValue::SelectorList(v.to_arc()),
            FrozenAttr::Other(_, v) => (**v).clone(),
        })
    }
}

// PORT: skipped (rust-idiom): one sorted (index, value) slice replaces the small and large packed layouts and their byte-index search: RuleOrMacroInstance.freezeSmall, RuleOrMacroInstance.freezeLarge, RuleOrMacroInstance.binarySearchAttrBytes
// PORT: skipped (dead-at-pin): no caller at the pin: RuleOrMacroInstance.copyAttributesFrom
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
    /// Slots sorted by index while unfrozen; boxed and freed on `freeze()`.
    mutable_stored: parking_lot::Mutex<Option<CompactBox<Vec<Slot>>>>,
    /// Index and shared list of a `test_suite`'s `$implicit_tests` value (boxed: rare).
    pub(crate) implicit_tests: Option<CompactBox<(usize, ImplicitTestsRef)>>,
    /// The compact (frozen) state (Java `AttrState.FROZEN_*`), sorted by index. Populated once
    /// on `freeze()`; all post-freeze reads hit this lock-free.
    // PORT: Java compacts `attrValues`/`attrBytes` on freeze, omitting non-explicit values equal
    // to the attribute default. We drop omitted entries.
    frozen_state: CompactOnce<ThinSlice<FrozenAttr>>,
}

const _: () = assert!(std::mem::size_of::<AttributeContainer>() == 28);

/// Java `equalsHelper`: the generator name prefix length, the stored values and explicit bits
/// (`attrValues` and `attrBytes`) and the label.
///
/// PORT: Java compares its two arrays, whose layout differs between the mutable and the frozen
/// state; here the containers compare equal only in the same state, then by attribute count,
/// the `$implicit_tests` list (part of `attrValues` in Java) and the slots (index, explicit bit
/// and value) in index order.
// Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:116 RuleOrMacroInstance.equalsHelper
impl PartialEq for AttributeContainer {
    fn eq(&self, other: &Self) -> bool {
        self.generator_name_prefix_length == other.generator_name_prefix_length
            && self.is_frozen() == other.is_frozen()
            && self.attr_count == other.attr_count
            && match (&self.implicit_tests, &other.implicit_tests) {
                (None, None) => true,
                (Some(a), Some(b)) => a.0 == b.0 && *a.1.read() == *b.1.read(),
                _ => false,
            }
            && self.slots() == other.slots()
            && self.label == other.label
    }
}

impl AttributeContainer {
    /// The slots in index order, from the frozen or the mutable state.
    fn slots(&self) -> Vec<Slot> {
        match self.frozen_state.get() {
            Some(frozen) => frozen
                .iter()
                .map(|a| Slot {
                    index: a.index(),
                    explicit: a.is_explicit(),
                    value: a.to_attr_value(),
                })
                .collect(),
            None => self
                .mutable_stored
                .lock()
                .as_ref()
                .map(|stored| (**stored).clone())
                .unwrap_or_default(),
        }
    }

    /// Reads the slot at `attr_index` with the function of the state the container is in; `None`
    /// if there is no slot.
    #[inline]
    fn read_slot<R>(
        &self,
        attr_index: usize,
        frozen: impl Fn(&FrozenAttr) -> R,
        mutable: impl FnOnce(&Slot) -> R,
    ) -> Option<R> {
        let key = attr_index as u16;
        let in_frozen = |stored: &ThinSlice<FrozenAttr>| {
            let pos = stored.binary_search_by_key(&key, FrozenAttr::index).ok()?;
            Some(frozen(&stored[pos]))
        };
        if let Some(stored) = self.frozen_state.get() {
            return in_frozen(stored);
        }
        let guard = self.mutable_stored.lock();
        if let Some(stored) = self.frozen_state.get() {
            drop(guard);
            return in_frozen(stored);
        }
        let slots = guard.as_ref()?;
        let pos = slots.binary_search_by_key(&key, |slot| slot.index).ok()?;
        Some(mutable(&slots[pos]))
    }

    /// The slot at `attr_index` of an unfrozen container, made if there is none.
    fn slot_mut(&mut self, attr_index: usize) -> &mut Slot {
        let index = attr_index as u16;
        let slots = self.mutable_stored.get_mut().get_or_insert_default();
        let pos = match slots.binary_search_by_key(&index, |slot| slot.index) {
            Ok(pos) => pos,
            Err(pos) => {
                slots.insert(
                    pos,
                    Slot {
                        index,
                        explicit: false,
                        value: None,
                    },
                );
                pos
            }
        };
        &mut slots[pos]
    }

    fn check_index(&self, attr_index: usize) {
        let attr_count = self.attr_count as usize;
        blaze_util::check_argument!(
            attr_index < attr_count,
            "index ({}) must not be greater than size ({})",
            attr_index,
            attr_count as i64 - 1
        );
    }
}

impl AttributeContainer {
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:90 RuleOrMacroInstance.<init>
    pub fn new(label: Label, attr_count: usize) -> Self {
        assert!(attr_count <= EXPLICIT as usize, "{attr_count} attributes");
        AttributeContainer {
            label,
            generator_name_prefix_length: 0,
            attr_count: attr_count as u16,
            mutable_stored: parking_lot::Mutex::new(None),
            implicit_tests: None,
            frozen_state: CompactOnce::new(),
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
        let slot = self.slot_mut(attr_index);
        if value.is_some() || slot.explicit {
            slot.value = value;
        } else if let Some(slots) = self.mutable_stored.get_mut() {
            slots.retain(|slot| slot.index != attr_index as u16);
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
        let mut slots = guard.take().map(CompactBox::into_inner).unwrap_or_default();
        let implicit_idx = self.implicit_tests.as_ref().map(|tests| tests.0 as u16);
        slots.retain(|slot| {
            // Non-explicit value matches the attribute's default. Save space by omitting
            // storage.
            slot.explicit
                || Some(slot.index) == implicit_idx
                || slot.value.as_ref()
                    != attribute_provider
                        .get_attribute(slot.index as usize)
                        .get_default_value_unchecked()
        });
        if let Some(tests) = self.implicit_tests.as_ref() {
            let index = tests.0 as u16;
            let value = Some(AttrValue::LabelList(tests.1.read().clone()));
            match slots.binary_search_by_key(&index, |slot| slot.index) {
                Ok(pos) => slots[pos].value = value,
                Err(pos) => slots.insert(
                    pos,
                    Slot {
                        index,
                        explicit: false,
                        value,
                    },
                ),
            }
        }
        let _ = self
            .frozen_state
            .set(slots.into_iter().map(FrozenAttr::from_slot).collect());
    }

    /// Returns the stored `SelectorList` at `attr_index`, if any, without cloning other values.
    // PORT: no Java counterpart (performance, baab60e9)
    pub fn get_selector_list_if_stored(
        &self,
        attr_index: usize,
    ) -> Option<Arc<BuildTypeSelectorList>> {
        self.check_index(attr_index);
        self.read_slot(
            attr_index,
            |frozen| match frozen {
                FrozenAttr::SelectorList(_, list) => Some(list.to_arc()),
                _ => None,
            },
            |slot| match &slot.value {
                Some(AttrValue::SelectorList(list)) => Some(list.clone()),
                _ => None,
            },
        )
        .flatten()
    }

    /// The stored value at `attr_index`, if any (Java `getAttrIfStored`).
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:280 RuleOrMacroInstance.getAttrIfStored
    pub fn get_attr_if_stored(&self, attr_index: usize) -> Option<AttrValue> {
        self.check_index(attr_index);
        self.read_slot(attr_index, FrozenAttr::to_attr_value, |slot| {
            slot.value.clone()
        })
        .flatten()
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
        self.read_slot(attr_index, FrozenAttr::is_explicit, |slot| slot.explicit)
            .unwrap_or(false)
    }

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:508 RuleOrMacroInstance.setExplicitBit
    pub fn set_explicit_bit(&mut self, attr_index: usize) {
        blaze_util::check_state!(!self.is_frozen(), "Already frozen: {}", self.label);
        self.slot_mut(attr_index).explicit = true;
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
    fn get_package_metadata(&self) -> &SmallArc<PackageMetadata>;

    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:575 RuleOrMacroInstance.getPackageDeclarations
    fn get_package_declarations(&self) -> &SmallArc<PackageDeclarations>;

    /// The innermost symbolic macro that declared this instance, if any.
    // Java: com/google/devtools/build/lib/packages/RuleOrMacroInstance.java:583 RuleOrMacroInstance.getDeclaringMacro
    fn get_declaring_macro(&self) -> Option<&SmallArc<MacroInstance>>;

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
        self.attribute_container_mut().implicit_tests = Some(CompactBox::new((attr_index, tests)));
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
