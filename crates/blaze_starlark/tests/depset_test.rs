//! Port of src/test/java/com/google/devtools/build/lib/collect/nestedset/DepsetTest.java
//! (Starlark-level tests; Java-API-only tests are adapted to the Rust API or ignored).

mod common;

use blaze_collect::Order;
use blaze_starlark::StarlarkSemantics;
use blaze_starlark::depset::Depset;
use blaze_starlark::depset::DepsetMemo;
use blaze_starlark::loader::LoadMap;
use common::global_repr;
use common::java_default::eval_expr;
use common::java_default::exec;
use common::java_default::exec_err;

fn elem_type(src: &str, name: &str) -> String {
    let m = exec(src).unwrap();
    let v = m.get(name).unwrap();
    Depset::from_value(v.value())
        .unwrap()
        .element_type()
        .to_owned()
}

fn to_list(expr: &str) -> String {
    eval_expr(&format!("({expr}).to_list()")).unwrap()
}

#[test]
fn test_constructor() {
    let m = exec("s = depset(order='default')").unwrap();
    assert_eq!(m.get("s").unwrap().value().get_type(), "depset");
}

#[test]
fn test_tuples() {
    let src = "\
s_one = depset([('1', '2'), ('3', '4')])
s_two = depset(direct = [('1', '2'), ('3', '4'), ('5', '6')])
s_three = depset(transitive = [s_one, s_two])
s_four = depset(direct = [('1', '3')], transitive = [s_one, s_two])
s_five = depset(direct = [('1', '3', '5')], transitive = [s_one, s_two])
s_six = depset(transitive = [s_one, s_five])
s_seven = depset(direct = [('1', '3')], transitive = [s_one, s_five])
s_eight = depset(direct = [(1, 3)], transitive = [s_one, s_two])
four = s_four.to_list()
five = s_five.to_list()
eight = s_eight.to_list()
";
    for n in ["s_one", "s_two", "s_three", "s_eight"] {
        assert_eq!(elem_type(src, n), "tuple");
    }
    let m = exec(src).unwrap();
    // containsExactly (any order) in Java; the order below is Java's default order.
    assert_eq!(
        global_repr(&m, "four"),
        r#"[("1", "2"), ("3", "4"), ("5", "6"), ("1", "3")]"#
    );
    assert_eq!(
        global_repr(&m, "five"),
        r#"[("1", "2"), ("3", "4"), ("5", "6"), ("1", "3", "5")]"#
    );
    assert_eq!(
        global_repr(&m, "eight"),
        r#"[("1", "2"), ("3", "4"), ("5", "6"), (1, 3)]"#
    );
}

