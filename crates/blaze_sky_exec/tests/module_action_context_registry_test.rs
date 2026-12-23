//! Port of `src/test/java/com/google/devtools/build/lib/exec/ModuleActionContextRegistryTest.java`.

use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use blaze_exec::actions::action_execution::ActionContextRef;
use blaze_exec::exec::action_execution_context::{ActionContext, ActionContextRegistry};
use blaze_sky_exec::module_action_context_registry::{
    ContextType, ModuleActionContextRegistry, RegisteredContext,
};

struct AC1;

impl ActionContext for AC1 {}

trait IT1: ActionContext {}

struct AC2;

impl ActionContext for AC2 {}

impl IT1 for AC2 {}

#[derive(Default)]
struct RecordingContext {
    used_calls: AtomicI32,
}

impl ActionContext for RecordingContext {
    fn used_context(&self, _action_context_registry: &dyn ActionContextRegistry) {
        self.used_calls.fetch_add(1, Ordering::SeqCst);
    }
}

/// `IT1.class`: the context is stored as `Arc<dyn IT1>`.
fn it1() -> ContextType {
    ContextType::of::<Arc<dyn IT1>>(
        "interface com.google.devtools.build.lib.exec.ModuleActionContextRegistryTest$IT1",
        "IT1",
    )
}

/// `AC1.class`.
fn ac1() -> ContextType {
    ContextType::of::<AC1>(
        "class com.google.devtools.build.lib.exec.ModuleActionContextRegistryTest$AC1",
        "AC1",
    )
}

/// `RecordingContext.class`.
fn recording_context() -> ContextType {
    ContextType::of::<RecordingContext>(
        "class com.google.devtools.build.lib.exec.ModuleActionContextRegistryTest$RecordingContext",
        "RecordingContext",
    )
}

/// An `AC2` registered for `IT1`.
fn as_it1(context: &Arc<AC2>) -> RegisteredContext {
    let it1: Arc<dyn IT1> = context.clone();
    RegisteredContext::new(Arc::new(it1) as ActionContextRef, "AC2")
}

/// `contextRegistry.getContext(IT1.class)`.
fn get_it1(registry: &ModuleActionContextRegistry) -> Option<Arc<dyn IT1>> {
    registry.get_typed::<Arc<dyn IT1>>().map(|c| (*c).clone())
}

/// `isEqualTo(context)`: the same instance (`AC2` keeps `Object.equals`).
fn is_same(actual: Option<Arc<dyn IT1>>, expected: &Arc<AC2>) -> bool {
    let expected: Arc<dyn IT1> = expected.clone();
    actual.is_some_and(|a| Arc::ptr_eq(&a, &expected))
}

// Java: src/test/java/com/google/devtools/build/lib/exec/ModuleActionContextRegistryTest.java:30 ModuleActionContextRegistryTest.testRegistration
#[test]
fn test_registration() {
    let context = Arc::new(AC2);
    let context_registry = ModuleActionContextRegistry::builder()
        .register(it1(), as_it1(&context), &[])
        .build()
        .unwrap();
    assert!(is_same(get_it1(&context_registry), &context));
}

// Java: src/test/java/com/google/devtools/build/lib/exec/ModuleActionContextRegistryTest.java:38 ModuleActionContextRegistryTest.testDoubleRegistration
#[test]
fn test_double_registration() {
    let context = Arc::new(AC2);
    let context_registry = ModuleActionContextRegistry::builder()
        .register(it1(), as_it1(&context), &[])
        .register(it1(), as_it1(&context), &[])
        .build()
        .unwrap();
    assert!(is_same(get_it1(&context_registry), &context));
}

// Java: src/test/java/com/google/devtools/build/lib/exec/ModuleActionContextRegistryTest.java:49 ModuleActionContextRegistryTest.testLastRegisteredHasPriority
#[test]
fn test_last_registered_has_priority() {
    let context1 = Arc::new(AC2);
    let context2 = Arc::new(AC2);
    let context_registry = ModuleActionContextRegistry::builder()
        .register(it1(), as_it1(&context1), &[])
        .register(it1(), as_it1(&context2), &[])
        .build()
        .unwrap();
    assert!(is_same(get_it1(&context_registry), &context2));
}

// Java: src/test/java/com/google/devtools/build/lib/exec/ModuleActionContextRegistryTest.java:61 ModuleActionContextRegistryTest.testSelfIdentifyingType
#[test]
fn test_self_identifying_type() {
    let context = Arc::new(AC1);
    let context_registry = ModuleActionContextRegistry::builder()
        .register(
            ac1(),
            RegisteredContext::new(context.clone() as ActionContextRef, "AC1"),
            &[],
        )
        .build()
        .unwrap();
    let actual = context_registry.get_typed::<AC1>().unwrap();
    assert!(Arc::ptr_eq(&actual, &context));
}

