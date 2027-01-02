//! One test per entry of third_party/starlark-rust/PATCHES.md. Expected values come from Bazel
//! 9.3.2 (oracle runs or the Java source cited in each patch).

use starlark::environment::Module;
use starlark::eval::Evaluator;
use starlark::syntax::AstModule;
use starlark_conformance::dialect;
use starlark_conformance::harness::bare_message;

/// Evaluates `src` (Bazel universe, recursion forbidden) on a big-stack thread; returns repr of
/// `r` or the error message.
fn eval(src: &'static str) -> Result<String, String> {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let globals = dialect::bazel_universe();
            let ast = AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect())
                .map_err(|e| bare_message(&e))?;
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.set_forbid_recursion(true);
                e.eval_module(ast, &globals).map_err(|e| bare_message(&e))?;
                Ok(module.get("r").map(|v| v.to_repr()).unwrap_or_default())
            })
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn patch_0001_left_shift_overflow() {
    assert_eq!(
        eval("r = (1 << 31, 2 << 31, -1 << 31, (1 << 62) - (2 << 31) + 1 == 0x3fffffff00000001)"),
        Ok("(2147483648, 4294967296, -2147483648, True)".into())
    );
    assert_eq!(eval("r = 1 << 511 > 0"), Ok("True".into()));
    assert_eq!(
        eval("r = 1 << 512"),
        Err("shift count too large: 512".into())
    );
}

#[test]
fn patch_0002_allocation_limits() {
    assert_eq!(
        eval("r = [1, 2, 3] * (1 << 30)"),
        Err("excessive repeat (3 * 1073741824 elements)".into())
    );
    assert_eq!(
        eval("r = (1, 2) * (1 << 30)"),
        Err("excessive repeat (2 * 1073741824 elements)".into())
    );
    assert_eq!(
        eval("r = 'abc' * (1 << 30)"),
        Err("excessive repeat (3 * 1073741824 characters)".into())
    );
    assert_eq!(
        eval("x = []\nx.extend(range((1 << 31) - 1))\nr = x"),
        Err("excessive capacity requested (0 + 2147483647 elements)".into())
    );
    assert_eq!(eval("r = len([1] * 1000)"), Ok("1000".into()));
}

#[test]
fn patch_0002_nesting_depth_guards() {
    // repr of a very deep value no longer overflows the native stack.
    let src = "def deep():\n    d = None\n    for i in range(100000):\n        d = [d]\n    return d\nr = len(str(deep())) > 0";
    assert_eq!(eval(src), Ok("True".into()));
}

#[test]
fn patch_0003_raw_string_keeps_backslash() {
    assert_eq!(
        eval(r#"r = (len(r"\""), r"a\'b", r'\'')"#),
        Ok(r#"(2, "a\\'b", "\\'")"#.into())
    );
}

#[test]
fn patch_0004_recursion_check() {
    assert_eq!(
        eval("def f(n):\n    return 0 if n == 0 else f(n - 1)\nr = f(3)"),
        Err("function 'f' called recursively".into())
    );
    // Mutual recursion and recursion through a lambda closure.
    assert_eq!(
        eval("def a(n):\n    return b(n)\ndef b(n):\n    return a(n)\nr = a(1)"),
        Err("function 'a' called recursively".into())
    );
    // Calling the same function twice in sequence is not recursion.
    assert_eq!(
        eval("def g(x):\n    return x + 1\ndef h():\n    return g(g(1))\nr = h()"),
        Ok("3".into())
    );
    // Without the flag (starlark-rust default) recursion is allowed.
    let globals = dialect::bazel_universe();
    let ast = AstModule::parse(
        "t.bzl",
        "def f(n):\n    return 0 if n == 0 else f(n - 1)\nr = f(3)".to_owned(),
        &dialect::bzl_dialect(),
    )
    .unwrap();
    Module::with_temp_heap(|module| {
        let mut e = Evaluator::new(&module);
        e.eval_module(ast, &globals).unwrap();
    });
}

/// Java StringModule.elems returns `StarlarkList.wrap(null, ...)`: an immutable list, so slicing,
/// indexing and `len` work (rules_python's parse_requirements_txt does `content.elems()[:]`).
#[test]
fn patch_0005_elems_list() {
    let ok = |src: &'static str, want: &str| {
        assert_eq!(eval_with_probe(src), Ok(want.to_owned()), "{src}");
    };
    ok(
        "x = 'abc'.elems()\nr = (type(x), x, len(x), x[1], x[1:], list_is_immutable(x))",
        r#"("list", ["a", "b", "c"], 3, "b", ["b", "c"], True)"#,
    );
    ok(
        "y = 'ab'.elems()[:]\ny.append('c')\nr = (y, ''.elems(), list_is_immutable(y))",
        r#"(["a", "b", "c"], [], False)"#,
    );
    assert_eq!(
        eval_with_probe("x = 'ab'.elems()\nx.append('c')\nr = x"),
        Err("trying to mutate a frozen list value".to_owned())
    );
}

/// Java StringModule.split/rsplit (StringModule.java:387, 426): `sep` required and nameable,
/// `maxsplit` nameable (negative: no limit), "Empty separator"; replace (StringModule.java:338):
/// a negative count means no limit.
#[test]
fn patch_0005_split_and_replace() {
    assert_eq!(
        eval(
            "r = ('a.b.c'.split(sep = '.', maxsplit = 1), 'a.b.c'.rsplit(sep = '.', maxsplit = 1), 'a-b-c'.split('-', -1), 'a-b-c'.rsplit('-', 0))"
        ),
        Ok(r#"(["a", "b.c"], ["a.b", "c"], ["a", "b", "c"], ["a-b-c"])"#.into())
    );
    assert_eq!(eval("r = 'abc'.rsplit('')"), Err("Empty separator".into()));
    assert_eq!(eval("r = 'abc'.split('')"), Err("Empty separator".into()));
    // Java has no whitespace split: `sep` is mandatory.
    assert!(eval("r = 'a b'.split()").is_err());
    assert_eq!(
        eval(
            "r = ('banana'.replace('a', 'o', -2), 'banana'.replace('a', 'o', 2), 'abc'.replace('', '-', 2))"
        ),
        Ok(r#"("bonono", "bonona", "-a-bc")"#.into())
    );
}

/// Java StarlarkSet (StarlarkSet.java:216 repr, 389-785 methods) and Eval.inplaceBinaryOp
/// (Eval.java:498-536).
#[test]
fn patch_0007_set_semantics() {
    assert_eq!(
        eval("r = (repr(set()), str(set([1])))"),
        Ok(r#"("set()", "set([1])")"#.into())
    );
    // Augmented assignment mutates the left set in place (aliases see it).
    assert_eq!(
        eval(
            "s = set([1, 2])\nt = s\ns |= set([3])\ns &= set([1, 3])\ns ^= set([3, 4])\ns -= set([4])\nt.add(9)\nr = (t, s)"
        ),
        Ok("(set([1, 9]), set([1, 9]))".into())
    );
    assert_eq!(
        eval("s = set([1])\nt = s\ns |= [2]\nr = t"),
        Err("unsupported binary operation: set | list".into())
    );
    // Variadic methods; dicts contribute keys.
    assert_eq!(
        eval(
            "s = set([1, 2, 3])\nr = (s.union([4], {5: 0}), s.intersection([1, 2], [2, 3]), s.difference([1], [3]), s.union())"
        ),
        Ok("(set([1, 2, 3, 4, 5]), set([2]), set([2]), set([1, 2, 3]))".into())
    );
    assert_eq!(
        eval(
            "s = set([1, 2, 3, 4])\ns.update([5], [6])\ns.intersection_update([1, 2, 3, 5, 6], [2, 3, 5, 6])\ns.difference_update([2], [6])\ns.symmetric_difference_update([3, 7])\nr = s"
        ),
        Ok("set([5, 7])".into())
    );
    assert_eq!(
        eval(
            "s = set([1, 2])\nr = (s.isdisjoint([3]), s.isdisjoint([2]), s.issubset(range(3)), s.issuperset((1,)))"
        ),
        Ok("(True, False, True, True)".into())
    );
    // pop removes the first element (insertion order).
    assert_eq!(
        eval("s = set([3, 1, 2])\nr = (s.pop(), s.pop(), s)"),
        Ok("(3, 1, set([2]))".into())
    );
    assert_eq!(eval("r = set().pop()"), Err("set is empty".into()));
    assert_eq!(
        eval("r = set().remove(1)"),
        Err("element 1 not found in set".into())
    );
    assert_eq!(
        eval("r = set().update(1)"),
        Err(
            "for update argument got value of type 'int', want a collection of hashable elements"
                .into()
        )
    );
    assert_eq!(
        eval("r = set().issubset('ab')"),
        Err("for issubset argument got value of type 'string', want a collection of hashable elements".into())
    );
}

/// Java StarlarkFloat.format (StarlarkFloat.java:120), Printer.formatWithList
/// (Printer.java:353-400), StarlarkInt.compareIntAndDouble (StarlarkInt.java:756),
/// StarlarkInt.toFiniteDouble (StarlarkInt.java:376), division texts (StarlarkFloat.java:213-229).
#[test]
fn patch_0008_floats() {
    assert_eq!(
        eval("r = [str(x) for x in (0.0, -0.0, 0.1, 1.0, 1e16, 1e17, 1.23e45, 1e-4, 1e-5, 1.5557538194652854e-61, 123456789.125)]"),
        Ok(r#"["0.0", "-0.0", "0.1", "1.0", "10000000000000000.0", "1e+17", "1.23e+45", "0.0001", "1e-05", "1.5557538194652854e-61", "123456789.125"]"#.into())
    );
    assert_eq!(
        eval("r = ('%e' % 123, '%e' % -1.23e-45, '%f' % 1.23e45, '%f' % -1.23e-45, '%g' % 1.110, '%E' % 0.000999999949, '%f' % 0.0000009)"),
        Ok(r#"("1.230000e+02", "-1.230000e-45", "1230000000000000000000000000000000000000000000.000000", "-0.000000", "1.11", "9.999999E-04", "0.000001")"#.into())
    );
    assert_eq!(
        eval("r = ('%d' % 1.23e45, '%x' % 123.0, '%o' % -8, '%x' % -1, '%X' % (-1 << 40), '%x' % (-1 << 128))"),
        Ok(r#"("1229999999999999973814869011019624571608236032", "7b", "37777777770", "ffffffff", "FFFFFF0000000000", "-100000000000000000000000000000000")"#.into())
    );
    assert_eq!(
        eval("r = '%d' % float('nan')"),
        Err("got nan, want a finite number".into())
    );
    assert_eq!(
        eval("r = '%x' % 'a'"),
        Err("got string for '%x' format, want int or float".into())
    );
    // Exact int/float comparison.
    assert_eq!(
        eval(
            "r = (1.23e45 == 1229999999999999973814869011019624571608236032, 1.23e45 != 1229999999999999973814869011019624571608236033, float((1 << 53) + 1) != (1 << 53) + 1, (1 << 53) + 1 > float((1 << 53) + 1))"
        ),
        Ok("(True, True, True, True)".into())
    );
    assert_eq!(
        eval("r = float(1 << 500 << 500 << 100)"),
        Err("int too large to convert to float".into())
    );
    assert_eq!(
        eval("r = (1 << 500 << 500 << 100) + 0.0"),
        Err("int too large to convert to float".into())
    );
    assert_eq!(
        eval("r = 1.0 / (1 << 500 << 500 << 100)"),
        Err("int too large to convert to float".into())
    );
    assert_eq!(
        eval("r = 1.0 / 0"),
        Err("floating-point division by zero".into())
    );
    assert_eq!(eval("r = 1.0 // 0"), Err("integer division by zero".into()));
    assert_eq!(
        eval("r = 1.0 % 0"),
        Err("floating-point modulo by zero".into())
    );
    assert_eq!(eval("r = 1 // 0"), Err("integer division by zero".into()));
    assert_eq!(eval("r = 1 % 0"), Err("integer modulo by zero".into()));
    assert_eq!(
        eval("r = int(float('-inf'))"),
        Err("can't convert float -inf to int".into())
    );
}

/// Java BuiltinFunction (type `builtin_function_or_method`, repr BuiltinFunction.java:192) and
/// StarlarkFunction.repr (StarlarkFunction.java:222).
#[test]
fn patch_0009_function_type_and_repr() {
    assert_eq!(
        eval("def f():\n    pass\nr = (type(len), str(len), type([].clear), str([].clear), str({}.get), type(f), str(f), str(lambda: 0))"),
        Ok(r#"("builtin_function_or_method", "<built-in function len>", "builtin_function_or_method", "<built-in method clear of list value>", "<built-in method get of dict value>", "function", "<function f>", "<function lambda>")"#.into())
    );
    // Builtins are unhashable (StarlarkValue.checkHashable: not immutable); defs are hashable.
    assert!(eval("r = {len: 1}").is_err());
    assert_eq!(eval("def f():\n    pass\nr = len({f: 1})"), Ok("1".into()));
}

/// Java Printer.repr (Printer.java:191): a value met again while printing is `...`.
#[test]
fn patch_0031_cycle_repr() {
    assert_eq!(
        eval("x = [1, 2]\nx.append(x)\nd = {1: 2}\nd[3] = d\nr = (repr(x), str(d))"),
        Ok(r#"("[1, 2, ...]", "{1: 2, 3: ...}")"#.into())
    );
}

#[test]
fn patch_0006_list_pop_negative_index() {
    assert_eq!(
        eval("x = [1, 2, 3, 4]\nr = (x.pop(-1), x.pop(-3), x)"),
        Ok("(4, 1, [2, 3])".into())
    );
    assert!(eval("x = [1]\nr = x.pop(-2)").is_err());
}

/// A test value for patches 0013 and 0014: `probe()` has no attributes, its own unknown-field
/// message, and a reflected `|` that returns `("ror", lhs)`.
mod probe {
    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::environment::GlobalsBuilder;
    use starlark::eval::DefModule;
    use starlark::eval::Evaluator;
    use starlark::starlark_module;
    use starlark::starlark_simple_value;
    use starlark::values::Heap;
    use starlark::values::NoSerialize;
    use starlark::values::StarlarkValue;
    use starlark::values::Value;
    use starlark::values::none::NoneOr;
    use starlark::values::starlark_value;
    use starlark::values::tuple::AllocTuple;

    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    pub struct Probe;

    impl std::fmt::Display for Probe {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "probe")
        }
    }

    starlark_simple_value!(Probe);

    #[starlark_value(type = "probe")]
    impl<'v> StarlarkValue<'v> for Probe {
        fn get_attr_error_message(&self, attribute: &str) -> Option<String> {
            Some(format!(
                "'probe' value has no field or method '{attribute}'"
            ))
        }

        fn rbit_or(&self, lhs: Value<'v>, heap: Heap<'v>) -> Option<starlark::Result<Value<'v>>> {
            Some(Ok(heap.alloc(AllocTuple([heap.alloc("ror"), lhs]))))
        }
    }

    /// Patches 0026 and 0027: attributes, `[]` and `in` that fail or read the evaluator.
    /// `ok` is 1, `bad` fails, `marker` is the executing module's global `marker`; `x[i]` is
    /// `(i, marker)`; `v in x` fails for "bad", else is `v == marker`.
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    pub struct Fallible;

    impl std::fmt::Display for Fallible {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "fallible")
        }
    }

    starlark_simple_value!(Fallible);

    fn marker<'v>(eval: &Evaluator<'v, '_, '_>) -> Value<'v> {
        eval.module().get("marker").unwrap_or_else(Value::new_none)
    }

    #[starlark_value(type = "fallible")]
    impl<'v> StarlarkValue<'v> for Fallible {
        fn get_attr(&self, attribute: &str, _heap: Heap<'v>) -> Option<Value<'v>> {
            (attribute == "ok").then(|| _heap.alloc(1))
        }

        fn get_attr_fallible(
            &self,
            attribute: starlark::collections::Hashed<&str>,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> starlark::Result<Option<Value<'v>>> {
            match *attribute.key() {
                "bad" => Err(starlark::Error::new_other(anyhow::anyhow!(
                    "computing 'bad' failed"
                ))),
                "marker" => Ok(Some(marker(eval))),
                other => Ok(self.get_attr(other, eval.heap())),
            }
        }

        fn has_attr_fallible(
            &self,
            attribute: &str,
            _eval: &mut Evaluator<'v, '_, '_>,
        ) -> starlark::Result<bool> {
            match attribute {
                "bad" => Err(starlark::Error::new_other(anyhow::anyhow!(
                    "computing 'bad' failed"
                ))),
                other => Ok(other == "ok" || other == "marker"),
            }
        }

        fn at_with_eval(
            &self,
            index: Value<'v>,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> starlark::Result<Value<'v>> {
            let m = marker(eval);
            Ok(eval.heap().alloc(AllocTuple([index, m])))
        }

        fn is_in_with_eval(
            &self,
            other: Value<'v>,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> starlark::Result<bool> {
            if other.unpack_str() == Some("bad") {
                return Err(starlark::Error::new_other(anyhow::anyhow!(
                    "'bad' in fallible"
                )));
            }
            other.equals(marker(eval))
        }
    }

    #[starlark_module]
    pub fn globals(builder: &mut GlobalsBuilder) {
        fn probe() -> anyhow::Result<Probe> {
            Ok(Probe)
        }

        fn fallible() -> anyhow::Result<Fallible> {
            Ok(Fallible)
        }

        /// Patch 0016: Java `StarlarkList.immutableCopyOf(x)`.
        fn immutable_list<'v>(x: Value<'v>, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
            let elems: Vec<Value<'v>> = x.iterate(heap)?.collect();
            Ok(starlark::values::list::alloc_immutable_list(heap, &elems))
        }

        /// Patch 0016: `StarlarkList.isImmutable`, None for non-lists.
        fn list_is_immutable<'v>(x: Value<'v>) -> anyhow::Result<NoneOr<bool>> {
            Ok(NoneOr::from_option(
                starlark::values::list::list_is_immutable(x),
            ))
        }

        /// Patch 0018: Java `Dict.immutableCopyOf(x)`.
        fn immutable_dict<'v>(x: Value<'v>, heap: Heap<'v>) -> anyhow::Result<Value<'v>> {
            let d = starlark::values::dict::DictRef::from_value(x)
                .ok_or_else(|| anyhow::anyhow!("not a dict"))?;
            let content = d.iter_hashed().collect();
            Ok(starlark::values::dict::alloc_immutable_dict(
                heap,
                starlark::values::dict::Dict::new(content),
            ))
        }

        /// Patch 0063: Java `Dict.Builder.buildImmutableWithKeyTracking` of the entries of `x`.
        fn key_tracking_dict<'v>(x: Value<'v>, heap: Heap<'v>) -> anyhow::Result<Value<'v>> {
            let d = starlark::values::dict::DictRef::from_value(x)
                .ok_or_else(|| anyhow::anyhow!("not a dict"))?;
            let content = d.iter_hashed().collect();
            Ok(starlark::values::dict::alloc_immutable_key_tracking_dict(
                heap,
                starlark::values::dict::Dict::new(content),
            ))
        }

        /// Patch 0063: `ImmutableKeyTrackingDict.getAccessedKeys()`, None for other values.
        fn accessed_keys<'v>(x: Value<'v>) -> anyhow::Result<NoneOr<Vec<Value<'v>>>> {
            Ok(NoneOr::from_option(
                starlark::values::dict::dict_accessed_keys(x),
            ))
        }

        /// Patch 0064: whether the running evaluation's `extra` is visible from native code
        /// without the evaluator, and is the test's marker.
        fn current_extra_is_marker() -> anyhow::Result<NoneOr<bool>> {
            Ok(NoneOr::from_option(starlark::eval::with_current_extra(
                |extra| extra.map(|e| e.downcast_ref::<super::ExtraMarker>().is_some()),
            )))
        }

        /// Patch 0018: `Dict.isImmutable`, None for non-dicts.
        fn dict_is_immutable<'v>(x: Value<'v>) -> anyhow::Result<NoneOr<bool>> {
            Ok(NoneOr::from_option(
                starlark::values::dict::dict_is_immutable(x),
            ))
        }

        /// Patch 0025: Java `StarlarkSet.immutableCopyOf(x)`.
        fn immutable_set<'v>(x: Value<'v>, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
            let elems: Vec<Value<'v>> = x.iterate(heap)?.collect();
            starlark::values::set::alloc_immutable_set(heap, elems)
        }

        /// Patch 0025: `StarlarkSet.isImmutable`, None for non-sets.
        fn set_is_immutable<'v>(x: Value<'v>) -> anyhow::Result<NoneOr<bool>> {
            Ok(NoneOr::from_option(
                starlark::values::set::set_is_immutable(x),
            ))
        }

        /// Patch 0017: file name of the module `f` was defined in.
        fn def_module_file<'v>(f: Value<'v>) -> anyhow::Result<NoneOr<String>> {
            Ok(NoneOr::from_option(
                DefModule::of_function(f).map(|m| m.file_name().to_owned()),
            ))
        }

        /// Patch 0017: `(file, frozen)` of the `depth`-th innermost Starlark function's module.
        fn innermost_module<'v>(
            depth: i32,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> anyhow::Result<NoneOr<(String, bool)>> {
            Ok(NoneOr::from_option(
                eval.innermost_enclosing_def_module(depth as usize)
                    .map(|m| (m.file_name().to_owned(), m.is_frozen())),
            ))
        }

        /// Patch 0017: Java `fn.getModule().getGlobal(name)`.
        fn module_global<'v>(
            f: Value<'v>,
            name: &str,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> anyhow::Result<NoneOr<Value<'v>>> {
            Ok(NoneOr::from_option(
                DefModule::of_function(f).and_then(|m| m.get_global(name, eval)),
            ))
        }
    }
}

/// Like [`eval`], with `probe()` in the universe.
fn eval_with_probe(src: &'static str) -> Result<String, String> {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let (mut builder, _, _) = dialect::bazel_universe_builder();
            probe::globals(&mut builder);
            let globals = builder.build();
            let ast = AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect())
                .map_err(|e| bare_message(&e))?;
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.eval_module(ast, &globals).map_err(|e| bare_message(&e))?;
                Ok(module.get("r").map(|v| v.to_repr()).unwrap_or_default())
            })
        })
        .unwrap()
        .join()
        .unwrap()
}

/// Bazel: `Starlark.getattr` raises `Structure.getErrorMessageForUnknownField` (for `x.f` and
/// `getattr(x, "f")`).
#[test]
fn patch_0013_unknown_field_message() {
    assert_eq!(
        eval_with_probe("r = probe().foo"),
        Err("'probe' value has no field or method 'foo'".into())
    );
    assert_eq!(
        eval_with_probe("r = getattr(probe(), 'foo')"),
        Err("'probe' value has no field or method 'foo'".into())
    );
    assert_eq!(
        eval_with_probe("r = getattr(probe(), 'foo', 3)"),
        Ok("3".into())
    );
    // Values without the hook keep starlark-rust's text.
    assert!(
        eval_with_probe("r = [].foo")
            .unwrap_err()
            .contains("value has no field or method")
    );
}

