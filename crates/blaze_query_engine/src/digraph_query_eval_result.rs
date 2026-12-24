//! Port of `query2/engine/DigraphQueryEvalResult.java`.

use std::sync::Arc;

use blaze_util::graph::Digraph;
use parking_lot::{Mutex, MutexGuard};

use crate::query_eval_result::QueryEvalResult;

/// `QueryEvalResult` along with a digraph giving the structure of the results.
///
/// PORT: the graph is shared with the environment that built it (Java hands out the
/// environment's own `Digraph`). The graph sits behind a lock because the environment's
/// `LabelVisitor` writes it from its worker threads (BlazeQueryEnvironment.java:413-436).
// Java: com/google/devtools/build/lib/query2/engine/DigraphQueryEvalResult.java:22 DigraphQueryEvalResult
pub struct DigraphQueryEvalResult<T> {
    result: QueryEvalResult,
    graph: Arc<Mutex<Digraph<T>>>,
}

impl<T: Send + Sync> DigraphQueryEvalResult<T> {
    // Java: com/google/devtools/build/lib/query2/engine/DigraphQueryEvalResult.java:26 DigraphQueryEvalResult.<init>
    pub fn new(result: QueryEvalResult, graph: Arc<Mutex<Digraph<T>>>) -> Self {
        DigraphQueryEvalResult { result, graph }
    }

    /// The `QueryEvalResult` part (Java: the superclass).
    pub fn get_result(&self) -> &QueryEvalResult {
        &self.result
    }

    /// Returns the recorded graph
    // Java: com/google/devtools/build/lib/query2/engine/DigraphQueryEvalResult.java:33 DigraphQueryEvalResult.getGraph
    pub fn get_graph(&self) -> MutexGuard<'_, Digraph<T>> {
        self.graph.lock()
    }
}