// Java: src/test/java/com/google/devtools/build/lib/exec/ModuleActionContextRegistryTest.java:69 ModuleActionContextRegistryTest.testIdentifierFilter
#[test]
fn test_identifier_filter() {
    let general = Arc::new(AC2);
    let specific = Arc::new(AC2);
    let context_registry = ModuleActionContextRegistry::builder()
        .register(it1(), as_it1(&general), &[])
        .register(it1(), as_it1(&specific), &["specific", "foo"])
        .register(it1(), as_it1(&general), &[])
        .restrict_to(it1(), "specific")
        .build()
        .unwrap();
    assert!(is_same(get_it1(&context_registry), &specific));
}

// Java: src/test/java/com/google/devtools/build/lib/exec/ModuleActionContextRegistryTest.java:83 ModuleActionContextRegistryTest.testLastRegisteredHasPriorityWithIdentifier
#[test]
fn test_last_registered_has_priority_with_identifier() {
    let context1 = Arc::new(AC2);
    let context2 = Arc::new(AC2);
    let context_registry = ModuleActionContextRegistry::builder()
        .register(it1(), as_it1(&context1), &["foo"])
        .register(it1(), as_it1(&context2), &["foo"])
        .restrict_to(it1(), "foo")
        .build()
        .unwrap();
    assert!(is_same(get_it1(&context_registry), &context2));
}

// Java: src/test/java/com/google/devtools/build/lib/exec/ModuleActionContextRegistryTest.java:96 ModuleActionContextRegistryTest.testUsedNotification
#[test]
fn test_used_notification() {
    let context = Arc::new(RecordingContext::default());
    let registered = || {
        RegisteredContext::with_used_context(
            context.clone() as ActionContextRef,
            "RecordingContext",
            context.clone(),
        )
    };
    let context_registry = ModuleActionContextRegistry::builder()
        .register(recording_context(), registered(), &[])
        .register(recording_context(), registered(), &[])
        .build()
        .unwrap();

    context_registry.notify_used();

    assert_eq!(context.used_calls.load(Ordering::SeqCst), 1);
}

// Java: src/test/java/com/google/devtools/build/lib/exec/ModuleActionContextRegistryTest.java:110 ModuleActionContextRegistryTest.testEmptyRestriction
#[test]
fn test_empty_restriction() {
    let general = Arc::new(AC2);
    let specific = Arc::new(AC2);
    let context_registry = ModuleActionContextRegistry::builder()
        .register(it1(), as_it1(&general), &[])
        .register(it1(), as_it1(&specific), &["specific", "foo"])
        .register(it1(), as_it1(&general), &[])
        .restrict_to(it1(), "specific")
        .restrict_to(it1(), "")
        .build()
        .unwrap();
    assert!(is_same(get_it1(&context_registry), &general));
}

// Java: src/test/java/com/google/devtools/build/lib/exec/ModuleActionContextRegistryTest.java:125 ModuleActionContextRegistryTest.testNoMatch
#[test]
fn test_no_match() {
    let context_registry = ModuleActionContextRegistry::builder()
        .register(
            ac1(),
            RegisteredContext::new(Arc::new(AC1) as ActionContextRef, "AC1"),
            &[],
        )
        .build()
        .unwrap();

    assert!(get_it1(&context_registry).is_none());
}

// Java: src/test/java/com/google/devtools/build/lib/exec/ModuleActionContextRegistryTest.java:133 ModuleActionContextRegistryTest.testUnfulfilledRestriction
#[test]
fn test_unfulfilled_restriction() {
    let context1 = Arc::new(AC2);
    let context2 = Arc::new(AC2);
    let mut builder = ModuleActionContextRegistry::builder();
    builder
        .register(it1(), as_it1(&context1), &["foo"])
        .register(it1(), as_it1(&context2), &["baz", "boz"])
        .restrict_to(it1(), "bar");

    let exception = match builder.build() {
        Ok(_) => panic!("expected AbruptExitException"),
        Err(e) => e,
    };
    // containsMatch: a find of the Java pattern in the message.
    let pattern = blaze_util::java_regex::Pattern::compile("IT1.*bar.*[foo, baz, boz]", 0).unwrap();
    assert!(
        pattern.find(exception.get_message()).is_some(),
        "{}",
        exception.get_message()
    );
}