/// Bazel EvalUtils.binaryOp: `x | y` falls back to `y`'s HasBinary.binaryOp(thisLeft = false)
/// when `x` (here a dict, int, list) does not support `|` with `y`; `dict |= y` too
/// (Eval.inplaceBinaryOp only merges dict |= map).
#[test]
fn patch_0014_reflected_bit_or() {
    assert_eq!(
        eval_with_probe("r = {'a': 1} | probe()"),
        Ok(r#"("ror", {"a": 1})"#.into())
    );
    assert_eq!(
        eval_with_probe("r = 1 | probe()"),
        Ok(r#"("ror", 1)"#.into())
    );
    assert_eq!(
        eval_with_probe("r = {'a': 1}\nr |= probe()"),
        Ok(r#"("ror", {"a": 1})"#.into())
    );
    assert_eq!(
        eval_with_probe("r = [1]\nr |= probe()"),
        Ok(r#"("ror", [1])"#.into())
    );
    // Unchanged: dict | dict, dict |= dict, and unsupported operands without a reflected form.
    assert_eq!(
        eval_with_probe("r = {'a': 1} | {'b': 2}"),
        Ok(r#"{"a": 1, "b": 2}"#.into())
    );
    assert_eq!(
        eval_with_probe("d = {'a': 1}\nr = d\nd |= {'b': 2}"),
        Ok(r#"{"a": 1, "b": 2}"#.into())
    );
    assert!(eval_with_probe("r = {'a': 1} | 1").is_err());
    assert!(eval_with_probe("r = probe() | 1").is_err());
}

/// Bazel StarlarkSet.immutableCopyOf / iteration of a `Set` without a thread.
#[test]
fn patch_0015_alloc_set() {
    use starlark::values::set::SetRef;
    use starlark::values::set::alloc_set;
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let items = vec![heap.alloc("b"), heap.alloc("a"), heap.alloc("b")];
        let set = alloc_set(heap, items).unwrap();
        assert_eq!(set.to_repr(), r#"set(["b", "a"])"#);
        let r = SetRef::from_value(set).unwrap();
        assert_eq!(r.len(), 2);
        assert!(!r.is_empty());
        let elems: Vec<String> = r.iter().map(|v| v.to_repr()).collect();
        assert_eq!(elems, vec![r#""b""#, r#""a""#]);
        assert!(
            alloc_set(
                heap,
                vec![heap.alloc(starlark::values::list::AllocList([1]))]
            )
            .is_err()
        );
        assert!(SetRef::from_value(heap.alloc("x")).is_none());
    });
}

/// Java StarlarkList.immutableCopyOf (ImmutableStarlarkList): reads like a list, every mutation
/// fails with Starlark.checkMutable's "trying to mutate a frozen list value", isImmutable is true
/// without looking at the elements, and it stays unhashable ("Even a frozen list is unhashable").
#[test]
fn patch_0016_immutable_list() {
    let base = "x = immutable_list([3, [1], 2])\n";
    let ok = |body: &str, want: &str| {
        let src: &'static str = Box::leak(format!("{base}{body}").into_boxed_str());
        assert_eq!(eval_with_probe(src), Ok(want.to_owned()), "{body}");
    };
    let fails = |body: &str, want: &str| {
        let src: &'static str = Box::leak(format!("{base}{body}").into_boxed_str());
        assert_eq!(eval_with_probe(src), Err(want.to_owned()), "{body}");
    };
    ok(
        "r = (type(x), repr(x), str(x), len(x), x[1], x[-1], x[1:], 2 in x, x == [3, [1], 2], [3, [1], 2] == x)",
        r#"("list", "[3, [1], 2]", "[3, [1], 2]", 3, [1], 2, [[1], 2], True, True, True)"#,
    );
    ok("r = [e for e in x] + x", "[3, [1], 2, 3, [1], 2]");
    ok(
        "r = (sorted([3, 1, 2]), x * 2, list(x), list_is_immutable(x))",
        "([1, 2, 3], [3, [1], 2, 3, [1], 2], [3, [1], 2], True)",
    );
    // Copies are ordinary mutable lists.
    ok(
        "y = x + []\ny.append(1)\nr = (y, list_is_immutable(y), list_is_immutable(x[:]))",
        "([3, [1], 2, 1], False, False)",
    );
    // Elements keep their own mutability (Java copies references).
    ok("x[1].append(5)\nr = x", "[3, [1, 5], 2]");
    for m in [
        "x.append(1)",
        "x.extend([1])",
        "x.insert(0, 1)",
        "x.pop()",
        "x.remove(2)",
        "x.clear()",
        "x[0] = 1",
        "x += [1]",
    ] {
        fails(m, "trying to mutate a frozen list value");
    }
    fails("r = {x: 1}", "unhashable type: 'list'");
    ok(
        "r = (list_is_immutable([1]), list_is_immutable((1,)), list_is_immutable(immutable_list([])))",
        "(False, None, True)",
    );
}

/// Java StarlarkFunction.getModule / Module.ofInnermostEnclosingStarlarkFunction: a function's
/// module is where its `def` ran (closures made by a loaded function belong to the loaded
/// module); the toplevel of the executing module counts as a Starlark function. `f`, `g` and `g2`
/// (`return` of a call) are inlined by starlark-rust's optimizer; `k` is not.
#[test]
fn patch_0017_def_module() {
    use starlark::environment::FrozenModule;
    use starlark::eval::ReturnFileLoader;
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let (mut builder, _, _) = dialect::bazel_universe_builder();
            probe::globals(&mut builder);
            let globals = builder.build();
            let run = |file: &str, src: &str, loads: &[(&str, &FrozenModule)]| {
                let ast = AstModule::parse(file, src.to_owned(), &dialect::bzl_dialect())
                    .map_err(|e| bare_message(&e))
                    .unwrap();
                Module::with_temp_heap(|module| {
                    let loader = ReturnFileLoader { modules: &loads.iter().copied().collect() };
                    let mut e = Evaluator::new(&module);
                    e.set_loader(&loader);
                    e.eval_module(ast, &globals).map_err(|e| bare_message(&e)).unwrap();
                    drop(e);
                    let r = module.get("r").map(|v| v.to_repr()).unwrap_or_default();
                    anyhow::Ok((r, module.freeze()?))
                })
                .unwrap()
            };
            let (r, a) = run(
                "a.bzl",
                r#"
def f():
    return innermost_module(0)
def make():
    return lambda: innermost_module(0)
def g():
    return (innermost_module(0), innermost_module(1), innermost_module(2))
def g2():
    return g()
def k():
    x = innermost_module(0)
    return (x, innermost_module(1))
def _private():
    pass
r = (def_module_file(f), f(), innermost_module(0), module_global(f, "f") == f, module_global(f, "_private") == _private, module_global(f, "nope"))
"#,
                &[],
            );
            assert_eq!(
                r,
                r#"("a.bzl", ("a.bzl", False), ("a.bzl", False), True, True, None)"#
            );
            let (r, _) = run(
                "b.bzl",
                r#"
load("a.bzl", "f", "g", "g2", "k", "make")
def h():
    return g()
c = make()
r = (def_module_file(f), def_module_file(c), def_module_file(h), def_module_file(len), def_module_file(1),
     f(), c(), h(), innermost_module(0), innermost_module(1),
     module_global(f, "f") == f, module_global(f, "make") == make, module_global(c, "f") == f,
     module_global(h, "h") == h, module_global(f, "h"),
     g2(), k())
"#,
                &[("a.bzl", &a)],
            );
            assert_eq!(
                r,
                concat!(
                    r#"("a.bzl", "a.bzl", "b.bzl", None, None, "#,
                    r#"("a.bzl", True), ("a.bzl", True), "#,
                    r#"(("a.bzl", True), ("b.bzl", False), ("b.bzl", False)), "#,
                    r#"("b.bzl", False), None, "#,
                    r#"True, True, True, True, None, "#,
                    r#"(("a.bzl", True), ("a.bzl", True), ("b.bzl", False)), "#,
                    r#"(("a.bzl", True), ("b.bzl", False)))"#
                )
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Java Dict.immutableCopyOf: reads like a dict; every mutation fails with Starlark.checkMutable's
/// "trying to mutate a frozen dict value" (checked before the key lookup, as in Dict.pop);
/// isImmutable is true without looking at keys or values (Dict.isImmutable: mutability frozen);
/// still unhashable ("Even a frozen dict is unhashable").
#[test]
fn patch_0018_immutable_dict() {
    let run = |body: &str| {
        let src: &'static str = Box::leak(
            format!("d = immutable_dict({{'a': [1], 2: 'b'}})\ndef f():\n    {body}\nf()\n")
                .into_boxed_str(),
        );
        eval_with_probe(src)
    };
    let ok = |body: &str, want: &str| {
        let src: &'static str =
            Box::leak(format!("d = immutable_dict({{'a': [1], 2: 'b'}})\n{body}").into_boxed_str());
        assert_eq!(eval_with_probe(src), Ok(want.to_owned()), "{body}");
    };
    ok(
        "r = (type(d), repr(d), len(d), d['a'], d.get(2), d.get(3, 0), 'a' in d, 3 in d, d == {'a': [1], 2: 'b'}, {2: 'b', 'a': [1]} == d)",
        r#"("dict", "{\"a\": [1], 2: \"b\"}", 2, [1], "b", 0, True, False, True, True)"#,
    );
    ok(
        "r = (d.keys(), d.values(), d.items(), [k for k in d], dict(d), d | {3: 4}, dict_is_immutable(d))",
        r#"(["a", 2], [[1], "b"], [("a", [1]), (2, "b")], ["a", 2], {"a": [1], 2: "b"}, {"a": [1], 2: "b", 3: 4}, True)"#,
    );
    // Copies are mutable; values keep their own mutability.
    ok(
        "e = dict(d)\ne[5] = 6\nd['a'].append(2)\nr = (d, e, dict_is_immutable(e), dict_is_immutable({}), dict_is_immutable(immutable_dict({})), dict_is_immutable([]))",
        r#"({"a": [1, 2], 2: "b"}, {"a": [1, 2], 2: "b", 5: 6}, False, False, True, None)"#,
    );
    for m in [
        "d['c'] = 1",
        "d['a'] = 1",
        "d.update({'c': 1})",
        "d.update()",
        "d.pop('a')",
        "d.pop('zz', 0)",
        "d.popitem()",
        "d.setdefault('c', 1)",
        "d.setdefault('a')",
        "d.clear()",
        "x = d\n    x |= {'c': 1}",
        "x = d\n    x |= x",
    ] {
        assert_eq!(
            run(m),
            Err("trying to mutate a frozen dict value".to_owned()),
            "{m}"
        );
    }
    assert!(
        eval_with_probe("r = {immutable_dict({1: 2}): 1}")
            .unwrap_err()
            .contains("unhashable type")
    );
}

/// Java Dict.get / Dict.setdefault / Dict.pop: `default` is `named = true`; `key` is positional.
#[test]
fn patch_0019_dict_named_default() {
    assert_eq!(
        eval_with_probe(
            "d = {'a': 1}\nr = (d.get('b', default = 2), d.get('a', default = 2), d.setdefault('c', default = 3), d.pop('a', default = 4), d)"
        ),
        Ok(r#"(2, 1, 3, 1, {"c": 3})"#.to_owned())
    );
    assert!(eval_with_probe("r = {}.get(key = 'a')").is_err());
}

/// Parses `src` with Bazel 9.3.2's default type syntax mode (`DialectTypes::ParseOnly`:
/// FileOptions allowTypeSyntax, no resolveTypeSyntax, tolerateInvalidTypeExpressions) and
/// evaluates it; returns repr of `r` or the error message.
fn eval_with_type_syntax(src: &'static str) -> Result<String, String> {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let globals = dialect::bazel_universe();
            let mut d = dialect::bzl_dialect();
            d.enable_types = starlark::syntax::DialectTypes::ParseOnly;
            let ast =
                AstModule::parse("t.bzl", src.to_owned(), &d).map_err(|e| bare_message(&e))?;
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.set_forbid_recursion(true);
                e.eval_module(ast, &globals).map_err(|e| bare_message(&e))?;
                Ok(module.get("r").map(|v| v.to_repr()).unwrap_or_default())
            })
        })
        .unwrap()
        .join()
        .unwrap()
}

/// Java Parser.java (type syntax; `--experimental_starlark_type_syntax` defaults to true at
/// 9.3.2, FlagConstants.java:36) with BzlCompileFunction's options: annotations are arbitrary
/// expressions (Parser.parseTypeExprWithFallback), not resolved (Resolver.java:874) and not
/// evaluated; `cast(T, e)` is `e` (Eval.java:568); `type X = T` does nothing (Eval.java:322).
#[test]
fn patch_0020_bazel_type_syntax() {
    // Annotations on parameters, the return type and assignments, with names that are not
    // defined anywhere and expressions that are not type expressions.
    assert_eq!(
        eval_with_type_syntax(
            "def f(x: int, y: Undefined[str] = 2, *args: list[NoSuchType], **kwargs: 1 + 2) -> Nope | None:\n    z: whatever = x + y\n    return z\nr = f(1)"
        ),
        Ok("3".into())
    );
    // The same file without type syntax is a syntax error.
    assert!(eval("def f(x: int):\n    return x\nr = f(1)").is_err());
    // cast() evaluates to its operand; the type is not evaluated.
    assert_eq!(
        eval_with_type_syntax("r = cast(list[Undefined], [1, 2],)"),
        Ok("[1, 2]".into())
    );
    // `cast` and `isinstance` are keywords when type syntax is allowed (Lexer.java:615) ...
    assert!(eval_with_type_syntax("cast = 1\nr = cast").is_err());
    assert!(eval_with_type_syntax("def isinstance(x):\n    return x\nr = 1").is_err());
    // ... and ordinary identifiers when it is not.
    assert_eq!(eval("cast = 1\nr = cast"), Ok("1".into()));
    // Resolver.java:897
    assert_eq!(
        eval_with_type_syntax("r = isinstance(1, int)"),
        Err("isinstance() is not yet supported".into())
    );
    // Type aliases bind nothing and are top-level only (Resolver.java:906).
    assert_eq!(
        eval_with_type_syntax("type X = list[Undefined]\ntype Y[T, U] = dict[T, U]\nr = 1"),
        Ok("1".into())
    );
    assert_eq!(
        eval_with_type_syntax("def f():\n    type X = int\nr = 1"),
        Err("type alias statement not at top level".into())
    );
    // `type` stays an ordinary identifier.
    assert_eq!(eval_with_type_syntax("r = type(1)"), Ok("\"int\"".into()));
    // Generic defs: `def f[T](...)`.
    assert_eq!(
        eval_with_type_syntax("def f[T, U](x: T) -> U:\n    return x\nr = f(7)"),
        Ok("7".into())
    );
    // A var statement (`x: T` without a value) binds `x` without a value (patch 0030).
    assert_eq!(eval_with_type_syntax("x: int\nr = 1"), Ok("1".into()));
}

/// Java Parser.java:1582 (VarStatement), Resolver.java:562 (bound in the enclosing block),
/// Eval.java:324 (executing it does nothing).
#[test]
fn patch_0030_var_statement() {
    // A global declared but not assigned reads as unassigned; a later assignment sets it.
    assert!(
        eval_with_type_syntax("x: int\nr = x")
            .unwrap_err()
            .contains("referenced before assignment")
    );
    assert_eq!(
        eval_with_type_syntax("x: list[Undefined]\ndef f():\n    return x\nx = [1]\nr = f()"),
        Ok("[1]".into())
    );
    // In a function it declares a local: the global of the same name is shadowed.
    assert!(
        eval_with_type_syntax("y = 1\ndef f():\n    y: int\n    return y\nr = f()")
            .unwrap_err()
            .contains("referenced before assignment")
    );
    assert_eq!(
        eval_with_type_syntax("def f():\n    y: int\n    y = 2\n    return y\nr = f()"),
        Ok("2".into())
    );
    // Only a single identifier may be annotated (Parser.java:1586).
    assert_eq!(
        eval_with_type_syntax("a, b: int\nr = 1"),
        Err("type annotations must have a single identifier on the left-hand side".into())
    );
    assert_eq!(
        eval_with_type_syntax("x = struct()\nx.f: int\nr = 1"),
        Err("type annotations must have a single identifier on the left-hand side".into())
    );
    // Without type syntax it stays a syntax error.
    assert!(eval("x: int\nr = 1").is_err());
}

/// Java Module.getGlobals(): every global binding, `_private` names included (and, in a file
/// compiled with loadBindsGlobally, names bound by load()).
#[test]
fn patch_0021_frozen_module_names_any_visibility() {
    use starlark::eval::ReturnFileLoader;
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let globals = dialect::bazel_universe();
            let run =
                |file: &str, src: &str, loads: &[(&str, &starlark::environment::FrozenModule)]| {
                    let ast = AstModule::parse(file, src.to_owned(), &dialect::bzl_dialect())
                        .map_err(|e| bare_message(&e))
                        .unwrap();
                    Module::with_temp_heap(|module| {
                        let loader = ReturnFileLoader {
                            modules: &loads.iter().copied().collect(),
                        };
                        let mut e = Evaluator::new(&module);
                        e.set_loader(&loader);
                        e.eval_module(ast, &globals)
                            .map_err(|e| bare_message(&e))
                            .unwrap();
                        drop(e);
                        module.freeze()
                    })
                    .unwrap()
                };
            let a = run("a.bzl", "foo = 'FOO'\n", &[]);
            let b = run(
                "b.bzl",
                "load('a.bzl', 'foo')\n_hidden = 1\npublic = 2\n",
                &[("a.bzl", &a)],
            );
            let mut public: Vec<String> = b.names().map(|n| n.as_str().to_owned()).collect();
            public.sort();
            assert_eq!(public, ["public"]);
            let mut all: Vec<String> = b
                .names_any_visibility()
                .map(|n| n.as_str().to_owned())
                .collect();
            all.sort();
            assert_eq!(all, ["_hidden", "foo", "public"]);
            assert_eq!(
                b.get_any_visibility("foo").unwrap().0.value().to_repr(),
                "\"FOO\""
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Java `fn.getModule().getClientData()`: a frozen function reaches the extra value of the
/// module that defined it, also when two modules were executed from the same file name.
#[test]
fn patch_0022_def_module_frozen_extra_value() {
    use starlark::eval::DefModule;
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let globals = dialect::bazel_universe();
            let run = |extra: i32| {
                let ast = AstModule::parse(
                    "same.bzl",
                    "def f():\n    pass\n".to_owned(),
                    &dialect::bzl_dialect(),
                )
                .map_err(|e| bare_message(&e))
                .unwrap();
                Module::with_temp_heap(|module| {
                    module.set_extra_value(module.heap().alloc(extra));
                    let mut e = Evaluator::new(&module);
                    e.eval_module(ast, &globals)
                        .map_err(|e| bare_message(&e))
                        .unwrap();
                    // While the module executes, its defs are not frozen.
                    let f = module.get("f").unwrap();
                    let m = DefModule::of_function(f).unwrap();
                    assert!(!m.is_frozen());
                    assert!(m.frozen_extra_value().is_none());
                    drop(e);
                    module.freeze()
                })
                .unwrap()
            };
            let one = run(1);
            let two = run(2);
            let extra_of = |m: &starlark::environment::FrozenModule| {
                let f = m.get("f").unwrap();
                let d = DefModule::of_function(f.value()).unwrap();
                assert!(d.is_frozen());
                d.frozen_extra_value().map(|v| v.to_value().to_repr())
            };
            assert_eq!(extra_of(&one), Some("1".to_owned()));
            assert_eq!(extra_of(&two), Some("2".to_owned()));
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Java Starlark.checkMutable: "trying to mutate a frozen %s value" for a value frozen with its
/// module (PackageFunctionTest.testPreludeSymbolCannotBeMutated).
#[test]
fn patch_0023_frozen_mutation_text() {
    use starlark::eval::ReturnFileLoader;
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let globals = dialect::bazel_universe();
            let a = {
                let ast = AstModule::parse(
                    "a.bzl",
                    "L = ['FOO']\nD = {'a': 1}\n".to_owned(),
                    &dialect::bzl_dialect(),
                )
                .unwrap();
                Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    e.eval_module(ast, &globals).unwrap();
                    drop(e);
                    module.freeze()
                })
                .unwrap()
            };
            let run = |src: &str| -> Result<(), String> {
                let ast = AstModule::parse("b.bzl", src.to_owned(), &dialect::bzl_dialect())
                    .map_err(|e| bare_message(&e))?;
                Module::with_temp_heap(|module| {
                    let modules = [("a.bzl", &a)].into_iter().collect();
                    let loader = ReturnFileLoader { modules: &modules };
                    let mut e = Evaluator::new(&module);
                    e.set_loader(&loader);
                    e.eval_module(ast, &globals).map_err(|e| bare_message(&e))?;
                    Ok(())
                })
            };
            for (src, want) in [
                (
                    "load('a.bzl', 'L')\nL.append('BAR')\n",
                    "trying to mutate a frozen list value",
                ),
                (
                    "load('a.bzl', 'L')\nL[0] = 'BAR'\n",
                    "trying to mutate a frozen list value",
                ),
                (
                    "load('a.bzl', 'D')\nD['b'] = 2\n",
                    "trying to mutate a frozen dict value",
                ),
                (
                    "load('a.bzl', 'D')\nD.pop('a')\n",
                    "trying to mutate a frozen dict value",
                ),
            ] {
                let err = run(src).unwrap_err();
                assert!(err.contains(want), "{src:?}: {err}");
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Java StarlarkSet.immutableCopyOf (net/starlark/java/eval/StarlarkSet.java:374): reads like a
/// set; every mutator calls Starlark.checkMutable first ("trying to mutate a frozen set value",
/// before the element is looked at and before the for-loop check); isImmutable is true
/// (StarlarkSet.java:187: mutability frozen); still unhashable (StarlarkSet.java:206 "Even a
/// frozen set is unhashable"). A set frozen with its module fails with the same text (as 0023
/// for lists and dicts).
#[test]
fn patch_0025_immutable_set() {
    use starlark::eval::ReturnFileLoader;
    use starlark::values::set::SetRef;
    use starlark::values::set::alloc_immutable_set;
    use starlark::values::set::alloc_set;
    use starlark::values::set::set_is_immutable;
    // The native functions (`alloc_immutable_set` takes what 0015's `alloc_set` takes).
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let items = vec![heap.alloc("b"), heap.alloc("a"), heap.alloc("b")];
        let set = alloc_immutable_set(heap, items).unwrap();
        assert_eq!(set.get_type(), "set");
        assert_eq!(set.to_repr(), r#"set(["b", "a"])"#);
        assert_eq!(SetRef::from_value(set).unwrap().len(), 2);
        assert_eq!(set_is_immutable(set), Some(true));
        let empty = alloc_immutable_set(heap, Vec::<starlark::values::Value>::new()).unwrap();
        assert!(SetRef::from_value(empty).unwrap().is_empty());
        assert_eq!(set_is_immutable(empty), Some(true));
        let mutable = alloc_set(heap, vec![heap.alloc("a")]).unwrap();
        assert_eq!(set_is_immutable(mutable), Some(false));
        assert_eq!(set_is_immutable(heap.alloc("x")), None);
        assert!(
            alloc_immutable_set(
                heap,
                vec![heap.alloc(starlark::values::list::AllocList([1]))]
            )
            .is_err()
        );
    });

    let base = "x = immutable_set([3, \"a\", 3])\n";
    let ok = |body: &str, want: &str| {
        let src: &'static str = Box::leak(format!("{base}{body}").into_boxed_str());
        assert_eq!(eval_with_probe(src), Ok(want.to_owned()), "{body}");
    };
    let run = |body: &str| {
        let src: &'static str =
            Box::leak(format!("{base}def f():\n    {body}\nf()\n").into_boxed_str());
        eval_with_probe(src)
    };
    ok(
        "r = (type(x), repr(x), str(x), len(x), 3 in x, 4 in x, x == set([3, \"a\"]), set([\"a\", 3]) == x, list(x))",
        r#"("set", "set([3, \"a\"])", "set([3, \"a\"])", 2, True, False, True, True, [3, "a"])"#,
    );
    ok(
        "r = (x.union([1]), x | set([1]), x.intersection([3]), x - set([3]), [e for e in x], bool(x), set_is_immutable(x))",
        r#"(set([3, "a", 1]), set([3, "a", 1]), set([3]), set(["a"]), [3, "a"], True, True)"#,
    );
    // Copies are ordinary mutable sets.
    ok(
        "y = set(x)\ny.add(5)\nz = x | set()\nz.add(6)\nr = (x, y, z, set_is_immutable(y), set_is_immutable(z), set_is_immutable(set([1])), set_is_immutable(immutable_set([])), set_is_immutable([]))",
        r#"(set([3, "a"]), set([3, "a", 5]), set([3, "a", 6]), False, False, False, True, None)"#,
    );
    for m in [
        "x.add(1)",
        "x.add(3)",
        "x.update([1])",
        "x.update(x)",
        "x.remove(3)",
        "x.remove(99)",
        "x.discard(3)",
        "x.discard(99)",
        "x.pop()",
        "x.clear()",
        "for e in x:\n        x.add(1)",
    ] {
        assert_eq!(
            run(m),
            Err("trying to mutate a frozen set value".to_owned()),
            "{m}"
        );
    }
    assert!(
        eval_with_probe("r = {immutable_set([1]): 1}")
            .unwrap_err()
            .contains("unhashable type")
    );

    // Frozen with its module: a set on a frozen heap (was "Immutable"), and a flagged set that
    // became an ordinary frozen set.
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let (mut builder, _, _) = dialect::bazel_universe_builder();
            probe::globals(&mut builder);
            let globals = builder.build();
            let a = {
                let ast = AstModule::parse(
                    "a.bzl",
                    "S = set([1, 2])\nX = immutable_set([1, 2])\n".to_owned(),
                    &dialect::bzl_dialect(),
                )
                .unwrap();
                Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    e.eval_module(ast, &globals).unwrap();
                    drop(e);
                    module.freeze()
                })
                .unwrap()
            };
            let run = |src: &str| -> Result<String, String> {
                let ast = AstModule::parse("b.bzl", src.to_owned(), &dialect::bzl_dialect())
                    .map_err(|e| bare_message(&e))?;
                Module::with_temp_heap(|module| {
                    let modules = [("a.bzl", &a)].into_iter().collect();
                    let loader = ReturnFileLoader { modules: &modules };
                    let mut e = Evaluator::new(&module);
                    e.set_loader(&loader);
                    e.eval_module(ast, &globals).map_err(|e| bare_message(&e))?;
                    Ok(module.get("r").map(|v| v.to_repr()).unwrap_or_default())
                })
            };
            assert_eq!(
                run(
                    "load('a.bzl', 'S', 'X')\nr = (S, X, S == X, 1 in X, set_is_immutable(S), set_is_immutable(X), set_is_immutable(set(X)))\n"
                ),
                Ok("(set([1, 2]), set([1, 2]), True, True, True, True, False)".to_owned())
            );
            for src in [
                "load('a.bzl', 'S')\nS.add(3)\n",
                "load('a.bzl', 'S')\nS.update([3])\n",
                "load('a.bzl', 'S')\nS.remove(1)\n",
                "load('a.bzl', 'S')\nS.discard(1)\n",
                "load('a.bzl', 'S')\nS.pop()\n",
                "load('a.bzl', 'S')\nS.clear()\n",
                "load('a.bzl', 'X')\nX.add(3)\n",
                "load('a.bzl', 'X')\nX.clear()\n",
            ] {
                let err = run(src).unwrap_err();
                assert!(
                    err.contains("trying to mutate a frozen set value"),
                    "{src:?}: {err}"
                );
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Java StarlarkFunction.getLocation (net/starlark/java/eval/StarlarkFunction.java:172): the name
/// of a `def`, the `lambda` keyword of a lambda. The source is the map_each probe of
/// blaze_actions, whose oracle recording (`tests/data/map_each_probe/expected.txt`) prints
/// "declared at <file>:9:9" for the nested def `inner` and "<file>:21:11" for the top-level
/// lambda.
#[test]
fn patch_0024_def_declaration_span() {
    use starlark::eval::DefModule;
    const CASES_BZL: &str =
        include_str!("../../blaze_actions/tests/data/map_each_probe/workspace/cases.bzl");
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let globals = dialect::bazel_universe();
            // The first 21 lines: the functions under test. (The rest calls `depset`, which this
            // crate's universe does not have.)
            let mut source: String = CASES_BZL
                .lines()
                .take(21)
                .map(|l| format!("{l}\n"))
                .collect();
            source.push_str("_not_a_def = len\nnested = _nested\nlam = _lambda\n");
            let ast = AstModule::parse("/workspace/cases.bzl", source, &dialect::bzl_dialect())
                .map_err(|e| bare_message(&e))
                .unwrap();
            // (file, 1-based line, 1-based column) of the start of the declaration span.
            let position = |f: starlark::values::Value| {
                DefModule::declaration_span(f).map(|span| {
                    let begin = span.resolve_span().begin;
                    (span.filename().to_owned(), begin.line + 1, begin.column + 1)
                })
            };
            let at = |line, column| Some(("/workspace/cases.bzl".to_owned(), line, column));
            let frozen = Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.eval_module(ast, &globals)
                    .map_err(|e| bare_message(&e))
                    .unwrap();
                drop(e);
                // While the module executes.
                assert_eq!(position(module.get("nested").unwrap()), at(9, 9));
                assert_eq!(position(module.get("lam").unwrap()), at(21, 11));
                module.freeze()
            })
            .unwrap();
            // Frozen: the nested def, a top-level def and its alias, the lambda.
            let get = |name: &str| position(frozen.get_any_visibility(name).unwrap().0.value());
            assert_eq!(get("_nested"), at(9, 9));
            assert_eq!(get("_mk"), at(8, 5));
            assert_eq!(get("_top"), at(16, 5));
            assert_eq!(get("_alias"), at(16, 5));
            assert_eq!(get("_lambda"), at(21, 11));
            // Not a def or lambda.
            assert_eq!(get("_not_a_def"), None);
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Bazel: `Structure.getValue` may throw; `Starlark.getattr` (Starlark.java:978) returns the
/// default only for a missing field and propagates the error otherwise; `Starlark.hasattr`
/// (Starlark.java:967) propagates it too.
#[test]
fn patch_0026_fallible_attributes() {
    assert_eq!(eval_with_probe("r = fallible().ok"), Ok("1".into()));
    assert_eq!(
        eval_with_probe("marker = 'm'\nr = fallible().marker"),
        Ok(r#""m""#.into())
    );
    assert_eq!(
        eval_with_probe("r = fallible().bad"),
        Err("computing 'bad' failed".into())
    );
    assert_eq!(
        eval_with_probe("r = getattr(fallible(), 'bad', None)"),
        Err("computing 'bad' failed".into())
    );
    assert_eq!(
        eval_with_probe("r = hasattr(fallible(), 'bad')"),
        Err("computing 'bad' failed".into())
    );
    assert_eq!(
        eval_with_probe(
            "r = (getattr(fallible(), 'nosuch', 7), hasattr(fallible(), 'nosuch'), hasattr(fallible(), 'ok'))"
        ),
        Ok("(7, False, True)".into())
    );
    assert_eq!(
        eval_with_probe("def f(x):\n    return x.bad\nr = f(fallible())"),
        Err("computing 'bad' failed".into())
    );
    // A global's field is read when the function runs (fields are never folded at compile
    // time; only methods are).
    assert_eq!(
        eval_with_probe("F = fallible()\ndef f():\n    return F.marker\nmarker = 'late'\nr = f()"),
        Ok(r#""late""#.into())
    );
    // Methods are still found first.
    assert_eq!(
        eval_with_probe("r = getattr([], 'append', 1) != 1"),
        Ok("True".into())
    );
}

/// Bazel: `StarlarkIndexable.Threaded.getIndex` / `containsKey` receive the thread.
#[test]
fn patch_0027_index_and_in_with_evaluator() {
    assert_eq!(
        eval_with_probe("marker = 'm'\nr = fallible()[3]"),
        Ok(r#"(3, "m")"#.into())
    );
    assert_eq!(
        eval_with_probe(
            "marker = 'm'\nr = ('m' in fallible(), 'x' in fallible(), 'x' not in fallible())"
        ),
        Ok("(True, False, True)".into())
    );
    assert_eq!(
        eval_with_probe("r = 'bad' in fallible()"),
        Err("'bad' in fallible".into())
    );
    assert_eq!(
        eval_with_probe("r = (2 in [1, 2], [5, 6][1])"),
        Ok("(True, 6)".into())
    );
}

/// The error of `src` as (1-based line, 1-based column, source text of the error span, frame
/// names outermost first).
fn error_span(src: &'static str) -> (usize, usize, String, Vec<String>) {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let globals = dialect::bazel_universe();
            let ast = AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                let err = e.eval_module(ast, &globals).unwrap_err();
                assert!(
                    !matches!(err.kind(), starlark::ErrorKind::Parser(_)),
                    "{src}: parser kind"
                );
                let span = err.span().expect("error has a span");
                let begin = span.resolve_span().begin;
                let frames = err
                    .call_stack()
                    .frames
                    .iter()
                    .map(|f| f.name.clone())
                    .collect();
                (
                    begin.line + 1,
                    begin.column + 1,
                    span.source_span().to_owned(),
                    frames,
                )
            })
        })
        .unwrap()
        .join()
        .unwrap()
}

/// Java Eval's error locations (crates/blaze_starlark/tests/data/locations/*.oracle.txt): the
/// failing node keeps its own span, which blaze_starlark maps to Java's token.
#[test]
fn patch_0028_error_locations() {
    // `if` conditions keep their span (Java: the operator), not the statement's.
    assert_eq!(
        error_span("def f(a):\n    if a + 'x':\n        pass\nf(1)").2,
        "a + 'x'"
    );
    // Index assignment and unpacking: the statement (Java: the `=`).
    assert_eq!(error_span("x = (1, 2)\nx[0] = 3").2, "x[0] = 3");
    assert_eq!(error_span("a, b = 1").2, "a, b = 1");
    // `for` over a non-iterable: the collection's start (an empty span).
    let (line, col, text, _) = error_span("def f():\n    for x in 1:\n        pass\nf()");
    assert_eq!((line, col, text.as_str()), (2, 14, ""));
    // `x.f op= y`: reading or setting the field is located at `x.f` (Java: the `.`).
    assert_eq!(
        error_span("def f():\n    s = 'abc'\n    s.a += 1\nf()").2,
        "s.a"
    );
    // A failed method lookup: `object.method` (Java: the `.`), not the call.
    assert_eq!(error_span("x = 'abc'.nosuch()").2, "'abc'.nosuch");
    // ... while an error of the call itself keeps the call's span.
    assert_eq!(error_span("x = 'abc'.index(1)").2, "'abc'.index(1)");
    // Dict literal: the failing entry's `:`.
    let (line, col, text, _) = error_span("k = 1\nx = {k: 1, 1: 2}");
    assert_eq!((line, col, text.as_str()), (2, 13, ":"));
    // Argument and recursion errors: the callee's declaration, in the callee's frame.
    let (line, col, text, frames) = error_span("def g(a):\n    return a\n\ng(1, 2)");
    assert_eq!((line, col, text.as_str()), (1, 5, "g"));
    assert_eq!(frames.last().map(String::as_str), Some("g"));
    // `int("x")` fails as a value error, not a syntax error (asserted in `error_span`).
    error_span("x = int('x')");
}

/// Java's Resolver reports every undefined name (Resolver.java:941); `eval_module` stops at the
/// first, `resolve_errors` lists them all in source order without executing.
#[test]
fn patch_0029_resolve_errors() {
    let globals = dialect::bazel_universe();
    let ast = AstModule::parse(
        "t.bzl",
        "x = y\ndef f():\n    return zz + w\nq = len(x)\n".to_owned(),
        &dialect::bzl_dialect(),
    )
    .unwrap();
    let errors = starlark::eval::resolve_errors(&ast, &globals);
    let got: Vec<(usize, usize, String)> = errors
        .iter()
        .map(|e| {
            let span = e.span().unwrap();
            let begin = span.resolve_span().begin;
            (
                begin.line + 1,
                begin.column + 1,
                span.source_span().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (1, 5, "y".to_owned()),
            (3, 12, "zz".to_owned()),
            (3, 17, "w".to_owned())
        ]
    );
    let ok =
        AstModule::parse("t.bzl", "x = len([])\n".to_owned(), &dialect::bzl_dialect()).unwrap();
    assert!(starlark::eval::resolve_errors(&ok, &globals).is_empty());
}

/// Like `eval`, but the source is read as Bazel reads files (one char per byte of its UTF-8,
/// `ParserInput.fromLatin1`) and the byte-strings flag is `utf8_byte_strings`; returns the
/// Latin-1 bytes of `str(r)`, or the error message.
fn eval_bytes(src: &'static str, utf8_byte_strings: bool) -> Result<Vec<u8>, String> {
    std::thread::Builder::new()
        .stack_size(1 << 28)
        .spawn(move || {
            let globals = dialect::bazel_universe();
            let source = blaze_util::string_encoding::latin1_decode(src.as_bytes()).into_owned();
            let ast = AstModule::parse("t.bzl", source, &dialect::bzl_dialect())
                .map_err(|e| bare_message(&e))?;
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.set_forbid_recursion(true);
                e.set_utf8_byte_strings(utf8_byte_strings);
                e.eval_module(ast, &globals).map_err(|e| bare_message(&e))?;
                let r = module.get("r").map(|v| v.to_str()).unwrap_or_default();
                Ok(blaze_util::string_encoding::latin1_encode_lossy(&r).into_owned())
            })
        })
        .unwrap()
        .join()
        .unwrap()
}

/// The error of parsing `src` (Latin-1 decoded), as Java's `SyntaxError.toString`.
fn syntax_error(src: &'static str) -> String {
    let source = blaze_util::string_encoding::latin1_decode(src.as_bytes()).into_owned();
    let e = AstModule::parse("t.bzl", source, &dialect::bzl_dialect()).unwrap_err();
    match blaze_starlark::EvalError::from_starlark(&e).kind {
        blaze_starlark::error::EvalErrorKind::Syntax(errors) => errors[0].to_string(),
        k => panic!("not a syntax error: {k:?}"),
    }
}

/// Java Lexer.java:322-404 (escapes) and :301 (unclosed literal). Expected values: Bazel's
/// interpreter (java/StarlarkProbe.java; tests/data/escape_*.latin1.txt).
#[test]
fn patch_0032_lexer_escapes() {
    // Octal escapes are one char 0..=0xFF; non-ASCII source bytes pass through as chars.
    assert_eq!(
        eval_bytes(
            r#"r = (len("\0"), len("\0000"), len("\377"), "\303\251" == "é", len("é"))"#,
            true
        ),
        Ok(b"(1, 2, 1, True, 2)".to_vec())
    );
    assert_eq!(
        eval_bytes(r#"r = repr("\0\1\12\123\1234\08\377")"#, true),
        Ok(b"\"\\x00\\x01\\nSS4\\x008\xff\"".to_vec())
    );
    assert_eq!(
        eval_bytes(r#"r = repr("\a\b\f\n\r\t\v\\\'\"")"#, true),
        Ok(br#""\x07\x08\x0c\n\r\t\x0b\\'\"""#.to_vec())
    );
    // Unknown escapes, including \x \u \U \N and a non-ASCII byte, are errors at the escape char.
    assert_eq!(
        syntax_error("x = \"a\\qb\"\n"),
        "t.bzl:1:8: invalid escape sequence: \\q. Use '\\\\' to insert '\\'."
    );
    assert_eq!(
        syntax_error("x = 1\ny = \"\\x41\"\n"),
        "t.bzl:2:7: invalid escape sequence: \\x. Use '\\\\' to insert '\\'."
    );
    assert_eq!(
        syntax_error("y = \"ab\\u0041\"\n"),
        "t.bzl:1:9: invalid escape sequence: \\u. Use '\\\\' to insert '\\'."
    );
    assert_eq!(
        syntax_error("y = '\\U00000041'\n"),
        "t.bzl:1:7: invalid escape sequence: \\U. Use '\\\\' to insert '\\'."
    );
    assert_eq!(
        syntax_error("y = \"\"\"\n\\N{DASH}\"\"\"\n"),
        "t.bzl:2:2: invalid escape sequence: \\N. Use '\\\\' to insert '\\'."
    );
    assert_eq!(
        syntax_error("x = \"\\é\"\n"),
        "t.bzl:1:7: invalid escape sequence: \\\u{c3}. Use '\\\\' to insert '\\'."
    );
    // Octal above \377: at the last digit.
    assert_eq!(
        syntax_error("x = \"ab\\400\"\n"),
        "t.bzl:1:11: octal escape sequence out of range (maximum is \\377)"
    );
    assert_eq!(
        syntax_error("x = \"\\7777\"\n"),
        "t.bzl:1:9: octal escape sequence out of range (maximum is \\377)"
    );
    assert_eq!(
        syntax_error("x = \"abc\\"),
        "t.bzl:1:5: unclosed string literal"
    );
    // Carriage returns: kept in literals; a backslash before CR or CRLF continues the line; in a
    // raw literal a backslash-CRLF is backslash-LF, a backslash-CR stays (Java's quick scan).
    assert_eq!(
        eval_bytes(
            "r = \"|\".join([str(len(\"a\\\rb\")), str(len(\"a\\\r\nb\")), str(len(\"\"\"a\r\nb\"\"\")), \
             str(len(r\"a\\\r\nb\")), repr(r\"a\\\rb\"), repr(r\"\"\"a\\\rb\"\"\"), repr(\"\"\"x\ry\"\"\")])",
            true
        ),
        Ok(br#"2|2|4|4|"a\\\rb"|"a\\\nb"|"x\ry""#.to_vec())
    );
}

/// Java StringModule.java:174-182 (Ascii.toUpperCase/toLowerCase), :526 capitalize, :542 title,
/// :757-878 predicates. Expected values: the oracle (07-byte-strings.md 2.3) and Bazel's
/// interpreter (tests/data/latin1_chars.latin1.txt, strings_misc.latin1.txt).
#[test]
fn patch_0033_case_mapping_and_predicates() {
    // ASCII-only upper/lower: "aé🐷".upper(), "AÉ".lower() (oracle).
    assert_eq!(
        eval_bytes(
            r#"r = "|".join(["aé🐷".upper(), "AÉ".lower(), "中".upper()])"#,
            true
        ),
        Ok(b"A\xc3\xa9\xf0\x9f\x90\xb7|a\xc3\x89|\xe4\xb8\xad".to_vec())
    );
    // Character.toUpperCase per char: "中".capitalize() turns the lead byte E4 into C4 (oracle);
    // "été".title() lowers Ã after a letter (oracle).
    assert_eq!(
        eval_bytes(
            r#"r = "|".join(["中".capitalize(), "été".title(), "AÉ".capitalize()])"#,
            true
        ),
        Ok(b"\xc4\xb8\xad|\xc3\xa9T\xe3\xa9|A\xc3\x89".to_vec())
    );
    // ÿ (U+00FF) and µ (U+00B5) leave Latin-1 as in Java; ß has no one-char upper case.
    assert_eq!(
        eval(r#"r = ["\377".capitalize(), "\265".title(), "\337".capitalize(), "\337a\377".title(), "\377".upper(), "\300\330".lower()]"#),
        Ok("[\"\u{178}\", \"\u{39c}\", \"\u{df}\", \"\u{df}a\u{ff}\", \"\u{ff}\", \"\u{c0}\u{d8}\"]".into())
    );
    // Predicates: ASCII matchers, javaDigit, Guava whitespace (oracle and Java).
    assert_eq!(
        eval_bytes(
            r#"r = ("é".isalpha(), "é".isalnum(), "é".isdigit(), "aé".islower(), "AÉ".isupper(), "Éa".istitle(), "\205".isspace(), "\240".isspace(), "\034".isspace(), "ÉCOLE".isupper(), "Été Été".istitle(), "aB".istitle(), "1é".isalnum())"#,
            true
        ),
        Ok(b"(False, False, False, True, True, False, True, True, False, True, False, False, False)".to_vec())
    );
}

/// Java StringModule.java:196-206, :326 matcher: without `chars`, strip removes ASCII whitespace
/// (with U+001C..U+001F) under the byte-strings flag, Latin-1 whitespace (plus U+0085, U+00A0)
/// without it. The flag is the evaluator's (default true, Bazel's default).
#[test]
fn patch_0034_strip_whitespace_flag() {
    let src = r#"r = "|".join([" é ".strip(), "Å".strip(), "\240a\240".strip(), "\205a\205".lstrip(), "\205a\205".rstrip(), "\034a\037".strip(), "\240a".strip("\240")])"#;
    // Oracle: [C3 A9], [C3 85], [A0 61 A0].
    assert_eq!(
        eval_bytes(src, true),
        Ok(b"\xc3\xa9|\xc3\x85|\xa0a\xa0|\x85a\x85|\x85a\x85|a|a".to_vec())
    );
    assert_eq!(
        eval_bytes(src, false),
        Ok(b"\xc3\xa9|\xc3|a|a\x85|\x85a|a|a".to_vec())
    );
    // The default evaluator has the flag on.
    assert_eq!(eval(r#"r = "\240a".strip()"#), Ok("\"\u{a0}a\"".into()));
}

/// Java Printer.java:239 escapeCharacter: only `"`, `\`, and chars below 0x20 are escaped.
#[test]
fn patch_0035_repr_escapes() {
    // Oracle: repr("é\001\177\200"), str(["é"]), "%s|%r" % (e, e).
    assert_eq!(
        eval_bytes(
            r#"r = "|".join([repr("é\001\177\200"), str(["é"]), "%s|%r" % ("é", "é"), repr({"\377": "\t"})])"#,
            true
        ),
        Ok(
            b"\"\xc3\xa9\\x01\x7f\x80\"|[\"\xc3\xa9\"]|\xc3\xa9|\"\xc3\xa9\"|{\"\xff\": \"\\t\"}"
                .to_vec()
        )
    );
    // Not even DEL or chars above U+00FF (Java appends them as they are).
    assert_eq!(
        eval("r = repr(\"\u{200b}\u{7f}\")"),
        Ok("\"\\\"\u{200b}\u{7f}\\\"\"".into())
    );
}

/// Java EvalUtils.java:433 repeatString: the limit and the message count chars (= bytes of an
/// internal string).
#[test]
fn patch_0036_repeat_limit_counts_chars() {
    assert_eq!(
        eval_bytes(r#"r = "é" * (1 << 30)"#, true),
        Err("excessive repeat (2 * 1073741824 characters)".to_owned())
    );
    assert_eq!(eval_bytes(r#"r = len("é" * 3)"#, true), Ok(b"6".to_vec()));
}

/// Java Lexer.tokenize (Lexer.java:824-828) ignores tabs and carriage returns between tokens and
/// inside brackets (newlineInsideExpression, :191); Lexer.computeIndentation (:217-220) rejects
/// a tab anywhere in indentation, also on blank and comment-only lines and at the end of the
/// file; a comment runs to the line feed (scanToNewline, :555). Expected values: Bazel's
/// interpreter (tests/data/interp/lex_tab_*.latin1.txt, lex_cr_*.latin1.txt).
#[test]
fn patch_0037_lexer_whitespace() {
    assert_eq!(eval("x =\t1\nr = x"), Ok("1".into()));
    assert_eq!(eval("x = 1\t# c\nr = x"), Ok("1".into()));
    assert_eq!(eval("r = [1,\n\t2]"), Ok("[1, 2]".into()));
    assert_eq!(eval("x = 1 + \\\n\t2\nr = x"), Ok("3".into()));
    assert_eq!(eval("x = 1 \r+ 2\nr = x"), Ok("3".into()));
    assert_eq!(eval("x = 1  # a\rb\nr = x"), Ok("1".into()));
    assert_eq!(eval("# a\rb\nr = 1"), Ok("1".into()));
    assert_eq!(eval("x = 1\r\r\nr = x"), Ok("1".into()));
    assert_eq!(eval("r = [1,\r2]"), Ok("[1, 2]".into()));
    let tab = "Tab characters are not allowed for indentation. Use spaces instead.";
    assert_eq!(
        syntax_error("x = 1\n\t\nr = x\n"),
        format!("t.bzl:2:2: {tab}")
    );
    assert_eq!(
        syntax_error("x = 1\n\t# c\nr = x\n"),
        format!("t.bzl:2:2: {tab}")
    );
    assert_eq!(syntax_error("r = 1\n\t"), format!("t.bzl:2:2: {tab}"));
    assert_eq!(syntax_error("\t\nr = 1\n"), format!("t.bzl:1:2: {tab}"));
    assert_eq!(
        syntax_error("def f():\n\treturn 1\n"),
        format!("t.bzl:2:2: {tab}")
    );
    // A lone CR is not a line end.
    assert!(eval("x = 1\rr = x").is_err());
}

/// Java IntLiteral.scan (IntLiteral.java:69-84): no binary literals and no leading 0 ("invalid
/// octal literal"); Lexer.scanNumberOrDotOrEllipsis (:1005-1008): "floating-point literal too
/// large". Expected values: tests/data/interp/lex_binary_literal*.latin1.txt,
/// lex_int_00.latin1.txt, lex_float_too_large.latin1.txt.
#[test]
fn patch_0038_number_literals() {
    assert_eq!(
        syntax_error("r = 0b101\n"),
        "t.bzl:1:5: invalid octal literal: 0b101 (use '0ob101')"
    );
    assert_eq!(
        syntax_error("r = 0B1\n"),
        "t.bzl:1:5: invalid octal literal: 0B1 (use '0oB1')"
    );
    assert_eq!(
        syntax_error("r = 00\n"),
        "t.bzl:1:5: invalid octal literal: 00 (use '0o0')"
    );
    assert_eq!(
        syntax_error("r = 1e999\n"),
        "t.bzl:1:5: floating-point literal too large"
    );
    assert_eq!(
        eval("r = (0o17, 0O17, 0x1F, 0XaB, 1., .5e1, 01.5, 0e0, 1e308)"),
        Ok("(15, 15, 31, 171, 1.0, 5.0, 1.5, 0.0, 1e+308)".into())
    );
}

/// Java's keywordMap (Lexer.java:569-599) has no `async` and `await`: they are identifiers.
#[test]
fn patch_0039_async_await_identifiers() {
    assert_eq!(
        eval("async = 1\nawait = 2\nr = (async, await)"),
        Ok("(1, 2)".into())
    );
}

/// Bazel has no bytes literals: `b"x"` is the identifier `b` and a string, a syntax error
/// (tests/data/interp/lex_bytes_*.latin1.txt). Upstream dialects keep them.
#[test]
fn patch_0040_no_bytes_literals() {
    for src in ["r = b\"abc\"\n", "r = rb\"abc\"\n", "r = br'abc'\n"] {
        let e = AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap_err();
        assert!(
            bare_message(&e).starts_with("syntax error at '\"abc\"'"),
            "{src}: {}",
            bare_message(&e)
        );
    }
    assert!(
        AstModule::parse(
            "t.bzl",
            "r = b\"abc\"\n".to_owned(),
            &starlark::syntax::Dialect::Standard
        )
        .is_ok()
    );
}

/// Java StringModule.substringIndices (StringModule.java:111-126): indices clamped, an end
/// before the start is the start. Expected values: tests/data/interp/str_values.latin1.txt.
#[test]
fn patch_0041_string_index_clamping() {
    assert_eq!(
        eval(
            "s = 'abc'\nr = (s.find('', 5), s.rfind('', 5), s.index('', 5), s.rindex('', 5), \
             s.find('', 2, 1), s.rfind('', 2, 1), s.find('', -10), s.rfind('', -10, -20))"
        ),
        Ok("(3, 3, 3, 3, 2, 2, 0, 0)".into())
    );
    assert_eq!(
        eval(
            "s = 'abc'\nr = (s.count('', 2, 1), s.count('', 5), s.count(''), s.count('', -1), \
             s.startswith('', 5), s.endswith('', 5), s.startswith('', 3, 1), \
             s.endswith(('x', ''), 5), s.startswith('c', 2, 1), s.find('a', 1, 0))"
        ),
        Ok("(1, 1, 4, 2, True, True, True, True, False, -1)".into())
    );
}

/// Java Starlark.slice (Starlark.java:692, :698): a `None` bound is the default.
#[test]
fn patch_0042_string_slice_none_bounds() {
    assert_eq!(
        eval("s = 'abc'\nr = (s[None:2], s[1:None], s[None:None:None], s[None:None:-1])"),
        Ok("(\"ab\", \"bc\", \"abc\", \"cba\")".into())
    );
}

/// Java StringModule has no `codepoints`.
#[test]
fn patch_0043_no_codepoints() {
    assert!(eval("r = 'abc'.codepoints()").is_err());
    assert_eq!(eval("r = 'codepoints' in dir('')"), Ok("False".into()));
}

/// Java MethodLibrary.intForStarlark (MethodLibrary.java:613) and StarlarkInt.parse
/// (StarlarkInt.java:99-168). Expected values: tests/data/interp/str_int_*.latin1.txt,
/// more_i_*.latin1.txt.
#[test]
fn patch_0044_int_parse() {
    assert_eq!(
        eval(
            "r = (int('0x10', 0), int('0b11', 0), int('0o7', 0), int('10', 16), int('-0x10', 0), \
             int('0b1', 16), int('z', 36), int('+7'), int('-0'), int('0', 0), int('-0o7', 0))"
        ),
        Ok("(16, 3, 7, 16, -16, 177, 35, 7, 0, 0, -7)".into())
    );
    for (src, want) in [
        ("r = int('1_000')", "invalid base-10 literal: \"1_000\""),
        ("r = int('f_f', 16)", "invalid base-16 literal: \"f_f\""),
        ("r = int('0x10')", "invalid base-10 literal: \"0x10\""),
        (
            "r = int('010', 0)",
            "cannot infer base when string begins with a 0: \"010\"",
        ),
        (
            "r = int('00', 0)",
            "cannot infer base when string begins with a 0: \"00\"",
        ),
        ("r = int('1', 1)", "invalid base 1 (want 2 <= base <= 36)"),
        ("r = int('')", "empty string"),
        ("r = int('0x-1', 16)", "invalid base-16 literal: \"0x-1\""),
        (
            "r = int(10, 2)",
            "can't convert non-string with explicit base",
        ),
    ] {
        assert_eq!(eval(src), Err(want.to_owned()), "{src}");
    }
    assert!(eval("r = int()").is_err());
}

/// Java FormatParser (FormatParser.java:85-100, :193): no `!r`/`!s` conversions (the whole field
/// is the key); a field of digits and `-` is an index when Integer.parseInt accepts it.
/// Expected values: tests/data/interp/str_format_*.latin1.txt, more_f_*.latin1.txt.
#[test]
fn patch_0045_format_fields() {
    assert!(eval("r = '{!r}'.format(1)").is_err());
    assert!(eval("r = '{0!r}'.format('a')").is_err());
    assert!(eval("r = '{x!s}'.format(x = 1)").is_err());
    assert_eq!(eval("r = '{a!r}'.format(**{'a!r': 1})"), Ok("\"1\"".into()));
    assert_eq!(eval("r = '{-0}'.format('a')"), Ok("\"a\"".into()));
    assert!(eval("r = '{-1}'.format('a')").is_err());
    assert_eq!(
        eval("r = '{99999999999}'.format(**{'99999999999': 7})"),
        Ok("\"7\"".into())
    );
    assert_eq!(eval("r = '{-}'.format(**{'-': 8})"), Ok("\"8\"".into()));
}

/// Java StringModule.strip/lstrip/rstrip (StringModule.java:243-320): `chars` may be None.
#[test]
fn patch_0046_strip_none_chars() {
    assert_eq!(
        eval("r = (' a '.strip(None), ' a '.lstrip(None), ' a '.rstrip(None))"),
        Ok("(\"a\", \"a \", \" a\")".into())
    );
}

/// Java Parser.parsePrimary (Parser.java:775-778) and parseTypeExprWithFallback (:1084-1095):
/// under type syntax `...` is allowed only inside a type annotation. Expected values: the
/// oracle on a .bzl file (`scripts/starlark/interp-diff binary`, cases lex_ellipsis and
/// lex_ellipsis_in_type).
#[test]
fn patch_0047_ellipsis_only_in_type_expressions() {
    assert_eq!(
        eval_with_type_syntax("x = ...\nr = 1"),
        Err(
            "syntax error at '...': ellipsis ('...') is not allowed outside type expressions"
                .into()
        )
    );
    assert_eq!(
        eval_with_type_syntax(
            "def f(x: tuple[int, ...], *a: Callable[..., None]) -> list[...]:\n    return x\nr = (f(1), cast(tuple[int, ...], 2))"
        ),
        Ok("(1, 2)".into())
    );
    assert!(eval_with_type_syntax("def f(x: int = ...):\n    return x\nr = 1").is_err());
}

/// Java Lexer.java:615 (`cast`, `isinstance` are keywords under type syntax) and
/// Parser.parseArgument / parseLoadStatement: a cast in a call argument is a cast expression,
/// and neither word is an argument or load name. Expected values: the oracle on a .bzl file
/// (`scripts/starlark/interp-diff binary`, cases lex_cast_argument, lex_cast_named_argument).
#[test]
fn patch_0048_type_keywords_in_arguments() {
    assert_eq!(
        eval_with_type_syntax("r = (str(cast(int, 3)), [cast(int, 4)], len(cast(list, [1])))"),
        Ok("(\"3\", [4], 1)".into())
    );
    assert_eq!(
        eval_with_type_syntax("r = str(isinstance(1, int))"),
        Err("isinstance() is not yet supported".into())
    );
    assert!(eval_with_type_syntax("def f(**kw):\n    return kw\nr = f(cast = 1)").is_err());
    let mut d = dialect::bzl_dialect();
    d.enable_types = starlark::syntax::DialectTypes::ParseOnly;
    assert!(AstModule::parse("t.bzl", "load(':x.bzl', cast = 'y')\n".to_owned(), &d).is_err());
}

/// Parses `src` with the `.bzl` dialect; the first syntax error's `line:col: message`.
fn parse_error(src: &str) -> String {
    match AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()) {
        Ok(_) => "<parsed>".to_owned(),
        Err(e) => {
            let pos = e
                .span()
                .map(|s| {
                    let p = s.resolve_span().begin;
                    format!("{}:{}", p.line + 1, p.column + 1)
                })
                .unwrap_or_default();
            format!("{pos}: {}", bare_message(&e))
        }
    }
}

// Java: src/test/java/net/starlark/java/spelling/SpellCheckerTest.java
#[test]
fn patch_0049_spell_checker() {
    use starlark::errors::spell_checker::edit_distance;
    use starlark::errors::spell_checker::suggest;
    let d = |a: &str, b: &str, m: i32| {
        edit_distance(
            &a.chars().collect::<Vec<_>>(),
            &b.chars().collect::<Vec<_>>(),
            m,
        )
    };
    let assert_distance = |a: &str, b: &str, n: i32| {
        assert_eq!(d(a, b, 100), n, "{a} {b}");
        assert_eq!(d(a, b, n), n, "{a} {b}");
        assert_eq!(d(b, a, 100), n, "{b} {a}");
        assert_eq!(d(b, a, n), n, "{b} {a}");
    };
    // editDistance_1
    for (a, b) in [
        ("abcdef", "abdef"),
        ("abcdef", "abcde"),
        ("abcdef", "bcdef"),
        ("abcdef", "_bcdef"),
        ("abcdef", "abc_ef"),
        ("abcdef", "abcde_"),
        ("abcdef", "_abcdef"),
        ("abcdef", "abcd_ef"),
        ("abcdef", "abcdef_"),
    ] {
        assert_distance(a, b, 1);
    }
    // editDistance_general
    assert_distance("", "", 0);
    assert_distance("abcd", "abcd", 0);
    assert_distance("abcde", "", 5);
    assert_distance("abcde", "12345", 5);
    assert_distance("ab", "ba", 2);
    assert_distance("abba", "acca", 2);
    assert_distance("abaa", "aaca", 2);
    assert_distance("kitten", "sitting", 3);
    assert_distance("kitten kitten", "sitting sitting", 6);
    assert_distance("flaw", "lawn", 2);
    // editDistance_maxDistance
    assert_eq!(d("kitten", "sitting", 0), -1);
    assert_eq!(d("kitten", "sitting", 1), -1);
    assert_eq!(d("kitten", "sitting", 2), -1);
    assert_eq!(d("kitten", "sitting", 3), 3);
    assert_eq!(d("kitten", "sitting", 4), 3);
    assert_eq!(d("abcdefg", "s", 2), -1);
    // suggest
    let dict = [
        "isalnum",
        "isalpha",
        "isdigit",
        "islower",
        "isupper",
        "find",
        "join",
        "range",
        "rsplit",
        "rstrip",
        "split",
        "splitlines",
        "startswith",
        "strip",
        "title",
        "upper",
        "x",
        "xyz",
    ];
    for (input, want) in [
        ("isdfit", Some("isdigit")),
        ("rspit", Some("rsplit")),
        ("IS_LOWER", Some("islower")),
        ("sartwigh", Some("startswith")),
        ("SplitAllLines", Some("splitlines")),
        ("fird", Some("find")),
        ("stip", Some("strip")),
        ("isAln", Some("isalnum")),
        ("targe", Some("range")),
        ("rarget", Some("range")),
        ("xyw", Some("xyz")),
        ("target", None),
        ("isAl", None),
        ("", None),
        ("f", None),
        ("fir", None),
        ("wqevxc", None),
        ("ialsnuaip", None),
        ("xy", None),
    ] {
        assert_eq!(suggest(input, dict), want, "{input}");
    }
    // java.util.HashSet<String> order: buckets by spread hash, 16 buckets.
    assert_eq!(
        starlark::errors::spell_checker::java_hash_set_order(["b", "a", "c"].map(str::to_owned)),
        ["a", "b", "c"]
    );
}

#[test]
fn patch_0050_name_errors() {
    assert_eq!(eval("r = foo"), Err("name 'foo' is not defined".into()));
    assert_eq!(
        eval("r = lenn([])"),
        Err("name 'lenn' is not defined (did you mean 'len'?)".into())
    );
    assert_eq!(
        eval("def f():\n  print(x)\n  x = 1\nf()"),
        Err("local variable 'x' is referenced before assignment.".into())
    );
    assert_eq!(
        eval("def f():\n  return y\nr = f()\ny = 1"),
        Err("global variable 'y' is referenced before assignment.".into())
    );
}

#[test]
fn patch_0051_value_errors() {
    for (src, want) in [
        ("r = 1 + 'a'", "unsupported binary operation: int + string"),
        ("r = -'a'", "unsupported unary operation: -string"),
        ("r = 1 < 'a'", "unsupported comparison: int <=> string"),
        (
            "r = 1 in 'a'",
            "'in <string>' requires string as left operand, not 'int'",
        ),
        ("r = 1 in 2", "unsupported binary operation: int in int"),
        ("r = 1[0]", "type 'int' has no operator [](int)"),
        ("r = 1()", "'int' object is not callable"),
        ("r = [x for x in 1]", "type 'int' is not iterable"),
        (
            "r = [1][5]",
            "index out of range (index is 5, but sequence has 1 elements)",
        ),
        (
            "r = 'ab'[-3]",
            "index out of range (index is -3, but sequence has 2 elements)",
        ),
        ("r = [1]['a']", "got string for sequence index, want int"),
        ("r = {}['a']", "key \"a\" not found in dictionary"),
        ("r = {}[[]]", "key [] not found in dictionary"),
        ("r = {[]: 1}", "unhashable type: 'list'"),
        (
            "r = {1: 1, 1: 2}",
            "dictionary expression has duplicate key: 1",
        ),
        ("r = (1).foo", "'int' value has no field or method 'foo'"),
        (
            "r = 'a'.uper()",
            "'string' value has no field or method 'uper' (did you mean 'upper'?)",
        ),
        (
            "a, b = 1",
            "got 'int' in sequence assignment (want 2-element sequence)",
        ),
        ("a, b = [1]", "too few values to unpack (got 1, want 2)"),
        (
            "a, b = [1, 2, 3]",
            "too many values to unpack (got 3, want 2)",
        ),
        ("r = (1,)[1:2:0]", "slice step cannot be zero"),
        ("r = 1 >> -1", "negative shift count: -1"),
        (
            "r = 1 << (1 << 40)",
            "got 1099511627776 for shift count, want value in signed 32-bit range",
        ),
        (
            "r = '%z' % (1,)",
            "unsupported format character \"z\" at index 1 in \"%z\"",
        ),
        (
            "r = '%s %s' % (1,)",
            "not enough arguments for format pattern \"%s %s\": (1,)",
        ),
        (
            "r = '%s' % (1, 2)",
            "not all arguments converted during string formatting",
        ),
        ("r = '{}'.format()", "No replacement found for index 0"),
        ("r = '{x}'.format()", "Missing argument 'x'"),
        (
            "r = '{} {0}'.format(1, 2)",
            "Cannot mix manual and automatic numbering of positional fields",
        ),
        ("r = float('x')", "invalid float literal: x"),
        ("r = float('1e999')", "floating-point number too large"),
        ("r = range(1, 2, 0)", "step cannot be 0"),
        (
            "r = [].pop()",
            "index out of range (index is -1, but sequence has 0 elements)",
        ),
        ("r = [1].index(2)", "item 2 not found in list"),
        ("r = {}.pop('a')", "KeyError: \"a\""),
        ("r = {}.popitem()", "popitem: empty dictionary"),
        (
            "r = dict([1])",
            "in dict, dictionary update sequence element #0 is not iterable (int)",
        ),
        ("r = 'a'.index('b')", "substring not found"),
        ("r = 'a'.partition('')", "empty separator"),
        ("r = max([])", "expected at least one item"),
        (
            "r = 'a'.startswith((1,))",
            "at index 0 of sub, got element of type int, want string",
        ),
    ] {
        assert_eq!(eval(src), Err(want.to_owned()), "{src}");
    }
    assert_eq!(
        eval("def f():\n  l = [1]\n  for x in l:\n    l.append(x)\nf()"),
        Err("list value is temporarily immutable due to active for-loop iteration".into())
    );
    // Java Sequence.compare tests equality first; `list += tuple` is the binary `+`.
    assert_eq!(eval("r = (None,) < (None,)"), Ok("False".into()));
    assert_eq!(
        eval("def f():\n  l = [1]\n  l += (2,)\nf()"),
        Err("unsupported binary operation: list + tuple".into())
    );
    assert_eq!(eval("r = float(' 1.5 ')"), Ok("1.5".into()));
}

#[test]
fn patch_0052_argument_errors() {
    for (src, want) in [
        (
            "def f(a, b):\n  pass\nf(1)",
            "f() missing 1 required positional argument: b",
        ),
        (
            "def f(*, a, b):\n  pass\nf()",
            "f() missing 2 required keyword-only arguments: a, b",
        ),
        (
            "def f(a):\n  pass\nf(1, 2)",
            "f() accepts no more than 1 positional argument but got 2",
        ),
        (
            "def f():\n  pass\nf(1)",
            "f() does not accept positional arguments, but got 1",
        ),
        (
            "def f(a):\n  pass\nf(b = 1, c = 2)",
            "f() got unexpected keyword arguments: b, c",
        ),
        (
            "def f(alpha):\n  pass\nf(alpah = 1)",
            "f() got unexpected keyword argument: alpah (did you mean 'alpha'?)",
        ),
        (
            "def f(a):\n  pass\nf(1, a = 2)",
            "f() got multiple values for parameter 'a'",
        ),
        (
            "f = lambda a: a\nf()",
            "lambda() missing 1 required positional argument: a",
        ),
        ("len()", "len() missing 1 required positional argument: x"),
        (
            "len([], [])",
            "len() accepts no more than 1 positional argument but got 2",
        ),
        (
            "len(x = [])",
            "len() got named argument for positional-only parameter 'x'",
        ),
        (
            "'a'.split(maxsplt = 1)",
            "split() got unexpected keyword argument 'maxsplt' (did you mean 'maxsplit'?)",
        ),
        ("'a'.elems(1)", "elems() got unexpected positional argument"),
        (
            "len(1)",
            "in call to len(), parameter 'x' got value of type 'int', want 'iterable or string'",
        ),
        (
            "'a'.startswith(1)",
            "in call to startswith(), parameter 'sub' got value of type 'int', want 'string or tuple'",
        ),
        (
            "int([])",
            "in call to int(), parameter 'x' got value of type 'list', want 'string, bool, int, or float'",
        ),
        (
            "list(1)",
            "in call to list(), parameter 'x' got value of type 'int', want 'iterable'",
        ),
        (
            "','.join([1])",
            "expected string for sequence element 0, got '1' of type int",
        ),
        (
            "def f(*a):\n  pass\nf(*1)",
            "argument after * must be an iterable, not int",
        ),
        (
            "def f(**a):\n  pass\nf(**1)",
            "argument after ** must be a dict, not int",
        ),
        (
            "def f(**a):\n  pass\nf(**{1: 2})",
            "keywords must be strings, not int",
        ),
        (
            "range('a')",
            "in call to range(), parameter 'start_or_stop' got value of type 'string', want 'int'",
        ),
        (
            "range(1 << 40)",
            "got 1099511627776 for stop, want value in signed 32-bit range",
        ),
    ] {
        assert_eq!(eval(src), Err(want.to_owned()), "{src}");
    }
}

#[test]
fn patch_0053_lexer_errors() {
    for (src, want) in [
        ("x = 1 $ 2\n", "1:7: invalid character: '$'"),
        (
            "def f():\n        x = 1\n    y = 2\n",
            "3:4: indentation error",
        ),
        ("x = 0x\n", "1:5: invalid hex literal"),
        ("x = 0o9\n", "1:5: invalid base-8 integer literal: 0o9"),
        ("x = 1e\n", "1:5: invalid float literal"),
        (
            "import os\n",
            "1:1: 'import' not supported, use 'load' instead",
        ),
        ("class X: pass\n", "1:1: keyword 'class' not supported"),
    ] {
        assert_eq!(parse_error(src), want, "{src:?}");
    }
}

#[test]
fn patch_0054_parser_errors() {
    for (src, want) in [
        (
            "x = \n",
            "1:5: syntax error at 'newline': expected expression",
        ),
        ("x = (1, 2\ny = 3\n", "2:1: syntax error at 'y': expected )"),
        (
            "x = [1 2]\n",
            "1:8: syntax error at '2': expected ',', 'for' or ']'",
        ),
        (
            "x = [y for y in z :]\n",
            "1:19: syntax error at ':': expected ']', 'for' or 'if'",
        ),
        (
            "x = f(y for y in z)\n",
            "1:9: syntax error at 'for': Starlark does not support Python-style generator expressions",
        ),
        (
            "x = \"a\" \"b\"\n",
            "1:9: Implicit string concatenation is forbidden, use the + operator",
        ),
        (
            "x = 1 < 2 < 3\n",
            "1:11: Operator '<' is not associative with operator '<'. Use parens.",
        ),
        (
            "x = 1 if 2\n",
            "1:5: missing else clause in conditional expression or semicolon before if",
        ),
        (
            "load(\":a.bzl\")\n",
            "1:14: syntax error at ')': expected at least one symbol to load",
        ),
        (
            "load(\":a.bzl\", x = 1)\n",
            "1:20: syntax error at '1': expected string",
        ),
        ("def f():\nx = 1\n", "2:1: expected an indented block"),
        ("x = 1\n  y = 2\n", "2:2: indentation error"),
        ("print(1 2)\n", "1:9: syntax error at '2': expected ,"),
    ] {
        assert_eq!(parse_error(src), want, "{src:?}");
    }
}

#[test]
fn patch_0055_static_errors() {
    for (src, want) in [
        (
            "f(*a, 1)\n",
            "1:7: positional argument may not follow *args",
        ),
        ("f(a = 1, a = 2)\n", "1:10: duplicate keyword argument: a"),
        (
            "f(**a, b = 1)\n",
            "1:8: keyword argument b may not follow **kwargs",
        ),
        ("def f(a, a):\n  pass\n", "1:10: duplicate parameter: a"),
        (
            "def f(a = 1, b):\n  pass\n",
            "1:14: required positional parameter b may not follow an optional parameter",
        ),
        (
            "def f(**k, a):\n  pass\n",
            "1:12: required parameter a may not follow **k",
        ),
        (
            "def f(*a, *b):\n  pass\n",
            "1:11: multiple * parameters not allowed",
        ),
        (
            "def f(*):\n  pass\n",
            "1:7: bare * must be followed by keyword-only parameters",
        ),
        (
            "for x in []:\n  pass\n",
            "1:1: for loops are not allowed at the top level. You may move it inside a function or use a comprehension, [f(x) for x in sequence]",
        ),
        (
            "def f():\n  break\n",
            "2:3: break statement must be inside a for loop",
        ),
        ("1 = 2\n", "1:1: cannot assign to '1'"),
        (
            "[a, b] += 1\n",
            "1:8: cannot perform augmented assignment on a list or tuple expression",
        ),
        (
            "x = 1, 2,\n",
            "1:10: Trailing comma is allowed only in parenthesized tuples.",
        ),
        (
            "def f(x: int):\n  pass\n",
            "1:8: syntax error at ':': type annotations are disallowed",
        ),
    ] {
        assert_eq!(parse_error(src), want, "{src:?}");
    }
}

/// Java Eval.execLoad (Eval.java:261): a symbol the loaded file does not bind globally (missing,
/// or only bound by that file's own `load`) fails with "file 'M' does not contain symbol 'S'"
/// and SpellChecker's suggestion over the file's globals, located one char after the start of
/// the original name's string literal.
#[test]
fn patch_0057_load_missing_symbol() {
    use starlark::environment::FrozenModule;
    use starlark::eval::ReturnFileLoader;
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let globals = dialect::bazel_universe();
            let run = |file: &str,
                       src: &str,
                       loads: &[(&str, &FrozenModule)]|
             -> Result<FrozenModule, (String, String)> {
                let ast = AstModule::parse(file, src.to_owned(), &dialect::bzl_dialect()).unwrap();
                Module::with_temp_heap(|module| {
                    let loader = ReturnFileLoader {
                        modules: &loads.iter().copied().collect(),
                    };
                    let mut e = Evaluator::new(&module);
                    e.set_loader(&loader);
                    if let Err(err) = e.eval_module(ast, &globals) {
                        let span = err.span().expect("error has a span");
                        let p = span.resolve_span().begin;
                        return Err((
                            format!("{}:{}", p.line + 1, p.column + 1),
                            bare_message(&err),
                        ));
                    }
                    drop(e);
                    Ok(module.freeze().unwrap())
                })
            };
            let a = run("a.bzl", "foo = 1\n_bar = 2\n", &[]).unwrap();
            assert_eq!(
                run("b.bzl", "load('a.bzl', 'fooo')\n", &[("a.bzl", &a)]).unwrap_err(),
                (
                    "1:16".to_owned(),
                    "file 'a.bzl' does not contain symbol 'fooo' (did you mean 'foo'?)".to_owned()
                )
            );
            // Private globals are candidates (Module.getGlobals has them).
            assert_eq!(
                run("b.bzl", "load('a.bzl', x = 'bar')\n", &[("a.bzl", &a)]).unwrap_err(),
                (
                    "1:20".to_owned(),
                    "file 'a.bzl' does not contain symbol 'bar' (did you mean '_bar'?)".to_owned()
                )
            );
            assert_eq!(
                run("b.bzl", "load('a.bzl', 'zzzzzz')\n", &[("a.bzl", &a)]).unwrap_err(),
                (
                    "1:16".to_owned(),
                    "file 'a.bzl' does not contain symbol 'zzzzzz'".to_owned()
                )
            );
            // A name the loaded file only binds by `load` is not one of its globals.
            let b = run(
                "b.bzl",
                "load('a.bzl', 'foo')\nfood = 2\n",
                &[("a.bzl", &a)],
            )
            .unwrap();
            assert_eq!(
                b.java_globals()
                    .map(|n| n.as_str().to_owned())
                    .collect::<Vec<_>>(),
                ["food"]
            );
            assert_eq!(
                run("c.bzl", "load('b.bzl', 'foo')\n", &[("b.bzl", &b)]).unwrap_err(),
                (
                    "1:16".to_owned(),
                    "file 'b.bzl' does not contain symbol 'foo' (did you mean 'food'?)".to_owned()
                )
            );
            assert_eq!(
                run(
                    "c.bzl",
                    "load('b.bzl', 'food')\nx = food\n",
                    &[("b.bzl", &b)]
                )
                .unwrap()
                .java_globals()
                .map(|n| n.as_str().to_owned())
                .collect::<Vec<_>>(),
                ["x"]
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Java ParamDescriptor.getTypeErrorMessage from Bazel's annotations, by receiver: `list.index`
/// declares `start` as `int`, `string.index` as `int or NoneType` (oracle probes p27, p28 of the
/// loading-fix-1 report).
#[test]
fn patch_0058_java_param_types() {
    assert_eq!(
        eval("r = [1].index(1, 'a')"),
        Err("in call to index(), parameter 'start' got value of type 'string', want 'int'".into())
    );
    assert_eq!(
        eval("r = 'a'.index('a', 'x')"),
        Err(
            "in call to index(), parameter 'start' got value of type 'string', want 'int or NoneType'"
                .into()
        )
    );
}

/// Bazel 9.3.2 indexes no builtin function: `list[int]` is "type 'builtin_function_or_method'
/// has no operator [](builtin_function_or_method)" (oracle probe q89 of the loading-fix-1
/// report).
#[test]
fn patch_0059_builtin_has_no_index() {
    assert_eq!(
        eval("r = list[int]"),
        Err(
            "type 'builtin_function_or_method' has no operator [](builtin_function_or_method)"
                .into()
        )
    );
    assert_eq!(
        eval("r = set[1]"),
        Err("type 'builtin_function_or_method' has no operator [](int)".into())
    );
}

/// Java compares nested values without a depth limit: Bazel 9.3.2 evaluates `a == b` for two
/// 5000-deep lists to True (oracle probe q87). Run on a 256 MiB stack, Blaze's evaluation
/// stack (`blaze_starlark::eval::EVAL_STACK_SIZE`), in this (debug) build.
#[test]
fn patch_0060_deep_comparison() {
    let r = std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            let globals = dialect::bazel_universe();
            let src = "def f(n):\n    a = []\n    b = []\n    for i in range(n):\n        a = [a]\n        b = [b]\n    return a == b, a < [b]\nr = f(15000)\n";
            let ast = AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.eval_module(ast, &globals).map_err(|e| bare_message(&e))?;
                Ok::<_, String>(module.get("r").unwrap().to_repr())
            })
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(r, Ok("(True, True)".to_owned()));
}

/// Patch 0060, round 2: on a thread with a small stack (2 MiB here; 15000 levels need more than
/// that, so the 20000-level cap alone would let the native stack overflow) a deep comparison
/// stops with an error before the native stack overflows; a 5000-deep tuple hashes on a 256 MiB stack (Bazel hashes it: oracle probe
/// q105 of loading-fix-2).
#[test]
fn patch_0060_guard_follows_the_thread_stack() {
    let run = |stack: usize, src: &'static str| {
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn(move || {
                let globals = dialect::bazel_universe();
                let ast =
                    AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
                Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    e.eval_module(ast, &globals).map_err(|e| bare_message(&e))?;
                    Ok::<_, String>(module.get("r").unwrap().to_repr())
                })
            })
            .unwrap()
            .join()
            .unwrap()
    };
    let deep_eq = "def f(n):\n    a = []\n    b = []\n    for i in range(n):\n        a = [a]\n        b = [b]\n    return a == b\nr = f(15000)\n";
    assert_eq!(
        run(2 << 20, deep_eq),
        Err("Too many recursion levels".to_owned())
    );
    let deep_hash = "def f(n):\n    t = ()\n    for i in range(n):\n        t = (t,)\n    return len({t: 1})\nr = f(5000)\n";
    assert_eq!(run(256 << 20, deep_hash), Ok("1".to_owned()));
}

/// Patch 0064: the `extra` of the running evaluator (Blaze: the `ThreadContext`).
#[derive(starlark::any::ProvidesStaticType)]
struct ExtraMarker;

/// Java `Dict.ImmutableKeyTrackingDict` (net/starlark/java/eval/Dict.java:789): only present
/// keys are tracked; `containsKey` and `get` (`in`, `[]`, `get`) record the key, `keySet` and
/// `entrySet` (iteration, `repr`, copies, `**`) record every key; `keys()`, `items()`,
/// `values()`, `len` and `==` read the contents and record nothing.
#[test]
fn patch_0063_key_tracking_dict() {
    let ok = |body: &str, want: &str| {
        let src: &'static str = Box::leak(
            format!("d = key_tracking_dict({{'a': 1, 'b': 2, 'c': 3}})\n{body}").into_boxed_str(),
        );
        assert_eq!(eval_with_probe(src), Ok(want.to_owned()), "{body}");
    };
    ok("r = accessed_keys(d)", "[]");
    ok(
        "x = ('z' in d, d.get('y'), d.get('y', 0))\nr = accessed_keys(d)",
        "[]",
    );
    ok(
        "x = ('c' in d, d['a'], d.get('c'), 'a' in d)\nr = accessed_keys(d)",
        r#"["c", "a"]"#,
    );
    ok(
        "x = (d.keys(), d.items(), d.values(), len(d), d == {}, dict_is_immutable(d))\nr = accessed_keys(d)",
        "[]",
    );
    ok(
        "x = d['b']\nx = [k for k in d]\nr = accessed_keys(d)",
        r#"["b", "a", "c"]"#,
    );
    ok("x = repr(d)\nr = accessed_keys(d)", r#"["a", "b", "c"]"#);
    ok("x = str(d)\nr = accessed_keys(d)", r#"["a", "b", "c"]"#);
    ok("x = dict(d)\nr = accessed_keys(d)", r#"["a", "b", "c"]"#);
    ok("x = {} | d\nr = accessed_keys(d)", r#"["a", "b", "c"]"#);
    ok("x = {}\nx |= d\nr = accessed_keys(d)", r#"["a", "b", "c"]"#);
    ok(
        "x = {}\nx.update(d)\nr = accessed_keys(d)",
        r#"["a", "b", "c"]"#,
    );
    ok(
        "def f(**kw):\n    return kw\nx = f(**d)\nr = accessed_keys(d)",
        r#"["a", "b", "c"]"#,
    );
    ok("r = accessed_keys({'a': 1})", "None");
    // Round 2 (P63-2): Java `x == d` is `x.contents.equals(d)`. A mutable `x`
    // (`AbstractMap.equals`) reads `d.get(k)` for its keys, in order, when the sizes are equal,
    // until the first missing key or unequal value; an immutable `x` (`ImmutableMap`) reads
    // `d.entrySet()`. `d == x` reads nothing of `d`.
    ok(
        "x = {'c': 3, 'a': 1, 'b': 2} == d\nr = accessed_keys(d)",
        r#"["c", "a", "b"]"#,
    );
    ok(
        "x = {'b': 2, 'z': 0, 'a': 1} == d\nr = accessed_keys(d)",
        r#"["b"]"#,
    );
    ok(
        "x = {'b': 9, 'a': 1, 'c': 3} == d\nr = accessed_keys(d)",
        r#"["b"]"#,
    );
    ok("x = {'a': 1} == d\nr = accessed_keys(d)", "[]");
    ok(
        "x = d == {'a': 1, 'b': 2, 'c': 3}\nr = accessed_keys(d)",
        "[]",
    );
    ok(
        "x = immutable_dict({'a': 1}) == d\nr = accessed_keys(d)",
        r#"["a", "b", "c"]"#,
    );
    // Immutable as patch 0018's dicts.
    assert_eq!(
        eval_with_probe("d = key_tracking_dict({'a': 1})\nd['b'] = 2"),
        Err("trying to mutate a frozen dict value".into())
    );
    assert_eq!(
        eval_with_probe("d = key_tracking_dict({'a': 1})\nr = d['z']"),
        Err("key \"z\" not found in dictionary".into())
    );
}

/// `Starlark.str(x, semantics)` reads the semantics of the thread that converts; a value's
/// `collect_str` reaches it through the running evaluator's `extra`, set for the duration of
/// `eval_module` and `eval_function` and restored afterwards.
#[test]
fn patch_0064_current_extra() {
    assert_eq!(
        eval_with_probe("r = current_extra_is_marker()"),
        Ok("None".into())
    );
    let r = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let (mut builder, _, _) = dialect::bazel_universe_builder();
            probe::globals(&mut builder);
            let globals = builder.build();
            let ast = AstModule::parse(
                "t.bzl",
                "def f():\n    return current_extra_is_marker()\nr = (current_extra_is_marker(), f())".to_owned(),
                &dialect::bzl_dialect(),
            )
            .unwrap();
            let marker = ExtraMarker;
            let outside_before = starlark::eval::with_current_extra(|e| e.is_some());
            let r = Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.extra = Some(&marker);
                e.eval_module(ast, &globals).map_err(|e| bare_message(&e))?;
                Ok::<_, String>(module.get("r").map(|v| v.to_repr()).unwrap_or_default())
            });
            let outside_after = starlark::eval::with_current_extra(|e| e.is_some());
            (outside_before, r, outside_after)
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(r, (false, Ok("(True, True)".to_owned()), false));
}

/// Patch 0062 (round 3): the table's Java class names that are not Starlark type names:
/// `StarlarkValue` and `Iterable` in the crate, the provider interfaces through a registered
/// matcher (here one that takes a tuple for a `structure`, standing in for Blaze's).
#[test]
fn patch_0062_round_3_java_interface_names() {
    use starlark::values::dict::AllocDict;
    use starlark::values::list::AllocList;
    use starlark::values::{Heap, Value, java_param_accepts, register_java_interface_matcher};
    Heap::temp(|heap| {
        let string = heap.alloc("s");
        let int = heap.alloc(1);
        let tuple = heap.alloc((1,));
        let list = heap.alloc(AllocList([1]));
        let dict = heap.alloc(AllocDict([("u", 1)]));
        let none = Value::new_none();
        let bool_ = Value::new_bool(true);
        // `cc_internal.freeze(value: StarlarkValue)`: every value but a string or a bool.
        let freeze = |v| java_param_accepts("freeze", Some("cc_internal"), "value", v);
        assert_eq!(freeze(int), Some(true));
        assert_eq!(freeze(none), Some(true));
        assert_eq!(freeze(dict), Some(true));
        assert_eq!(freeze(string), Some(false));
        assert_eq!(freeze(bool_), Some(false));
        // `repository_ctx.download(url: string or Iterable)`.
        let download = |v| java_param_accepts("download", Some("repository_ctx"), "url", v);
        assert_eq!(download(string), Some(true));
        assert_eq!(download(list), Some(true));
        assert_eq!(download(tuple), Some(true));
        assert_eq!(download(dict), Some(true));
        assert_eq!(download(int), Some(false));
        // `proto.encode_text(x: structure or NativeInfo)`: unknown until a matcher knows the
        // embedder's interfaces (patch 0096). Another test may have registered the matcher.
        let encode = |v| java_param_accepts("encode_text", Some("proto"), "x", v);
        assert!(matches!(encode(tuple), None | Some(true)));
        fn matcher(name: &str, v: Value) -> Option<bool> {
            (name == "structure").then(|| v.get_type() == "tuple")
        }
        register_java_interface_matcher(matcher);
        register_java_interface_matcher(matcher);
        assert_eq!(encode(tuple), Some(true));
        // Not a `structure`; no matcher decides `NativeInfo` here: no answer (patch 0096).
        assert_eq!(encode(int), None);
    });
}

/// Patch 0096 (re-check, 2026-12-12): the type table no longer rejects what Java accepts when a
/// builtin's own error is replaced by Java's first argument error. On the oracle
/// (`~/.cache/blaze/work/debugger-fix/s1-1212/run.sh`), `glob(range(3))` fails with "expected
/// value of type 'string' for element 0 of 'glob' argument, but got 0 (int)" (a range is a
/// `Sequence`, RangeList.java:54), and `proto.encode_text(struct(a = [None]))` with "in struct
/// field .a: at list index 0: got NoneType, ..." (a struct is a `Structure`): neither is a
/// parameter type error. An embedder interface that no matcher decides gives no answer, so no
/// type error is made up for it.
#[test]
fn patch_0096_type_table_accepts_what_java_accepts() {
    use starlark::values::java_param_accepts;
    let globals = dialect::bazel_universe();
    let ast = AstModule::parse(
        "t.bzl",
        "(range(3), [\"a\"], 1)".to_owned(),
        &dialect::bzl_dialect(),
    )
    .unwrap();
    Module::with_temp_heap(|module| {
        let mut e = Evaluator::new(&module);
        let values = e.eval_module(ast, &globals).unwrap();
        let (range, list, int) = (
            values.at(module.heap().alloc(0), module.heap()).unwrap(),
            values.at(module.heap().alloc(1), module.heap()).unwrap(),
            values.at(module.heap().alloc(2), module.heap()).unwrap(),
        );
        assert_eq!(range.get_type(), "range");
        let glob = |v| java_param_accepts("glob", Some("native"), "include", v);
        assert_eq!(glob(range), Some(true));
        assert_eq!(glob(list), Some(true));
        assert_eq!(glob(int), Some(false));
        // `cc_common.compile(cc_toolchain: Info)`: no matcher for `Info` in this process.
        let compile = |v| java_param_accepts("compile", Some("cc_common"), "cc_toolchain", v);
        assert_eq!(compile(int), None);
    });
}

/// A native callable with a location (Java `StarlarkCallable.getLocation()` other than BUILTIN,
/// e.g. a provider at its definition): a call stack frame of it carries that location.
mod located {
    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::codemap::FileSpan;
    use starlark::eval::Arguments;
    use starlark::eval::Evaluator;
    use starlark::starlark_simple_value;
    use starlark::values::NoSerialize;
    use starlark::values::StarlarkValue;
    use starlark::values::Value;
    use starlark::values::starlark_value;

    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    pub struct Located;

    impl std::fmt::Display for Located {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "<located>")
        }
    }

    starlark_simple_value!(Located);

    #[starlark_value(type = "located")]
    impl<'v> StarlarkValue<'v> for Located {
        fn invoke(
            &self,
            _me: Value<'v>,
            _args: &Arguments<'v, '_>,
            _eval: &mut Evaluator<'v, '_, '_>,
        ) -> starlark::Result<Value<'v>> {
            Err(starlark::Error::new_other(anyhow::anyhow!("boom")))
        }

        fn name_for_call_stack(&self, _me: Value<'v>) -> String {
            "Located".to_owned()
        }

        fn callable_location(&self) -> Option<FileSpan> {
            Some(FileSpan::new(
                "def.bzl".to_owned(),
                "Located = x".to_owned(),
            ))
        }
    }
}

/// Patch 0066: an error raised by a native callable with a location has that location on the
/// callable's frame (`Frame::callable_location`); other frames have none.
#[test]
fn patch_0066_native_callable_location() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let globals = dialect::bazel_universe();
            let ast = AstModule::parse(
                "t.bzl",
                "def f():\n    located()\nf()\n".to_owned(),
                &dialect::bzl_dialect(),
            )
            .unwrap();
            Module::with_temp_heap(|module| {
                module.set("located", module.heap().alloc(located::Located));
                let mut e = Evaluator::new(&module);
                let err = e.eval_module(ast, &globals).unwrap_err();
                let frames = &err.call_stack().frames;
                let names: Vec<&str> = frames.iter().map(|f| f.name.as_str()).collect();
                assert_eq!(names, ["f", "Located"]);
                assert!(frames[0].callable_location.is_none());
                let location = frames[1].callable_location.as_ref().unwrap();
                assert_eq!(location.filename(), "def.bzl");
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Patch 0067: Java `StarlarkFunction.repr` names the module's client data also while the module
/// executes (`<function f from //p:t.bzl>`); without an extra value there is no ` from`.
#[test]
fn patch_0067_def_repr_during_module_execution() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let globals = dialect::bazel_universe();
            let run = |extra: Option<&'static str>| {
                let ast = AstModule::parse(
                    "t.bzl",
                    "def f():\n    pass\nr = repr(f)\nl = str([lambda: 0])\n".to_owned(),
                    &dialect::bzl_dialect(),
                )
                .unwrap();
                Module::with_temp_heap(|module| {
                    if let Some(extra) = extra {
                        module.set_extra_value(module.heap().alloc(extra));
                    }
                    let mut e = Evaluator::new(&module);
                    e.eval_module(ast, &globals).unwrap();
                    (
                        module.get("r").unwrap().unpack_str().unwrap().to_owned(),
                        module.get("l").unwrap().unpack_str().unwrap().to_owned(),
                    )
                })
            };
            assert_eq!(
                run(Some("//p:t.bzl")),
                (
                    "<function f from //p:t.bzl>".to_owned(),
                    "[<function lambda from //p:t.bzl>]".to_owned()
                )
            );
            assert_eq!(
                run(None),
                ("<function f>".to_owned(), "[<function lambda>]".to_owned())
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

mod java_map {
    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::starlark_simple_value;
    use starlark::values::Heap;
    use starlark::values::NoSerialize;
    use starlark::values::StarlarkValue;
    use starlark::values::Value;
    use starlark::values::starlark_value;

    /// A native value Java would implement as a `Map` (like Bazel's `existing_rule` views):
    /// `{"a": 1, "b": 2}`.
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    pub struct JavaMap;

    impl std::fmt::Display for JavaMap {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "<java map>")
        }
    }

    starlark_simple_value!(JavaMap);

    // Java `Starlark.type` of a `Map` that is not a `Dict` (Starlark.java:397).
    #[starlark_value(type = "Map")]
    impl<'v> StarlarkValue<'v> for JavaMap {
        fn java_map_entries(
            &self,
            heap: Heap<'v>,
        ) -> Option<starlark::Result<Vec<(Value<'v>, Value<'v>)>>> {
            Some(Ok(vec![
                (heap.alloc("a"), heap.alloc(1)),
                (heap.alloc("b"), heap.alloc(2)),
            ]))
        }
    }
}

/// Patch 0068: a native value with `java_map_entries` is accepted where Java accepts any `Map`:
/// `dict(m)`, `d.update(m)`, `f(**m)`, `m | d`, `d | m`, `m | m`, `d |= m` and set methods.
#[test]
fn patch_0068_java_map_values() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let globals = dialect::bazel_universe();
            let program = r#"
def f(**kw):
    return kw
d = {"z": 0}
d.update(m)
e = {"z": 0}
e |= m
r = repr((
    dict(m),
    dict(m, c = 3),
    d,
    f(**m),
    m | {"c": 3},
    {"c": 3} | m,
    m | m,
    e,
    sorted(set().union(m)),
))
"#;
            let ast =
                AstModule::parse("t.bzl", program.to_owned(), &dialect::bzl_dialect()).unwrap();
            Module::with_temp_heap(|module| {
                module.set("m", module.heap().alloc(java_map::JavaMap));
                let mut e = Evaluator::new(&module);
                e.eval_module(ast, &globals).unwrap();
                assert_eq!(
                    module.get("r").unwrap().unpack_str().unwrap(),
                    "({\"a\": 1, \"b\": 2}, {\"a\": 1, \"b\": 2, \"c\": 3}, \
                     {\"z\": 0, \"a\": 1, \"b\": 2}, {\"a\": 1, \"b\": 2}, \
                     {\"a\": 1, \"b\": 2, \"c\": 3}, {\"c\": 3, \"a\": 1, \"b\": 2}, \
                     {\"a\": 1, \"b\": 2}, {\"z\": 0, \"a\": 1, \"b\": 2}, [\"a\", \"b\"])"
                );
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Patch 0069: a dict equals a native `Map` with the same entries (Java `Dict.equals`, i.e.
/// `AbstractMap.equals`); the map's own equality stays identity (Bazel's views do not override
/// `equals`). `java_map_entries` is public.
#[test]
fn patch_0069_dict_equals_java_map() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let globals = dialect::bazel_universe();
            let program = r#"
r = repr((
    dict(m) == m,
    m == dict(m),
    {"b": 2, "a": 1} == m,
    {"a": 1} == m,
    {"a": 1, "b": 3} == m,
    {"a": 1, "b": 2, "c": 3} == m,
    dict(m) != m,
    [dict(m)] == [m],
    (dict(m),) == (m,),
    m == m,
))
"#;
            let ast =
                AstModule::parse("t.bzl", program.to_owned(), &dialect::bzl_dialect()).unwrap();
            Module::with_temp_heap(|module| {
                let m = module.heap().alloc(java_map::JavaMap);
                module.set("m", m);
                let entries = starlark::values::dict::java_map_entries(m, module.heap())
                    .unwrap()
                    .unwrap();
                assert_eq!(entries.len(), 2);
                assert!(
                    starlark::values::dict::java_map_entries(module.heap().alloc(1), module.heap())
                        .is_none()
                );
                let mut e = Evaluator::new(&module);
                e.eval_module(ast, &globals).unwrap();
                assert_eq!(
                    module.get("r").unwrap().unpack_str().unwrap(),
                    "(True, False, True, False, False, False, False, True, True, True)"
                );
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Patch 0075: `x in list` and `x in tuple` compare `x.equals(elem)`, the left operand first
/// (Java `MutableStarlarkList.contains`, `RegularTuple.contains`). With patch 0069's asymmetric
/// equality a native `Map` is not in a list holding an equal dict, but the dict is in a list
/// holding the map (review 2026-11-26-patches-fixture round 2, R2-1; the oracle prints
/// `False True False True` for the `existing_rule` view).
#[test]
fn patch_0075_in_compares_left_operand_first() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let globals = dialect::bazel_universe();
            let program = r#"
d = dict(m)
r = repr((
    m in [d],
    d in [m],
    m in (d,),
    d in (m,),
    m in (1, d),
    d in (1, m),
    m in [m],
    d in [d],
    1 in [1.0],
))
"#;
            let ast =
                AstModule::parse("t.bzl", program.to_owned(), &dialect::bzl_dialect()).unwrap();
            Module::with_temp_heap(|module| {
                module.set("m", module.heap().alloc(java_map::JavaMap));
                let mut e = Evaluator::new(&module);
                e.eval_module(ast, &globals).unwrap();
                assert_eq!(
                    module.get("r").unwrap().unpack_str().unwrap(),
                    "(False, True, False, True, False, True, True, True, True)"
                );
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Patch 0070: with `Evaluator::before_each_statement`, the hook runs once before every
/// statement, at its start, as Java's `Eval.exec` calls its debugger (Eval.java:287): a module
/// docstring, a `load`, a `def`, a function's docstring, `pass`, a constant `if` and the
/// statement under it, a `for` over an empty list, an expression statement without effect, and
/// `return`. Continued statements (after a call returns) are reported as such.
#[test]
fn patch_0070_hook_before_every_statement() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            use starlark::codemap::FileSpanRef;
            use starlark::eval::BeforeStmtFunc;
            use starlark::eval::ReturnFileLoader;
            let globals = dialect::bazel_universe();
            let other = Module::with_temp_heap(|module| {
                module.set("K", module.heap().alloc(7));
                module.freeze()
            })
            .unwrap();
            let program = r#""""Module doc."""
load(":other.bzl", "K")

def helper(name):
    """Doc."""
    pass
    if True:
        x = 1
    elif K:
        pass
    for i in []:
        pass
    [name, name]
    return x

helper("a")
"#;
            let ast =
                AstModule::parse("t.bzl", program.to_owned(), &dialect::bzl_dialect()).unwrap();
            let calls = std::cell::RefCell::new(Vec::<(usize, usize, bool)>::new());
            let hook = |span: FileSpanRef, continued: bool, _: &mut Evaluator<'_, '_, '_>| {
                let at = span.resolve_span().begin;
                calls
                    .borrow_mut()
                    .push((at.line + 1, at.column + 1, continued));
            };
            let modules = std::collections::HashMap::from([(":other.bzl", &other)]);
            let loader = ReturnFileLoader { modules: &modules };
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.set_loader(&loader);
                e.before_each_statement(BeforeStmtFunc::Fn(&hook));
                e.eval_module(ast, &globals).unwrap();
            });
            let statements: Vec<(usize, usize)> = calls
                .borrow()
                .iter()
                .filter(|(_, _, continued)| !continued)
                .map(|&(l, c, _)| (l, c))
                .collect();
            assert_eq!(
                statements,
                [
                    (1, 1),
                    (2, 1),
                    (4, 1),
                    (16, 1),
                    (5, 5),
                    (6, 5),
                    (7, 5),
                    (8, 9),
                    (11, 5),
                    (13, 5),
                    (14, 5),
                ]
            );
            // The rest of `helper("a")` after the call returns.
            assert!(
                calls
                    .borrow()
                    .iter()
                    .any(|&(l, _, continued)| l == 16 && continued)
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

mod frames_probe {
    use starlark::environment::GlobalsBuilder;
    use starlark::eval::Evaluator;
    use starlark::starlark_module;
    use starlark::values::none::NoneType;

    thread_local! {
        pub static SEEN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// `frames()` records the locals of each call-stack entry (patch 0071), innermost first;
    /// `debug_eval(code)` and `debug_eval_in(code)` run patch 0072 (the latter with the module
    /// globals `k = 7` and `m = 1`).
    #[starlark_module]
    pub fn globals(builder: &mut GlobalsBuilder) {
        fn frames<'v>(eval: &mut Evaluator<'v, '_, '_>) -> anyhow::Result<NoneType> {
            let entries: Vec<String> = eval
                .locals_of_call_stack_frames()
                .into_iter()
                .map(|l| match l {
                    None => "native".to_owned(),
                    Some(m) => m
                        .iter()
                        .map(|(k, v)| format!("{k}={}", v.to_repr()))
                        .collect::<Vec<_>>()
                        .join(","),
                })
                .collect();
            SEEN.with(|s| s.borrow_mut().push(entries.join(" | ")));
            Ok(NoneType)
        }

        fn debug_eval<'v>(
            code: &str,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> anyhow::Result<starlark::values::Value<'v>> {
            let ast = starlark::syntax::AstModule::parse(
                "<debug eval>",
                code.to_owned(),
                &starlark_conformance::dialect::bzl_dialect(),
            )
            .map_err(|e| anyhow::anyhow!("{e}"))?;
            Ok(match eval.eval_statements_in_module(ast, None) {
                Ok((v, _)) => v,
                Err(e) => eval.heap().alloc(format!(
                    "error: {}",
                    starlark_conformance::harness::bare_message(&e)
                )),
            })
        }

        fn debug_eval_in<'v>(
            code: &str,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> anyhow::Result<starlark::values::Value<'v>> {
            let ast = starlark::syntax::AstModule::parse(
                "<debug eval>",
                code.to_owned(),
                &starlark_conformance::dialect::bzl_dialect(),
            )
            .map_err(|e| anyhow::anyhow!("{e}"))?;
            let globals = vec![
                ("k".to_owned(), eval.heap().alloc(7)),
                ("m".to_owned(), eval.heap().alloc(1)),
            ];
            let (v, after) = eval
                .eval_statements_in_module(ast, Some(&globals))
                .map_err(|e| {
                    anyhow::anyhow!("{}", starlark_conformance::harness::bare_message(&e))
                })?;
            let after: Vec<String> = after
                .iter()
                .map(|(k, v)| format!("{k}={}", v.to_repr()))
                .collect();
            Ok(eval
                .heap()
                .alloc(format!("{} | {}", v.to_repr(), after.join(","))))
        }
    }
}

/// Patch 0071: the locals of each call-stack entry, innermost first, with native entries
/// (`sorted`, the probe itself) as `None`: a native between two functions does not shift the
/// frames (`local_variables_at_frame` panicked or read the wrong frame there).
#[test]
fn patch_0071_locals_of_call_stack_frames() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let (mut builder, _, _) = dialect::bazel_universe_builder();
            frames_probe::globals(&mut builder);
            let globals = builder.build();
            let program = r#"
def keyfn(v):
    w = v + 10
    frames()
    return v

def helper(name):
    d = {"a": 1}
    return sorted([2, 1], key = keyfn)

helper("a")
"#;
            let ast =
                AstModule::parse("t.bzl", program.to_owned(), &dialect::bzl_dialect()).unwrap();
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.eval_module(ast, &globals).unwrap();
            });
            let seen = frames_probe::SEEN.with(|s| s.borrow().clone());
            assert_eq!(
                seen,
                [
                    r#"native | v=2,w=12 | native | name="a",d={"a": 1}"#,
                    r#"native | v=1,w=11 | native | name="a",d={"a": 1}"#,
                ]
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Patch 0072: a debugger statement runs in the module of the innermost Starlark function
/// (Java `Starlark.execFile` in `Module.ofInnermostEnclosingStarlarkFunction`): the frame's
/// locals are not visible, an assignment in the executing module stays, and with another
/// module's globals the assignment is reported and the executing module is left as it was.
#[test]
fn patch_0072_eval_statements_in_module() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let (mut builder, _, _) = dialect::bazel_universe_builder();
            frames_probe::globals(&mut builder);
            let globals = builder.build();
            let program = r#"
g = 10

def f(a):
    b = 1
    return (
        debug_eval("g + 1"),
        debug_eval("b"),
        debug_eval("y = 3"),
        debug_eval_in("k + m"),
        debug_eval_in("z = k * 2\nm = 5"),
    )

r = f(0)
"#;
            let ast =
                AstModule::parse("t.bzl", program.to_owned(), &dialect::bzl_dialect()).unwrap();
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.eval_module(ast, &globals).unwrap();
                let r = module.get("r").unwrap().to_repr();
                assert!(r.starts_with("(11, \"error: "), "{r}");
                assert!(
                    r.ends_with(", None, \"8 | k=7,m=1\", \"None | k=7,m=5,z=14\")"),
                    "{r}"
                );
                assert_eq!(module.get("y").unwrap().to_repr(), "3");
                assert_eq!(module.get("g").unwrap().to_repr(), "10");
                // The names bound for `debug_eval_in` are gone again.
                assert!(module.get("z").is_none());
                assert!(module.get("k").is_none());
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

mod locals_probe {
    use starlark::environment::GlobalsBuilder;
    use starlark::eval::Evaluator;
    use starlark::starlark_module;
    use starlark::values::none::NoneType;

    thread_local! {
        pub static SEEN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    fn show<'v>(
        m: &starlark::collections::SmallMap<String, starlark::values::Value<'v>>,
    ) -> String {
        m.iter()
            .map(|(k, v)| format!("{k}={}", v.to_repr()))
            .collect::<Vec<_>>()
            .join(",")
    }

    /// `locals()` records the locals of the call-stack entries below it (its own entry, a
    /// native one, left out), then `|| top: ` and the module top level's.
    #[starlark_module]
    pub fn globals(builder: &mut GlobalsBuilder) {
        fn locals<'v>(eval: &mut Evaluator<'v, '_, '_>) -> anyhow::Result<NoneType> {
            let calls: Vec<String> = eval
                .locals_of_call_stack_frames()
                .into_iter()
                .skip(1)
                .map(|l| l.as_ref().map_or("native".to_owned(), show))
                .collect();
            let top = eval
                .locals_of_module_top_level()
                .as_ref()
                .map_or("none".to_owned(), show);
            SEEN.with(|s| {
                s.borrow_mut()
                    .push(format!("{} || top: {top}", calls.join(" | ")))
            });
            Ok(NoneType)
        }
    }
}

/// Patch 0073: Java's `Debug.Frame.getLocals` (StarlarkThread.java:203) shows a comprehension
/// variable only while the frame's position is in the comprehension's scope, not in its first
/// iterable (`ComprehensionBinding.inScope`); a comprehension variable that shadows a parameter
/// shows its value at the parameter's place (`buildKeepingLast`); a free variable of a nested
/// function is no local, a captured one is shown by value; the module's top level has its
/// comprehension variables as locals. Expected values: oracle, scenario "followup" of
/// scripts/starlark-debug/e2e (`comp` at defs.bzl:11, :12, :13, :14; `inner`/`outer`; `r`).
#[test]
fn patch_0073_comprehension_and_free_variables_in_locals() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let (mut builder, _, _) = dialect::bazel_universe_builder();
            locals_probe::globals(&mut builder);
            let globals = builder.build();
            let program = r#"
def f(v):
    locals()
    return v

def comp(p):
    k = 5
    a = [f(x) for x in [p + 10]]
    b = [x for x in f([p])]
    c = [f(p) for p in [k]]
    locals()
    return a

def outer():
    x = [1]
    def inner():
        return f(x)
    return inner()

comp(3)
outer()
r = [f(y) for y in [7]]
r2 = [h for h in [f]][0](8)
"#;
            let ast =
                AstModule::parse("t.bzl", program.to_owned(), &dialect::bzl_dialect()).unwrap();
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.eval_module(ast, &globals).unwrap();
            });
            let seen = locals_probe::SEEN.with(|s| s.borrow().clone());
            assert_eq!(
                seen,
                [
                    "v=13 | p=3,k=5,x=13 || top: ",
                    "v=[3] | p=3,k=5,a=[13] || top: ",
                    "v=5 | p=5,k=5,a=[13],b=[3] || top: ",
                    "p=3,k=5,a=[13],b=[3],c=[5] || top: ",
                    "v=[1] |  | x=[1],inner=<function inner> || top: ",
                    "v=7 || top: y=7",
                    // The call's `(` is outside the comprehension (review round 3 R3-1).
                    "v=8 || top: ",
                ]
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Patch 0070: a lambda's body is a `return` statement that starts at the body expression
/// (Java `Resolver.java:848`, `ReturnStatement.java:35`): its mark is there, not at `lambda`
/// (oracle: review round 2 R2-1, `STEPPING at defs.bzl:27:9` for a body on the next line).
#[test]
fn patch_0070_lambda_body_mark() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            use starlark::codemap::FileSpanRef;
            use starlark::eval::BeforeStmtFunc;
            let globals = dialect::bazel_universe();
            let program = "f = lambda v: (\n    v)\nf(1)\ng = lambda: 2\ng()\n";
            let ast =
                AstModule::parse("t.bzl", program.to_owned(), &dialect::bzl_dialect()).unwrap();
            let calls = std::cell::RefCell::new(Vec::<(usize, usize)>::new());
            let hook = |span: FileSpanRef, continued: bool, _: &mut Evaluator<'_, '_, '_>| {
                if !continued {
                    let at = span.resolve_span().begin;
                    calls.borrow_mut().push((at.line + 1, at.column + 1));
                }
            };
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.before_each_statement(BeforeStmtFunc::Fn(&hook));
                e.eval_module(ast, &globals).unwrap();
            });
            assert_eq!(
                *calls.borrow(),
                [(1, 1), (3, 1), (2, 5), (4, 1), (5, 1), (4, 13)]
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

mod depth_probe {
    use starlark::environment::GlobalsBuilder;
    use starlark::eval::Evaluator;
    use starlark::starlark_module;

    /// `depth()`: the call-stack depth where it is called.
    #[starlark_module]
    pub fn globals(builder: &mut GlobalsBuilder) {
        fn depth<'v>(eval: &mut Evaluator<'v, '_, '_>) -> anyhow::Result<i32> {
            Ok(eval.call_stack_count() as i32)
        }
    }
}

/// Patch 0070 and inlining: patch 0028 switched call inlining off (every Starlark call is a
/// frame, as in Java), with or without the statement hook, so a one-expression function called
/// from a frozen module keeps its frame (module, g, f, depth) and an error raised in it has its
/// frame (oracle, no debugger: `g` then `f2`, case `inline` of the round-2 response). The only
/// body still replaced at its call sites is `return type(x) == "..."` (`try_type_is`), which
/// cannot fail; with the hook it is not replaced either (its body starts with a statement mark).
#[test]
fn patch_0070_inlining_and_tracebacks() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            use starlark::eval::BeforeStmtFunc;
            use starlark::eval::ReturnFileLoader;
            let (mut builder, _, _) = dialect::bazel_universe_builder();
            depth_probe::globals(&mut builder);
            let globals = builder.build();
            let lib = "def f(v):\n    return depth()\n\ndef g():\n    return f(1)\n\ndef f3(v):\n    return v // 0\n\ndef g3():\n    return f3(1)\n";
            let run = |hook: bool| -> (String, Vec<String>) {
                let noop = |_: starlark::codemap::FileSpanRef,
                            _: bool,
                            _: &mut Evaluator<'_, '_, '_>| {};
                let frozen = Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    if hook {
                        e.before_each_statement(BeforeStmtFunc::Fn(&noop));
                    }
                    let ast = AstModule::parse("a.bzl", lib.to_owned(), &dialect::bzl_dialect())
                        .unwrap();
                    e.eval_module(ast, &globals).unwrap();
                    drop(e);
                    module.freeze()
                })
                .unwrap();
                let modules = std::collections::HashMap::from([("a.bzl", &frozen)]);
                let loader = ReturnFileLoader { modules: &modules };
                Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    e.set_loader(&loader);
                    let ast = AstModule::parse(
                        "b.bzl",
                        "load(\"a.bzl\", \"g\", \"g3\")\nr = g()\n".to_owned(),
                        &dialect::bzl_dialect(),
                    )
                    .unwrap();
                    e.eval_module(ast, &globals).unwrap();
                    let depth = module.get("r").unwrap().to_repr();
                    let ast = AstModule::parse(
                        "c.bzl",
                        "load(\"a.bzl\", \"g3\")\ng3()\n".to_owned(),
                        &dialect::bzl_dialect(),
                    )
                    .unwrap();
                    let err = e.eval_module(ast, &globals).unwrap_err();
                    let frames = err
                        .call_stack()
                        .frames
                        .iter()
                        .map(|f| f.name.clone())
                        .collect();
                    (depth, frames)
                })
            };
            assert_eq!(run(false), ("4".to_owned(), vec!["g3".to_owned(), "f3".to_owned()]));
            assert_eq!(run(true), ("4".to_owned(), vec!["g3".to_owned(), "f3".to_owned()]));
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Patch 0074: Java's computation steps of a BUILD file that loads `f` from `m.bzl` and calls
/// it, both compiled with `enable_computation_steps` (the BUILD file's evaluator counts, as
/// Java's BUILD thread does; the `.bzl`'s top level runs on its own evaluator).
fn build_file_steps(bzl: &'static str, build: &'static str) -> u64 {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            use starlark::eval::ReturnFileLoader;
            let globals = dialect::bazel_universe();
            let frozen = Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.enable_computation_steps();
                let ast =
                    AstModule::parse("m.bzl", bzl.to_owned(), &dialect::bzl_dialect()).unwrap();
                e.eval_module(ast, &globals).unwrap();
                drop(e);
                module.freeze()
            })
            .unwrap();
            let modules = std::collections::HashMap::from([(":m.bzl", &frozen)]);
            let loader = ReturnFileLoader { modules: &modules };
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.enable_computation_steps();
                e.set_loader(&loader);
                let ast =
                    AstModule::parse("BUILD", build.to_owned(), &dialect::build_dialect()).unwrap();
                e.eval_module(ast, &globals).unwrap();
                e.executed_steps()
            })
        })
        .unwrap()
        .join()
        .unwrap()
}

