//! `BlazeExecutor`'s constructor hands the action context registry to
//! `SpawnStrategyRegistry.notifyUsed` (BlazeExecutor.java:82). A `DynamicSpawnStrategy` that is in
//! use answers with `DynamicStrategyRegistry.notifyUsedDynamic` (DynamicSpawnStrategy.java:738),
//! so the local and remote dynamic strategies are notified as well.
//!
//! No JUnit class at the pin covers the constructor; the expectations follow the Java of
//! `BlazeExecutor.<init>`, `SpawnStrategyRegistry.notifyUsed` (:191),
//! `SpawnStrategyRegistry.notifyUsedDynamic` (:149) and `DynamicSpawnStrategy.usedContext`.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use blaze_exec::actions::spawn_strategy::{
    SandboxedSpawnStrategy, SpawnStrategy, StopConcurrentSpawns,
};
use blaze_exec::actions::{ExecException, Spawn, SpawnResult};
use blaze_exec::dynamic::branch::DynamicExecutorService;
use blaze_exec::dynamic::dynamic_execution_module::{NoPostProcessingSpawn, get_execution_policy};
use blaze_exec::dynamic::dynamic_spawn_strategy::DynamicSpawnStrategy;
use blaze_exec::exec::action_execution_context::{ActionContextRegistry, ActionExecutionContext};
use blaze_exec::exec::spawn_strategy_registry::SpawnStrategyRegistry;
use blaze_optdefs::misc::dynamic_execution_options::DynamicExecutionOptions;
use blaze_options::Options;
use blaze_sky_exec::skyframe_action_executor::ActionContexts;
use indexmap::IndexMap;

/// A sandboxed strategy that counts its `usedContext` calls.
struct RecordingStrategy {
    name: String,
    used_called: AtomicI32,
}

impl RecordingStrategy {
    fn new(name: &str) -> Arc<RecordingStrategy> {
        Arc::new(RecordingStrategy {
            name: name.to_string(),
            used_called: AtomicI32::new(0),
        })
    }

    fn used_called(&self) -> i32 {
        self.used_called.load(Ordering::SeqCst)
    }
}

impl fmt::Display for RecordingStrategy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

impl SpawnStrategy for RecordingStrategy {
    fn exec(
        &self,
        _spawn: &dyn Spawn,
        _ctx: &dyn ActionExecutionContext,
    ) -> Result<Vec<SpawnResult>, ExecException> {
        panic!("UnsupportedOperationException")
    }
    fn can_exec(&self, _spawn: &dyn Spawn, _registry: &dyn ActionContextRegistry) -> bool {
        false
    }
    fn used_context(&self, _registry: Option<&dyn ActionContextRegistry>) {
        self.used_called.fetch_add(1, Ordering::SeqCst);
    }
    fn get_simple_class_name(&self) -> String {
        "RecordingStrategy".to_string()
    }
    fn as_sandboxed_spawn_strategy(&self) -> Option<&dyn SandboxedSpawnStrategy> {
        Some(self)
    }
}

impl SandboxedSpawnStrategy for RecordingStrategy {
    fn exec_with_stop_concurrent_spawns(
        &self,
        _spawn: &dyn Spawn,
        _ctx: &dyn ActionExecutionContext,
        _stop: Option<&dyn StopConcurrentSpawns>,
    ) -> Result<Vec<SpawnResult>, ExecException> {
        panic!("UnsupportedOperationException")
    }
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn mnemonic_map(mnemonic: &str, ids: &[&str]) -> IndexMap<String, Vec<String>> {
    let mut m = IndexMap::new();
    m.insert(mnemonic.to_string(), strings(ids));
    m
}

fn dynamic_strategy() -> Arc<DynamicSpawnStrategy> {
    DynamicSpawnStrategy::new(
        DynamicExecutorService::ThreadPerTask,
        Arc::new(Options::<DynamicExecutionOptions>::get_defaults()),
        Arc::new(get_execution_policy),
        Arc::new(NoPostProcessingSpawn),
        10,
        10,
        None,
    )
}

fn contexts_with(registry: SpawnStrategyRegistry) -> ActionContexts {
    let mut contexts = ActionContexts::default();
    contexts.spawn_strategy_registry = Some(Arc::new(registry));
    contexts
}

#[test]
fn notify_used_notifies_the_strategies_in_use() {
    let used = RecordingStrategy::new("used");
    let overridden = RecordingStrategy::new("overridden");
    let unreferenced = RecordingStrategy::new("unreferenced");
    let registry = SpawnStrategyRegistry::builder()
        .register_strategy(overridden.clone(), &["used"]) // replaced by the next registration
        .register_strategy(used.clone(), &["used"])
        .register_strategy(unreferenced.clone(), &["unreferenced"])
        .set_default_strategies(&strings(&["used"]))
        .build()
        .unwrap();
    let contexts = contexts_with(registry);

    contexts.notify_used();

    assert_eq!(used.used_called(), 1);
    assert_eq!(overridden.used_called(), 0);
    assert_eq!(unreferenced.used_called(), 0);
}

#[test]
fn notify_used_reaches_the_dynamic_strategies_through_the_dynamic_strategy() {
    let local = RecordingStrategy::new("local");
    let remote = RecordingStrategy::new("remote");
    let unreferenced = RecordingStrategy::new("unreferenced");
    let registry = SpawnStrategyRegistry::builder()
        .register_strategy(local.clone(), &["local"])
        .register_strategy(remote.clone(), &["remote"])
        .register_strategy(unreferenced.clone(), &["unreferenced"])
        .register_strategy(dynamic_strategy(), &["dynamic"])
        .set_default_strategies(&strings(&["dynamic"]))
        .add_dynamic_local_strategies(&mnemonic_map("", &["local"]))
        .add_dynamic_remote_strategies(&mnemonic_map("", &["remote"]))
        .build()
        .unwrap();
    let contexts = contexts_with(registry);

    contexts.notify_used();

    // DynamicSpawnStrategy.usedContext -> getContext(DynamicStrategyRegistry.class)
    // .notifyUsedDynamic(registry): each dynamic strategy once.
    assert_eq!(local.used_called(), 1);
    assert_eq!(remote.used_called(), 1);
    assert_eq!(unreferenced.used_called(), 0);
}
