//! Port of `exec/ModuleActionContextRegistry.java`: the registry of the action contexts the
//! modules register for one build, with the command-line identifier filter (`restrictTo`).

use std::any::TypeId;
use std::fmt;
use std::sync::Arc;

use crate::actions::action_execution::ActionContextRef;
use crate::exec::action_execution_context::{ActionContext, ActionContextRegistry};
use crate::exec::spawn_strategy_registry::AbruptExitException;
use blaze_protos::failure_details::{self, FailureDetail, failure_detail};
use indexmap::{IndexMap, IndexSet};

/// The identifying type of a registration, Java's `Class<?>` key: the `TypeId` contexts are
/// looked up by (the type the context is stored as, `Arc<dyn Trait>` for a trait), the class's
/// `toString()` (`"interface com.google...FileWriteActionContext"`, for the log and the message
/// of an unmatched restriction) and its `getSimpleName()` (for that message's first part).
///
/// PORT: Java keys the registry by `Class` objects; Blaze's contexts are type-erased values
/// looked up by `TypeId`, so the names the Java messages print travel with the key. Two
/// `ContextType`s are the same key when their `TypeId`s are equal.
#[derive(Clone, Copy)]
pub struct ContextType {
    type_id: TypeId,
    class_name: &'static str,
    simple_name: &'static str,
}

impl ContextType {
    /// The identifying type stored as `T`, with Java's `Class.toString()` and
    /// `Class.getSimpleName()` of the class it stands for.
    pub fn of<T: 'static + ?Sized>(
        class_name: &'static str,
        simple_name: &'static str,
    ) -> ContextType {
        ContextType {
            type_id: TypeId::of::<T>(),
            class_name,
            simple_name,
        }
    }

    /// The identifying type stored under `type_id` (for registrations that hand out
    /// `(TypeId, ActionContextRef)` pairs), with the class's names as in [`ContextType::of`].
    pub fn new(
        type_id: TypeId,
        class_name: &'static str,
        simple_name: &'static str,
    ) -> ContextType {
        ContextType {
            type_id,
            class_name,
            simple_name,
        }
    }

    pub fn type_id(&self) -> TypeId {
        self.type_id
    }

    /// `Class.toString()`.
    pub fn class_name(&self) -> &'static str {
        self.class_name
    }

    /// `Class.getSimpleName()`.
    pub fn simple_name(&self) -> &'static str {
        self.simple_name
    }
}

impl PartialEq for ContextType {
    fn eq(&self, other: &ContextType) -> bool {
        self.type_id == other.type_id
    }
}

impl Eq for ContextType {}

impl std::hash::Hash for ContextType {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.type_id.hash(state);
    }
}

impl fmt::Debug for ContextType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.class_name)
    }
}

/// A registered context: the type-erased value, the simple name of its class (Java's
/// `context.getClass().getSimpleName()`, for the log) and its `usedContext`.
///
/// PORT: the registry stores contexts type-erased (`ActionContextRef`), so it cannot call
/// `ActionContext.usedContext` on them; a registration passes the context as an
/// [`ActionContext`] when its class overrides `usedContext` in Java, and every other context
/// keeps the interface's default (no call has an effect). At the pin no module context overrides
/// it (only spawn strategies do, which `SpawnStrategyRegistry.notifyUsed` serves).
#[derive(Clone)]
pub struct RegisteredContext {
    context: ActionContextRef,
    class_simple_name: String,
    used_context: Option<Arc<dyn ActionContext>>,
}

impl RegisteredContext {
    /// A context whose class keeps `ActionContext.usedContext`'s default.
    pub fn new(context: ActionContextRef, class_simple_name: &str) -> RegisteredContext {
        RegisteredContext {
            context,
            class_simple_name: class_simple_name.to_owned(),
            used_context: None,
        }
    }

    /// A context whose class overrides `usedContext` (`used_context` is the same context).
    pub fn with_used_context(
        context: ActionContextRef,
        class_simple_name: &str,
        used_context: Arc<dyn ActionContext>,
    ) -> RegisteredContext {
        RegisteredContext {
            context,
            class_simple_name: class_simple_name.to_owned(),
            used_context: Some(used_context),
        }
    }

    /// The type-erased context.
    pub fn context(&self) -> &ActionContextRef {
        &self.context
    }

    /// `getClass().getSimpleName()`.
    pub fn class_simple_name(&self) -> &str {
        &self.class_simple_name
    }

    // Java: com/google/devtools/build/lib/actions/ActionContext.java:29 ActionContext.usedContext
    fn used_context(&self, action_context_registry: &dyn ActionContextRegistry) {
        if let Some(context) = &self.used_context {
            context.used_context(action_context_registry);
        }
    }
}