/// Patch 0074: Java's computation steps, equal to the oracle's for the same BUILD files
/// (`bazel query --max_computation_steps=1`: "BUILD file computation took N steps"; workspace
/// `~/.cache/blaze/work/debugger-fix/steps/ws`, packages p1 to p5). Each BUILD file is
/// `load(":m.bzl", "f")` and `f()`, but p1, which is `x = 1`.
#[test]
fn patch_0074_computation_steps() {
    assert_eq!(build_file_steps("", "x = 1\n"), 2); // p1
    let cases: &[(&'static str, u64)] = &[
        (
            r#"def f():
    """Doc."""
    pass
    a = 1
    a += 2
    b = [a, a + 1, -a, not a]
    c = {"k": b[0], "j": b[1:2]}
    d = c["k"] if a else None
    e = a and b or c
    s = "x".upper()
    t = "x".upper
    return len(b)
"#,
            55,
        ), // p2
        (
            r#"def f():
    n = 0
    for i in [1, 2, 3]:
        if i == 2:
            continue
        n += i
    for j in []:
        pass
    l = [x * 2 for x in range(3) if x]
    m = {k: v for k, v in [(1, 2)]}
    return n
"#,
            56,
        ), // p3
        (
            r#"def g(x, y = 1 + 1):
    return x + y

def f():
    h = lambda v, w = 2: v * w
    d = {(1, 2): 3}
    q = d[(1, 2)]
    r = sorted([3, 1, 2], key = lambda v: -v)
    def inner(z = 5):
        return z
    return g(1) + h(2) + inner() + q
"#,
            61,
        ), // p4
        (
            r#"def is_int(x):
    return type(x) == "int"

def f():
    s = "a" + "b"
    if True:
        s = s + "c"
    k = is_int(1)
    t = (1, 2)[0]
    u = [1][0]
    return s
"#,
            35,
        ), // p5
        (
            r#"def f():
    x = "z"
    a = "a" + ("b" + "c")
    b = "a" + "b" + x
    c = x + "a" + "b"
    return a
"#,
            20,
        ), // p6
    ];
    for (bzl, steps) in cases {
        assert_eq!(
            build_file_steps(bzl, "load(\":m.bzl\", \"f\")\nf()\n"),
            *steps,
            "{bzl}"
        );
    }
}

/// Patch 0074: the step limit fails the evaluation with Java's message, and without
/// `enable_computation_steps` nothing is counted.
#[test]
fn patch_0074_step_limit_and_no_counting() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            let globals = dialect::bazel_universe();
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.enable_computation_steps();
                e.set_max_execution_steps(4);
                assert_eq!(e.max_execution_steps(), 4);
                let ast = AstModule::parse(
                    "t.bzl",
                    "a = 1\nb = 2\n".to_owned(),
                    &dialect::bzl_dialect(),
                )
                .unwrap();
                let err = e.eval_module(ast, &globals).unwrap_err();
                assert_eq!(
                    bare_message(&err),
                    "Starlark computation cancelled: too many steps"
                );
                assert_eq!(e.executed_steps(), 4);
            });
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                let ast = AstModule::parse(
                    "t.bzl",
                    "a = 1\nb = [a, a]\n".to_owned(),
                    &dialect::bzl_dialect(),
                )
                .unwrap();
                e.eval_module(ast, &globals).unwrap();
                assert_eq!(e.executed_steps(), 0);
                e.increment_executed_steps(7);
                assert_eq!(e.executed_steps(), 7);
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Patch 0074: where "too many steps" stands. Java's step error has no location of its own: the
/// innermost handler whose `try` covers the step sets it (an assignment's operator, a `for`'s
/// start), else the frame's location (its last call's `(`, else the `def`'s name). Expected:
/// the oracle, `cquery --output=starlark` with these `format` functions (Java's limit 500,000,
/// StarlarkOutputFormatterCallback.java:228), `~/.cache/blaze/work/debugger-fix/steps74/
/// run.sh` (v01 is the query thread's `cqstar` case).
#[test]
fn patch_0074_step_limit_locations() {
    let cases: &[(&'static str, &[&str])] = &[
        (
            "def format(target):\n    n = 0\n    for i in range(100000):\n        for j in range(100000):\n            n += 1\n    return str(n)\n",
            &["line 5, column 15, in format"],
        ),
        (
            "def format(target):\n    n = 0\n    for i in range(1000000):\n        n = n + 1\n    return str(n)\n",
            &["line 4, column 11, in format"],
        ),
        (
            "def format(target):\n    l = [0]\n    for i in range(1000000):\n        l[0] += 1\n    return str(l)\n",
            &["line 3, column 5, in format"],
        ),
        (
            "def format(target):\n    d = {\"k\": 0}\n    for i in range(1000000):\n        d[\"k\"] = d[\"k\"] + 1\n    return str(d)\n",
            &["line 4, column 16, in format"],
        ),
        (
            "def format(target):\n    n = 0\n    for i in range(1000000):\n        n += len([i])\n    return str(n)\n",
            &["line 4, column 11, in format"],
        ),
        (
            "def format(target):\n    x = None\n    for i in range(1000000):\n        x = [j for j in range(10) if j]\n    return str(x)\n",
            &["line 4, column 11, in format"],
        ),
        (
            "def format(target):\n    def f(v):\n        return v + 1\n    n = 0\n    for i in range(1000000):\n        n += f(i)\n    return str(n)\n",
            &["line 6, column 15, in format", "line 2, column 9, in f"],
        ),
        (
            "def format(target):\n    n = 0\n    for i in range(1000000):\n        if i % 2:\n            n += 1\n        else:\n            n -= 1\n    return str(n)\n",
            &["line 3, column 5, in format"],
        ),
        (
            "def format(target):\n    a, b = 1, 2\n    for i in range(1000000):\n        a, b = b, a\n    return str(a)\n",
            &["line 4, column 14, in format"],
        ),
        (
            "def format(target):\n    n = 0\n    for i in range(1000000):\n        n = n + 1 if i else n - 1\n    return str(n)\n",
            &["line 4, column 11, in format"],
        ),
    ];
    for (i, (src, frames)) in cases.iter().enumerate() {
        let src: &'static str = src;
        let got = std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn(move || {
                let globals = dialect::bazel_universe();
                let ast =
                    AstModule::parse("v.cquery", src.to_owned(), &dialect::bzl_dialect()).unwrap();
                Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    e.enable_computation_steps();
                    e.eval_module(ast, &globals).unwrap();
                    let format = module.get("format").unwrap();
                    // The format call's own thread: its steps from 0, limit 500,000.
                    e.set_max_execution_steps(e.executed_steps() + 500_000);
                    let err = e
                        .eval_function(format, &[starlark::values::Value::new_none()], &[])
                        .unwrap_err();
                    blaze_starlark::error::EvalError::from_starlark(&err).to_string()
                })
            })
            .unwrap()
            .join()
            .unwrap();
        let want: Vec<String> = frames
            .iter()
            .map(|f| format!("File \"v.cquery\", {f}"))
            .chain(["Error: Starlark computation cancelled: too many steps".to_owned()])
            .collect();
        assert_eq!(traceback_frames(&got), want, "v{:02}\n{got}", i + 1);
    }
}