#[test]
fn test_get_set() {
    assert_eq!(to_list("depset(['a', 'b'])"), r#"["a", "b"]"#);
}

#[test]
fn test_get_set_direct() {
    assert_eq!(to_list("depset(direct = ['a', 'b'])"), r#"["a", "b"]"#);
}

#[test]
fn test_to_list() {
    assert_eq!(to_list("depset(['a', 'b'])"), r#"["a", "b"]"#);
}

#[test]
fn test_to_list_direct() {
    assert_eq!(to_list("depset(direct = ['a', 'b'])"), r#"["a", "b"]"#);
}

#[test]
fn test_order() {
    let m = exec("s = depset(['a', 'b'], order='postorder')").unwrap();
    let s = m.get("s").unwrap();
    assert_eq!(
        Depset::from_value(s.value()).unwrap().order(),
        Order::COMPILE_ORDER
    );
}

#[test]
fn test_order_direct() {
    let m = exec("s = depset(direct = ['a', 'b'], order='postorder')").unwrap();
    let s = m.get("s").unwrap();
    assert_eq!(
        Depset::from_value(s.value()).unwrap().order(),
        Order::COMPILE_ORDER
    );
}

#[test]
fn test_bad_order() {
    assert_eq!(
        exec_err("depset(['a'], order='non_existing')"),
        Err("Invalid order: non_existing".into())
    );
}

#[test]
fn test_bad_order_direct() {
    assert_eq!(
        exec_err("depset(direct = ['a'], order='non_existing')"),
        Err("Invalid order: non_existing".into())
    );
}

#[test]
fn test_empty_generic_type() {
    assert_eq!(elem_type("s = depset()", "s"), "empty");
}

#[test]
fn test_homogeneous_generic_type() {
    assert_eq!(
        elem_type("s = depset(direct = ['a', 'b', 'c'])", "s"),
        "string"
    );
}

#[test]
fn test_homogeneous_generic_type_direct() {
    assert_eq!(
        elem_type("s = depset(direct = ['a', 'b', 'c'], transitive = [])", "s"),
        "string"
    );
}

#[test]
fn test_homogeneous_generic_type_transitive() {
    assert_eq!(
        elem_type(
            "s = depset(direct = ['a', 'b', 'c'], transitive = [depset(['x'])])",
            "s"
        ),
        "string"
    );
}

#[test]
fn test_transitive_incompatible_order() {
    assert_eq!(
        exec_err(
            "depset(direct = ['a', 'b'], order='postorder',\n       transitive = [depset(['c', 'd'], order='topological')])"
        ),
        Err("Order 'postorder' is incompatible with order 'topological'".into())
    );
}

#[test]
fn test_bad_generic_type() {
    assert_eq!(
        exec_err("depset(['a', 5])"),
        Err("cannot add an item of type 'int' to a depset of 'string'".into())
    );
}

#[test]
fn test_bad_generic_type_direct() {
    assert_eq!(
        exec_err("depset(direct = ['a', 5])"),
        Err("cannot add an item of type 'int' to a depset of 'string'".into())
    );
}

#[test]
fn test_bad_generic_type_transitive() {
    assert_eq!(
        exec_err("depset(['a', 'b'], transitive=[depset([1])])"),
        Err("cannot add an item of type 'int' to a depset of 'string'".into())
    );
}

#[test]
fn test_too_many_positionals() {
    // Java: "depset() accepts no more than 2 positional arguments but got 3"; text differs.
    assert!(exec_err("depset([], 'default', [])").is_err());
}

#[test]
fn test_transitive_order_direct() {
    assert_eq!(
        to_list("depset(direct=[], transitive=[depset(['a', 'b', 'c'])])"),
        r#"["a", "b", "c"]"#
    );
    assert_eq!(
        to_list("depset(direct=['a'], transitive = [depset(['b', 'c'])])"),
        r#"["b", "c", "a"]"#
    );
    assert_eq!(
        to_list("depset(direct=['a', 'b'], transitive = [depset(['c'])])"),
        r#"["c", "a", "b"]"#
    );
    assert_eq!(
        to_list("depset(direct=['a', 'b', 'c'], transitive = [depset([])])"),
        r#"["a", "b", "c"]"#
    );
}

#[test]
fn test_incompatible_union() {
    // Java: "unsupported binary operation: depset + list" (text differs).
    assert!(exec_err("depset([]) + ['a']").is_err());
    assert!(exec_err("depset([]) | ['a']").is_err());
}

#[test]
fn test_to_string() {
    assert_eq!(
        eval_expr("str(depset([3, 4, 5], transitive = [depset([2, 4, 6])]))"),
        Ok(r#""depset([2, 4, 6, 3, 5])""#.into())
    );
}

#[test]
fn test_to_string_with_order() {
    assert_eq!(
        eval_expr(
            "str(depset([3, 4, 5], transitive = [depset([2, 4, 6])], order = 'topological'))"
        ),
        Ok(r#""depset([3, 5, 6, 4, 2], order = \"topological\")""#.into())
    );
}

#[test]
fn test_to_list_for_starlark() {
    assert_eq!(
        to_list("depset([3, 4, 5], transitive = [depset([2, 4, 6])])"),
        "[2, 4, 6, 3, 5]"
    );
}

#[test]
fn test_depset_is_not_iterable() {
    for src in [
        "list(depset(['a', 'b']))",
        "max(depset([1, 2, 3]))",
        "1 in depset([1, 2, 3])",
        "sorted(depset(['a', 'b']))",
        "tuple(depset(['a', 'b']))",
        "[x for x in depset()]",
        "len(depset(['a']))",
    ] {
        assert!(exec_err(&format!("x = {src}")).is_err(), "{src}");
    }
}

#[test]
fn test_order_compatibility() {
    let orders = ["default", "postorder", "topological", "preorder"];
    for first in orders {
        for second in orders {
            let src = format!(
                "s1 = depset(['1', '11'], order = '{first}')\n\
                 s2 = depset(['2', '22'], order = '{second}')\n\
                 x = depset(transitive = [s1, s2], order = '{first}')\n"
            );
            let compatible = exec(&src).is_ok();
            let want = first == "default" || second == "default" || first == second;
            assert_eq!(compatible, want, "{first} {second}");
        }
    }
}

#[test]
fn test_mutable_depset_elements_desired_behavior() {
    for (src, want) in [
        (
            "depset([[1,2,3]])",
            "depset elements must not be mutable values",
        ),
        (
            "depset(direct=[[1,2,3]])",
            "depset elements must not be mutable values",
        ),
        (
            "depset([struct(a=[])])",
            "depset elements must not be mutable values",
        ),
        (
            "depset(direct=[struct(a=[])])",
            "depset elements must not be mutable values",
        ),
        ("depset([{}])", "depset elements must not be mutable values"),
        (
            "depset(direct=[{}])",
            "depset elements must not be mutable values",
        ),
        (
            "depset([struct(a={})])",
            "depset elements must not be mutable values",
        ),
        (
            "depset(direct=[struct(a={})])",
            "depset elements must not be mutable values",
        ),
    ] {
        assert_eq!(exec_err(&format!("x = {src}")), Err(want.into()), "{src}");
    }
}

#[test]
fn test_frozen_list_element() {
    // Java: a frozen list is immutable but still "depsets cannot contain items of type 'list'";
    // a tuple holding it is accepted.
    let mut loads = LoadMap::new();
    let lib = exec("x = []").unwrap();
    loads.insert(":lib.bzl", lib);
    let (r, _) = common::exec_with(
        // Java also accepts depset([(x,)]); starlark-rust lists are never hashable, so that
        // fails here with "Value of type `list` is not hashable" (known difference).
        "load(':lib.bzl', 'x')\nbad = depset([x])\n",
        StarlarkSemantics::java_default(),
        loads,
    );
    assert_eq!(
        r.unwrap_err().message,
        "depsets cannot contain items of type 'list'"
    );
}

#[test]
fn test_constructor_depth_limit() {
    let setup = "def create_depset(depth):\n  x = depset([0])\n  for i in range(1, depth):\n    x = depset([i], transitive = [x])\n";
    assert!(exec(&format!("{setup}r = create_depset(3000)\n")).is_ok());
    assert_eq!(
        exec_err(&format!("{setup}r = create_depset(4000)\n")),
        Err("depset depth 3501 exceeds limit (3500)".into())
    );
    let sem = StarlarkSemantics {
        nested_set_depth_limit: 100,
        ..StarlarkSemantics::java_default()
    };
    let (r, _) = common::exec_with(
        &format!("{setup}r = create_depset(99)\n"),
        sem.clone(),
        LoadMap::new(),
    );
    assert!(r.is_ok());
    let (r, _) = common::exec_with(
        &format!("{setup}r = create_depset(1000)\n"),
        sem,
        LoadMap::new(),
    );
    assert_eq!(
        r.unwrap_err().message,
        "depset depth 101 exceeds limit (100)"
    );
}

// Java: DepsetTest.testElementTypeOf. PORT: Java's `ElementType.of(Class)` names a Java class;
// Blaze's element type is the type name of an element value, so the legal cases are depsets of
// such values. Not applicable: the classes no Starlark value has (`Float`, `Number`,
// `CharSequence`, `Object`, the test's local class `V`, the abstract `Sequence`,
// `StarlarkCallable` and `StarlarkIterable`), and `list` and `dict`, whose values a depset
// rejects (mutable).
#[test]
fn test_element_type_of() {
    // legal values
    assert_eq!(elem_type("s = depset(['a'])", "s"), "string");
    assert_eq!(elem_type("s = depset([1])", "s"), "int");
    assert_eq!(elem_type("s = depset([True])", "s"), "bool");
    // concrete classes that implement StarlarkValue
    assert_eq!(elem_type("s = depset([(1, 2)])", "s"), "tuple");
}

#[test]
fn test_set_comparison() {
    assert_eq!(
        exec_err("x = depset([1, 2]) < depset([3, 4])"),
        Err("unsupported comparison: depset <=> depset".into())
    );
}

#[test]
fn test_depset_direct_invalid_type() {
    assert_eq!(
        exec_err("depset(direct='hello')"),
        Err(
            "in call to depset(), parameter 'direct' got value of type 'string', want 'sequence or NoneType'"
                .into()
        )
    );
}

#[test]
fn test_empty_depset_interned_per_order() {
    let m = exec(
        "stable1 = depset()\nstable2 = depset()\npreorder1 = depset(order = 'preorder')\npreorder2 = depset(order = 'preorder')\n",
    )
    .unwrap();
    let same = |a: &str, b: &str| m.get(a).unwrap().value().ptr_eq(m.get(b).unwrap().value());
    assert!(same("stable1", "stable2"));
    assert!(same("preorder1", "preorder2"));
    assert!(!same("stable1", "preorder1"));
}

#[test]
fn test_single_non_empty_transitive_and_no_directs_unwrapped() {
    let m = exec(
        "inner = depset([1, 2, 3])\nouter = depset(transitive = [depset(), inner, depset()])\n",
    )
    .unwrap();
    let inner = m.get("inner").unwrap();
    let outer = m.get("outer").unwrap();
    assert!(inner.value().ptr_eq(outer.value()));
}

#[test]
fn test_single_non_empty_transitive_and_matching_direct_unwrapped() {
    let m = exec(
        "inner = depset([1])\nouter = depset([1], transitive = [depset(), inner, depset()])\n",
    )
    .unwrap();
    let inner = m.get("inner").unwrap();
    let outer = m.get("outer").unwrap();
    assert!(inner.value().ptr_eq(outer.value()));
}

#[test]
fn depset_survives_freezing_and_converts_to_nested_set() {
    // Not in Java: the Rust conversion to blaze_collect::NestedSet keeps to_list order.
    let m = exec(
        "a = depset(['x', 'y'])\nb = depset(['z'], transitive = [a], order = 'topological')\nc = depset(['w', 'x'], transitive = [a, depset(['q'])], order = 'preorder')\n",
    )
    .unwrap();
    for name in ["a", "b", "c"] {
        let v = m.get(name).unwrap();
        let d = Depset::from_value(v.value()).unwrap();
        let starlark: Vec<String> = d.to_list().unwrap().iter().map(|v| v.to_str()).collect();
        let ns = d
            .to_nested_set(&mut |v| Ok(v.unpack_str().unwrap().to_owned()))
            .unwrap();
        assert_eq!(*ns.to_list(), starlark, "{name}");
    }
}

// W4-analysis: to_nested_set_cached keeps Java's NestedSet identity across calls.
// Java: Depset.getSet returns the wrapped NestedSet; NestedSetBuilder.build returns a lone
// transitive set of the same order (NestedSetBuilder.java build), and sub-sets share their array.
#[test]
fn to_nested_set_cached_keeps_node_identity_across_calls() {
    use blaze_collect::NestedSet;

    let m = exec(
        "\
a = depset(['x', 'y'])
b = depset(['z'], transitive = [a])
c = depset(['w'], transitive = [a])
d = depset(transitive = [a])
",
    )
    .unwrap();
    let convert = |name: &str| -> NestedSet<String> {
        let v = m.get(name).unwrap();
        Depset::from_value(v.value())
            .unwrap()
            .to_nested_set_cached(&mut |e| Ok(e.unpack_str().unwrap().to_owned()))
            .unwrap()
    };
    let b1 = convert("b");
    let b2 = convert("b");
    assert_eq!(b1.node_id(), b2.node_id());
    let a = convert("a");
    let c = convert("c");
    let d = convert("d");
    // The same order and elements as the plain conversion.
    let plain = |name: &str| -> Vec<String> {
        let v = m.get(name).unwrap();
        Depset::from_value(v.value())
            .unwrap()
            .to_nested_set(&mut |e| Ok(e.unpack_str().unwrap().to_owned()))
            .unwrap()
            .to_list()
            .to_vec()
    };
    assert_eq!(b1.to_list().to_vec(), plain("b"));
    assert_eq!(c.to_list().to_vec(), plain("c"));
    assert_eq!(d.to_list().to_vec(), plain("d"));
    // `a`'s node is the one inside `b` and `c` (one sub-array, shared), and `d` is `a`'s set.
    let sub = |s: &NestedSet<String>| -> Vec<usize> {
        match s.children() {
            blaze_collect::nestedset::NestedSetChildren::Array(entries) => entries
                .into_iter()
                .filter_map(|e| match e {
                    blaze_collect::nestedset::NestedSetChild::Set(x) => Some(x.node_id()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    assert_eq!(sub(&b1), vec![a.node_id()]);
    assert_eq!(sub(&c), vec![a.node_id()]);
    assert_eq!(d.node_id(), a.node_id());
}

/// Review 2026-12-12 F-9: the cross-call memo pins the heap that owns a converted depset until
/// it is cleared, so no visited node can be freed (and its address taken by another depset
/// node, which would then get the first node's conversion) while its entry exists.
#[test]
fn depset_memo_pins_the_owner_heap() {
    let m = exec("s = depset(['a', 'b'], transitive = [depset(['c'])])").unwrap();
    let v = m.get("s").unwrap();
    let mut memo: DepsetMemo<String> = DepsetMemo::default();
    let set = Depset::from_value(v.value())
        .unwrap()
        .to_nested_set_with_memo(v.owner(), &mut memo, &mut |x| {
            Ok(x.unpack_str().unwrap().to_owned())
        })
        .unwrap();
    assert_eq!(*set.to_list(), ["c", "a", "b"]);
    assert!(!memo.is_empty());
    let owner = v.owner().clone();
    // Every other holder of the heap goes away: the memo still pins it.
    drop(v);
    drop(m);
    assert!(memo.pins(&owner));
    memo.clear();
    assert!(!memo.pins(&owner));
    assert!(memo.is_empty());
}

/// The identity of a depset node is decided when it is made and moves with the node through the
/// collector's copy and through freeze; a dict keyed by the depset still finds it after the copy.
/// (blaze_starlark depset.rs module documentation, the identity contract.)
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:554 Depset.hashCode
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:559 Depset.equals
#[test]
fn depset_identity_moves_with_the_node_through_the_collector_and_freeze() {
    use starlark::environment::{GlobalsBuilder, Module};
    use starlark::eval::Evaluator;
    use starlark::syntax::{AstModule, Dialect};
    let globals = GlobalsBuilder::standard()
        .with(blaze_starlark::depset::register_depset)
        .build();
    let parse = |src: &str| AstModule::parse("t.bzl", src.to_owned(), &Dialect::Extended).unwrap();
    Module::with_temp_heap(|module| {
        let mut eval = Evaluator::new(&module);
        eval.eval_module(parse("d = depset([1, 2])\nk = {d: 1}\n"), &globals)
            .unwrap();
        let d = module.get("d").unwrap();
        let address_before = format!("{:?}", d.identity());
        let before = Depset::from_value(d).unwrap().identity();
        // The collector runs between top-level statements once the heap has grown past its
        // threshold (starlark-rust `possible_gc`, 100 kB at first): grow it, drop the garbage,
        // and run one more statement.
        eval.eval_module(
            parse("x = [str(i) for i in range(20000)]\nx = None\ny = 1\n"),
            &globals,
        )
        .unwrap();
        let d = module.get("d").unwrap();
        assert_ne!(
            format!("{:?}", d.identity()),
            address_before,
            "the collector copied the node"
        );
        assert_eq!(Depset::from_value(d).unwrap().identity(), before);
        eval.eval_module(parse("r = k.get(d, 0)\ns = d == d\n"), &globals)
            .unwrap();
        assert_eq!(module.get("r").unwrap().unpack_i32(), Some(1));
        drop(eval);
        let frozen = module.freeze().unwrap();
        let d = frozen.get("d").unwrap();
        assert_eq!(Depset::from_value(d.value()).unwrap().identity(), before);
    });
}

/// A second element type of one depset (Java: one `NestedSet` object, `getSet` of any class
/// returns it): every converted set object, cached or not, has the depset's identity, and another
/// depset's sets do not (review finding N-8, docs/reviews/2026-12-13-performance-commits-recheck4.md).
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:207 Depset.getSet
#[test]
fn every_element_type_of_one_depset_has_the_depset_identity() {
    #[derive(Clone, PartialEq, Eq, Hash)]
    struct Other(String);
    let m = exec("d = depset(['a', 'b'])\ne = depset(['a', 'b'])\n").unwrap();
    let dv = m.get("d").unwrap();
    let d = Depset::from_value(dv.value()).unwrap();
    let strings = d
        .to_nested_set_cached(&mut |v| Ok(v.unpack_str().unwrap().to_owned()))
        .unwrap();
    let others = d
        .to_nested_set_cached(&mut |v| Ok(Other(v.unpack_str().unwrap().to_owned())))
        .unwrap();
    let uncached = d
        .to_nested_set(&mut |v| Ok(v.unpack_str().unwrap().to_owned()))
        .unwrap();
    assert_eq!(strings.identity(), d.identity());
    assert_eq!(others.identity(), d.identity());
    assert_eq!(uncached.identity(), d.identity());
    let ev = m.get("e").unwrap();
    let e = Depset::from_value(ev.value()).unwrap();
    let e_strings = e
        .to_nested_set_cached(&mut |v| Ok(v.unpack_str().unwrap().to_owned()))
        .unwrap();
    assert_ne!(e_strings.identity(), d.identity());
    assert_ne!(e.identity(), d.identity());
}

/// `name`'s depset converted to strings, cached (`getSet`) or not.
fn strings_of(
    m: &starlark::environment::FrozenModule,
    name: &str,
    cached: bool,
) -> blaze_collect::NestedSet<String> {
    let v = m.get(name).unwrap();
    let d = Depset::from_value(v.value()).unwrap();
    let mut f = |x: starlark::values::Value| -> starlark::Result<String> {
        Ok(x.unpack_str().unwrap().to_owned())
    };
    if cached {
        d.to_nested_set_cached(&mut f).unwrap()
    } else {
        d.to_nested_set(&mut f).unwrap()
    }
}

/// `name`'s elements as Starlark lists them.
fn starlark_list(m: &starlark::environment::FrozenModule, name: &str) -> Vec<String> {
    let v = m.get(name).unwrap();
    Depset::from_value(v.value())
        .unwrap()
        .to_list()
        .unwrap()
        .into_iter()
        .map(|x| x.unpack_str().unwrap().to_owned())
        .collect()
}

/// Review N-9 (docs/reviews/2026-12-13-performance-commits-recheck5.md): a children array that
/// holds one nested array twice converts with it twice. Java adds each transitive member's array
/// as it comes (NestedSet.java:236), so `depset(transitive = [d, e])`, `e` another order over `d`'s
/// array, has children `[A, A]`. Before the repair the conversion's builder kept one and the set
/// took `A` itself as its children.
// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:236 NestedSet.<init>
#[test]
fn depset_holding_one_array_twice_converts_with_it_twice() {
    use blaze_collect::nestedset::{NestedSetChild, NestedSetChildren};
    let m = exec(
        "d = depset(['a', 'b'])\n\
         e = depset(transitive = [d], order = 'postorder')\n\
         z = depset(transitive = [d, e])\n",
    )
    .unwrap();
    for cached in [true, false] {
        let z = strings_of(&m, "z", cached);
        let NestedSetChildren::Array(entries) = z.children() else {
            panic!("z's children are not an array (cached: {cached})");
        };
        let ids: Vec<usize> = entries
            .iter()
            .map(|entry| match entry {
                NestedSetChild::Set(s) => s.node_id(),
                NestedSetChild::Leaf(e) => panic!("leaf {e} in z's array (cached: {cached})"),
            })
            .collect();
        assert_eq!(ids.len(), 2, "cached: {cached}");
        assert_eq!(ids[0], ids[1], "cached: {cached}");
        if cached {
            assert_eq!(ids[0], strings_of(&m, "d", true).node_id());
        }
        assert_eq!(z.to_list().to_vec(), starlark_list(&m, "z"));
    }
    // Every order: the converted set lists what the depset lists.
    for order in ["default", "postorder", "preorder", "topological"] {
        let m = exec(&format!(
            "d = depset(['a', 'b'], order = '{order}')\n\
             e = depset(transitive = [d])\n\
             z = depset(['c'], transitive = [d, e, depset(['b', 'f'], order = '{order}')], order = '{order}')\n"
        ))
        .unwrap();
        for cached in [true, false] {
            assert_eq!(
                strings_of(&m, "z", cached).to_list().to_vec(),
                starlark_list(&m, "z"),
                "{order}, cached: {cached}"
            );
        }
    }
}

/// Review N-10 (same report): a depset over the array of a depset of an incompatible order
/// converts. `depset()` checks only its direct transitive members (Order.java:185-187), so `z`
/// (postorder) may hold the array of `x` (preorder) through `y` (default order); Java's set was
/// made when the depset was. Before the repair every conversion panicked with "Order mismatch:
/// preorder != postorder".
// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:253 NestedSet.<init>
#[test]
fn depset_over_the_array_of_an_incompatible_order_converts() {
    let m = exec(
        "x = depset(['a', 'b'], order = 'preorder')\n\
         y = depset(transitive = [x])\n\
         z = depset(transitive = [y], order = 'postorder')\n\
         w = depset(['c'], transitive = [y], order = 'postorder')\n",
    )
    .unwrap();
    for name in ["z", "w"] {
        for cached in [true, false] {
            assert_eq!(
                strings_of(&m, name, cached).to_list().to_vec(),
                starlark_list(&m, name),
                "{name}, cached: {cached}"
            );
        }
    }
}

/// Review T-1 (docs/reviews/2026-12-13-depset-conversion-n9-n10.md): the filtered conversion over the
/// array of a depset of an incompatible order. `Filtered` is an element type of its own, so no
/// set cached by another conversion answers the call (the cache is keyed by element type), and
/// `v` reaches the preorder part `x` twice (through `y`, which shares `x`'s array, and inside
/// `y2`'s array), so the second reach is answered by the filtered memo of `x` and is given the
/// node's order again. Before the repair the conversion panicked with "Order mismatch: preorder
/// != postorder".
// PORT: the filtered conversion has no Java counterpart (performance, d52c52e1); its result
// must equal the depset's own expansion (Depset.toList).
#[test]
fn depset_filtered_over_the_array_of_an_incompatible_order_converts() {
    #[derive(Clone, PartialEq, Eq, Hash, Debug)]
    struct Filtered(String);
    let m = exec(
        "x = depset(['a', 'b'], order = 'preorder')\n\
         y = depset(transitive = [x])\n\
         y2 = depset(['d'], transitive = [x])\n\
         z = depset(transitive = [y], order = 'postorder')\n\
         w = depset(['c'], transitive = [y], order = 'postorder')\n\
         v = depset(['e'], transitive = [y, y2], order = 'postorder')\n",
    )
    .unwrap();
    for name in ["z", "w", "v"] {
        let value = m.get(name).unwrap();
        let filtered = Depset::from_value(value.value())
            .unwrap()
            .to_nested_set_filtered_cached(&mut |x| {
                Ok(Some(Filtered(x.unpack_str().unwrap().to_owned())))
            })
            .unwrap();
        let expected: Vec<Filtered> = starlark_list(&m, name).into_iter().map(Filtered).collect();
        assert_eq!(filtered.to_list().to_vec(), expected, "{name}, filtered");
    }
}