/// Registry containing all available action contexts, keyed by their identifying type. Several
/// contexts may be registered for one type; the last one whose command-line identifiers match
/// the type's restriction (if any) is kept.
///
/// PORT: Java's map (`ImmutableClassToInstanceMap.copyOf` of a `MutableClassToInstanceMap`, a
/// `HashMap` keyed by `Class` objects) iterates in the order of the classes' identity hashes,
/// which differs between runs of the same server; this one iterates in the order of each type's
/// first kept registration (it shows in `logActionContexts` and in the order of `notifyUsed`).
// Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:53 ModuleActionContextRegistry
pub struct ModuleActionContextRegistry {
    identifying_type_to_context: IndexMap<ContextType, RegisteredContext>,
}

impl ModuleActionContextRegistry {
    // Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:60 ModuleActionContextRegistry.<init>
    fn new(
        identifying_type_to_context: IndexMap<ContextType, RegisteredContext>,
    ) -> ModuleActionContextRegistry {
        ModuleActionContextRegistry {
            identifying_type_to_context,
        }
    }

    /// `getContext(identifyingType)`: the context registered for the type, `None` for Java's
    /// null.
    // Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:66 ModuleActionContextRegistry.getContext
    pub fn get_context(&self, identifying_type: TypeId) -> Option<ActionContextRef> {
        // The map's keys compare by `TypeId` only.
        let key = ContextType {
            type_id: identifying_type,
            class_name: "",
            simple_name: "",
        };
        self.identifying_type_to_context
            .get(&key)
            .map(|c| c.context.clone())
    }

    /// `getContext(T.class)` downcast to the stored type `T`.
    pub fn get_typed<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.get_context(TypeId::of::<T>())
            .and_then(|c| c.downcast::<T>().ok())
    }

    /// Notifies all contexts stored in this registry that they've been used.
    // Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:74 ModuleActionContextRegistry.notifyUsed
    pub fn notify_used(&self) {
        for context in self.identifying_type_to_context.values() {
            context.used_context(self);
        }
    }

    /// Writes the registry to the server log, one record per identifying type.
    // Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:84 ModuleActionContextRegistry.logActionContexts
    pub fn log_action_contexts(&self) {
        for (identifying_type, context) in &self.identifying_type_to_context {
            blaze_util::server_logger::info(
                "com.google.devtools.build.lib.exec.ModuleActionContextRegistry",
                "logActionContexts",
                &format!(
                    "IdentifyingTypeToContext: \"{}\" = [{}]",
                    identifying_type.class_name, context.class_simple_name
                ),
            );
        }
    }

    /// The identifying types and the simple class names of their contexts, in the order
    /// [`ModuleActionContextRegistry::log_action_contexts`] writes them.
    pub fn entries(&self) -> impl Iterator<Item = (&ContextType, &RegisteredContext)> {
        self.identifying_type_to_context.iter()
    }

    /// Returns a new [`Builder`] suitable for creating instances of `ModuleActionContextRegistry`.
    // Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:95 ModuleActionContextRegistry.builder
    pub fn builder() -> Builder {
        Builder::default()
    }
}

impl ActionContextRegistry for ModuleActionContextRegistry {
    // Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:66 ModuleActionContextRegistry.getContext
    fn get_context_any(&self, type_id: TypeId) -> Option<ActionContextRef> {
        self.get_context(type_id)
    }
}

/// Builder collecting context registrations and restrictions thereon for a
/// [`ModuleActionContextRegistry`].
// Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:103 ModuleActionContextRegistry.Builder
#[derive(Default)]
pub struct Builder {
    action_contexts: Vec<ActionContextInformation>,
    /// Java's `HashMap<Class<?>, String>`; a later `restrictTo` of a type replaces the earlier
    /// one.
    ///
    /// PORT: iterated (for the unmatched restrictions) in the order of each type's first
    /// restriction, where Java's `HashMap` follows the classes' identity hashes.
    type_to_restriction: IndexMap<ContextType, String>,
}

impl Builder {
    /// Restricts the registry to only those contexts registered for the given type and with the
    /// given command-line identifier. Contexts registered for other identifiers of that type are
    /// dropped; an empty restriction keeps every one of them (the last registered wins). If no
    /// context of the type has the identifier, [`Builder::build`] fails.
    // Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:123 ModuleActionContextRegistry.Builder.restrictTo
    pub fn restrict_to(&mut self, identifying_type: ContextType, restriction: &str) -> &mut Self {
        self.type_to_restriction
            .insert(identifying_type, restriction.to_owned());
        self
    }