/// Patches 0070 to 0074 under a server-like sequence: a frozen module compiled once under each
/// setting (no hook, statement hook, computation steps, both) is called, "command" after
/// "command", by fresh caller modules under every setting, with garbage collection forced at
/// the callers' top level and a hook that reads every frame's locals (patches 0071, 0073).
/// Code compiled under one setting runs under any other: the statement marks are no-ops without
/// a hook, the step instructions count on whatever evaluator runs them, and neither adds a slot.
#[test]
fn patches_0070_to_0074_mixed_settings_server_sequence() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            use starlark::eval::BeforeStmtFunc;
            use starlark::eval::ReturnFileLoader;
            let globals = dialect::bazel_universe();
            let lib = r#"
"""Lib."""
def keyfn(v):
    return -v

def comp(p, k = 2 + 3):
    a = [x * k for x in range(p) if x]
    b = {y: [z for z in range(y)] for y in a}
    return sorted(a, key = keyfn), len(b)

def outer(n):
    acc = []
    def inner(z):
        acc.append(z + n)
        return lambda w: (
            w + len(acc))
    f = inner(1)
    for i in range(n):
        if i == 2:
            continue
        acc += [f(i)]
    return acc

def churn(n):
    return [[i, str(i), {"k": i}] for i in range(n)]
