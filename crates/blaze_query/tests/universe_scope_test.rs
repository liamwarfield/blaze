//! Port of `src/test/java/com/google/devtools/build/lib/query2/common/UniverseScopeTest.java`.

use std::collections::HashMap;
use std::sync::Arc;

use blaze_query::common::universe_scope::UniverseScope;
use blaze_query_engine::{QueryExpression, QueryFunction, QueryParser, RdepsFunction};
use blaze_vfs::PathFragment;

// Java: src/test/java/com/google/devtools/build/lib/query2/common/UniverseScopeTest.java:54 UniverseScopeTest.parse
fn parse(expr_string: &str) -> QueryExpression {
    let mut functions: HashMap<String, Arc<dyn QueryFunction<()>>> = HashMap::new();
    functions.insert("rdeps".to_owned(), Arc::new(RdepsFunction::new()));
    QueryParser::parse_with_functions(expr_string, &functions)
        .unwrap_or_else(|e| panic!("QuerySyntaxException: {}", e.get_message()))
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/UniverseScopeTest.java:33 UniverseScopeTest.testInferFromQueryExpression
#[test]
fn test_infer_from_query_expression() {
    let under_test = UniverseScope::InferFromQueryExpression;

    let cases: Vec<(QueryExpression, Vec<&str>)> = vec![
        (parse("//a/..."), vec!["//a/..."]),
        (parse("//a:a"), vec!["//a:a"]),
        (parse("set(//a:a //b/...)"), vec!["//a:a", "//b/..."]),
        (parse("//a:a + //b/..."), vec!["//a:a", "//b/..."]),
        (
            parse("let x = a/... in $x + a/... + b/..."),
            vec!["a/...", "b/..."],
        ),
        (
            parse("rdeps(a:a, b:b) - rdeps(c:c, d:d)"),
            vec!["a:a", "b:b", "c:c", "d:d"],
        ),
    ];
    for (expr, expected_inferred_target_patterns) in cases {
        assert_eq!(
            under_test
                .get_universe_key(Some(&expr), &PathFragment::empty_fragment())
                .get_patterns(),
            expected_inferred_target_patterns.as_slice(),
            "{expr}"
        );
    }
}