    /// Registers an action context implementing the given identifying type, under the given
    /// command-line identifiers (which [`Builder::restrict_to`] filters on).
    ///
    /// If multiple contexts are registered for the same identifying type, the last one wins.
    // Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:133 ModuleActionContextRegistry.Builder.register
    pub fn register(
        &mut self,
        identifying_type: ContextType,
        context: RegisteredContext,
        command_line_identifiers: &[&str],
    ) -> &mut Self {
        self.action_contexts.push(ActionContextInformation::new(
            context,
            identifying_type,
            command_line_identifiers
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
        ));
        self
    }

    /// Constructs the registry configured by this builder. Errors with `AbruptExitException`
    /// (`RESTRICTION_UNMATCHED_TO_ACTION_CONTEXT`) if a restriction matched no registered
    /// context.
    // Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:142 ModuleActionContextRegistry.Builder.build
    pub fn build(&self) -> Result<ModuleActionContextRegistry, AbruptExitException> {
        let mut used_types: IndexSet<ContextType> = IndexSet::new();
        let mut context_to_instance: IndexMap<ContextType, RegisteredContext> = IndexMap::new();
        for action_context_information in &self.action_contexts {
            let identifying_type = action_context_information.identifying_type;
            if let Some(restriction) = self.type_to_restriction.get(&identifying_type) {
                if !action_context_information
                    .command_line_identifiers
                    .iter()
                    .any(|i| i == restriction)
                    && !restriction.is_empty()
                {
                    continue;
                }
            }
            used_types.insert(identifying_type);
            action_context_information.add_to_map(&mut context_to_instance);
        }

        let unused_restrictions: Vec<ContextType> = self
            .type_to_restriction
            .keys()
            .filter(|t| !used_types.contains(*t))
            .copied()
            .collect();
        if !unused_restrictions.is_empty() {
            return Err(AbruptExitException::new(FailureDetail {
                message: self.get_missing_identifier_error_message(&unused_restrictions),
                category: Some(failure_detail::Category::ExecutionOptions(
                    failure_details::ExecutionOptions {
                        code: failure_details::execution_options::Code::RestrictionUnmatchedToActionContext
                            as i32,
                    },
                )),
            }));
        }

        Ok(ModuleActionContextRegistry::new(context_to_instance))
    }

    // Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:175 ModuleActionContextRegistry.Builder.getMissingIdentifierErrorMessage
    fn get_missing_identifier_error_message(&self, unused_restrictions: &[ContextType]) -> String {
        // Java: ArrayListMultimap (keys in a HashMap); here in the order of unusedRestrictions.
        let mut type_to_available_identifiers: IndexMap<ContextType, Vec<String>> = IndexMap::new();
        for r#type in unused_restrictions {
            for action_context_information in &self.action_contexts {
                if action_context_information.identifying_type == *r#type {
                    // putAll of an empty list adds no key.
                    if action_context_information
                        .command_line_identifiers
                        .is_empty()
                    {
                        continue;
                    }
                    type_to_available_identifiers
                        .entry(*r#type)
                        .or_default()
                        .extend(
                            action_context_information
                                .command_line_identifiers
                                .iter()
                                .cloned(),
                        );
                }
            }
        }
        let mut message = String::new();
        for (r#type, identifiers) in &type_to_available_identifiers {
            // String.format's %n: the line separator, "\n" on Linux.
            message.push_str(&format!(
                "No context of type {} registered for requested value '{}', available identifiers are: [{}]\n",
                r#type.simple_name,
                self.type_to_restriction[r#type],
                identifiers.join(", ")
            ));
        }
        // "unused " + unusedRestrictions: AbstractSet.toString of the Class objects.
        message.push_str("unused [");
        message.push_str(
            &unused_restrictions
                .iter()
                .map(|t| t.class_name)
                .collect::<Vec<_>>()
                .join(", "),
        );
        message.push(']');
        message
    }
}

/// One registration: the context, the type it is registered for and its command-line
/// identifiers.
// Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:202 ModuleActionContextRegistry.ActionContextInformation
struct ActionContextInformation {
    context: RegisteredContext,
    identifying_type: ContextType,
    command_line_identifiers: Vec<String>,
}

impl ActionContextInformation {
    // Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:204 ModuleActionContextRegistry.ActionContextInformation.<init>
    fn new(
        context: RegisteredContext,
        identifying_type: ContextType,
        command_line_identifiers: Vec<String>,
    ) -> ActionContextInformation {
        ActionContextInformation {
            context,
            identifying_type,
            command_line_identifiers,
        }
    }

    // Java: com/google/devtools/build/lib/exec/ModuleActionContextRegistry.java:210 ModuleActionContextRegistry.ActionContextInformation.addToMap
    fn add_to_map(&self, map: &mut IndexMap<ContextType, RegisteredContext>) {
        map.insert(self.identifying_type, self.context.clone());
    }
}