"#;
            let settings = [(false, false), (true, false), (false, true), (true, true)];
            let noop =
                |_: starlark::codemap::FileSpanRef, _: bool, e: &mut Evaluator<'_, '_, '_>| {
                    let _ = e.locals_of_call_stack_frames();
                    let _ = e.locals_of_module_top_level();
                };
            let libs: Vec<_> = settings
                .iter()
                .map(|&(hook, steps)| {
                    Module::with_temp_heap(|module| {
                        let mut e = Evaluator::new(&module);
                        if hook {
                            e.before_each_statement(BeforeStmtFunc::Fn(&noop));
                        }
                        if steps {
                            e.enable_computation_steps();
                        }
                        let ast =
                            AstModule::parse("lib.bzl", lib.to_owned(), &dialect::bzl_dialect())
                                .unwrap();
                        e.eval_module(ast, &globals).unwrap();
                        drop(e);
                        module.freeze()
                    })
                    .unwrap()
                })
                .collect();
            let caller = r#"
load("lib.bzl", "comp", "outer", "churn")
big = churn(3000)
r1 = comp(7)
big2 = churn(3000)
r2 = outer(5)
r3 = [comp(i)[1] for i in range(6)]
big3 = churn(3000)
r = (r1, r2, r3, len(big) + len(big2) + len(big3))
"#;
            let mut expected: Option<String> = None;
            for _command in 0..25 {
                for lib in &libs {
                    let modules = std::collections::HashMap::from([("lib.bzl", lib)]);
                    let loader = ReturnFileLoader { modules: &modules };
                    for &(hook, steps) in &settings {
                        let got = Module::with_temp_heap(|module| {
                            let mut e = Evaluator::new(&module);
                            e.set_loader(&loader);
                            if hook {
                                e.before_each_statement(BeforeStmtFunc::Fn(&noop));
                            }
                            if steps {
                                e.enable_computation_steps();
                            }
                            let ast = AstModule::parse(
                                "BUILD",
                                caller.to_owned(),
                                &dialect::bzl_dialect(),
                            )
                            .unwrap();
                            e.eval_module(ast, &globals).unwrap();
                            module.get("r").unwrap().to_repr()
                        });
                        match &expected {
                            None => expected = Some(got),
                            Some(want) => assert_eq!(&got, want),
                        }
                    }
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Patch 0080: Java parses a subscript's key with `parseExpr` (Parser.java:819): `x[a, b]` is
/// `x[(a, b)]`, in an index, an assignment and an augmented assignment, with any number of
/// elements, also as a slice's start; no trailing comma. Oracle (BUILD files q1 to q4 of the
/// round-3 response): `("a", "b", "c", "ax", 3)`, "got tuple for start index, want int",
/// "Trailing comma is allowed only in parenthesized tuples.", "got tuple for list index, want
/// int" (at the `=`, BUILD:5:9).
#[test]
fn patch_0080_tuple_subscript_key() {
    assert_eq!(
        eval(
            "d = {(1, 2): \"a\", (3, 4, 5): \"b\"}\nr1 = d[1, 2]\nr2 = d[3, 4, 5]\nd[6, 7] = \"c\"\nd[1, 2] += \"x\"\nr = (r1, r2, d[6, 7], d[1, 2], len(d))"
        ),
        Ok(r#"("a", "b", "c", "ax", 3)"#.into())
    );
    assert_eq!(
        eval("r = [1, 2, 3][1, 2:3]"),
        Err("got tuple for start index, want int".into())
    );
    assert_eq!(
        eval("r = (1, 2)[1,]"),
        Err("Trailing comma is allowed only in parenthesized tuples.".into())
    );
    assert_eq!(
        eval("y = [1, 2]\ny[0, 1] = 3"),
        Err("got tuple for list index, want int".into())
    );
    // Type expressions keep `dict[K, V]`.
    assert_eq!(
        eval_with_type_syntax("def f(x: dict[str, int]) -> int:\n    return 1\nr = f({})"),
        Ok("1".into())
    );
}

mod function_probe {
    use starlark::environment::GlobalsBuilder;
    use starlark::eval::DefModule;
    use starlark::eval::Evaluator;
    use starlark::starlark_module;
    use starlark::values::Value;

    /// `fn_info(f)`: "global=<bool> at=<line>:<col>" from patch 0081's API.
    #[starlark_module]
    pub fn globals(builder: &mut GlobalsBuilder) {
        fn fn_info<'v>(f: Value<'v>, eval: &mut Evaluator<'v, '_, '_>) -> anyhow::Result<String> {
            let global = DefModule::is_global(f, eval);
            let at = DefModule::callable_location(f).map(|s| {
                let p = s.resolve_span().begin;
                format!("{}:{}", p.line + 1, p.column + 1)
            });
            Ok(format!("global={global:?} at={at:?}"))
        }
    }
}

/// Patch 0081: Java `StarlarkFunction.isGlobal()` (`module.getGlobal(getName()) == this`) and
/// `getLocation()` for a function value, while its module executes and once frozen: a top-level
/// `def` is global; a lambda, a nested `def` and a function bound under another name are not
/// global under that name (the `def`'s own name decides); the location is the `def`'s name or
/// the `lambda` keyword (patch 0024); a builtin has none (`Location.BUILTIN`).
#[test]
fn patch_0081_function_is_global_and_location() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            use starlark::eval::ReturnFileLoader;
            let (mut builder, _, _) = dialect::bazel_universe_builder();
            function_probe::globals(&mut builder);
            let globals = builder.build();
            let lib = "def top():\n    def nested():\n        pass\n    return nested\n\nlam = lambda: 1\nalias = top\nlive = [fn_info(top), fn_info(lam), fn_info(top()), fn_info(len)]\n";
            let frozen = Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                let ast =
                    AstModule::parse("lib.bzl", lib.to_owned(), &dialect::bzl_dialect()).unwrap();
                e.eval_module(ast, &globals).unwrap();
                assert_eq!(
                    module.get("live").unwrap().to_repr(),
                    r#"["global=Some(true) at=Some(\"1:5\")", "global=Some(false) at=Some(\"6:7\")", "global=Some(false) at=Some(\"2:9\")", "global=None at=None"]"#
                );
                drop(e);
                module.freeze()
            })
            .unwrap();
            let modules = std::collections::HashMap::from([("lib.bzl", &frozen)]);
            let loader = ReturnFileLoader { modules: &modules };
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.set_loader(&loader);
                let ast = AstModule::parse(
                    "b.bzl",
                    "load(\"lib.bzl\", \"top\", \"lam\", \"alias\")\nr = [fn_info(top), fn_info(lam), fn_info(alias), fn_info(top())]\n".to_owned(),
                    &dialect::bzl_dialect(),
                )
                .unwrap();
                e.eval_module(ast, &globals).unwrap();
                assert_eq!(
                    module.get("r").unwrap().to_repr(),
                    r#"["global=Some(true) at=Some(\"1:5\")", "global=Some(false) at=Some(\"6:7\")", "global=Some(true) at=Some(\"1:5\")", "global=Some(false) at=Some(\"2:9\")"]"#
                );
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Patch 0081 against the oracle: Bazel's `Args.add_all(map_each = f)` and
/// `ctx.actions.map_directory(implementation = f)` refuse a function that is not global with
/// "the [map_each] function (declared at defs.bzl:L:C) must be declared by a top-level def
/// statement" (oracle, `~/.cache/blaze/work/debugger-fix/fn/ws`: the lambda at 7:20, the nested
/// `def` at 5:9; no error for the top-level `def`). Same layout here.
#[test]
fn patch_0081_oracle_map_each_and_map_directory_rows() {
    let program = r#"def top(x):
    return x

def _impl(ctx):
    def nested(x):
        return x
    f = {"lambda": lambda x: x, "nested": nested, "top": top}
    return [fn_info(f["lambda"]), fn_info(f["nested"]), fn_info(f["top"])]

r = _impl(None)
"#;
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let (mut builder, _, _) = dialect::bazel_universe_builder();
            function_probe::globals(&mut builder);
            let globals = builder.build();
            let ast =
                AstModule::parse("defs.bzl", program.to_owned(), &dialect::bzl_dialect()).unwrap();
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.eval_module(ast, &globals).unwrap();
                assert_eq!(
                    module.get("r").unwrap().to_repr(),
                    r#"["global=Some(false) at=Some(\"7:20\")", "global=Some(false) at=Some(\"5:9\")", "global=Some(true) at=Some(\"1:5\")"]"#
                );
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Patch 0074: the ten step-count programs of debugger review round 3 (`~/.cache/blaze/work/
/// review-ev1-debugger-3/ws`, packages p1 to p10; the oracle's counts from
/// `--max_computation_steps=1`): assignments and augmented assignments with every target,
/// unpacking, short-circuits, conditional expressions, unary operators, slices, `%`, string
/// folding, docstrings, expression statements, `;`, one-line `if`, `x[a, b]` (patch 0080), and
/// top-level comprehensions and loads of a BUILD file.
#[test]
fn patch_0074_computation_steps_review_rows() {
    let cases: &[(&'static str, &'static str, u64)] = &[
        (
            r##"def f():
    a = 1
    a += 2
    a -= 1
    l = [1, 2, 3]
    l[0] += 5
    l[a - 1] *= 2
    l += [4]
    d = {"k": 1}
    d["k"] += 1
    d["j"] = a
    x, y = a, 2
    x, y = y, x
    (p, q), r = (1, 2), 3
    [s, t] = [x, y]
    l[0], l[1] = l[1], l[0]
    return x + y + p + q + r + s + t
"##,
            r##"load(":m.bzl", "f")
f()
"##,
            87,
        ), // p1
        (
            r##"def f():
    a = 3
    b = 0
    c = a < 5 and a > 1
    d = b and a
    e = b or a or c
    g = a and b and c
    h = not a
    i = a not in [1, 2]
    j = a != b
    k = a if b else -a
    m = (a if a else b) if (b or a) else None
    n = - -a
    o = +a
    p = ~a
    q = a == 3 or b == 1
    r = None
    s = True and False
    t = 1.5 * 2
    u = a in (1, 2, 3)
    v = not (a and b)
    return k
"##,
            r##"load(":m.bzl", "f")
f()
"##,
            94,
        ), // p2
        (
            r##"def f():
    s = "hello world"
    a = s[:]
    b = s[1:]
    c = s[:2]
    d = s[::2]
    e = s[1:5:2]
    g = s[-1]
    h = s[1:-1][0]
    i = "%s" % s
    j = "%s-%d" % (s, 3)
    k = "a" + "b"
    l = "a" + "b" + "c"
    m = "a" + ("b" + "c")
    n = ("a") + "b"
    o = s + "a" + "b"
    p = "a" + "b" + s
    r = "%s" % ("a" + "b")
    t = ("a" + "b") * 2
    u = [1, 2, 3][1:][0]
    v = (1, 2)[0]
    w = {"x": [1, 2]}["x"][1]
    return k + l + m
"##,
            r##"load(":m.bzl", "f")
f()
"##,
            107,
        ), // p3
        (
            r##"def g(x, y = 1 + 1):
    return x + y

def f():
    h = lambda v, w = 2 * 3: v * w
    k = lambda: 7
    def inner(z = g(1), *args, **kwargs):
        return z + len(args) + len(kwargs)
    total = 0
    for i in [1, 2]:
        def loop_fn(q = i + 1):
            return q
        total += loop_fn()
    r = sorted([3, 1, 2], key = lambda v: -v)
    m = (lambda a: a + 1)(2)
    return g(1) + h(2) + k() + inner() + inner(1, 2, 3, n = 4) + total + r[0] + m
"##,
            r##"load(":m.bzl", "f")
f()
"##,
            129,
        ), // p4
        (
            r##"def f():
    n = 0
    d = {}
    for i in range(4):
        if i == 0:
            continue
        elif i == 1:
            pass
        elif i == 2:
            n += i
        else:
            break
        n += 1
    for a, (b, c) in [(1, (2, 3)), (4, (5, 6))]:
        n += a + b + c
    for d["k"] in [7, 8]:
        n += d["k"]
    l = [0, 0]
    for l[n - n] in (1, 2):
        pass
    for e in []:
        n += 1
    for k in {"x": 1, "y": 2}:
        n += len(k)
    for z in [1, 2, 3]:
        if z == 2:
            return n
    return 0
"##,
            r##"load(":m.bzl", "f")
f()
"##,
            155,
        ), // p5
        (
            r##"def f():
    a = [1, 2, 3]
    b = [0, 1]
    c = [x * 2 for x in a]
    d = [x for x in a if x != 2]
    e = [x + y for x in a if x for y in b if y if x != y]
    g = {k: v for k, v in [(1, 2), (3, 4)]}
    h = {x: [y for y in b] for x in a if x > 1}
    i = [(x, y) for x, y in [(1, 2)]]
    j = [x for x in []]
    k = [z for z in [w for w in a]]
    m = {}
    n = [1 for m["k"] in a]
    o = [x for x in range(3) if x if x > 1]
    return len(c) + len(d) + len(e) + len(g) + len(h) + len(i) + len(j) + len(k) + len(n) + len(o)
"##,
            r##"load(":m.bzl", "f")
f()
"##,
            195,
        ), // p6
        (
            r##"def add(a, b = 2, *args, **kwargs):
    return a + b + len(args) + len(kwargs)

def ident(x):
    return x

def f():
    l = [3, 1, 2]
    a = len(l)
    b = max(1, 2, len(l))
    c = add(1)
    d = add(1, 2)
    e = add(1, b = 3)
    g = add(*l)
    h = add(1, **{"k": 1})
    i = add(1, 2, 3, *l, **{"k": l})
    j = "a,b".split(",")
    k = "x".upper().lower().strip()
    m = "x".upper
    n = m()
    o = ident(ident)(ident(4))
    p = ",".join([str(x) for x in l])
    q = {"a": 1}.get("a", 0)
    r = dict(a = 1, b = [2])
    s = l.index(1)
    t = "{}-{}".format(a, b)
    return a + b + c
"##,
            r##"load(":m.bzl", "f")
f()
"##,
            207,
        ), // p7
        (
            r##"def noop():
    """Doc."""
    pass

def early(x):
    if x: return
    x = 1; y = 2
    return

def f():
    """Docstring
    of f."""
    1
    []
    "s"
    noop()
    early(1)
    early(0)
    a = 1; b = 2; c = a + b
    if a: b = 3
    if not a: b = 4
    else: b = 5
    x = noop() == None
    return c
"##,
            r##"load(":m.bzl", "f")
f()
"##,
            63,
        ), // p8
        (
            r##"def f():
    d = {(1, 2): 3, 4: 5}
    a = d[1, 2]
    b = d[(1, 2)]
    c = d[4]
    d[5, 6] = 7
    d[1, 2] += 1
    e = d[1, 2] if (1, 2) in d else 0
    return a + b + c + e
"##,
            r##"load(":m.bzl", "f")
f()
"##,
            60,
        ), // p9
        (
            r##"K = 2 * 3

def f(x):
    return x + K
"##,
            r##"load(":m.bzl", "K", "f")
load(":m.bzl", g = "f")
X = [f(i) for i in range(3) if i]
Y = g(1) + K if K else 0
Z = "%s" % (X,)
[f(z) for z in X]
W = {k: f(k) for k in X}
"##,
            77,
        ), // p10
    ];
    for (bzl, build, steps) in cases {
        assert_eq!(build_file_steps(bzl, build), *steps, "{bzl}\n{build}");
    }
}

/// Blaze's printed traceback (`EvalError`, as `bazel query` prints it) of the error of
/// `src`, evaluated as the file `t.bzl` with Bazel's universe.
fn blaze_traceback(src: &'static str) -> String {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let globals = dialect::bazel_universe();
            let ast = AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                let err = e.eval_module(ast, &globals).unwrap_err();
                blaze_starlark::error::EvalError::from_starlark(&err).to_string()
            })
        })
        .unwrap()
        .join()
        .unwrap()
}

/// The frame lines (`File ..., line L, column C, in NAME`) and the last line of a traceback.
fn traceback_frames(t: &str) -> Vec<String> {
    let lines: Vec<&str> = t.lines().collect();
    let mut out: Vec<String> = lines
        .iter()
        .filter(|l| l.trim_start().starts_with("File "))
        .map(|l| l.trim().to_owned())
        .collect();
    out.push(lines.last().unwrap().trim().to_owned());
    out
}

/// Patch 0082: a builtin's argument binding error raised while Java adds an argument (a call
/// with named arguments and no enclosing statement that sets the location) leaves the caller's
/// frame where `Eval.evalCall` last set it: the `(` of the last call that ran in the arguments
/// added so far, else the call's own `(`; the builtin has no frame of its own and its error reads
/// `Error in NAME:` (review 2026-12-02 round 4, P82-1 and P82-2). Expected: the oracle (Bazel
/// 9.3.2, `query` of BUILD files: rows c1 to c11 in `~/.cache/blaze/work/debugger-fix/m5/ws`,
/// the reviewer's r2 and r6 to r11 in `~/.cache/blaze/work/review-ev2-debugger-4/ws`), recorded
/// on Bazel's interpreter in `~/.cache/blaze/work/debugger-fix/p82/cases`.
#[test]
fn patch_0082_builtin_binding_error_frame_location() {
    let sorted_reverse = "Error in sorted: in call to sorted(), parameter 'reverse' got value of type 'string', want 'bool'";
    let rows: [(&str, &str, &str); 7] = [
        // r8: the argument's own call ran last.
        (
            "sorted([1], reverse = str(1))\n",
            "line 1, column 26",
            sorted_reverse,
        ),
        // r2: `len("")` ran, `str(2)` did not.
        (
            "sorted([1], reverse = len(\"\") and str(2))\n",
            "line 1, column 26",
            "Error in sorted: in call to sorted(), parameter 'reverse' got value of type 'int', want 'bool'",
        ),
        // r10, r11: no call ran in the arguments: the call's own `(`.
        (
            "sorted([1], reverse = 0 and str(2))\n",
            "line 1, column 7",
            "Error in sorted: in call to sorted(), parameter 'reverse' got value of type 'int', want 'bool'",
        ),
        (
            "sorted([1], reverse = str(1) if False else 0)\n",
            "line 1, column 7",
            "Error in sorted: in call to sorted(), parameter 'reverse' got value of type 'int', want 'bool'",
        ),
        // r9: `or` ran both.
        (
            "sorted([1], reverse = len(\"\") or str(2))\n",
            "line 1, column 37",
            sorted_reverse,
        ),
        // r7: a method keeps `Error in split:`; the positional argument `len("x")` ran.
        (
            "\"a b\".split(len(\"x\"), maxsplit = len(\"a\") + int(\"1\"))\n",
            "line 1, column 16",
            "Error in split: in call to split(), parameter 'sep' got value of type 'int', want 'string'",
        ),
        // A failing positional argument: the calls in it ran, the later arguments' did not
        // (Java adds the argument before it evaluates the next one).
        (
            "\"abc\".find(len(\"a\"), *[len(\"bc\")])\n",
            "line 1, column 15",
            "Error in find: in call to find(), parameter 'sub' got value of type 'int', want 'string'",
        ),
    ];
    for (src, at, error) in rows {
        let t = blaze_traceback(src);
        assert_eq!(
            traceback_frames(&t),
            [
                format!("File \"t.bzl\", {at}, in <toplevel>"),
                error.to_owned()
            ],
            "{src}\n{t}"
        );
    }
    // In a function (c1): the caller's frame stands at the call that ran.
    let t = blaze_traceback("def f():\n    return sorted([1], reverse = str(1))\n\nf()\n");
    assert_eq!(
        traceback_frames(&t),
        [
            "File \"t.bzl\", line 4, column 2, in <toplevel>".to_owned(),
            "File \"t.bzl\", line 2, column 37, in f".to_owned(),
            sorted_reverse.to_owned(),
        ],
        "{t}"
    );
}

/// Patch 0083: "'T' object is not callable" is raised before the call sets the frame's
/// location (Java `Eval.evalCall`, `Starlark.getStarlarkCallable`), so the frame stands where it
/// was: at its last call, else at its function's own location (the start of the file for the
/// top level, a `def`'s name). Java's recorded runs (tests/data/interp `err_ev_not_callable*`,
/// `err_misc_bool_none_call`): 1:1 (`x = 1`), 1:6 (`print(1)`), 1:5 (`def f`), 1:1, 1:1.
#[test]
fn patch_0083_not_callable_at_the_frame_location() {
    let at = |src: &'static str| {
        let (line, column, text, _) = error_span(src);
        (line, column, text)
    };
    assert_eq!(at("x = 1\nx()\n"), (1, 1, String::new()));
    // The `(` of `print(1)` (column 6).
    assert_eq!(at("print(1)\nx = 1\nx()\n"), (1, 6, "(".to_owned()));
    assert_eq!(
        at("def f():\n    y = 2\n    return y()\nf()\n"),
        (1, 5, "f".to_owned())
    );
    assert_eq!(at("\"abc\"()\n"), (1, 1, String::new()));
    assert_eq!(at("None()\n"), (1, 1, String::new()));
    // With an enclosing statement that sets the location, that one (the `=`).
    assert_eq!(at("x = 1\ny = x()\n").2, "=");
    // Calls compiled to instructions (`len`, `type`) and calls of builtins on constants move the
    // frame's location too (review 2026-12-02 round 4, P83-1; oracle rows r3, r5, r12, r13 of
    // `~/.cache/blaze/work/review-ev2-debugger-4/ws`), as Blaze prints them.
    for (src, at) in [
        ("x = 1\nlen(\"a\")\nx()\n", "line 2, column 4"),
        ("x = 1\nstr(type(x))\nx()\n", "line 2, column 4"),
        ("x = 1\nstr(x)\nx()\n", "line 2, column 4"),
        (
            "x = 1\ny = [len(str(k)) for k in [x]]\nx()\n",
            "line 2, column 9",
        ),
        ("x = 1\ntype(x)\nx()\n", "line 2, column 5"),
    ] {
        let t = blaze_traceback(src);
        assert_eq!(
            traceback_frames(&t),
            [
                format!("File \"t.bzl\", {at}, in <toplevel>"),
                "Error: 'int' object is not callable".to_owned()
            ],
            "{src}\n{t}"
        );
    }
}

/// Patch 0084: Java's string order (UTF-16 code units): ScriptTest `sorted.star:108` without
/// byte strings, `sorted(["\u{fffd}", "\u{1f33f}"]) == ["\u{1f33f}", "\u{fffd}"]`; strings of
/// one char per byte (byte strings) keep byte order.
#[test]
fn patch_0084_string_order() {
    assert_eq!(
        eval("r = sorted([\"\u{fffd}\", \"\u{1f33f}\", \"a\", \"\u{e000}\", \"\u{d7ff}\"])"),
        Ok("[\"a\", \"\u{d7ff}\", \"\u{1f33f}\", \"\u{e000}\", \"\u{fffd}\"]".into())
    );
    assert_eq!(
        eval("r = (\"\u{1f33f}\" < \"\u{fffd}\", \"\u{ff}\" < \"\u{e9}\", \"ab\" < \"abc\")"),
        Ok("(True, False, True)".into())
    );
}

/// Patch 0086: `range`'s parameters are typed, so a positional argument's type error comes before
/// the arity (Java `@Param(allowedTypes = StarlarkInt)` checked as each argument is added;
/// Java's recorded run tests/data/interp `err_call_range_type_before_arity`).
#[test]
fn patch_0086_range_type_before_arity() {
    assert_eq!(
        eval("r = range(\"a\", 2, 3, 4)"),
        Err(
            "in call to range(), parameter 'start_or_stop' got value of type 'string', want 'int'"
                .into()
        )
    );
    assert_eq!(
        eval("r = range(1, \"b\")"),
        Err("in call to range(), parameter 'stop' got value of type 'string', want 'int'".into())
    );
    assert_eq!(eval("r = list(range(1, 2 * 4, 3))"), Ok("[1, 4, 7]".into()));
    assert_eq!(
        eval("r = range(1, 2, 3, 4)"),
        Err("range() accepts no more than 3 positional arguments but got 4".into())
    );
}

/// Patch 0085: the call-stack hook (Java `StarlarkThread.push`/`pop`, where `CpuProfiler`
/// samples) and Java's call stack with each frame's `fr.loc`: an entry below the top stands at
/// the `(` of the call above it; the top entry at its last call's `(`, at a push already the call
/// being made, else none (its own location). `sorted([3, 1])` inside a `def` gives a push and a
/// pop of `sorted`, a builtin, after its arguments; a failing call is popped too. (`len` and
/// `type` are compiled to intrinsics and push no entry; Java pushes one.) The module's top level
/// is pushed (on an empty stack) and popped (at its last call's `(`) through the hook as well,
/// also when it fails (Java's `execFileProgram` runs it as a call).
#[test]
fn patch_0085_call_stack_hook() {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(|| {
            use starlark::eval::CallStackEvent;
            let globals = dialect::bazel_universe();
            let seen = std::cell::RefCell::new(Vec::<String>::new());
            let hook = |event: CallStackEvent, eval: &Evaluator<'_, '_, '_>| {
                let frames: Vec<String> = eval
                    .java_call_stack()
                    .iter()
                    .map(|f| {
                        let at = f.location.as_ref().map(|l| l.source_span().to_owned());
                        format!("{}@{}", f.function.callable_name(), at.unwrap_or_default())
                    })
                    .collect();
                seen.borrow_mut()
                    .push(format!("{event:?} {}", frames.join(" ")));
            };
            let ast = AstModule::parse(
                "t.bzl",
                "def f():\n    return sorted([3, 1])\nr = f()\nsorted(1)\n".to_owned(),
                &dialect::bzl_dialect(),
            )
            .unwrap();
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.set_call_stack_hook(Some(&hook));
                let err = e.eval_module(ast, &globals).unwrap_err();
                assert!(bare_message(&err).contains("sorted"), "{err}");
                assert!(e.java_call_stack().is_empty());
            });
            assert_eq!(
                *seen.borrow(),
                [
                    "BeforePush ",
                    "BeforePush None@()",
                    "BeforePush None@() f@([3, 1])",
                    "BeforePop None@() f@([3, 1]) sorted@",
                    "BeforePop None@() f@([3, 1])",
                    "BeforePush None@(1)",
                    "BeforePop None@(1) sorted@",
                    "BeforePop None@(1)",
                ]
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Patch 0085: a hook boxed as `dyn for<'v, 'a, 'e> Fn(CallStackEvent, &Evaluator<'v, 'a, 'e>)`
/// (no `'e: 'a` bound, as Blaze's CPU profiler keeps it) can read the call stack.
#[test]
fn patch_0085_boxed_hook_reads_the_call_stack() {
    use starlark::eval::CallStackEvent;
    type Hook = Box<dyn for<'v, 'a, 'e> Fn(CallStackEvent, &Evaluator<'v, 'a, 'e>) + Send + Sync>;
    let depth = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = depth.clone();
    let hook: Hook = Box::new(move |_, eval| {
        let frames = eval.java_call_stack();
        let names: Vec<String> = frames.iter().map(|f| f.function.callable_name()).collect();
        if names.len() == 3 {
            assert_eq!(names[1..], ["f", "sorted"]);
        }
        seen.fetch_max(frames.len(), std::sync::atomic::Ordering::Relaxed);
    });
    let globals = dialect::bazel_universe();
    let ast = AstModule::parse(
        "t.bzl",
        "def f():\n    return sorted([2, 1])\nr = f()\n".to_owned(),
        &dialect::bzl_dialect(),
    )
    .unwrap();
    Module::with_temp_heap(|module| {
        let mut e = Evaluator::new(&module);
        e.set_call_stack_hook(Some(&*hook));
        e.eval_module(ast, &globals).unwrap();
    });
    assert_eq!(depth.load(std::sync::atomic::Ordering::Relaxed), 3);
}

/// Patch 0087: with a call-stack hook installed, `len` and `type` (compiled to instructions) are
/// pushed and popped as every call is (Java `StarlarkThread.push`, where the CPU profiler
/// samples); the printed error of a failing `len` is the same with and without a hook.
#[test]
fn patch_0087_len_and_type_push_with_a_hook() {
    use starlark::eval::CallStackEvent;
    fn run(src: &'static str, hook: bool) -> (Vec<String>, Option<String>) {
        std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn(move || {
                let seen = std::cell::RefCell::new(Vec::new());
                let record = |ev: CallStackEvent, eval: &Evaluator| {
                    // The top level's own push sees an empty stack.
                    let top = eval
                        .java_call_stack()
                        .last()
                        .map(|f| f.function.callable_name())
                        .unwrap_or_else(|| "-".to_owned());
                    seen.borrow_mut().push(format!("{ev:?} {top}"));
                };
                let globals = dialect::bazel_universe();
                let ast =
                    AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
                let err = Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    if hook {
                        e.set_call_stack_hook(Some(&record));
                    }
                    e.eval_module(ast, &globals).err().map(|err| {
                        blaze_starlark::error::EvalError::from_starlark(&err).to_string()
                    })
                });
                (seen.into_inner(), err)
            })
            .unwrap()
            .join()
            .unwrap()
    }
    let (seen, err) = run("x = len([1]) + len(type(1))\n", true);
    assert_eq!(err, None);
    assert_eq!(
        seen,
        [
            "BeforePush -",
            "BeforePush None",
            "BeforePop len",
            "BeforePush None",
            "BeforePop type",
            "BeforePush None",
            "BeforePop len",
            "BeforePop None",
        ]
    );
    let failing = "def f():\n    return len(1)\n\nf()\n";
    assert_eq!(run(failing, true).1, run(failing, false).1);
    assert!(run(failing, false).1.unwrap().contains("Error in len: "));
}

/// Evaluates `src` as Blaze reads a file in the given mode (flag true: one char per byte; flag
/// false: UTF-8) and returns `repr(r)`, the error, or `PANIC: ...` when evaluation panicked.
fn eval_mode(src: &'static str, utf8_byte_strings: bool) -> Result<String, String> {
    std::thread::Builder::new()
        .stack_size(1 << 28)
        .spawn(move || {
            let semantics = blaze_starlark::semantics::StarlarkSemantics::default();
            let globals = blaze_starlark::env::universe_builder(&semantics)
                .with(blaze_starlark::json::register_json)
                .build();
            let source = if utf8_byte_strings {
                blaze_util::string_encoding::latin1_decode(src.as_bytes()).into_owned()
            } else {
                src.to_owned()
            };
            let ast = AstModule::parse("t.bzl", source, &dialect::bzl_dialect())
                .map_err(|e| bare_message(&e))?;
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    e.set_utf8_byte_strings(utf8_byte_strings);
                    e.eval_module(ast, &globals).map_err(|e| bare_message(&e))?;
                    Ok(module.get("r").map(|v| v.to_repr()).unwrap_or_default())
                })
            }))
            .unwrap_or_else(|p| {
                let m = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                Err(format!("PANIC: {m}"))
            })
        })
        .unwrap()
        .join()
        .unwrap()
}

/// blaze_util's generated `java.lang.Character` data (the same JDK as patch 0109's tables, made by
/// another generator), read as text.
const BLAZE_UTIL_CHAR_TABLES: &str = include_str!("../../blaze_util/src/java_regex/char_tables.rs");
const BLAZE_UTIL_CASE_TABLE: &str = include_str!("../../blaze_util/src/java_regex/case_table.rs");

/// The rows of the generated table `name` in `src`: the `(0x.., 0x..)` items between its
/// declaration and the next `];`, each with `width` numbers. Anything else fails loudly.
fn generated_table(src: &str, name: &str, width: usize) -> Vec<Vec<u32>> {
    let head = format!("const {name}: &[");
    let start = src
        .find(&head)
        .unwrap_or_else(|| panic!("{name} is not in the generated source"));
    let body = &src[start..];
    let body = &body[body.find("= &[").expect("the table's start") + "= &[".len()..];
    let body = &body[..body.find("];").expect("the table's end")];
    let mut rows = Vec::new();
    for item in body.split("),") {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let item = item
            .strip_prefix('(')
            .unwrap_or_else(|| panic!("{name}: unexpected text {item:?}"));
        let row: Vec<u32> = item
            .split(',')
            .map(|v| {
                let v = v.trim();
                v.strip_prefix("0x")
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .unwrap_or_else(|| panic!("{name}: unexpected value {v:?}"))
            })
            .collect();
        assert_eq!(row.len(), width, "{name}: unexpected row {item:?}");
        rows.push(row);
    }
    assert!(!rows.is_empty(), "{name}: no rows");
    rows
}

/// Patch 0109: for every char of U+0100..U+FFFF but the surrogates, with
/// `--internal_starlark_utf_8_byte_strings=false`, `isdigit` and `isalnum` (Guava `javaDigit`,
/// StringModule.java:872-876), `capitalize` (:531, `Character.toUpperCase(char)`), `title` (:542-
/// 558) of the char alone and of `"A" + c` give what blaze_util's tables of the same JDK say.
/// Those tables are made by another generator (`scripts/java-char-tables`,
/// `tests/data/JavaCaseTable.java`), so this does not judge patch 0109's tables by themselves.
#[test]
fn patch_0109_bmp_character_data_matches_the_jdk() {
    let in_ranges = |name: &str| -> std::collections::HashSet<u32> {
        generated_table(BLAZE_UTIL_CHAR_TABLES, name, 2)
            .iter()
            .flat_map(|r| r[0]..=r[1])
            .collect()
    };
    let digit = in_ranges("DIGIT");
    let letter = in_ranges("LETTER");
    let upper = in_ranges("UPPER_CASE");
    let lower = in_ranges("LOWER_CASE");
    let case: std::collections::HashMap<u32, (u32, u32)> =
        generated_table(BLAZE_UTIL_CASE_TABLE, "JAVA_CASE", 3)
            .iter()
            .map(|r| (r[0], (r[1], r[2])))
            .collect();
    let to_upper = |c: u32| case.get(&c).map_or(c, |m| m.0);
    let to_lower = |c: u32| case.get(&c).map_or(c, |m| m.1);
    let chars: Vec<u32> = (0x100..=0xFFFFu32)
        .filter(|c| !(0xD800..=0xDFFF).contains(c))
        .collect();
    let mut digits = String::new();
    let (mut cap, mut title, mut title_after) = (Vec::new(), Vec::new(), Vec::new());
    for &c in &chars {
        digits.push(if digit.contains(&c) { '1' } else { '0' });
        cap.push(to_upper(c));
        // The char alone: a letter not after a letter becomes upper case if it is lower case.
        title.push(if letter.contains(&c) && lower.contains(&c) {
            to_upper(c)
        } else {
            c
        });
        // After `A`, a letter: a letter becomes lower case if it is upper case.
        title_after.push(if letter.contains(&c) && upper.contains(&c) {
            to_lower(c)
        } else {
            c
        });
    }
    let decoded = |cps: &[u32]| -> String {
        let escapes: String = cps.iter().map(|c| format!("\\\\u{c:04x}")).collect();
        format!("json.decode('\"{escapes}\"')")
    };
    let src = format!(
        "def f():\n    chars = {}\n    digits = \"{digits}\"\n    cap = {}\n    title = {}\n    title_a = {}\n    bad = []\n    for i in range(len(chars)):\n        c = chars[i]\n        if (\"1\" if c.isdigit() else \"0\") != digits[i]:\n            bad.append([\"isdigit\", i])\n        if (\"1\" if c.isalnum() else \"0\") != digits[i]:\n            bad.append([\"isalnum\", i])\n        if c.capitalize() != cap[i]:\n            bad.append([\"capitalize\", i])\n        if c.title() != title[i]:\n            bad.append([\"title\", i])\n        if (\"A\" + c).title()[1] != title_a[i]:\n            bad.append([\"title after A\", i])\n    return [len(chars), bad]\n\nr = f()\n",
        decoded(&chars),
        decoded(&cap),
        decoded(&title),
        decoded(&title_after)
    );
    let got = eval_mode(Box::leak(src.into_boxed_str()), false);
    let want = format!("[{}, []]", chars.len());
    if got.as_deref() != Ok(want.as_str()) {
        let text = got.unwrap_or_else(|e| e);
        let re = regex::Regex::new(r#"\["([a-zA-Z ]+)", (\d+)\]"#).unwrap();
        let first: Vec<String> = re
            .captures_iter(&text)
            .take(20)
            .map(|m| format!("U+{:04X} {}", chars[m[2].parse::<usize>().unwrap()], &m[1]))
            .collect();
        panic!(
            "differs from the JDK's data; first rows: {first:?}; result: {}",
            &text[..text.len().min(400)]
        );
    }
}

/// Patch 0109: the rows of a run on the oracle's JDK 25.0.2
/// (`~/.cache/blaze/work/debugger-fix/x5/latin1-probe.txt`, sha256 78619f6c…, program
/// `x5/Latin1Probe.java`): U+2160 and U+2460 are not digits, U+0345 is not a letter (so `title`
/// leaves it), U+1F80 upper-cases to U+1F88. JDK-run checked, not Bazel-checked.
#[test]
fn patch_0109_jdk_run_rows() {
    let src = r#"def J(s):
    return json.decode('"' + s + '"')

r = [J("\\u2160").isdigit(), J("\\u2460").isdigit(), J("\\u0345").title() == J("\\u0345"), J("\\u1f80").capitalize() == J("\\u1f88")]
"#;
    assert_eq!(
        eval_mode(src, false),
        Ok("[False, False, True, True]".to_owned())
    );
}

/// Patch 0108, amendment X5 (a): `replace` on a receiver that holds a character outside the
/// BMP runs Java's loop over UTF-16 code units (StringModule.java:355-384). Expected values: the
/// oracle with the flag false (`~/.cache/blaze/work/debugger-fix/probe/x5a-record.txt`, sha256
/// 3ede5f2180bbf5a6e65ca79f9980db902415c0db973a63fd00f9da19ec7a4bcc, made by
/// `scripts/x5a-replace-probe`; the probe's `x5a/cases.bzl`). The record prints each result with
/// its length; a unit or pair above U+00FF prints as `?`. The equalities below are the record's
/// own rows (`c2_same`, `empty_new_same`) or follow from its length and printed text (`c0`
/// `4 a?b`, `empty_new_all` `4 a?b`, `old_b` `4 a?-`).
#[test]
fn patch_0108_replace_counts_code_units() {
    const PRELUDE: &str = r#"s = json.decode('"a\\ud83d\\ude39b"')
pair = json.decode('"\\ud83d\\ude39"')
"#;
    let src = |expr: &str| -> &'static str {
        Box::leak(format!("{PRELUDE}r = {expr}\n").into_boxed_str())
    };
    let mut failures = Vec::new();
    // (record row, expression, the record's value)
    let values: [(&str, &str, &str); 7] = [
        ("len_s", "len(s)", "4"),
        (
            "c2 / c2_same",
            "[len(s.replace(\"\", \"-\", 2)), s.replace(\"\", \"-\", 2) == \"-a-\" + pair + \"b\"]",
            "[6, True]",
        ),
        (
            "c0",
            "[len(s.replace(\"\", \"-\", 0)), s.replace(\"\", \"-\", 0) == s]",
            "[4, True]",
        ),
        (
            "empty_new_c3 / empty_new_same",
            "[len(s.replace(\"\", \"\", 3)), s.replace(\"\", \"\", 3) == s]",
            "[4, True]",
        ),
        (
            "empty_new_all",
            "[len(s.replace(\"\", \"\")), s.replace(\"\", \"\") == s]",
            "[4, True]",
        ),
        (
            "old_pair",
            "[len(s.replace(pair, \"X\")), s.replace(pair, \"X\")]",
            "[3, \"aXb\"]",
        ),
        (
            "old_b",
            "[len(s.replace(\"b\", \"-\")), s.replace(\"b\", \"-\") == \"a\" + pair + \"-\"]",
            "[4, True]",
        ),
    ];
    for (row, expr, want) in values {
        let got = eval_mode(src(expr), false);
        if got != Ok(want.to_owned()) {
            failures.push(format!("{row}: got {got:?}, want {want:?}"));
        }
    }
    // Rows whose result holds unpaired surrogates (the record: c3 `7 -a-?-?b`, c4 `8 -a-?-?-b`,
    // cdefault and cminus1 `9 -a-?-?-b-`, and the unit rows c3_units, c4_units and call_units all
    // True): Blaze fails at the one site.
    let lone = [
        "s.replace(\"\", \"-\", 3)",
        "s.replace(\"\", \"-\", 4)",
        "s.replace(\"\", \"-\")",
        "s.replace(\"\", \"-\", -1)",
    ];
    for expr in lone {
        let got = eval_mode(src(expr), false);
        let want = Err(
            "PANIC: blaze: not ported yet: StringModule.replace: a result that holds an unpaired surrogate (UTF-16) with --internal_starlark_utf_8_byte_strings=false"
                .to_owned(),
        );
        if got != want {
            failures.push(format!("{expr}: got {got:?}, want {want:?}"));
        }
    }
    // The default mode (flag true) is unchanged: nothing fails loudly.
    for expr in values.iter().map(|(_, expr, _)| *expr).chain(lone) {
        if let Err(e) = eval_mode(src(expr), true)
            && e.starts_with("PANIC")
        {
            failures.push(format!("flag true: {expr}: {e}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} rows differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Patch 0108 (in place of 0088's loud check): with `--internal_starlark_utf_8_byte_strings=false`
/// (Java's UTF-16 strings) operations on a string holding a character outside the BMP count UTF-16
/// code units; a result that holds an unpaired surrogate fails loudly at one site. Expected values:
/// the oracle with the flag false (`~/.cache/blaze/work/debugger-fix/x3-probe/out/oracle-x3.txt`,
/// sha256 5da09adde6005ba6c54f9bbc72e3c9e6ab46915df30133f50a1f99796d6ff217; the probe's
/// `ws/rows.bzl`): the strings are made by `json.decode` (Bazel reads files one char per byte) and
/// each value is fingerprinted as `[len, hash]` (Java's `String.hashCode`). The first block (BMP
/// text and operations that never counted units) is 0088's, from Bazel's interpreter in that mode
/// (java/StarlarkProbe.java `unicode`, `~/.cache/blaze/work/debugger-fix/utf16/cases`).
#[test]
fn patch_0108_utf16_code_units_outside_the_bmp() {
    let allowed = r#"s = "aé€x"
t = "a😹b"
r = [len(s), s[2], s[1:3], s.elems(), s.find("x"), s.rfind("é"), s.index("€"), s.rindex("a"),
     s.count("x", 1), s.startswith("é", 1), s.endswith("€", 0, 3), "éa".capitalize(),
     "éa b".title(), t.count("b"), t.startswith("a"), t.endswith("b"), "a😹".capitalize(),
     json.encode(t), hash(t), "😹a".capitalize(), "a😹 b".title(), t.split("😹"),
     t.replace("😹", "-"), json.decode('"\\ud83d\\ude39"') == "😹", sorted([t, "a"])]
"#;
    assert_eq!(
        eval_mode(allowed, false),
        Ok(r#"[4, "€", "é€", ["a", "é", "€", "x"], 3, 1, 2, 0, 1, True, True, "Éa", "Éa B", 1, True, True, "A😹", "\"a😹b\"", 57851461, "😹a", "A😹 B", ["a", "b"], "a-b", True, ["a", "a😹b"]]"#.to_owned())
    );
    const PRELUDE: &str = r#"def J(s):
    return json.decode('"' + s + '"')

d = J("\\ud83d\\ude39")   # U+1F639
d8 = J("\\ud83d\\ude38")  # U+1F638, same high surrogate
e = J("\\ud83e\\udcb9")   # U+1F8B9, other high surrogate
dl = J("\\ud801\\udc28")  # U+10428, a lower-case letter
du = J("\\ud801\\udc00")  # U+10400, its upper case
f = J("\\ud83e\\ude39")   # U+1FA39, the same low surrogate as d
g = J("\\ud83d\\udc00")   # U+1F400, the same high surrogate as d
t = "a" + d + "b"

def fp1(v):
    if type(v) == "string":
        return [len(v), hash(v)]
    return v

def fp(v):
    if type(v) == "list":
        return [fp1(x) for x in v]
    return fp1(v)
"#;
    let src = |expr: &str| -> &'static str {
        Box::leak(format!("{PRELUDE}\nr = fp({expr})\n").into_boxed_str())
    };
    let mut failures = Vec::new();
    // (record row, expression, the record's value or error)
    let values: [(&str, &str, Result<&str, &str>); 23] = [
        (
            "setup",
            "[d, t, d8, e, dl, du]",
            Ok(
                "[[2, 1772956], [4, 57851461], [2, 1772955], [2, 1772603], [2, 1770567], [2, 1770527]]",
            ),
        ),
        ("len", "len(t)", Ok("4")),
        ("len.dyn", "[f for f in [len]][0](t)", Ok("4")),
        (
            "find",
            "[t.find(\"b\"), t.find(\"b\", 2), t.find(\"b\", 3), t.find(d), t.find(d, 1, 2), t.find(d, 1, 3), t.find(d, 2), t.find(\"b\", -1), t.find(d8)]",
            Ok("[3, 3, 3, 1, -1, 1, -1, 3, -1]"),
        ),
        (
            "rfind",
            "[t.rfind(\"a\"), t.rfind(\"b\", 0, 3), t.rfind(d), t.rfind(d, 0, 2), t.rfind(\"\", 2)]",
            Ok("[0, -1, 1, -1, 4]"),
        ),
        (
            "index",
            "[t.index(\"b\"), t.index(d), t.index(\"b\", 3)]",
            Ok("[3, 1, 3]"),
        ),
        (
            "rindex",
            "[t.rindex(\"b\"), t.rindex(\"a\"), t.rindex(d, 0, 3)]",
            Ok("[3, 0, 1]"),
        ),
        (
            "count",
            "[t.count(\"b\", 1), t.count(\"b\", 3), t.count(\"b\", 4), t.count(\"\"), t.count(\"\", 2), t.count(d), t.count(d, 2), t.count(d, 1, 2)]",
            Ok("[1, 1, 0, 5, 3, 1, 0, 0]"),
        ),
        (
            "startswith",
            "[t.startswith(\"b\", 2), t.startswith(\"b\", 3), t.startswith(d, 1), t.startswith(d, 2), t.startswith(\"a\", -4), t.startswith((\"x\", \"b\"), 3)]",
            Ok("[False, True, True, False, True, True]"),
        ),
        (
            "endswith",
            "[t.endswith(\"a\", 0, 1), t.endswith(d, 0, 3), t.endswith(d, 0, 2), t.endswith(\"b\", 0, -1), t.endswith(\"b\")]",
            Ok("[True, True, False, False, True]"),
        ),
        (
            "capitalize",
            "[(dl + \"a\").capitalize() == dl + \"a\", (dl + \"A\").capitalize() == dl + \"a\", (d + \"A\").capitalize() == d + \"a\", (\"a\" + d).capitalize() == \"A\" + d]",
            Ok("[True, True, True, True]"),
        ),
        (
            "title",
            "[(\"a\" + du).title() == \"A\" + du, (dl + \"b c\").title() == dl + \"b C\", (t + \" c\").title() == \"A\" + d + \"B C\", (\"ab\" + du + \"cd\").title() == \"Ab\" + du + \"Cd\"]",
            Ok("[True, False, True, True]"),
        ),
        (
            "index.whole",
            "[t[0], t[3], t[-1], t[-4]]",
            Ok("[[1, 97], [1, 98], [1, 98], [1, 97]]"),
        ),
        // The record's slice.whole row without its last two values (they hold unpaired
        // surrogates, below).
        (
            "slice.whole",
            "[t[0:1], t[1:3] == d, t[3:4], t[0:4] == t, t[::3], t[-3:] == d + \"b\", t[1:] == d + \"b\", t[:1]]",
            Ok("[[1, 97], True, [1, 98], True, [2, 3105], True, True, [1, 97]]"),
        ),
        (
            "strip.whole",
            "[t.strip(\"ab\") == d, (d + \"x\").strip(\"x\") == d, t.strip(d8) == t, t.lstrip(\"a\") == d + \"b\", t.rstrip(\"b\") == \"a\" + d, (d + d).strip(d) == \"\", (\"x\" + d).lstrip(\"x\") == d]",
            Ok("[True, True, True, True, True, True, True]"),
        ),
        ("lone.rstrip", "d.rstrip(e)", Ok("[2, 1772956]")),
        ("lone.lstrip", "d.lstrip(e)", Ok("[2, 1772956]")),
        (
            "case.values",
            "[(dl + \"a\").capitalize(), (dl + \"A\").capitalize(), (d + \"A\").capitalize(), (\"a\" + d).capitalize(), (\"a\" + du).title(), (dl + \"b c\").title(), (t + \" c\").title(), (\"ab\" + du + \"cd\").title(), (du + \"AB\").title(), (dl + \"x\").title()]",
            Ok(
                "[[3, 54887674], [3, 54887674], [3, 54961733], [3, 1835421], [3, 1832992], [5, 1207418430], [6, -1155483352], [6, -642088799], [4, 1701478560], [3, 54887665]]",
            ),
        ),
        (
            "case.cands",
            "[(dl + \"b c\").title() == dl + \"B C\", (du + \"AB\").title() == du + \"Ab\", (dl + \"x\").title() == dl + \"X\"]",
            Ok("[True, True, True]"),
        ),
        (
            "upper.lower",
            "[t.upper() == \"A\" + d + \"B\", (dl + \"a\").upper(), (du + \"A\").lower()]",
            Ok("[True, [3, 54887642], [3, 54886434]]"),
        ),
        // The record's err1, err3 and err2 cases (the same string, decoded in a BUILD file).
        (
            "err1",
            "t[4]",
            Err("index out of range (index is 4, but sequence has 4 elements)"),
        ),
        (
            "err3",
            "t[-5]",
            Err("index out of range (index is -5, but sequence has 4 elements)"),
        ),
        ("err2", "t.index(\"x\", 1)", Err("substring not found")),
    ];
    for (row, expr, want) in values {
        let got = eval_mode(src(expr), false);
        let want = want.map(str::to_owned).map_err(str::to_owned);
        if got != want {
            failures.push(format!("{row}: got {got:?}, want {want:?}"));
        }
    }
    // Rows whose result holds an unpaired surrogate (the record's lone.* rows): Java gives a
    // value (lone.index1 [1, 55357], lone.index2 [1, 56889], lone.slice02 [2, 58364], lone.slice2
    // [2, 1763657], lone.reverse [4, 59306011], lone.elems [[1, 97], [1, 55357], [1, 56889], [1,
    // 98]], lone.strip [1, 56889], lone.rstrip2 [1, 55357], lone.lstrip2 [1, 56889], lone.strip3
    // [[1, 55357], [1, 56889]]; json.encode of one gives U+FFFD, printing gives `?`); Blaze fails
    // at the one site, naming the Java method that made the value.
    let lone: [(&str, &str); 15] = [
        ("t[1]", "EvalUtils.index"),
        ("t[2]", "EvalUtils.index"),
        ("t[0:2]", "StringModule.slice"),
        ("t[2:]", "StringModule.slice"),
        ("t[::-1]", "StringModule.slice"),
        ("t[3:1:-1]", "StringModule.slice"),
        ("t.elems()", "StringModule.elems"),
        ("d.strip(d8)", "StringModule.strip"),
        ("d.rstrip(f)", "StringModule.rstrip"),
        ("d.lstrip(g)", "StringModule.lstrip"),
        (
            "[(d + \"x\").strip(\"x\" + f), (\"x\" + d).strip(g + \"x\")]",
            "StringModule.strip",
        ),
        ("[t[1] + t[2] == d, t[0:2] + t[2:] == t]", "EvalUtils.index"),
        (
            "[json.encode(t[0:2]), json.encode(t[1])]",
            "StringModule.slice",
        ),
        ("\"\".join(t.elems()) == t", "StringModule.elems"),
        ("[repr(t[1]), str(t[1])]", "EvalUtils.index"),
    ];
    for (expr, java) in lone {
        let got = eval_mode(src(expr), false);
        let want = Err(format!(
            "PANIC: blaze: not ported yet: {java}: a result that holds an unpaired surrogate (UTF-16) with --internal_starlark_utf_8_byte_strings=false"
        ));
        if got != want {
            failures.push(format!("{expr}: got {got:?}, want {want:?}"));
        }
    }
    // The default mode (flag true) is unchanged: `json.decode` gives the UTF-8 bytes one char
    // per byte there, and nothing fails loudly.
    for expr in values
        .iter()
        .filter(|(_, _, want)| want.is_ok())
        .map(|(_, expr, _)| *expr)
        .chain(lone.iter().map(|(expr, _)| *expr))
    {
        if let Err(e) = eval_mode(src(expr), true)
            && e.starts_with("PANIC")
        {
            failures.push(format!("flag true: {expr}: {e}"));
        }
    }
    // Review re-check 54, O88-2: nothing counts units at compile time (a `len` of a constant in
    // a function that never runs does not fail); `strip` with characters of the BMP only is
    // Java's result.
    assert_eq!(
        eval_mode("def f():\n    return len(\"a\u{1f639}\")\nr = 1\n", false),
        Ok("1".to_owned())
    );
    assert_eq!(
        eval_mode("r = \"\u{1f639}x\".strip(\"x\")\n", false),
        Ok("\"\u{1f639}\"".to_owned())
    );
    // A literal holds such a character only where source text is read as UTF-8 (Bazel's
    // ScriptTest): no compile-time `len`, index or slice; the record's `len(t)` and
    // `t[1:3] == d`.
    for (src, want) in [
        ("r = len(\"a\u{1f639}b\")\n", "4"),
        ("r = \"a\u{1f639}b\"[1:3]\n", "\"\u{1f639}\""),
    ] {
        let got = eval_mode(src, false);
        if got != Ok(want.to_owned()) {
            failures.push(format!("literal {src:?}: got {got:?}, want {want:?}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} rows differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Patch 0091: with a debugger's statement hook, Java sets the frame's location to the start of
/// every statement (`Eval.exec`, Eval.java:289), so "'T' object is not callable" after a
/// statement that called `len` stands at the failing statement's start, as Blaze prints it.
/// Oracle: `scripts/starlark-debug/e2e --scenario stmtloc` (pkg2/BUILD 4:1, pkg/defs.bzl 5:5);
/// without a debugger the frame stands at `len`'s `(` (patch 0083).
#[test]
fn patch_0091_statement_location_with_a_debugger() {
    use starlark::eval::BeforeStmtFunc;
    fn run(src: &'static str, debugger: bool) -> Vec<String> {
        std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn(move || {
                let globals = dialect::bazel_universe();
                let ast =
                    AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
                let hook =
                    |_: starlark::codemap::FileSpanRef, _: bool, _: &mut Evaluator<'_, '_, '_>| {};
                Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    if debugger {
                        e.before_each_statement(BeforeStmtFunc::Fn(&hook));
                    }
                    let err = e.eval_module(ast, &globals).unwrap_err();
                    traceback_frames(
                        &blaze_starlark::error::EvalError::from_starlark(&err).to_string(),
                    )
                })
            })
            .unwrap()
            .join()
            .unwrap()
    }
    let top = "x = 1\nlen(\"a\")\ny = 2\nx()\n";
    let not_callable = "Error: 'int' object is not callable".to_owned();
    assert_eq!(
        run(top, true),
        [
            "File \"t.bzl\", line 4, column 1, in <toplevel>".to_owned(),
            not_callable.clone()
        ]
    );
    assert_eq!(
        run(top, false),
        [
            "File \"t.bzl\", line 2, column 4, in <toplevel>".to_owned(),
            not_callable.clone()
        ]
    );
    let def = "def f():\n    x = 1\n    len(\"a\")\n    y = 2\n    x()\n\nf()\n";
    assert_eq!(
        run(def, true),
        [
            "File \"t.bzl\", line 7, column 2, in <toplevel>".to_owned(),
            "File \"t.bzl\", line 5, column 5, in f".to_owned(),
            not_callable,
        ]
    );
}

mod lookup_count {
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;

    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::environment::GlobalsBuilder;
    use starlark::eval::Evaluator;
    use starlark::starlark_module;
    use starlark::starlark_simple_value;
    use starlark::values::Heap;
    use starlark::values::NoSerialize;
    use starlark::values::StarlarkValue;
    use starlark::values::Value;
    use starlark::values::starlark_value;

    /// How many times a `Counting` value's field was computed.
    pub static LOOKUPS: AtomicUsize = AtomicUsize::new(0);

    /// A host value whose field `f` (the global `callee`) is computed on every read, as a host
    /// `getValue` may be (Java's `ctx.outputs` creates the default executable on read).
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    pub struct Counting;

    impl std::fmt::Display for Counting {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "counting")
        }
    }

    starlark_simple_value!(Counting);

    #[starlark_value(type = "counting")]
    impl<'v> StarlarkValue<'v> for Counting {
        fn get_attr(&self, _attribute: &str, _heap: Heap<'v>) -> Option<Value<'v>> {
            None
        }

        fn get_attr_fallible(
            &self,
            attribute: starlark::collections::Hashed<&str>,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> starlark::Result<Option<Value<'v>>> {
            if *attribute.key() != "f" {
                return Ok(None);
            }
            let n = LOOKUPS.fetch_add(1, Ordering::SeqCst);
            // With a global `callees`, the n-th lookup gives its n-th element (which call used
            // which lookup shows in the result).
            if let Some(callees) = eval.module().get("callees") {
                let len = callees.length()? as usize;
                return Ok(Some(callees.at(eval.heap().alloc(n % len), eval.heap())?));
            }
            Ok(eval.module().get("callee"))
        }
    }

    #[starlark_module]
    pub fn globals(builder: &mut GlobalsBuilder) {
        fn counting() -> anyhow::Result<Counting> {
            Ok(Counting)
        }
    }
}

/// Patch 0093: `x.f(...)` with `f` a field computed by the host is looked up once, though patch
/// 0089 resolves it before the arguments: the call takes the value the check looked up.
#[test]
fn patch_0093_one_lookup_of_a_called_field() {
    use std::sync::atomic::Ordering;
    let run = |src: &'static str| {
        std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn(move || {
                let (mut builder, _, _) = dialect::bazel_universe_builder();
                lookup_count::globals(&mut builder);
                let globals = builder.build();
                let ast =
                    AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
                lookup_count::LOOKUPS.store(0, Ordering::SeqCst);
                let r = Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    e.eval_module(ast, &globals).map_err(|e| bare_message(&e))?;
                    Ok::<_, String>(module.get("r").map(|v| v.to_repr()).unwrap_or_default())
                });
                (r, lookup_count::LOOKUPS.load(Ordering::SeqCst))
            })
            .unwrap()
            .join()
            .unwrap()
    };
    // The check runs (the argument is a call); one lookup.
    assert_eq!(
        run("callee = str\nc = counting()\nr = c.f(len(\"ab\"))\n"),
        (Ok("\"2\"".to_owned()), 1)
    );
    // Named arguments with effects after the first (per-argument checks too); one lookup.
    assert_eq!(
        run("callee = sorted\nc = counting()\nr = c.f([2, 1], reverse = len(\"\") == 0)\n"),
        (Ok("[2, 1]".to_owned()), 1)
    );
    // Review re-check 54, O93-1: a call of the same field inside the argument is another call;
    // each looks it up once.
    // The outer call's check looks up first (`str`), the inner call second (`len`), and the
    // outer call uses its own lookup: `str(len("ab"))`. (Before: the inner call took the outer
    // one's, `str("ab")`, and the outer call looked up again, `len("ab")`.)
    assert_eq!(
        run(
            "callees = [str, len]\nc = counting()\ndef g():\n    return c.f(\"ab\")\nr = c.f(g())\n"
        ),
        (Ok("\"2\"".to_owned()), 2)
    );
    // In a loop, each call looks it up once.
    assert_eq!(
        run("callee = str\nc = counting()\nr = [c.f(len(\"ab\")) for _ in range(3)]\n"),
        (Ok("[\"2\", \"2\", \"2\"]".to_owned()), 3)
    );
}

mod flag_params {
    use starlark::environment::GlobalsBuilder;
    use starlark::starlark_module;

    /// A builtin named like Java's `use_extension`, whose `isolate` parameter Java's annotation
    /// enables only with `-experimental_isolated_extension_usages` (java_param_flags.tsv).
    #[starlark_module]
    pub fn globals(builder: &mut GlobalsBuilder) {
        fn use_extension<'v>(
            #[starlark(require = pos)] extension_bzl_file: &str,
            #[starlark(default = "")] extension_name: &str,
            // Checked in the body with the builtin's own text, as Blaze's `use_extension` does.
            #[starlark(require = named)] dev_dependency: Option<starlark::values::Value<'v>>,
            #[starlark(require = named, default = false)] isolate: bool,
            #[starlark(require = named, default = 0)] extra: i32,
        ) -> anyhow::Result<String> {
            if dev_dependency.is_some_and(|v| v.unpack_bool().is_none()) {
                anyhow::bail!("use_extension: dev_dependency must be a bool");
            }
            let _ = (extension_name, isolate, extra);
            Ok(extension_bzl_file.to_owned())
        }
    }

    thread_local! {
        /// Flags a test turns on for its evaluating thread (others are at their defaults).
        pub static ON: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// The semantics flag reader of the tests: every flag at its default (`+`: true), except the
    /// ones the thread turned on.
    pub fn defaults(key: &str) -> Option<bool> {
        if ON.with(|on| on.borrow().iter().any(|f| Some(*f) == key.get(1..))) {
            return Some(true);
        }
        key.strip_prefix('+')
            .map(|_| true)
            .or_else(|| key.strip_prefix('-').map(|_| false))
    }
}

/// Patch 0094: a parameter a semantics flag disables fails when it is added
/// (`BuiltinFunction.java:371`, "in call to F(), parameter 'P' is experimental ..."), before a
/// later argument with an effect (review re-check 54, S3).
#[test]
fn patch_0094_parameter_disabled_by_a_flag() {
    starlark::values::register_java_semantics_flag(flag_params::defaults);
    let run = |src: &'static str| {
        std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn(move || {
                let (mut builder, _, _) = dialect::bazel_universe_builder();
                flag_params::globals(&mut builder);
                let globals = builder.build();
                let ast =
                    AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
                Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    e.eval_module(ast, &globals).map_err(|e| bare_message(&e))?;
                    Ok::<_, String>(module.get("r").map(|v| v.to_repr()).unwrap_or_default())
                })
            })
            .unwrap()
            .join()
            .unwrap()
    };
    assert_eq!(
        run("r = use_extension(\"a\", isolate = True, extra = fail(\"later\"))\n"),
        Err(
            "in call to use_extension(), parameter 'isolate' is experimental and thus \
             unavailable with the current flags. It may be enabled by setting \
             --experimental_isolated_extension_usages"
                .to_owned()
        )
    );
    // Not given: no error.
    assert_eq!(
        run("r = use_extension(\"a\", extra = len(\"x\"))\n"),
        Ok("\"a\"".to_owned())
    );
    // Where the frame stands (patch 0061's handler): an enclosing assignment sets it (its `=`).
    let traceback = |src: &'static str| {
        std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn(move || {
                let (mut builder, _, _) = dialect::bazel_universe_builder();
                flag_params::globals(&mut builder);
                let globals = builder.build();
                let ast =
                    AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
                Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    let err = e.eval_module(ast, &globals).unwrap_err();
                    blaze_starlark::error::EvalError::from_starlark(&err).to_string()
                })
            })
            .unwrap()
            .join()
            .unwrap()
    };
    // The oracle (Bazel 9.3.2, MODULE.bazel with `use_extension("//:e.bzl", "e", ...)`,
    // `~/.cache/blaze/work/debugger-fix/p94loc`): 1:5 under an assignment, also through
    // `**kwargs`; the call's `(` (1:14) as an expression statement. Exit 48 on both sides.
    let isolate = "Error in use_extension: in call to use_extension(), parameter 'isolate' is \
                   experimental and thus unavailable with the current flags. It may be enabled by \
                   setting --experimental_isolated_extension_usages";
    for (src, at) in [
        (
            "ext = use_extension(\"//:e.bzl\", \"e\", isolate = True)\n",
            "line 1, column 5",
        ),
        (
            "ext = use_extension(\"//:e.bzl\", \"e\", **{\"isolate\": True})\n",
            "line 1, column 5",
        ),
        (
            "use_extension(\"//:e.bzl\", \"e\", isolate = True)\n",
            "line 1, column 14",
        ),
    ] {
        let t = traceback(src);
        assert_eq!(
            traceback_frames(&t),
            [
                format!("File \"t.bzl\", {at}, in <toplevel>"),
                isolate.to_owned()
            ],
            "{src}\n{t}"
        );
    }
    // Review re-check 55, R1-4: the builtin's own type check of `dev_dependency` (another
    // text, at the call's `(`) is Java's argument error, at the assignment's `=`. Oracle:
    // `ext = use_extension("//fx:e.bzl", "e", dev_dependency = 1, isolate = True)` in
    // MODULE.bazel, 2:5, with and without --experimental_isolated_extension_usages
    // (`~/.cache/blaze/work/review-rechecks-55/out/bazel-m.txt`, case m4).
    let t = traceback("ext = use_extension(\"//:e.bzl\", \"e\", dev_dependency = 1)\n");
    assert_eq!(
        traceback_frames(&t),
        [
            "File \"t.bzl\", line 1, column 5, in <toplevel>".to_owned(),
            "Error in use_extension: in call to use_extension(), parameter 'dev_dependency' got value of type 'int', want 'bool'".to_owned()
        ],
        "{t}"
    );
}

mod attr_field {
    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::environment::{GlobalsBuilder, Methods, MethodsBuilder, MethodsStatic};
    use starlark::starlark_module;
    use starlark::starlark_simple_value;
    use starlark::values::{NoSerialize, StarlarkValue, starlark_value};

    /// A host value with a field its type declares as an attribute (`#[starlark(attribute)]`),
    /// as Blaze's `Label.name` or `ctx.label`.
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    pub struct WithAttr;

    impl std::fmt::Display for WithAttr {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "with_attr")
        }
    }

    starlark_simple_value!(WithAttr);

    #[starlark_value(type = "with_attr")]
    impl<'v> StarlarkValue<'v> for WithAttr {
        fn get_methods() -> Option<&'static Methods> {
            static RES: MethodsStatic = MethodsStatic::new("with_attr", methods);
            Some(RES.methods())
        }
    }

    #[starlark_module]
    fn methods(builder: &mut MethodsBuilder) {
        #[starlark(attribute)]
        fn name<'v>(this: &WithAttr) -> anyhow::Result<String> {
            let _ = this;
            Ok("b".to_owned())
        }
    }

    #[starlark_module]
    pub fn globals(builder: &mut GlobalsBuilder) {
        fn with_attr() -> anyhow::Result<WithAttr> {
            Ok(WithAttr)
        }
    }
}

/// Patch 0089, review re-check 54, O89-1: a field the type declares as an attribute is a value
/// (`Eval.evalDot`) and calling it calls that value: a string is not callable, before any
/// argument (oracle: `Label("//a:b").name(pr("arg"))` fails "'string' object is not callable",
/// nothing printed). Before, the arguments were dropped and the field's value returned.
#[test]
fn patch_0089_called_attribute_field() {
    struct Collect(std::cell::RefCell<Vec<String>>);
    impl starlark::PrintHandler for Collect {
        fn println(&self, text: &str) -> starlark::Result<()> {
            self.0.borrow_mut().push(text.to_owned());
            Ok(())
        }
    }
    let run = |src: &'static str| {
        std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn(move || {
                let (mut builder, _, _) = dialect::bazel_universe_builder();
                attr_field::globals(&mut builder);
                let globals = builder.build();
                let ast =
                    AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
                let printed = Collect(Default::default());
                let r = Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    e.set_print_handler(&printed);
                    e.eval_module(ast, &globals).map_err(|e| bare_message(&e))?;
                    Ok::<_, String>(module.get("r").map(|v| v.to_repr()).unwrap_or_default())
                });
                (r, printed.0.into_inner())
            })
            .unwrap()
            .join()
            .unwrap()
    };
    let not_callable = Err("'string' object is not callable".to_owned());
    assert_eq!(
        run("r = with_attr().name(print(\"arg\"))\n"),
        (not_callable.clone(), vec![])
    );
    assert_eq!(
        run("r = with_attr().name()\n"),
        (not_callable.clone(), vec![])
    );
    assert_eq!(
        run("r = with_attr().name(print(\"arg\"), y = print(\"y\"))\n"),
        (not_callable, vec![])
    );
    assert_eq!(
        run("r = with_attr().name\n"),
        (Ok("\"b\"".to_owned()), vec![])
    );
}

mod thread_interrupt {
    use std::cell::RefCell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    thread_local! {
        /// The interrupt flag of the test's evaluating thread (each thread its own, so the
        /// parallel tests of this binary are never interrupted).
        pub static FLAG: RefCell<Arc<AtomicBool>> = RefCell::new(Arc::new(AtomicBool::new(false)));
    }

    /// The test's `Thread.interrupted()`: returns and clears this thread's flag.
    pub fn interrupted() -> bool {
        FLAG.with(|f| f.borrow().swap(false, Ordering::SeqCst))
    }

    pub fn source() -> Option<starlark::eval::JavaThreadInterrupt> {
        Some(starlark::eval::JavaThreadInterrupt {
            flag: FLAG.with(|f| Arc::clone(&f.borrow())),
            interrupted,
        })
    }
}

/// Patch 0095: Java `StarlarkThread.checkInterrupt` (Eval.java:66 a function body, :142 a `for`
/// iteration, :671 a call, :889 a comprehension clause). The thread's interrupt, set from another
/// thread while a long loop runs, stops the evaluation with an interrupt (`Evaluation cancelled`,
/// which blaze_starlark reads as Java's `InterruptedException`) and clears the status, as
/// `Thread.interrupted()` does (review 2026-12-04-ports-55, F2.1).
#[test]
fn patch_0095_thread_interrupt_stops_the_evaluation() {
    starlark::eval::register_java_thread_interrupt(thread_interrupt::source);
    let run = |src: &'static str| {
        std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn(move || {
                let flag = thread_interrupt::FLAG.with(|f| f.borrow().clone());
                let setter = std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    flag.store(true, std::sync::atomic::Ordering::SeqCst);
                });
                let globals = dialect::bazel_universe();
                let ast =
                    AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
                let start = std::time::Instant::now();
                let r = Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    e.eval_module(ast, &globals)
                        .map(|_| ())
                        .map_err(|e| bare_message(&e))
                });
                setter.join().unwrap();
                let cleared = !thread_interrupt::FLAG
                    .with(|f| f.borrow().load(std::sync::atomic::Ordering::SeqCst));
                (r, cleared, start.elapsed())
            })
            .unwrap()
            .join()
            .unwrap()
    };
    for src in [
        // A `for` loop without calls (Eval.java:142).
        "def g():\n    for i in range(1000000000):\n        pass\ng()\n",
        // A comprehension at the top level (Eval.java:889).
        "x = [i for i in range(1000000000) if i < 0]\n",
        // Calls in a loop body, and a function's body (Eval.java:671, :66).
        "def f(i):\n    return i\ndef g():\n    for i in range(1000000000):\n        f(i)\ng()\n",
        // `len` and `type` compiled to instructions are calls too.
        "def g():\n    for i in range(1000000000):\n        len(\"a\")\n        type(i)\ng()\n",
    ] {
        let (r, cleared, elapsed) = run(src);
        assert_eq!(r, Err("Evaluation cancelled".to_owned()), "{src}");
        assert!(cleared, "Thread.interrupted() clears the status: {src}");
        assert!(
            elapsed < std::time::Duration::from_secs(60),
            "{src}: {elapsed:?}"
        );
    }
}

mod processors {
    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::docs::{DocFunction, DocParam, DocParams, DocReturn};
    use starlark::environment::GlobalsBuilder;
    use starlark::eval::{Arguments, Evaluator};
    use starlark::starlark_module;
    use starlark::starlark_simple_value;
    use starlark::typing::Ty;
    use starlark::values::function::JavaArgumentProcessor;
    use starlark::values::{Heap, NoSerialize, StarlarkValue, Trace, Value, starlark_value};

    /// A host provider whose call is a Java `selfCall` (`TemplateVariableInfo(vars)`), with its
    /// own (Blaze-like) texts for the errors it checks itself.
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    pub struct SelfCallProvider;

    impl std::fmt::Display for SelfCallProvider {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "<provider>")
        }
    }

    starlark_simple_value!(SelfCallProvider);

    #[starlark_value(type = "Provider")]
    impl<'v> StarlarkValue<'v> for SelfCallProvider {
        // Java's `StarlarkCallable.getName()`, the name of the call's frame.
        fn name_for_call_stack(&self, _me: Value<'v>) -> String {
            "TemplateVariableInfo".to_owned()
        }

        fn invoke(
            &self,
            _me: Value<'v>,
            args: &Arguments<'v, '_>,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> starlark::Result<Value<'v>> {
            let pos = args.positions(eval.heap())?.count();
            if pos > 1 {
                return Err(anyhow::anyhow!(
                    "TemplateVariableInfo() accepts no more than 1 positional argument but got {pos}"
                )
                .into());
            }
            for (k, _) in args.names_map()? {
                if k.as_str() != "vars" {
                    return Err(anyhow::anyhow!(
                        "TemplateVariableInfo() got unexpected keyword argument: {}",
                        k.as_str()
                    )
                    .into());
                }
            }
            Ok(Value::new_none())
        }

        fn java_argument_processor(&self, _me: Value<'v>) -> Option<JavaArgumentProcessor<'v>> {
            Some(JavaArgumentProcessor::Builtin {
                name: "TemplateVariableInfo".to_owned(),
                receiver: Some("Provider".to_owned()),
                docs: DocFunction {
                    docs: None,
                    params: DocParams {
                        pos_or_named: vec![DocParam {
                            name: "vars".to_owned(),
                            docs: None,
                            typ: Ty::any(),
                            default_value: None,
                        }],
                        ..DocParams::default()
                    },
                    ret: DocReturn::default(),
                },
            })
        }
    }

    /// A `provider()` without `init` (`RawArgumentProcessor`): a positional argument fails at
    /// once.
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    pub struct RawProvider;

    impl std::fmt::Display for RawProvider {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "<provider P>")
        }
    }

    starlark_simple_value!(RawProvider);

    fn unexpected_positional() -> starlark::Error {
        anyhow::anyhow!("P: unexpected positional arguments").into()
    }

    #[starlark_value(type = "provider")]
    impl<'v> StarlarkValue<'v> for RawProvider {
        fn invoke(
            &self,
            _me: Value<'v>,
            args: &Arguments<'v, '_>,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> starlark::Result<Value<'v>> {
            if args.positions(eval.heap())?.next().is_some() {
                return Err(unexpected_positional());
            }
            Ok(Value::new_none())
        }

        fn java_argument_processor(&self, _me: Value<'v>) -> Option<JavaArgumentProcessor<'v>> {
            Some(JavaArgumentProcessor::RejectPositional(Box::new(|_| {
                unexpected_positional()
            })))
        }
    }

    /// A `provider()` with `init` (`ArgumentProcessorWithInit`): the call is `init`'s.
    #[derive(Trace, Debug, ProvidesStaticType, NoSerialize, Allocative)]
    pub struct InitProvider<'v> {
        init: Value<'v>,
    }

    impl std::fmt::Display for InitProvider<'_> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "<provider P>")
        }
    }

    #[starlark_value(type = "provider")]
    impl<'v> StarlarkValue<'v> for InitProvider<'v> {
        fn invoke(
            &self,
            _me: Value<'v>,
            args: &Arguments<'v, '_>,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> starlark::Result<Value<'v>> {
            let pos: Vec<Value<'v>> = args.positions(eval.heap())?.collect();
            let named: Vec<(String, Value<'v>)> = args
                .names_map()?
                .into_iter()
                .map(|(k, v)| (k.as_str().to_owned(), v))
                .collect();
            let named: Vec<(&str, Value<'v>)> =
                named.iter().map(|(k, v)| (k.as_str(), *v)).collect();
            eval.eval_function(self.init, &pos, &named)
        }

        fn java_argument_processor(&self, _me: Value<'v>) -> Option<JavaArgumentProcessor<'v>> {
            Some(JavaArgumentProcessor::Delegate(self.init))
        }
    }

    /// A provider like `DefaultInfo`: named-only parameters (`files`), its own arity text.
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    pub struct NamedOnlyProvider;

    impl std::fmt::Display for NamedOnlyProvider {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "<provider>")
        }
    }

    starlark_simple_value!(NamedOnlyProvider);

    #[starlark_value(type = "Provider")]
    impl<'v> StarlarkValue<'v> for NamedOnlyProvider {
        // Java's `StarlarkCallable.getName()`, the name of the call's frame.
        fn name_for_call_stack(&self, _me: Value<'v>) -> String {
            "DefaultInfo".to_owned()
        }

        fn invoke(
            &self,
            _me: Value<'v>,
            args: &Arguments<'v, '_>,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> starlark::Result<Value<'v>> {
            let pos = args.positions(eval.heap())?.count();
            if pos > 0 {
                return Err(anyhow::anyhow!(
                    "DefaultInfo() accepts no more than 0 positional arguments but got {pos}"
                )
                .into());
            }
            Ok(Value::new_none())
        }

        fn java_argument_processor(&self, _me: Value<'v>) -> Option<JavaArgumentProcessor<'v>> {
            Some(JavaArgumentProcessor::Builtin {
                name: "DefaultInfo".to_owned(),
                receiver: Some("Provider".to_owned()),
                docs: DocFunction {
                    docs: None,
                    params: DocParams {
                        named_only: vec![DocParam {
                            name: "files".to_owned(),
                            docs: None,
                            typ: Ty::any(),
                            default_value: Some("None".to_owned()),
                        }],
                        ..DocParams::default()
                    },
                    ret: DocReturn::default(),
                },
            })
        }
    }

    #[starlark_module]
    pub fn globals(builder: &mut GlobalsBuilder) {
        const DefaultInfo: NamedOnlyProvider = NamedOnlyProvider;
        const TemplateVariableInfo: SelfCallProvider = SelfCallProvider;
        const RawP: RawProvider = RawProvider;
        fn with_init<'v>(init: Value<'v>, heap: Heap<'v>) -> anyhow::Result<Value<'v>> {
            Ok(heap.alloc_complex_no_freeze(InitProvider { init }))
        }
    }
}

/// Patch 0096: a host callable that Java processes with its own `ArgumentProcessor` (review
/// re-check 55, R1-1): a `selfCall` provider adds its arguments as a builtin does and gives
/// Java's texts; `provider()` without `init` fails at its first positional argument; with
/// `init`, the arguments go to `init`. Expected: the oracle (Bazel 9.3.2, re-check 55's cases
/// n06, x02, x08, x10, `~/.cache/blaze/work/review-rechecks-55/out/bazel-{n,x2}.txt`): what is
/// printed and the error's text.
#[test]
fn patch_0096_host_argument_processors() {
    struct Collect(std::cell::RefCell<Vec<String>>);
    impl starlark::PrintHandler for Collect {
        fn println(&self, text: &str) -> starlark::Result<()> {
            self.0.borrow_mut().push(text.to_owned());
            Ok(())
        }
    }
    let run = |src: &'static str| {
        std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn(move || {
                let (mut builder, _, _) = dialect::bazel_universe_builder();
                processors::globals(&mut builder);
                let globals = builder.build();
                let src = format!("def pr(x):\n    print(\"pr\", x)\n    return x\n{src}");
                let ast = AstModule::parse("t.bzl", src, &dialect::bzl_dialect()).unwrap();
                let printed = Collect(Default::default());
                let r = Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    e.set_print_handler(&printed);
                    e.eval_module(ast, &globals)
                        .map(|_| ())
                        .map_err(|e| bare_message(&e))
                });
                (r, printed.0.into_inner())
            })
            .unwrap()
            .join()
            .unwrap()
    };
    let strs = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // n06: the type of `vars` fails when it is added, before `bogus` is evaluated.
    assert_eq!(
        run("TemplateVariableInfo(pr(1), bogus = pr(2))\n"),
        (
            Err("in call to TemplateVariableInfo(), parameter 'vars' got value of type 'int', want 'dict'".to_owned()),
            strs(&["pr 1"])
        )
    );
    // x02: Java's text for the unexpected keyword (the call's own text replaced).
    assert_eq!(
        run("TemplateVariableInfo({}, bogus = 1)\n"),
        (
            Err("TemplateVariableInfo() got unexpected keyword argument 'bogus'".to_owned()),
            vec![]
        )
    );
    // x08: `provider()` without `init` fails at its positional argument.
    assert_eq!(
        run("RawP(pr(1), a = pr(2))\n"),
        (
            Err("P: unexpected positional arguments".to_owned()),
            strs(&["pr 1"])
        )
    );
    // x10: with `init`, `init`'s processor: `a` bound twice fails before `b` is evaluated.
    assert_eq!(
        run(
            "def _init(a):\n    return {\"a\": a}\nP = with_init(_init)\nP(pr(1), a = pr(2), b = pr(3))\n"
        ),
        (
            Err("_init() got multiple values for parameter 'a'".to_owned()),
            strs(&["pr 1", "pr 2"])
        )
    );
}

mod attr_like {
    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::environment::{GlobalsBuilder, Methods, MethodsBuilder, MethodsStatic};
    use starlark::starlark_module;
    use starlark::starlark_simple_value;
    use starlark::values::{NoSerialize, StarlarkValue, Value, starlark_value};

    /// A module like Bazel's `attr`: `label` reads `materializer = None` as "not given",
    /// `label_list` checks the value in its body with its own text (as Blaze's attr module).
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    pub struct Attr;

    impl std::fmt::Display for Attr {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "<attr>")
        }
    }

    starlark_simple_value!(Attr);

    #[starlark_value(type = "attr")]
    impl<'v> StarlarkValue<'v> for Attr {
        fn get_methods() -> Option<&'static Methods> {
            static RES: MethodsStatic = MethodsStatic::new("attr", methods);
            Some(RES.methods())
        }
    }

    #[starlark_module]
    fn methods(builder: &mut MethodsBuilder) {
        fn label<'v>(
            this: &Attr,
            #[starlark(require = named, default = starlark::values::none::NoneOr::None)]
            materializer: starlark::values::none::NoneOr<Value<'v>>,
        ) -> anyhow::Result<String> {
            let _ = (this, materializer);
            Ok("<attr.label>".to_owned())
        }

        fn label_list<'v>(
            this: &Attr,
            #[starlark(require = named)] materializer: Option<Value<'v>>,
        ) -> anyhow::Result<String> {
            let _ = this;
            if let Some(m) = materializer {
                if m.get_type() != "function" {
                    anyhow::bail!(
                        "Expected a function in 'materializer' parameter, got '{}'",
                        m.get_type()
                    );
                }
            }
            Ok("<attr.label_list>".to_owned())
        }
    }

    #[starlark_module]
    pub fn globals(builder: &mut GlobalsBuilder) {
        const attr: Attr = Attr;
    }
}

/// Patch 0096 (review re-check 55, R1-2): with `--experimental_dormant_deps`, an explicit
/// `materializer = None` is rejected as Java's `checkParamValue` rejects it (allowed types:
/// function only), and the attr module's own check of `label_list(materializer = 1)` gives
/// Java's text, at Java's location. Expected: the oracle (cases x01, x11, f09,
/// `~/.cache/blaze/work/review-rechecks-55/out/bazel-{x2,f-on}.txt`).
#[test]
fn patch_0096_materializer_argument_types() {
    starlark::values::register_java_semantics_flag(flag_params::defaults);
    let traceback = |src: &'static str| {
        std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn(move || {
                flag_params::ON.with(|on| on.borrow_mut().push("experimental_dormant_deps"));
                let (mut builder, _, _) = dialect::bazel_universe_builder();
                attr_like::globals(&mut builder);
                let globals = builder.build();
                let ast =
                    AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
                Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    match e.eval_module(ast, &globals) {
                        Ok(_) => "ok".to_owned(),
                        Err(err) => {
                            blaze_starlark::error::EvalError::from_starlark(&err).to_string()
                        }
                    }
                })
            })
            .unwrap()
            .join()
            .unwrap()
    };
    let none = "Error in label: in call to label(), parameter 'materializer' got value of type 'NoneType', want 'function'";
    let int = "Error in label_list: in call to label_list(), parameter 'materializer' got value of type 'int', want 'function'";
    for (src, at, error) in [
        // x01: at the assignment's `=` (column 3).
        (
            "a = attr.label(materializer = None)\n",
            "line 1, column 3",
            none,
        ),
        (
            "a = attr.label(**{\"materializer\": None})\n",
            "line 1, column 3",
            none,
        ),
        // x11: the call's `(`.
        (
            "attr.label_list(materializer = 1)\n",
            "line 1, column 16",
            int,
        ),
        // f09: through `**`, at the `(` of the call that ran last in the arguments.
        (
            "def pr(x):\n    return x\nattr.label_list(**pr({\"materializer\": 1}))\n",
            "line 3, column 21",
            int,
        ),
    ] {
        let t = traceback(src);
        assert_eq!(
            traceback_frames(&t),
            [
                format!("File \"t.bzl\", {at}, in <toplevel>"),
                error.to_owned()
            ],
            "{src}\n{t}"
        );
    }
    // A function is accepted.
    assert_eq!(
        traceback("def m(ctx):\n    return []\na = attr.label(materializer = m)\n"),
        "ok"
    );
}

/// Patch 0096 (review re-check 56, R1-1d): a declared provider's surplus positional argument is
/// Java's call-time error (`BuiltinFunction.java:419`, at the call's `(`), and an argument error
/// of a positional parameter supplied by `*args` stands at that argument. Expected: the oracle,
/// `~/.cache/blaze/work/debugger-fix/r56/oracle.txt` (cases c1, c3, c5; y02 and y12 of the
/// re-check).
#[test]
fn patch_0096_declared_provider_positionals() {
    let traceback = |src: &'static str| {
        std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn(move || {
                let (mut builder, _, _) = dialect::bazel_universe_builder();
                processors::globals(&mut builder);
                let globals = builder.build();
                let src = format!("def pr(x):\n    return x\n{src}");
                let ast = AstModule::parse("t.bzl", src, &dialect::bzl_dialect()).unwrap();
                Module::with_temp_heap(|module| {
                    let mut e = Evaluator::new(&module);
                    let err = e.eval_module(ast, &globals).unwrap_err();
                    blaze_starlark::error::EvalError::from_starlark(&err).to_string()
                })
            })
            .unwrap()
            .join()
            .unwrap()
    };
    for (src, at, error) in [
        // c1 (y02): no positional parameter.
        (
            "DefaultInfo(pr(1))\n",
            "line 3, column 12",
            "Error in DefaultInfo: DefaultInfo() got unexpected positional argument",
        ),
        // c5: one positional parameter, two given through `*`.
        (
            "TemplateVariableInfo(*pr([{}, 2]))\n",
            "line 3, column 21",
            "Error in TemplateVariableInfo: TemplateVariableInfo() accepts no more than 1 positional argument but got 2",
        ),
        // c3 (y12): the type of `vars`, its value from `*args`: at that argument's call.
        (
            "TemplateVariableInfo(*pr([1, 2]), **pr({\"q\": 1}))\n",
            "line 3, column 25",
            "Error in TemplateVariableInfo: in call to TemplateVariableInfo(), parameter 'vars' got value of type 'int', want 'dict'",
        ),
    ] {
        let t = traceback(src);
        assert_eq!(
            traceback_frames(&t),
            [
                format!("File \"t.bzl\", {at}, in <toplevel>"),
                error.to_owned()
            ],
            "{src}\n{t}"
        );
    }
}

/// BLAZE PATCH 0097: a weak reference to a frozen heap gives it back while it is held, and not
/// after its last `FrozenHeapRef` is dropped; the static heap is always alive.
#[test]
fn patch_0097_weak_frozen_heap_ref() {
    use starlark::values::FrozenHeap;
    use starlark::values::FrozenHeapRef;

    let heap = FrozenHeap::new();
    heap.alloc_str("held");
    let r = heap.into_ref();
    let w = r.downgrade();
    assert!(w.is_alive());
    let up = w.upgrade();
    assert_eq!(up, Some(r.clone()));
    drop(up);
    drop(r);
    assert!(w.upgrade().is_none());
    assert!(!w.is_alive());

    let stat = FrozenHeapRef::default();
    assert!(stat.downgrade().is_alive());
    assert_eq!(stat.downgrade().upgrade(), Some(FrozenHeapRef::default()));
}

// BLAZE PATCH 0008 (amendment): the probe's values; expected lines from the oracle
// (~/.cache/blaze/work/server-5/staged/java-double/CASES.txt, bazel-9.3.2, JDK 25.0.2).
#[test]
fn patch_0008_java_double_to_string() {
    const VALUES: &str = "(5e-324, 1e-323, 2e-323, 1e23, 1e-5, 1.0, 1e17, 1e16, 0.1, 1e100, 1.7976931348623157e308, 123456789.125, 9.999999999999999e22)";
    const ORACLE: &str = r#"["4.9e-324", "9.9e-324", "2e-323", "1e+23", "1e-05", "1.0", "1e+17", "10000000000000000.0", "0.1", "1e+100", "1.7976931348623157e+308", "123456789.125", "1e+23"]"#;
    for form in ["str(x)", "repr(x)", "'%g' % x"] {
        let src: &'static str =
            Box::leak(format!("r = [{form} for x in {VALUES}]").into_boxed_str());
        assert_eq!(eval(src), Ok(ORACLE.to_owned()), "{form}");
    }
    // `%e` `%E` `%f` round Double.toString's decimal half-up (oracle, "percent-e, oracle only");
    // Starlark has no precision.
    assert_eq!(
        eval("r = ('%e' % 5e-324, '%E' % 1e-323, '%e' % 2e-323, '%f' % 5e-324)"),
        Ok(r#"("4.900000e-324", "9.900000E-324", "2.000000e-323", "0.000000")"#.to_owned())
    );
    assert_eq!(
        eval("r = '%.3e' % 5e-324"),
        Err("unsupported format character \".\" at index 1 in \"%.3e\"".to_owned())
    );
    use starlark::values::float::double_to_decimal;
    use starlark::values::float::format_17g;
    assert_eq!(double_to_decimal(5e-324), ("49".to_owned(), -324));
    assert_eq!(double_to_decimal(1e-323), ("99".to_owned(), -324));
    assert_eq!(double_to_decimal(2e-323), ("20".to_owned(), -323));
    assert_eq!(double_to_decimal(1e23), ("10".to_owned(), 23));
    assert_eq!(
        double_to_decimal(123456789.125),
        ("123456789125".to_owned(), 8)
    );
    // Expected values: `String.format(Locale.US, "%.17g", v)` on OpenJDK 25 (the server
    // thread's cases).
    #[allow(clippy::excessive_precision)]
    let cases: &[(f64, &str)] = &[
        (0.0, "0.0000000000000000"),
        (-0.0, "-0.0000000000000000"),
        (1.0, "1.0000000000000000"),
        (0.1, "0.10000000000000000"),
        (1e-4, "0.00010000000000000000"),
        (1e-5, "1.0000000000000000e-05"),
        (1.2e34, "1.2000000000000000e+34"),
        (1e15, "1000000000000000.0"),
        (1e16, "10000000000000000"),
        (12345678901234567.0, "12345678901234568"),
        (1e17, "1.0000000000000000e+17"),
        (123.0, "123.00000000000000"),
        (123456789.125, "123456789.12500000"),
        (1e100, "1.0000000000000000e+100"),
        (5e-324, "4.9000000000000000e-324"),
        (f64::MAX, "1.7976931348623157e+308"),
    ];
    for (v, expected) in cases {
        assert_eq!(&format_17g(*v), expected, "{v:e}");
    }
}

/// Patch 0098: static types of the tests (Java `Types.CallableType` as the dynamic checks use
/// it): each parameter and the return value declare `int`, `str` or `Any`; a value's type is
/// its Starlark type name (`str` for a string, as Java's `TypeChecker.type` prints it).
mod java_types {
    use std::sync::Arc;

    use starlark::eval::JavaFunctionType;
    use starlark::eval::JavaFunctionTypes;
    use starlark::values::Value;

    pub struct Callable {
        pub params: Vec<&'static str>,
        pub ret: &'static str,
    }

    fn type_name(v: Value) -> String {
        match v.get_type() {
            "string" => "str".to_owned(),
            t => t.to_owned(),
        }
    }

    fn check(want: &str, v: Value) -> Option<(String, String)> {
        let got = type_name(v);
        if want == "Any" || got == want {
            None
        } else {
            Some((got, want.to_owned()))
        }
    }

    impl JavaFunctionType for Callable {
        fn parameter_count(&self) -> usize {
            self.params.len()
        }

        fn check_parameter<'v>(&self, index: usize, value: Value<'v>) -> Option<(String, String)> {
            check(self.params[index], value)
        }

        fn check_return<'v>(&self, value: Value<'v>) -> Option<(String, String)> {
            check(self.ret, value)
        }
    }

    /// The type of each function by the offset of its name.
    pub struct Types(pub Vec<(u32, Arc<dyn JavaFunctionType>)>);

    impl JavaFunctionTypes for Types {
        fn function_type(&self, declaration_offset: u32) -> Option<Arc<dyn JavaFunctionType>> {
            self.0
                .iter()
                .find(|(o, _)| *o == declaration_offset)
                .map(|(_, t)| Arc::clone(t))
        }
    }
}

/// Runs `src` as `t.bzl` with annotations parsed (Bazel's `allowTypeSyntax`), the function named
/// in each row of `types` given its type, and `--experimental_starlark_type_checking` set when
/// `flag`; Java's traceback text, or "ok".
fn patch_0098_run(
    src: &'static str,
    types: Vec<(&'static str, Vec<&'static str>, &'static str)>,
    flag: bool,
) -> String {
    starlark::values::register_java_semantics_flag(flag_params::defaults);
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            if flag {
                flag_params::ON
                    .with(|on| on.borrow_mut().push("experimental_starlark_type_checking"));
            }
            let types = java_types::Types(
                types
                    .into_iter()
                    .map(|(def, params, ret)| {
                        // The name, after `def `.
                        let at = src.find(def).expect("the function's `def`") + "def ".len();
                        let t: std::sync::Arc<dyn starlark::eval::JavaFunctionType> =
                            std::sync::Arc::new(java_types::Callable { params, ret });
                        (at as u32, t)
                    })
                    .collect(),
            );
            let (builder, _, _) = dialect::bazel_universe_builder();
            let globals = builder.build();
            let dialect = starlark::syntax::Dialect {
                enable_types: starlark::syntax::DialectTypes::ParseOnly,
                ..dialect::bzl_dialect()
            };
            let ast = AstModule::parse("t.bzl", src.to_owned(), &dialect).unwrap();
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.set_java_function_types(Some(&types));
                match e.eval_module(ast, &globals) {
                    Ok(_) => "ok".to_owned(),
                    Err(err) => blaze_starlark::error::EvalError::from_starlark(&err).to_string(),
                }
            })
        })
        .unwrap()
        .join()
        .unwrap()
}

/// Patch 0098: Java's dynamic type checks under `--experimental_starlark_type_checking`
/// (Eval.java:186-197 default values; StarlarkFunction.java:540-586 arguments and the return
/// value). Expected: the oracle (Bazel 9.3.2, `~/.cache/blaze/work/sweep-2/types-oracle-2.txt`,
/// cases //a, //c, //d: the frames and the message's form; //d's list type is replaced here by
/// `int`, the test's types being plain names).
#[test]
fn patch_0098_dynamic_type_checks() {
    // //a: the return value, in the callee's frame at its declaration (no call ran in it).
    let t = patch_0098_run(
        "def f(x: int) -> str:\n    return x\nv = f(1)\n",
        vec![("def f", vec!["int"], "str")],
        true,
    );
    assert_eq!(
        traceback_frames(&t),
        [
            "File \"t.bzl\", line 3, column 6, in <toplevel>",
            "File \"t.bzl\", line 1, column 5, in f",
            "Error: f(): returns value of type 'int', declares 'str'",
        ],
        "{t}"
    );
    // //c: a default value, when the `def` runs, where the top level stands (no call yet).
    let t = patch_0098_run(
        "def h(x: str = 1):\n    pass\n",
        vec![("def h", vec!["str"], "Any")],
        true,
    );
    assert_eq!(
        traceback_frames(&t),
        [
            "File \"t.bzl\", line 1, column 1, in <toplevel>",
            "Error: h(): parameter 'x' has default value of type 'int', declares 'str'",
        ],
        "{t}"
    );
    // //d: an argument, in the callee's frame at its declaration.
    let t = patch_0098_run(
        "def f(a: int):\n    pass\n\nf(\"s\")\n",
        vec![("def f", vec!["int"], "Any")],
        true,
    );
    assert_eq!(
        traceback_frames(&t),
        [
            "File \"t.bzl\", line 4, column 2, in <toplevel>",
            "File \"t.bzl\", line 1, column 5, in f",
            "Error: in call to f(), parameter 'a' got value of type 'str', want 'int'",
        ],
        "{t}"
    );
    // Values of the declared types pass.
    assert_eq!(
        patch_0098_run(
            "def f(a: int, b: str = \"x\") -> str:\n    return b\nv = f(1, b = \"y\")\n",
            vec![("def f", vec!["int", "str"], "str")],
            true,
        ),
        "ok"
    );
}

/// Patch 0098: without the flag no check runs (Java: `functionType` is null unless the thread's
/// semantics enable `EXPERIMENTAL_STARLARK_TYPE_CHECKING`, StarlarkFunction.java:540-544,
/// Eval.java:175).
#[test]
fn patch_0098_no_checks_without_the_flag() {
    assert_eq!(
        patch_0098_run(
            "def f(x: int, y: str = 1) -> str:\n    return x\nv = f(\"a\")\n",
            vec![("def f", vec!["int", "str"], "str")],
            false,
        ),
        "ok"
    );
}

/// Patch 0099: repr of a range. Expected: the oracle's `print` of the same nine forms
/// (~/.cache/blaze/work/debugger-fix/range-repr/run.sh, bazel-9.3.2).
#[test]
fn patch_0099_range_repr() {
    assert_eq!(
        eval(
            "r = (repr(range(3)), str(range(3)), repr(range(1, 5)), repr(range(1, 5, 2)), repr(range(0)), repr(range(5, 0, -1)), \"%s\" % range(2), \"%r\" % range(2), str([range(2)]))"
        ),
        Ok(r#"("range(0, 3)", "range(0, 3)", "range(1, 5)", "range(1, 5, 2)", "range(0, 0)", "range(5, 0, -1)", "range(0, 2)", "range(0, 2)", "[range(0, 2)]")"#.to_owned())
    );
}

/// Patch 0098, amendment: a def's static type as `TypeChecker.type` reads it
/// (TypeChecker.java:150 -> StarlarkFunction.java:96): the type the evaluator stored for a `def`,
/// none for a `lambda` given none (Java: `ANY`), nothing for a builtin or another value.
#[test]
fn patch_0098_def_java_function_type() {
    let src = "def f(x):\n    return x\ng = lambda: 1\nb = len\nn = 1\n";
    let at = src.find("def f").unwrap() + "def ".len();
    let types = java_types::Types(vec![(
        at as u32,
        std::sync::Arc::new(java_types::Callable {
            params: vec!["int"],
            ret: "str",
        }) as std::sync::Arc<dyn starlark::eval::JavaFunctionType>,
    )]);
    let (builder, _, _) = dialect::bazel_universe_builder();
    let globals = builder.build();
    let ast = AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
    Module::with_temp_heap(|module| {
        let mut e = Evaluator::new(&module);
        e.set_java_function_types(Some(&types));
        e.eval_module(ast, &globals).unwrap();
        drop(e);
        let f = starlark::eval::DefModule::def_java_function_type(module.get("f").unwrap())
            .expect("a def")
            .expect("its type");
        let callable = (&*f as &dyn std::any::Any)
            .downcast_ref::<java_types::Callable>()
            .expect("the embedder's type");
        assert_eq!(
            (callable.params.clone(), callable.ret),
            (vec!["int"], "str")
        );
        assert!(matches!(
            starlark::eval::DefModule::def_java_function_type(module.get("g").unwrap()),
            Some(None)
        ));
        for name in ["b", "n"] {
            assert!(
                starlark::eval::DefModule::def_java_function_type(module.get(name).unwrap())
                    .is_none(),
                "{name}"
            );
        }
    });
}

/// Patch 0100: the descriptor key of a builtin function value (Java's `BuiltinFunction` holds
/// the `MethodDescriptor` of the receiver's class and the method's name, BuiltinFunction.java:59).
#[test]
fn patch_0100_java_builtin_key() {
    use starlark::values::function::java_builtin_key;
    let src = "b = len\nm = [].append\ns = 'x'.upper\ndef f():\n    pass\nn = 1\n";
    let (builder, _, _) = dialect::bazel_universe_builder();
    let globals = builder.build();
    let ast = AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
    let expected = [
        ("b", Some((None, "len".to_owned()))),
        ("m", Some((Some("list".to_owned()), "append".to_owned()))),
        ("s", Some((Some("string".to_owned()), "upper".to_owned()))),
        ("f", None),
        ("n", None),
    ];
    let frozen = Module::with_temp_heap(|module| {
        let mut e = Evaluator::new(&module);
        e.eval_module(ast, &globals).unwrap();
        drop(e);
        for (name, key) in &expected {
            assert_eq!(&java_builtin_key(module.get(name).unwrap()), key, "{name}");
        }
        module.freeze()
    })
    .unwrap();
    for (name, key) in &expected {
        assert_eq!(
            &java_builtin_key(frozen.get(name).unwrap().value()),
            key,
            "frozen {name}"
        );
    }
}

mod java_receiver_fns {
    use starlark::environment::GlobalsBuilder;
    use starlark::starlark_module;
    use starlark::values::none::NoneType;

    #[starlark_module]
    pub fn top(builder: &mut GlobalsBuilder) {
        fn top_fn() -> anyhow::Result<NoneType> {
            Ok(NoneType)
        }
    }

    #[starlark_module]
    pub fn glob(builder: &mut GlobalsBuilder) {
        fn glob_fn() -> anyhow::Result<NoneType> {
            Ok(NoneType)
        }
    }

    #[starlark_module]
    pub fn encode(builder: &mut GlobalsBuilder) {
        fn encode_fn() -> anyhow::Result<NoneType> {
            Ok(NoneType)
        }
    }

    #[starlark_module]
    pub fn after(builder: &mut GlobalsBuilder) {
        fn after_fn() -> anyhow::Result<NoneType> {
            Ok(NoneType)
        }
    }
}

/// Patch 0101: a builtin function keeps its Java receiver class however it is reached (Java's
/// BUILD `glob` and `native.glob` are one `BuiltinFunction` of `StarlarkNativeModule`,
/// StarlarkNativeModule.java:88, StarlarkGlobalsImpl.java:77, BazelStarlarkEnvironment.java:281);
/// a namespace's functions are its methods; a function outside both is a global.
#[test]
fn patch_0101_java_receiver() {
    use starlark::values::function::java_builtin_key;
    let (mut builder, _, _) = dialect::bazel_universe_builder();
    starlark::environment::LibraryExtension::StructType.add(&mut builder);
    java_receiver_fns::top(&mut builder);
    builder.java_receiver("native", |b| {
        java_receiver_fns::glob(b);
        b.namespace("inner", java_receiver_fns::encode);
    });
    builder.namespace("proto", java_receiver_fns::encode);
    java_receiver_fns::after(&mut builder);
    let globals = builder.build();
    let src = "a = top_fn\nb = glob_fn\nc = struct(g = glob_fn).g\nd = proto.encode_fn\n\
               e = inner.encode_fn\nf = after_fn\n";
    let ast = AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
    let key = |r: Option<&str>, n: &str| Some((r.map(str::to_owned), n.to_owned()));
    let expected = [
        ("a", key(None, "top_fn")),
        ("b", key(Some("native"), "glob_fn")),
        ("c", key(Some("native"), "glob_fn")),
        ("d", key(Some("proto"), "encode_fn")),
        ("e", key(Some("inner"), "encode_fn")),
        ("f", key(None, "after_fn")),
    ];
    let frozen = Module::with_temp_heap(|module| {
        let mut e = Evaluator::new(&module);
        e.eval_module(ast, &globals).unwrap();
        drop(e);
        for (name, k) in &expected {
            assert_eq!(&java_builtin_key(module.get(name).unwrap()), k, "{name}");
        }
        module.freeze()
    })
    .unwrap();
    for (name, k) in &expected {
        assert_eq!(
            &java_builtin_key(frozen.get(name).unwrap().value()),
            k,
            "frozen {name}"
        );
    }
}

/// Patch 0104: the repr and str of a builtin function with a Java receiver class (patch 0101) are
/// Java's method form `<built-in method NAME of TYPE value>`, the receiver object being a
/// `StarlarkValue` (BuiltinFunction.java:191-202; `native.glob` prints
/// `<built-in method glob of native value>`, PackageFunctionTest.testPreludeCanAccessBzlDialectFeatures);
/// a global function keeps `<built-in function NAME>`, also after freezing.
#[test]
fn patch_0104_native_method_repr() {
    let (mut builder, _, _) = dialect::bazel_universe_builder();
    starlark::environment::LibraryExtension::StructType.add(&mut builder);
    java_receiver_fns::top(&mut builder);
    builder.java_receiver("native", |b| {
        java_receiver_fns::glob(b);
    });
    builder.namespace("proto", java_receiver_fns::encode);
    let globals = builder.build();
    let src = "a = top_fn\nb = glob_fn\nc = struct(g = glob_fn).g\nd = proto.encode_fn\n\
               s = str(glob_fn)\nl = repr(len)\n";
    let ast = AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
    let expected = [
        ("a", "<built-in function top_fn>"),
        ("b", "<built-in method glob_fn of native value>"),
        ("c", "<built-in method glob_fn of native value>"),
        ("d", "<built-in method encode_fn of proto value>"),
    ];
    let frozen = Module::with_temp_heap(|module| {
        let mut e = Evaluator::new(&module);
        e.eval_module(ast, &globals).unwrap();
        drop(e);
        for (name, want) in &expected {
            assert_eq!(module.get(name).unwrap().to_repr(), *want, "{name}");
        }
        assert_eq!(
            module.get("s").unwrap().unpack_str(),
            Some("<built-in method glob_fn of native value>")
        );
        assert_eq!(
            module.get("l").unwrap().unpack_str(),
            Some("<built-in function len>")
        );
        module.freeze()
    })
    .unwrap();
    for (name, want) in &expected {
        assert_eq!(
            frozen.get(name).unwrap().value().to_repr(),
            *want,
            "frozen {name}"
        );
    }
}

/// Patch 0103: Java's parser folds `string literal + string literal` into one string literal
/// (Parser.java:1045 optimizeBinOpExpression), from x's start to y's end, left to right; a
/// parenthesized literal is the literal itself. Any other operand or operator stays an operation.
#[test]
fn patch_0103_string_literal_plus_string_literal_is_one_literal() {
    use starlark::syntax::ast::{AstLiteral, ExprP, StmtP};
    let src = "a = \"x\" + \"y\"\nb = \"x\" + \"y\" + 'z'\nc = \"x\" + (\"y\" + \"z\")\n\
               d = a + \"z\"\ne = \"x\" * 2\nf = \"x\" + 1\ng = (\"x\") + \"y\"\n";
    let ast = AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
    let StmtP::Statements(stmts) = &ast.statement().node else {
        panic!("statements");
    };
    let rhs: Vec<String> = stmts
        .iter()
        .map(|s| {
            let StmtP::Assign(assign) = &s.node else {
                panic!("assignment")
            };
            let text = ast.file_span(assign.rhs.span).source_span().to_owned();
            match &assign.rhs.node {
                ExprP::Literal(AstLiteral::String(s)) => {
                    assert_eq!(s.span, assign.rhs.span);
                    format!("literal {:?} at {text}", s.node)
                }
                ExprP::Op(..) => format!("op at {text}"),
                _ => format!("other at {text}"),
            }
        })
        .collect();
    assert_eq!(
        rhs,
        [
            "literal \"xy\" at \"x\" + \"y\"",
            "literal \"xyz\" at \"x\" + \"y\" + 'z'",
            // A parenthesized operand keeps the inner expression's offsets (Java: the paren
            // expression is not materialized, Parser.java:731), so the span ends at `"z"`.
            "literal \"xyz\" at \"x\" + (\"y\" + \"z\"",
            "op at a + \"z\"",
            "op at \"x\" * 2",
            "op at \"x\" + 1",
            "literal \"xy\" at \"x\") + \"y\"",
        ]
    );
    assert_eq!(
        eval("r = [\"a\" + \"b\", \"a\" + \"b\" + \"c\", (\"a\") + \"b\"]\n"),
        Ok("[\"ab\", \"abc\", \"ab\"]".to_owned())
    );
}

#[test]
fn patch_0102_is_def() {
    use starlark::values::function::is_def;
    let src = "def f():\n    pass\nl = lambda: 1\nb = len\nm = [].append\nn = 1\n";
    let (builder, _, _) = dialect::bazel_universe_builder();
    let globals = builder.build();
    let ast = AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
    let expected = [
        ("f", true),
        ("l", true),
        ("b", false),
        ("m", false),
        ("n", false),
    ];
    let frozen = Module::with_temp_heap(|module| {
        let mut e = Evaluator::new(&module);
        e.eval_module(ast, &globals).unwrap();
        drop(e);
        for (name, def) in expected {
            assert_eq!(is_def(module.get(name).unwrap()), def, "{name}");
        }
        module.freeze()
    })
    .unwrap();
    for (name, def) in expected {
        assert_eq!(
            is_def(frozen.get(name).unwrap().value()),
            def,
            "frozen {name}"
        );
    }
}

mod java_named_args_value {
    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::eval::{Arguments, Evaluator};
    use starlark::starlark_simple_value;
    use starlark::values::{NoSerialize, StarlarkValue, Value, starlark_value};

    /// A callable that answers with what `Arguments::java_named_args` gives it: `name=repr` for
    /// each argument, then `error: <text>` for an error (where a consumer stops).
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    pub struct NamedArgs;

    impl std::fmt::Display for NamedArgs {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "<named_args>")
        }
    }

    starlark_simple_value!(NamedArgs);

    #[starlark_value(type = "named_args")]
    impl<'v> StarlarkValue<'v> for NamedArgs {
        fn invoke(
            &self,
            _me: Value<'v>,
            args: &Arguments<'v, '_>,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> starlark::Result<Value<'v>> {
            let mut out = Vec::new();
            for item in args.java_named_args() {
                match item {
                    Ok((k, v)) => out.push(format!("{}={}", k.as_str(), v.to_repr())),
                    Err(e) => {
                        out.push(format!("error: {}", super::bare_message(&e)));
                        break;
                    }
                }
            }
            Ok(eval.heap().alloc(out))
        }
    }
}

/// Patch 0105: `Arguments::java_named_args` gives the named arguments as Java's `Eval.evalCall`
/// feeds them to the callee's processor (Eval.java:724-757): the explicit names, then the
/// `**kwargs` entries in order, a repeated name kept; a `**` value that is not a dict fails after
/// the explicit names, a key that is not a string at its entry.
#[test]
fn patch_0105_java_named_args() {
    let (mut builder, _, _) = dialect::bazel_universe_builder();
    builder.set("f", java_named_args_value::NamedArgs);
    let globals = builder.build();
    let cases = [
        ("f()", "[]"),
        (
            "f(a = 1, b = 2, **{'b': 3, 'c': 4})",
            r#"["a=1", "b=2", "b=3", "c=4"]"#,
        ),
        ("f(**{'x': 'y'})", r#"["x=\"y\""]"#),
        (
            "f(a = 1, **{'b': 2, 1: 3, 'c': 4})",
            r#"["a=1", "b=2", "error: keywords must be strings, not int"]"#,
        ),
        (
            "f(a = 1, **[1])",
            r#"["a=1", "error: argument after ** must be a dict, not list"]"#,
        ),
    ];
    for (call, want) in cases {
        let src = format!("r = repr({call})\n");
        let ast = AstModule::parse("t.bzl", src, &dialect::bzl_dialect()).unwrap();
        let got = Module::with_temp_heap(|module| {
            let mut e = Evaluator::new(&module);
            e.eval_module(ast, &globals).unwrap();
            drop(e);
            module.get("r").unwrap().unpack_str().unwrap().to_owned()
        });
        assert_eq!(got, want, "{call}");
    }
}

/// Patch 0106: `DefModule::def_parameters` names the `*` and `**` parameters by their source
/// identifiers, after the keyword-only ones, as Java's `getParameterNames` (Resolver.java:1106-1117
/// binds them by their own names), so `StarlarkFunction.toString` (StarlarkFunction.java:238)
/// prints `h(x, y, k, a, kw)`. A bare `*` binds no name (Resolver.java:1108: only a `*` with an
/// identifier is bound), so `g(a, *, b)` prints `g(a, b)`.
#[test]
fn patch_0106_def_parameters_star_names() {
    use starlark::eval::{DefModule, DefParameterRole};
    let src = "def h(x, y, *a, k = 1, **kw):\n    pass\n\
               def g(a, *, b):\n    pass\n\
               def f(*args, **kwargs):\n    pass\n\
               l = lambda *xs: 0\n";
    let (builder, _, _) = dialect::bazel_universe_builder();
    let globals = builder.build();
    let ast = AstModule::parse("t.bzl", src.to_owned(), &dialect::bzl_dialect()).unwrap();
    use DefParameterRole::*;
    let expected: [(&str, Vec<(&str, DefParameterRole)>); 4] = [
        (
            "h",
            vec![
                ("x", Ordinary),
                ("y", Ordinary),
                ("k", KeywordOnly),
                ("a", Varargs),
                ("kw", Kwargs),
            ],
        ),
        ("g", vec![("a", Ordinary), ("b", KeywordOnly)]),
        ("f", vec![("args", Varargs), ("kwargs", Kwargs)]),
        ("l", vec![("xs", Varargs)]),
    ];
    let names = |v: starlark::values::Value| {
        DefModule::def_parameters(v)
            .unwrap()
            .into_iter()
            .map(|p| (p.name, p.role))
            .collect::<Vec<_>>()
    };
    let want = |w: &Vec<(&str, DefParameterRole)>| {
        w.iter()
            .map(|(n, r)| (n.to_string(), *r))
            .collect::<Vec<_>>()
    };
    let frozen = Module::with_temp_heap(|module| {
        let mut e = Evaluator::new(&module);
        e.eval_module(ast, &globals).unwrap();
        drop(e);
        for (name, w) in &expected {
            assert_eq!(names(module.get(name).unwrap()), want(w), "{name}");
        }
        module.freeze()
    })
    .unwrap();
    for (name, w) in &expected {
        assert_eq!(
            names(frozen.get(name).unwrap().value()),
            want(w),
            "frozen {name}"
        );
    }
}

/// Patch 0107: a type application with three or more arguments (Java's parseTypeApplication,
/// Parser.java:1213-1222) parses inside a type expression as `IndexN`; one and two arguments
/// keep `Index` and `Index2`, and outside a type expression `x[a, b, c]` stays patch 0080's
/// tuple key.
#[test]
fn patch_0107_type_application_of_three_or_more() {
    use starlark::syntax::ast::{ExprP, ParameterP, StmtP};
    let mut d = dialect::bzl_dialect();
    d.enable_types = starlark::syntax::DialectTypes::ParseOnly;
    let src = "def f(a: tuple[int, str, bool], b: tuple[int, str, bool, None], \
               c: dict[str, tuple[int, int, int]], d: dict[str, int], e: list[int]):\n    pass\n";
    let ast = AstModule::parse("t.bzl", src.to_owned(), &d).unwrap();
    let def = match &ast.statement().node {
        StmtP::Def(def) => def,
        StmtP::Statements(stmts) => match &stmts[0].node {
            StmtP::Def(def) => def,
            _ => panic!("def"),
        },
        _ => panic!("def"),
    };
    let kinds: Vec<String> = def
        .params
        .iter()
        .map(|p| {
            let ParameterP::Normal(_, Some(ty), _) = &p.node else {
                panic!("typed parameter")
            };
            let kind = match &ty.expr.node {
                ExprP::Index(..) => "Index",
                ExprP::Index2(..) => "Index2",
                ExprP::IndexN(..) => "IndexN",
                _ => "other",
            };
            format!("{kind} {}", ty.expr.node)
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "IndexN tuple[int, str, bool]",
            "IndexN tuple[int, str, bool, None]",
            "Index2 dict[str, tuple[int, int, int]]",
            "Index2 dict[str, int]",
            "Index list[int]",
        ]
    );
    // Blaze's dialect (ParseOnly): annotations parse and are not evaluated.
    assert_eq!(
        eval_with_type_syntax(
            "def f(a: tuple[int, str, bool], b: dict[str, tuple[int, int, int]]) -> int:\n    return 1\nr = f(None, None)"
        ),
        Ok("1".into())
    );
    // A type argument must follow each comma (Parser.java:1218-1219). Blaze reports Java's
    // text from its own first parse, before this one runs.
    assert!(eval_with_type_syntax("def f(a: tuple[int, str,]):\n    pass\n").is_err());
    // Outside a type expression: patch 0080's tuple key.
    assert_eq!(
        eval("d = {(1, 2, 3): \"a\"}\nr = d[1, 2, 3]"),
        Ok("\"a\"".into())
    );
}

/// starlark-rust's own type checking (`DialectTypes::Enable`, not Blaze's dialect) over the
/// standard globals.
fn eval_with_types_enabled(src: &'static str) -> Result<String, String> {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let globals = starlark::environment::Globals::standard();
            let mut d = dialect::bzl_dialect();
            d.enable_types = starlark::syntax::DialectTypes::Enable;
            let ast =
                AstModule::parse("t.bzl", src.to_owned(), &d).map_err(|e| bare_message(&e))?;
            Module::with_temp_heap(|module| {
                let mut e = Evaluator::new(&module);
                e.eval_module(ast, &globals).map_err(|e| bare_message(&e))?;
                Ok(module.get("r").map(|v| v.to_repr()).unwrap_or_default())
            })
        })
        .unwrap()
        .join()
        .unwrap()
}

/// Patch 0107 under `DialectTypes::Enable`: `tuple` with N arguments is a tuple type of N
/// elements (Java's `TypeApplication` of `tuple`); another constructor with three or more
/// arguments is starlark-rust's TypeIndexOnNonDictOrTuple error.
#[test]
fn patch_0107_enable_dialect_tuple_types() {
    assert_eq!(
        eval_with_types_enabled(
            "def f(a: tuple[int, str, bool]):\n    return 1\nr = f((1, 'a', True))"
        ),
        Ok("1".into())
    );
    assert_eq!(
        eval_with_types_enabled(
            "def f(a: tuple[int, str, bool, int]):\n    return 2\nr = f((1, 'a', True, 3))"
        ),
        Ok("2".into())
    );
    assert!(
        eval_with_types_enabled(
            "def f(a: tuple[int, str, bool]):\n    return 1\nr = f((1, 2, True))"
        )
        .is_err()
    );
    assert!(
        eval_with_types_enabled("def f(a: tuple[int, str, bool]):\n    return 1\nr = f((1, 'a'))")
            .is_err()
    );
    let e = eval_with_types_enabled("def f(a: dict[int, str, bool]):\n    return 1\nr = 1")
        .unwrap_err();
    assert!(
        e.contains("[,] can only be applied to dict or tuple functions in type expression"),
        "{e}"
    );
}

/// A module's `name`, `peak_allocated_bytes` and references survive the smaller frozen heap, and
/// a heap made of nothing but values has neither of the first two.
#[test]
fn patch_0110_frozen_heap_keeps_its_origin_and_references() {
    use starlark::values::FrozenHeap;

    let frozen = Module::with_temp_heap(|module| {
        module.set("x", module.heap().alloc(vec![1, 2, 3]));
        module.freeze()
    })
    .unwrap();
    assert!(frozen.frozen_heap().peak_allocated_bytes().is_some());
    assert_eq!(frozen.get("x").unwrap().value().to_repr(), "[1, 2, 3]");

    let referenced: Vec<_> = (0..3)
        .map(|i| {
            let heap = FrozenHeap::new();
            heap.alloc_str(&format!("held {i}"));
            heap.into_ref()
        })
        .collect();
    let weak: Vec<_> = referenced.iter().map(|r| r.downgrade()).collect();
    let heap = FrozenHeap::new();
    let value = heap.alloc_str("value");
    for r in &referenced {
        heap.add_reference(r);
    }
    let heap = heap.into_ref();
    assert!(heap.name().is_none());
    assert_eq!(heap.peak_allocated_bytes(), None);
    assert!(heap.refs().eq(referenced.iter()));
    drop(referenced);
    assert!(weak.iter().all(|w| w.is_alive()));
    assert_eq!(value.as_str(), "value");
    drop(heap);
    assert!(!weak.iter().any(|w| w.is_alive()));
}

/// `Module::freeze_values`: a value reachable from both lists lives with the kept ones, and what
/// only the scratch values reach goes with them.
#[test]
fn patch_0111_freeze_values() {
    use starlark::values::FrozenHeap;

    let outside = FrozenHeap::new();
    let held = outside.alloc_str("outside");
    let outside = outside.into_ref();
    let cover = FrozenHeap::new();
    cover.alloc_str("cover");
    cover.add_reference(&outside);
    let cover = cover.into_ref();

    let (mut kept, mut scratch) = Module::with_temp_heap(|module| {
        module.frozen_heap().add_reference(&outside);
        let heap = module.heap();
        let shared = heap.alloc(vec![held.to_frozen_value().to_value()]);
        let kept = heap.alloc((shared, 1));
        let scratch = heap.alloc((shared, "scratch only"));
        module.freeze_values(&[kept], &[scratch], Some(&cover))
    })
    .unwrap();
    let (kept, scratch) = (kept.remove(0), scratch.remove(0));
    assert_eq!(kept.value().to_repr(), "([\"outside\"], 1)");
    assert_eq!(
        scratch.value().to_repr(),
        "([\"outside\"], \"scratch only\")"
    );
    let first_of = |v| {
        starlark::values::tuple::TupleRef::from_value(v)
            .unwrap()
            .content()[0]
    };
    assert!(first_of(kept.value()).ptr_eq(first_of(scratch.value())));
    // The reference to `outside` is replaced by the one to `cover`, which has it.
    assert!(kept.owner().refs().eq([&cover]));
    assert!(scratch.owner().refs().eq([kept.owner()]));

    let scratch_heap = scratch.owner().downgrade();
    drop(scratch);
    assert!(!scratch_heap.is_alive());
    drop((outside, cover));
    assert_eq!(kept.value().to_repr(), "([\"outside\"], 1)");

    // A function frozen this way still runs.
    let globals = dialect::bazel_universe();
    let ast = AstModule::parse(
        "t.bzl",
        "y = [40]\ndef f(x):\n    return x + y[0]\n".to_owned(),
        &dialect::bzl_dialect(),
    )
    .unwrap();
    let (kept, scratch) = Module::with_temp_heap(|module| {
        Evaluator::new(&module).eval_module(ast, &globals).unwrap();
        let frozen = module.freeze().unwrap();
        Module::with_temp_heap(|module| {
            let f = frozen.get("f").unwrap();
            module.frozen_heap().add_reference(f.owner());
            // SAFETY: the module's heap references the function's.
            let f = unsafe { f.unchecked_frozen_value() }.to_value();
            module.freeze_values(&[f], &[], None)
        })
    })
    .unwrap();
    assert!(scratch.is_empty());
    let got = Module::with_temp_heap(|module| {
        module.frozen_heap().add_reference(kept[0].owner());
        // SAFETY: the module's heap references the function's.
        let f = unsafe { kept[0].unchecked_frozen_value() }.to_value();
        let mut e = Evaluator::new(&module);
        let r = e.eval_function(f, &[module.heap().alloc(2)], &[]).unwrap();
        r.to_repr()
    });
    assert_eq!(got, "42");
}

/// Kept and soon dropped heaps, made in turns on several threads and dropped on another one: the
/// kept values read as before (where their memory is from cannot be seen from outside).
#[test]
fn patch_0112_kept_heaps_beside_dropped_ones() {
    use starlark::values::{FrozenHeap, OwnedFrozenValue};

    let kept: Vec<(String, OwnedFrozenValue)> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..4)
            .map(|t| {
                s.spawn(move || {
                    let mut kept = Vec::new();
                    for i in 0..2000 {
                        let text = format!("thread {t} value {i} {}", "x".repeat(i % 97));
                        let heap = FrozenHeap::new();
                        let v = heap.alloc_str(&text).to_frozen_value();
                        // SAFETY: allocated on this heap.
                        kept.push((text, unsafe { OwnedFrozenValue::new(heap.into_ref(), v) }));
                        let dropped = Module::with_short_lived_heap(|module| {
                            module.set("r", module.heap().alloc("y".repeat(i % 89)));
                            module.freeze()
                        })
                        .unwrap();
                        assert_eq!(
                            dropped
                                .get("r")
                                .unwrap()
                                .value()
                                .unpack_str()
                                .unwrap()
                                .len(),
                            i % 89
                        );
                    }
                    kept
                })
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|t| t.join().unwrap())
            .collect()
    });
    for (text, v) in &kept {
        assert_eq!(v.value().unpack_str(), Some(text.as_str()));
    }
}

/// `freeze_values` leaves out a reference to a heap that another referenced heap references.
#[test]
fn patch_0113_covered_references_are_dropped() {
    use starlark::values::FrozenHeap;

    let first = FrozenHeap::new();
    let text = first.alloc_str("first").to_frozen_value();
    let first = first.into_ref();
    let second = FrozenHeap::new();
    second.alloc_str("second");
    second.add_reference(&first);
    let second = second.into_ref();
    let (kept, _) = Module::with_temp_heap(|module| {
        module.frozen_heap().add_reference(&first);
        module.frozen_heap().add_reference(&second);
        let v = module.heap().alloc(vec![text.to_value()]);
        module.freeze_values(&[v], &[], None)
    })
    .unwrap();
    assert!(kept[0].owner().refs().eq([&second]));
    drop((first, second));
    assert_eq!(kept[0].value().to_repr(), "[\"first\"]");
}

/// `OwnedFrozenValue::narrowed`: the value's own heap, through a chain of single references; the
/// owner itself when it holds the value or when more than one heap could.
#[test]
fn patch_0114_narrowed() {
    use starlark::values::{FrozenHeap, OwnedFrozenValue};

    let inner = FrozenHeap::new();
    let value = inner.alloc_str("inner").to_frozen_value();
    let inner = inner.into_ref();
    let referencing = |heaps: &[&starlark::values::FrozenHeapRef]| {
        let heap = FrozenHeap::new();
        let own = heap.alloc_str("own").to_frozen_value();
        for r in heaps {
            heap.add_reference(r);
        }
        (heap.into_ref(), own)
    };
    let (middle, _) = referencing(&[&inner]);
    let (outer, own) = referencing(&[&middle]);
    // SAFETY (all): each value is kept alive by its owner.
    let narrowed = unsafe { OwnedFrozenValue::new(outer.clone(), value) }.narrowed();
    assert_eq!(narrowed.owner(), &inner);
    let whole = unsafe { OwnedFrozenValue::new(outer.clone(), own) }.narrowed();
    assert_eq!(whole.owner(), &outer);
    let (other, _) = referencing(&[]);
    let (two, _) = referencing(&[&other, &middle]);
    let undecided = unsafe { OwnedFrozenValue::new(two.clone(), value) }.narrowed();
    assert_eq!(undecided.owner(), &two);

    let outer_heap = outer.downgrade();
    drop((inner, middle, outer, whole, two, undecided));
    assert!(!outer_heap.is_alive());
    assert_eq!(narrowed.value().unpack_str(), Some("inner"));
}

mod already_frozen_value {
    use allocative::Allocative;
    use starlark::any::ProvidesStaticType;
    use starlark::values::{
        Freeze, FreezeResult, Freezer, NoSerialize, StarlarkValue, Trace, Value, starlark_value,
    };

    /// Records, when frozen, what `Freezer::already_frozen` says of its value before and after
    /// freezing it.
    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative, Trace)]
    pub struct Probe<'v>(pub Value<'v>);

    #[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
    pub struct FrozenProbe {
        pub before: bool,
        pub after_is_the_copy: bool,
    }

    impl std::fmt::Display for Probe<'_> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "<probe>")
        }
    }

    impl std::fmt::Display for FrozenProbe {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "<probe>")
        }
    }

    impl Freeze for Probe<'_> {
        type Frozen = FrozenProbe;

        fn freeze(self, freezer: &Freezer) -> FreezeResult<FrozenProbe> {
            let before = freezer.already_frozen(self.0).is_some();
            let copy = freezer.freeze(self.0)?;
            let after = freezer.already_frozen(self.0).expect("frozen just now");
            Ok(FrozenProbe {
                before,
                after_is_the_copy: after.to_value().ptr_eq(copy.to_value()),
            })
        }
    }

    #[starlark_value(type = "probe")]
    impl<'v> StarlarkValue<'v> for Probe<'v> {}

    #[starlark_value(type = "probe")]
    impl<'v> StarlarkValue<'v> for FrozenProbe {
        type Canonical = Self;
    }
}

/// `Freezer::already_frozen`: nothing for a value not frozen yet, then its frozen copy; a value
/// that was frozen before the freezer came is its own.
#[test]
fn patch_0115_already_frozen() {
    use already_frozen_value::{FrozenProbe, Probe};
    use starlark::values::ValueLike;

    let (kept, _) = Module::with_temp_heap(|module| {
        let heap = module.heap();
        let list = heap.alloc(vec![1, 2]);
        let first = heap.alloc_complex(Probe(list));
        let second = heap.alloc_complex(Probe(list));
        let frozen = heap.alloc_complex(Probe(starlark::values::Value::new_none()));
        module.freeze_values(&[first, second, frozen], &[], None)
    })
    .unwrap();
    let before: Vec<bool> = kept
        .iter()
        .map(|v| {
            let probe = v.value().downcast_ref::<FrozenProbe>().unwrap();
            assert!(probe.after_is_the_copy);
            probe.before
        })
        .collect();
    assert_eq!(before, [false, true, true]);
}

/// `OwnedFrozenValue::into_raw_parts` and `from_raw_parts`: the parts hold the one reference.
#[test]
fn patch_0116_raw_parts() {
    use starlark::values::{FrozenHeap, FrozenHeapRef, FrozenValue, OwnedFrozenValue};

    let heap = FrozenHeap::new();
    let v = heap.alloc_str("held").to_frozen_value();
    let heap = heap.into_ref();
    let weak = heap.downgrade();
    // SAFETY: allocated on this heap.
    let (owner, value) = unsafe { OwnedFrozenValue::new(heap, v) }.into_raw_parts();
    assert!(!owner.is_null());
    assert!(weak.is_alive());
    // SAFETY: the parts from above, once.
    let back = unsafe { OwnedFrozenValue::from_raw_parts(owner, value) };
    assert_eq!(back.value().unpack_str(), Some("held"));
    drop(back);
    assert!(!weak.is_alive());

    // SAFETY: `None` is static: no heap owns it.
    let none = unsafe { OwnedFrozenValue::new(FrozenHeapRef::default(), FrozenValue::new_none()) };
    let (owner, value) = none.into_raw_parts();
    assert!(owner.is_null());
    // SAFETY: as above.
    let back = unsafe { OwnedFrozenValue::from_raw_parts(owner, value) };
    assert_eq!(back.owner(), &FrozenHeapRef::default());
    assert!(back.value().is_none());
}

/// `Module::with_short_lived_heap` behaves as `with_temp_heap`: its values live as long as their
/// owner (the pool their memory is from cannot be seen from outside).
#[test]
fn patch_0117_short_lived_heap() {
    let globals = dialect::bazel_universe();
    let ast = AstModule::parse(
        "t.bzl",
        "def f(n):\n    return [n] * n\nr = {k: f(k) for k in range(4)}\n".to_owned(),
        &dialect::bzl_dialect(),
    )
    .unwrap();
    let r = Module::with_short_lived_heap(|module| {
        Evaluator::new(&module).eval_module(ast, &globals).unwrap();
        module.freeze().unwrap().get("r").unwrap()
    });
    assert_eq!(
        r.value().to_repr(),
        "{0: [], 1: [1], 2: [2, 2], 3: [3, 3, 3]}"
    );
}

/// Patch 0118: Java parses a `for`-statement iterable with `parseExpr` (Parser.java:1632):
/// `for x in a, b:` iterates over `(a, b)` (matching standard Starlark/Bazel grammar, e.g.
/// `gazelle` `0.55.0`'s `internal/env.bzl`); unparenthesized trailing commas are rejected, while
/// parenthesized trailing-comma tuples are accepted.
#[test]
fn patch_0118_for_loop_unparenthesized_tuple() {
    assert_eq!(
        eval(
            "def f():\n    out = []\n    for key in \"GONOPROXY\", \"GONOSUMDB\":\n        out.append(key)\n    return out\nr = f()\n"
        ),
        Ok(r#"["GONOPROXY", "GONOSUMDB"]"#.into())
    );
    assert_eq!(
        eval(
            "def f():\n    out = []\n    for k, v in (1, \"a\"), (2, \"b\"), (3, \"c\"):\n        out.append((k, v))\n    return out\nr = f()\n"
        ),
        Ok(r#"[(1, "a"), (2, "b"), (3, "c")]"#.into())
    );
    // Parenthesized tuples with trailing commas continue to work.
    assert_eq!(
        eval(
            "def f():\n    out = []\n    for x in (\"only\",):\n        out.append(x)\n    for y in (\"a\", \"b\",):\n        out.append(y)\n    return out\nr = f()\n"
        ),
        Ok(r#"["only", "a", "b"]"#.into())
    );
    // Unparenthesized trailing-comma forms are rejected.
    assert_eq!(
        eval("def f():\n    for x in \"a\",:\n        pass\nr = f()\n"),
        Err("Trailing comma is allowed only in parenthesized tuples.".into())
    );
    assert_eq!(
        eval("def f():\n    for x in \"a\", \"b\",:\n        pass\nr = f()\n"),
        Err("Trailing comma is allowed only in parenthesized tuples.".into())
    );
    // Comprehensions still forbid unparenthesized tuples as the iterable.
    assert!(eval("r = [x for x in 1, 2]").is_err());
}
