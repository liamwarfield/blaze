# Blaze patch queue for starlark-rust 0.14.2

Decision: docs/decisions.md (2026-11-17, vendor starlark-rust). Rationale and the full gap list:
docs/research/05-starlark-rust.md sections 3.2 and 4.3. Numbers follow the queue in that document;
a gap in the numbering is a queued patch that is not applied yet.

Rules: one entry per patch; each changed line carries `BLAZE PATCH NNNN`; each patch has a test in
`crates/starlark_conformance/tests/patches.rs` (`patch_NNNN_*`); expected behaviour comes from
Bazel 9.3.2 (oracle or the cited Java). Keep patches small; never change public signatures except
by adding.

| # | status | summary |
|---|---|---|
| 0001 | applied | `<<` overflow and Bazel's 512-bit shift limit |
| 0002 | applied | allocation limits (repeat, concat, extend) and nesting-depth guards (repr/str/to_json) |
| 0003 | applied | raw strings keep the backslash before a quote |
| 0004 | applied | opt-in recursion check (`Evaluator::set_forbid_recursion`) |
| 0005 | applied | string methods: `elems()` sequence; `split`/`rsplit` (`sep` required and nameable, named `maxsplit`, "Empty separator"); negative `replace` count |
| 0006 | applied | `list.pop` with a negative index |
| 0007 | applied | set semantics (in-place `\|=` `&=` `^=` `-=`, variadic methods, `pop` order, `set()` repr, `isdisjoint` and the `*_update` methods, Java's argument errors) |
| 0008 | applied | float repr and `%e`/`%f`/`%g` (Java's digits), `%d`/`%o`/`%x`/`%X` on floats and Java's two's complement, exact int/float comparison, "int too large to convert to float", division-by-zero texts |
| 0009 | applied | builtin `type()` / `repr` names (`builtin_function_or_method`, `<built-in function len>`, `<built-in method m of T value>`, `<function f[ from M]>`); builtins unhashable |
| 0010 | superseded | error texts, only where a test or the oracle needs them (now ported in general: 0049–0055, docs/decisions.md 2026-11-19) |
| 0011 | applied | `%s` and `"{}".format` use `str`, not `repr` |
| 0012 | applied | per-thread heap chunk size overflow |
| 0013 | applied | per-type unknown-attribute message (`StarlarkValue::get_attr_error_message`) |
| 0014 | applied | reflected `\|` (`StarlarkValue::rbit_or`), so `dict \| select(...)` reaches the select |
| 0015 | applied | public set allocation and heap-free iteration (`set::alloc_set`, `SetRef` accessors) |
| 0016 | applied | immutable lists on a mutable heap (`list::alloc_immutable_list`, `list::list_is_immutable`) |
| 0017 | applied | a function's defining module (`eval::DefModule`, `Evaluator::innermost_enclosing_def_module`) |
| 0018 | applied | immutable dicts on a mutable heap (`dict::alloc_immutable_dict`, `dict::dict_is_immutable`) |
| 0019 | applied | `dict.get` / `dict.setdefault` accept `default` by name |
| 0020 | applied | Bazel 9.3.2 type syntax in `DialectTypes::ParseOnly` (tolerant, unresolved annotations; `cast`, `isinstance`, `type X = T`, `def f[T]`); var statements: 0030 |
| 0021 | applied | `FrozenModule::names_any_visibility` (Java `Module.getGlobals`) |
| 0022 | applied | a function's defining module's extra value (`DefModule::frozen_extra_value`) |
| 0023 | applied | mutating a frozen list or dict fails with Java's text (part of 0010) |
| 0024 | applied | a function's declaration position (`DefModule::declaration_span`, Java `StarlarkFunction.getLocation`) |
| 0025 | applied | immutable sets on a mutable heap (`set::alloc_immutable_set`, `set::set_is_immutable`); mutating a frozen set fails with Java's text |
| 0026 | applied | fallible attribute access with the evaluator (`StarlarkValue::get_attr_fallible` / `has_attr_fallible`); `getattr` default only for a missing field |
| 0027 | applied | `x[i]` and `in` with the evaluator (`StarlarkValue::at_with_eval` / `is_in_with_eval`) |
| 0028 | applied | Java error locations (callee frame for argument errors, `=` of index/unpack assignments, `.` of method lookups and `x.f op=`, `if` conditions, `for` collections, dict `:`); no call inlining; `int()` parse errors are value errors |
| 0029 | applied | every unresolved name of a file (`starlark::eval::resolve_errors`) |
| 0030 | applied | var statements `x: T` under type syntax (bound, never assigned) |
| 0031 | applied | a cycle in repr/str prints `...` |
| 0032 | applied | string literal escapes as Bazel's lexer: octal `\0`-`\377` one char, `\x` `\u` `\U` `\N` and unknown escapes are errors (Java's texts and positions), carriage returns kept |
| 0033 | applied | `upper`/`lower` ASCII only; `capitalize`/`title` with Java's `Character` per char; `is*` predicates with Java's matchers |
| 0034 | applied | the byte-strings semantics flag on the evaluator (`Evaluator::set_utf8_byte_strings`, default true); `strip`/`lstrip`/`rstrip` whitespace by the flag |
| 0035 | applied | string repr escapes only `"`, `\` and chars below 0x20 (`\xNN`) |
| 0036 | applied | the string repeat limit counts chars |
| 0037 | applied | lexer whitespace: tabs and carriage returns between tokens ignored; a tab anywhere in indentation (blank and comment lines, end of file included) is an error with Java's text; a comment runs to the line feed |
| 0038 | applied | number literals: no binary literals, Java's "invalid octal literal" for a leading 0, "floating-point literal too large" |
| 0039 | applied | `async` and `await` are identifiers |
| 0040 | applied | `Dialect::enable_bytes_literals` (Bazel: none; `b"x"` is the identifier `b` and a string) |
| 0041 | applied | `start`/`end` of `find`, `rfind`, `index`, `rindex`, `count`, `startswith`, `endswith` clamped as Java's `substringIndices` |
| 0042 | applied | string slices accept `None` bounds |
| 0043 | applied | no `str.codepoints` |
| 0044 | applied | `int(x[, base])`: `x` required, base 10 by default, Java's `StarlarkInt.parse` (no `_`, no base inference from a leading 0) and texts |
| 0045 | applied | `str.format` fields as Java's FormatParser: no `!r`/`!s` conversions, Java's numeric-field rule; f-strings apply `repr` themselves |
| 0046 | applied | `strip`/`lstrip`/`rstrip` accept `chars = None` |
| 0047 | applied | under type syntax `...` only inside a type annotation |
| 0048 | applied | under type syntax `cast(...)` / `isinstance(...)` in call arguments are cast/isinstance expressions; neither is a load name |
| 0049 | applied | Bazel's spelling suggestions: Java `SpellChecker` and `java.util.HashSet` iteration order (`errors::spell_checker`) |
| 0050 | applied | name resolution texts: "name 'x' is not defined" with Java's suggestion; "local/global variable 'x' is referenced before assignment." |
| 0051 | applied | value and builtin error texts (operators, comparison, indexing, slicing, unpacking, hashing, attributes, mutation during iteration, `%`, `str.format`, `float()`, `range()`, list/dict/str/set methods) as Java's; Java's semantics where the text depends on it (`list += list` only, sequence comparison tests equality first, `range` sizes in 64 bits, shift counts) |
| 0052 | applied | call argument errors in Java's order and wording (`StarlarkFunction` / `BuiltinFunction`), parameter type errors, Java's parameter names for the core builtins |
| 0053 | applied | lexer texts and positions (invalid character, indentation error, forbidden keywords, malformed number literals) |
| 0054 | applied | parser texts: "syntax error at 'TOKEN': expected KIND" and Java's context messages (list/dict/comprehension, call arguments, load, conditional, generator, implicit concatenation) |
| 0055 | applied | static-check texts as Java's Resolver/Parser (call argument order, parameter order, top-level `for`/`if`, `break`/`continue`/`return`, `load` placement, `...`, type annotations, assignment targets, trailing comma) |
| 0057 | applied | `load()` of a symbol the file does not bind globally: Java's "file 'M' does not contain symbol 'S'" with SpellChecker's suggestion over the file's globals, at the original name; `FrozenModule::java_globals` (Java `Module.getGlobals`) |
| 0058 | applied | the "want" part of builtin parameter type errors from Bazel's `@Param` annotations (`values/java_param_types.tsv`, generated from the oracle's server jar), by receiver, method and parameter |
| 0059 | applied | a builtin function has no `[]` (`list[int]` is Java's "type 'builtin_function_or_method' has no operator [](...)") |
| 0060 | applied | the nesting guard of comparisons is 20000 levels in debug and release builds (Java has none) |
| 0061 | applied | Java's call-site error locations: an argument-binding error of a call with named or `*`/`**` arguments at the enclosing statement's location (`=`, `for`, `:`); `*x`/`**x` errors and calls of a non-callable value in the caller, without the callee's frame |
| 0062 | applied | a builtin's argument checks in Java's order: parameter types as the arguments are bound (positional, then named in call order) before the arity |
| 0063 | applied | key-tracking immutable dicts (Java `Dict.ImmutableKeyTrackingDict`, `ctx.var` with `--include_config_fragments_provider`): `alloc_immutable_key_tracking_dict`, `dict_accessed_keys` |
| 0064 | applied | the running evaluator's `extra` for code without an evaluator (`eval::with_current_extra`), so a value's `str` can read the thread's semantics (Java `Starlark.str(x, semantics)`) |
| 0066 | applied | a native callable's own location (`StarlarkValue::callable_location`, `Frame::callable_location`; Java `StarlarkCallable.getLocation()`): its traceback frame and `Error: ...` |
| 0067 | applied | a function's `repr` names its module's extra value also while that module executes (`<function f from //pkg:file.bzl>`) |
| 0068 | applied | native values Java implements as a `Map` (`StarlarkValue::java_map_entries`; Bazel's `existing_rule` views) in `dict(m)`, `d.update(m)`, `f(**m)`, `\|`, `\|=` and the set methods |
| 0069 | applied | `dict == m` for such a `Map` compares entries (Java `Dict.equals`, `AbstractMap.equals`); public `dict::java_map_entries` for Blaze's other `Map` readers (`json.encode`, attribute conversion) |
| 0070 | applied | the per-statement hook of Java's debugger (`Evaluator::before_each_statement`): one call before every statement of every kind (`load`, `pass`, docstrings, constant `if`, empty `for`, a lambda's body), at its start; no `type(x) ==` body replaced while it is installed |
| 0071 | applied | the locals of every call-stack entry for a debugger (`Evaluator::locals_of_call_stack_frames`; native entries have none and own no frame) |
| 0072 | applied | a debugger statement in the module of the innermost Starlark function (`Evaluator::eval_statements_in_module`, Java `Starlark.execFile`): no locals, assignments are that module's globals |
| 0073 | applied | a frame's locals for a debugger as Java's `getLocals`: comprehension variables only in their comprehension's scope, no free variables, a shadowing comprehension variable at the shadowed place; the module top level's locals (`Evaluator::locals_of_module_top_level`) |
| 0074 | applied | Java's computation steps (`StarlarkThread.steps`): `Evaluator::enable_computation_steps` compiles one step per statement executed and per expression evaluated; `executed_steps`, `increment_executed_steps`, `set_max_execution_steps`, `max_execution_steps`; "Starlark computation cancelled: too many steps", located at Java's enclosing handler or the frame's location |
| 0075 | applied | `x in list` and `x in tuple` compare `x.equals(elem)`, the left operand first (Java `MutableStarlarkList.contains`, `RegularTuple.contains`); visible with patch 0069's asymmetric equality |
| 0080 | applied | `x[a, b]` is `x[(a, b)]` (Java `parseExpr` for a subscript key): index, assignment, augmented assignment, any number of elements, a slice's start; type expressions keep `dict[K, V]` |
| 0081 | applied | a function's `isGlobal` (`DefModule::is_global`) and every callable's `getLocation` (`DefModule::callable_location`: a `def`'s or `lambda`'s declaration, a native's own location) |
| 0082 | applied | an argument binding error in a call with named or `*`/`**` arguments and no enclosing location handler: the caller's frame where Java's frame stood when the failing argument was added, recorded at run time after each argument (the `(` of the last call that ran, else the call's own `(`); the builtin keeps no frame of its own (Java `evalCall`) |
| 0083 | applied | "'T' object is not callable" at the frame's current location: its last call's `(`, else its function's own location (Java `evalCall` before `setLocation`); every call Java makes moves it: `len`/`type` instructions included, no call evaluated or dropped at compile time |
| 0084 | applied | string order is Java's `String.compareTo` (UTF-16 code units): a supplementary character sorts before U+E000..U+FFFF |
| 0085 | applied | Java's `StarlarkThread.push`/`pop` observation points (a push that overflows the stack is not seen) for the CPU profiler: `Evaluator::set_call_stack_hook` (`CallStackEvent::BeforePush`/`BeforePop`), `Evaluator::java_call_stack` (`JavaFrame`: function and Java's `fr.loc`), `Value::callable_name` |
| 0086 | applied | Java's argument-check order also for builtins that are types (`as_type`: `range`, ...): a positional argument's type error before the arity |
| 0087 | applied | with a call-stack hook installed, `len` and `type` (compiled to instructions) are call-stack entries, as every Java call is (`StarlarkThread.push`) |
| 0088 | applied | with `--internal_starlark_utf_8_byte_strings=false`, an operation whose result counts UTF-16 code units (`len`, index, slice, `elems`, `find`/`index` family, `start`/`end` positions, `capitalize`/`title` of letters) fails loudly on a string holding a character outside the BMP; free with the flag true; the loud check replaced by 0108 |
| 0089 | applied | Java's `evalCall` order: the function expression (a method's `getattr`) and the callable check before the arguments; a builtin's argument errors as Java's `ArgumentProcessor` raises them while adding each argument (positional, named, `*`, `**`), raised before a later argument with effects is evaluated (also a `def`'s repeated parameter) |
| 0090 | applied | `Evaluator::debugger_statement_heaps` and `FrozenHeap::referenced_heaps`: the heaps owning what a debugger statement can reach (K-1's table references them) |
| 0091 | applied | with a debugger's statement marks, the frame's location is set to each statement's start (Java `Eval.exec` with `fr.dbg`), for "not callable" and the call-stack hook |
| 0092 | applied | `StarlarkValue::java_is_callable` / `Value::java_is_callable` (Java `getStarlarkCallable`, for a type whose `invoke` serves only some values: Bazel's builtin providers without `selfCall`) and `values::java_not_callable_error` |
| 0093 | applied | `x.m(...)` with `m` a field: the value patch 0089's check looked up before the arguments is the one called (one `get_attr`) |
| 0094 | applied | a builtin's parameter that a semantics flag disables (Java `@Param(enableOnlyWithFlag, disableWithFlag)`) in Java's argument processing: skipped for positional arguments, an error for a named one; the flag read through the embedder's `register_java_semantics_flag` |
| 0095 | applied | Java `StarlarkThread.checkInterrupt`: the thread's interrupt status checked at every call, `for` and comprehension iteration, function body and file top level (one atomic load); a set status ends the evaluation as an interrupt (`Evaluation cancelled`) and is cleared; the status read through the embedder's `register_java_thread_interrupt` |
| 0096 | applied | Java's argument processing of a call where the builtin itself decides otherwise: a host callable names its Java `ArgumentProcessor` (`StarlarkValue::java_argument_processor`: a `selfCall` builtin's parameters, a delegate such as a provider's `init`, or `RawArgumentProcessor`'s refusal of positionals), used by 0089's check and on its call's failure; a documented builtin's own error is replaced by Java's first argument error from its annotations; an explicit `None` that Java's annotation does not allow is rejected before the call |
| 0097 | applied | `FrozenHeapRef::downgrade` and `WeakFrozenHeapRef` (`upgrade`, `is_alive`): a weak reference to a frozen heap, for an embedder memo that must not keep its values alive (Java's identity that lives as long as the set) |
| 0098 | applied | Java's dynamic type checks under `--experimental_starlark_type_checking`: each default value of a `def` with a static type when it runs, each argument the call binds, the return value (`eval::JavaFunctionType`/`JavaFunctionTypes` from the embedder, `Evaluator::set_java_function_types`); a def's type for `TypeChecker.type` (TypeChecker.java:150, StarlarkFunction.java:96: `DefModule::def_java_function_type`) |
| 0099 | applied | `repr`/`str` of a range as Java's `RangeList.repr`: `range(0, 3)` for `range(3)` (two arguments when the step is 1, else three) |
| 0100 | applied | `values::function::java_builtin_key`: the `(receiver, name)` of a builtin function or bound method, the key of Java's `MethodDescriptor` whose `getStarlarkType` `BuiltinFunction.getStarlarkType` returns (BuiltinFunction.java:59), as `java_param_types.tsv` keys it |
| 0101 | applied | `NativeFunction` carries its Java receiver class name (`GlobalsBuilder::java_receiver`, `GlobalsBuilder::namespace`); `java_builtin_key` gives `(Some(receiver), name)` for it, as Java's one `BuiltinFunction` for BUILD `glob` and `native.glob` (StarlarkNativeModule.java:88) |
| 0107 | applied | a type application with three or more arguments inside a type expression (Java `parseTypeApplication`, Parser.java:1213): new node `ExprP::IndexN` and `TypeExprUnpackP::IndexN`; `Index`/`Index2` and patch 0080 unchanged |
| 0109 | applied | for the chars U+0100..U+FFFF (only from `json.decode` with `--internal_starlark_utf_8_byte_strings=false`) the 0033 helpers use the oracle JDK's `Character` data (generated tables), in place of Rust's Unicode properties: `isdigit`/`isalnum`, `capitalize`, `title` |
| 0108 | applied | with `--internal_starlark_utf_8_byte_strings=false`, `len`, index, slice, `elems`, the `find`/`index`/`count`/`startswith`/`endswith` family, `strip` with characters and `replace` compute in UTF-16 code units on a string holding a character outside the BMP (replaces 0088's loud check); a result holding an unpaired surrogate fails loudly at one site |
| 0110 | applied | a frozen heap keeps only what it needs: `FinishedChunks` (the chunk chain, 16 bytes, for the 32-byte allocator), `ThinRefs` (one word for the references), name and peak size boxed and only when there are any |
| 0111 | applied | `Module::freeze_values`: freezes chosen values of a module, and others into a second heap that can go earlier; `FrozenHeap::cover_references` replaces references by one to a heap that has them |
| 0112 | applied | heaps that are kept and heaps that are soon dropped take their memory from separate chunk pools (`FrozenHeap::new_short_lived`, crate-private); kept heaps share chunks of at least 4 KiB |
| 0113 | applied | `freeze_values` leaves out references to heaps that another referenced heap references itself |
| 0114 | applied | `OwnedFrozenValue::narrowed`: the same value held through the heap it lives in, so that its holder does not keep the owner's other values |
| 0115 | applied | `Freezer::already_frozen`: the frozen copy of a value this freezer has frozen, for a `Freeze` that reads its other values |
| 0116 | applied | `OwnedFrozenValue::into_raw_parts` / `from_raw_parts`: owner and value as pointers, for a holder that packs them |
| 0117 | applied | `Module::with_short_lived_heap`: `with_temp_heap` for a module whose frozen values are soon dropped (0112's second pool) |
| 0118 | applied | `for x in a, b:` parses an unparenthesized tuple as the `for`-statement iterable (Java `Parser.parseForStatement` calls `parseExpr`; no trailing comma) |

Conformance (Bazel ScriptTest, `starlark_conformance run`; strict = Java ScriptTest semantics,
resilient = aborted chunks re-run statement by statement):

| tree | chunks | strict asserts | resilient asserts | unsafe-to-run asserts |
|---|---|---|---|---|
| stock 0.14.2 + harness json shim | 28/95 | 2060 | 2356/2714 | 4 (panic, 2 GiB+ allocations, stack overflow) |
| + patches 0001–0004, 0006 | 30/95 | 2077 | 2379/2725 | 0 |
| + blaze_starlark universe and `json` port | 30/95 | 2180 | 2443/2744 | 0 |
| + 0005, 0007–0009, 0026–0031 (tree of 2026-11-18, before commit) | 37/95 | 2494 | 2567/2773 | 0 |

Both of Bazel's ScriptTest targets (`starlark_conformance run` and `run --latin1`; columns as
above). `ScriptTest_Latin1` (ScriptTest.java:244-259: the chunk's UTF-8 bytes decoded one char per
byte, `-internal_bazel_only_utf_8_byte_strings` on, `_utf8_byte_strings = True`) is how Blaze
reads every Starlark file since the byte-strings switch (docs/research/07-byte-strings-rules.md),
so it is the column that matters; `ScriptTest` runs with the flag off.

| tree | mode | chunks | strict asserts | resilient asserts | unsafe-to-run asserts |
|---|---|---|---|---|---|
| through 0031 (working tree of 2026-11-18, `e98c83c` + uncommitted) | ScriptTest | 37/95 | 2494 | 2567/2773 | 0 |
| through 0031 (same) | ScriptTest_Latin1 | 37/95 | 2487 | 2561/2773 | 0 |
| + 0032–0036, blaze_starlark `json.decode` bytes (same tree + this work) | ScriptTest | 37/95 | 2494 | 2567/2773 | 0 |
| + 0032–0036, blaze_starlark `json.decode` bytes (same) | ScriptTest_Latin1 | 38/95 | 2495 | 2569/2773 | 0 |
| + 0037–0048, probe harness `fail` (working tree of 2026-11-19 on `3ab3b35`, other agents' uncommitted changes included) | ScriptTest | 37/95 | 2515 | 2588/2773 | 0 |
| + 0037–0048 (same) | ScriptTest_Latin1 | 38/95 | 2516 | 2590/2773 | 0 |
| + 0049–0055 (working tree of 2026-11-19 on `4f92912`, other agents' uncommitted changes included) | ScriptTest | 88/95 | 2608 | 2753/2777 | 0 |
| + 0049–0055 (same) | ScriptTest_Latin1 | 89/95 | 2682 | 2756/2778 | 0 |
| + 0056–0086 (working tree of 2026-12-03 on `940b36ad`, other agents' uncommitted changes included) | ScriptTest | 91/95 | 2624 | 2766/2783 | 0 |
| + 0056–0086 (same) | ScriptTest_Latin1 | 92/95 | 2697 | 2768/2784 | 0 |
| + 0082 rework, 0087, 0088 (working tree of 2026-12-03 on `41cc04f9`, other agents' uncommitted changes included) | ScriptTest | 91/95 | 2587 | 2766/2782 | 0 |
| + 0082 rework, 0087, 0088 (same) | ScriptTest_Latin1 | 92/95 | 2697 | 2768/2784 | 0 |

Present state (2026-12-03, `starlark_conformance` test `script_test` and the tool's `failures` and
`probe-diff`):
- ScriptTest_Latin1 (how Blaze reads every file): every assert that runs passes (2697/2697). The 16
  resilient asserts that fail and the 3 chunks are the 19 asserts of ScriptTest's `freeze()`
  (`dict.star:42-44`, `function.star:127-128`, `set.star`, 14), a builtin of Bazel's test harness
  only (ScriptTest.java), not of Bazel's Starlark environments: no BUILD or `.bzl` file can call
  it, so they stay as they are.
- ScriptTest (`--internal_starlark_utf_8_byte_strings=false`): besides `freeze()`, two asserts of
  `json.star` fail loudly (patch 0088, ruling of 2026-12-03): line 29 `json.encode("😹"[:1])` and
  line 115 `json.decode('"<' + "😹"[:1] + '>"')` slice half of a character outside the BMP, which
  Java's UTF-16 strings can hold (a lone surrogate) and Blaze's single string form (code points;
  decision of 2026-11-18) cannot. Line 96 (a decoded surrogate pair) passes: the decoded string is
  the same text in both forms. Line 115 passed before by coincidence (both sides gave U+FFFD).
  The strict count is lower because a panic ends its chunk. `sorted.star:108` is matched by 0084.
- Java's recorded interpreter runs (`probe-diff`, tests/data/interp): 566/566 equal.

Known gap left by 0002: GC tracing, freezing and equality of very deep values still recurse on
the native stack; Blaze runs evaluation on threads with large stacks
(`blaze_starlark::eval::run_on_evaluation_thread`, `EVAL_STACK_SIZE`).

## 0001 — `<<` overflow and shift limit

- Bug: `InlineInt::checked_shl` used `i32::checked_shl`, which only checks the shift count, so
  `1 << 31 == -2147483648` and `2 << 31 == 0` (oracle: 2147483648, 4294967296). Shift counts up
  to 100000 were accepted.
- Fix: `starlark/src/values/types/int/inline_int.rs` `checked_shl` shifts in i64 and rejects lost
  bits (falls back to BigInt). `int_or_big.rs` `left_shift` rejects counts >= 512 with Bazel's
  "shift count too large: N" (net/starlark/java/eval/StarlarkInt.java:650 shiftLeft).
- Test: `patch_0001_left_shift_overflow`.

## 0002 — allocation limits and nesting-depth guards

- Bug: `[1, 2, 3] * (1 << 30)` panicked ("AlignedSize must not exceed u32::MAX");
  `"abc" * (1 << 30)` allocated 3 GiB and `[].extend(range(2**31 - 1))` about 16 GiB; repr,
  str and `to_json` of a 100000-deep list overflowed the native stack (uncatchable abort).
- Fix:
  - `types/list/value.rs`: `MAX_ALLOC = 1 << 30` (StarlarkList.java:89), `check_repeat_elements`
    ("excessive repeat (N * M elements)", StarlarkList.repeat / RegularTuple.repeat) used by list
    and tuple `*`; `check_add_sizes` ("excessive capacity requested (N + M elements)",
    StarlarkList.addSizesAndFailIfExcessive) used by list `+`, `extend` (when the argument's
    length is known) and `x.extend(x)`.
  - `types/string/str_type.rs`: string `*` fails with "excessive repeat (N * M characters)" when
    the result exceeds `i32::MAX` bytes (EvalUtils.repeatString).
  - `recursive_repr_or_json_guard.rs`, `layout/value.rs`: nesting deeper than 1000 renders like a
    cycle in repr/str and fails `to_json` with "nesting depth limit exceeded" (Json.java:128).
- Still required of callers: a big native stack. GC tracing, freezing and equality of deep
  values recurse; Blaze runs evaluation on threads with large stacks (blaze_starlark
  `eval::run_on_evaluation_thread`). json.star's 100000-deep list passes on such a thread.
- Tests: `patch_0002_allocation_limits`, `patch_0002_nesting_depth_guards`.

## 0003 — raw strings

- Bug: in a raw string, `\"` and `\'` dropped the backslash: `len(r"\"") == 1` (oracle: 2).
- Fix: `starlark_syntax/src/lexer.rs` `string()` always keeps the backslash in raw mode
  (net/starlark/java/syntax/Lexer.java; Python semantics).
- Test: `patch_0003_raw_string_keeps_backslash`.

## 0004 — recursion check

- Gap: starlark-rust allows recursion; Bazel forbids it ("function 'f' called recursively",
  net/starlark/java/eval/StarlarkFunction.java, StarlarkThread.isRecursiveCall).
- Fix: `Evaluator::set_forbid_recursion(bool)` (default false, so upstream behaviour is
  unchanged); `eval/compiler/def.rs` `invoke_impl` fails when a function with the same compiled
  definition (`DefInfo`, so closures of one `lambda` count as the same function, as in Java) is
  active below the top frame (`CheapCallStack::has_active_def_below_top`). Cost: one stack scan
  per `def` call, as in Java.
- Test: `patch_0004_recursion_check`.

## 0005 — string methods

- Gap: Java `str.elems()` returns `StarlarkList.wrap(null, strings)` (net/starlark/java/eval/
  StringModule.java:932), an immutable list; starlark-rust returned a lazy `iterator` value, so
  `content.elems()[:]` (rules_python `parse_requirements_txt.bzl:59`, reached from workerd's
  `pip` extension) failed with "Operation `[::]` not supported on type `iterator`".
- Fix: `types/string/methods.rs` `elems` allocates the 1-element strings into an immutable list
  (`alloc_immutable_list`, patch 0016); `iter.rs` `iterate_chars` is now unused. Elements are
  code points (decisions.md: code-point string semantics); Java yields the internal Latin-1
  chars, i.e. UTF-8 bytes, which differ only for non-ASCII strings.
- Also (second part): `split` and `rsplit` follow net/starlark/java/eval/StringModule.java:387 and
  :426: `sep` is required (Java has no whitespace split) and may be named, `maxsplit` is an int,
  positional or named, negative meaning no limit; an empty separator fails with "Empty
  separator" (both methods). `replace` (StringModule.java:338) treats a negative `count` as no
  limit (was "Replace final argument was negative"). The whitespace-split helpers are unused
  (`#[allow(dead_code)]`).
- Tests: `patch_0005_elems_list`, `patch_0005_split_and_replace`.

## 0006 — `list.pop(negative)`

- Bug: `[1, 2, 3].pop(-2)` failed "Index `-2` is out of bound" (Bazel: 2).
- Fix: `types/list/methods.rs` `pop` resolves negative indexes against the length
  (StarlarkList.pop, EvalUtils.getSequenceIndex).
- Test: `patch_0006_list_pop_negative_index`.

## 0007 — set semantics

- Gap: starlark-rust's `set` differed from Java's StarlarkSet: `s |= t`, `&=`, `^=`, `-=` rebound
  `s` to a new set (Java Eval.inplaceBinaryOp, net/starlark/java/eval/Eval.java:498-536, mutates
  the left set when both operands are sets); `union`, `intersection`, `difference`, `update`
  took exactly one argument (Java: any number, StarlarkSet.java:451-723); `isdisjoint`,
  `intersection_update`, `difference_update`, `symmetric_difference_update` were missing; `pop`
  removed the last element (Java: the first, StarlarkSet.java:570); `repr(set())` was `set([])`
  (Java `set()`, StarlarkSet.java:216); arguments were any iterable (Java
  `toHashableCollection`, StarlarkSet.java:818: a set, dict keys, or a list/tuple/range, else
  "for <method> argument got value of type 'T', want a collection of hashable elements").
- Fix: `types/set/methods.rs`: the methods above rewritten after Java (texts: "set is empty",
  "element X not found in set"; `difference_update` names "intersection_update argument" as
  Java does); `hashable_collection`, `set_inplace_op` (`SetInplaceOp`). `eval/compiler/stmt.rs`
  `bit_or_assign` and new opcodes `SubAssign`, `BitAndAssign`, `BitXorAssign`
  (`bc/opcode.rs`, `bc/instr_impl.rs`, `bc/compiler/assign_modify.rs`) mutate a set in place;
  other operands keep the plain operator. Mutation goes through `SetMut` (0025's frozen text).
  `types/set/value.rs` Display: `set()` when empty.
- Not done: error texts of operators (`unsupported binary operation`), `unhashable type`,
  argument-count texts (queued 0010); Java's shallow `freeze()` (harness).
- Test: `patch_0007_set_semantics`.

## 0008 — floats

- Gap: `str(float)` used a `%g`-like format with 6 digits (`1.23e-45` where Bazel prints
  `1.2299999999999998e-45`; `1e16` where Bazel prints `10000000000000000.0`); `%d`/`%o`/`%x`/
  `%X` rejected floats; int/float comparison went through f64 (inexact for big ints); a big int
  combined with a float became `inf` (Java: "int too large to convert to float"); division texts
  were starlark-rust's.
- Fix (Java at net/starlark/java/eval/StarlarkFloat.java:120 `format`, Printer.java:353-400
  `formatWithList`, StarlarkInt.java:376 `toFiniteDouble`, :756 `compareIntAndDouble`):
  - `types/float/float.rs`: Java's digits are the shortest round-trip digits (Formatter /
    FormattedFloatingDecimal), rounded half-up for a precision: `java_e` (`%e`), `java_f` (`%f`),
    `java_g` (`%.17g` with StarlarkFloat's trailing-zero clean-up; used by `str`, `repr`, `%g`).
    Division texts: `//` "integer division by zero", `%` "floating-point modulo by zero".
  - `types/string/interpolation.rs`: `%d %o %x %X` take an int or a finite float (truncated;
    "got nan, want a finite number"); an int32/int64 prints in two's complement for `%o %x %X`
    (java.util.Formatter on Integer/Long), larger ints as sign and magnitude; other types fail
    "got T for '%c' format, want int or float". `%e %f %g` convert ints with toFiniteDouble.
  - `types/num/value.rs`: `NumRef` equality/ordering compare an int and a float exactly
    (`cmp_int_float`); `as_finite_float`, `check_float_operands` (used by float and big-int
    `+ - * / // %`, and `float()`); `/` by zero "floating-point division by zero".
  - `types/int/int_or_big.rs`: int `//` and `%` by zero "integer division by zero" / "integer
    modulo by zero"; `int(inf)` "can't convert float +inf to int" (MethodLibrary.java:634).
- Not done: the texts of `float("x")` ("invalid float literal: x") and of a string beyond the
  double range ("floating-point number too large"), left to 0010.
- Test: `patch_0008_floats`.
- Amendment (2026-12-12, S1 found by the server thread's probe on blaze-084c8c4): `str`, `repr` and
  `%g` of 5e-324 printed "5e-324" (Java "4.9e-324"), of 1e-323 "1e-323" (Java "9.9e-324").
  Java's digits are those of `Double.toString` (JDK 19 and later), which takes the closest
  two-digit decimal when the shortest has one digit; Rust's shortest digits differ only for
  subnormals of very few bits. `double_to_decimal` gives Double.toString's decimal, `java_17g`
  is Formatter's `%.17g`, and `java_g` is StarlarkFloat.format's clean-up as written. Both are
  exported for embedders as `starlark::values::float::{double_to_decimal, format_17g}` (Blaze's
  proto text and lockfile facts print doubles the same way). Test:
  `patch_0008_java_double_to_string` (the probe's 13 values in `str`, `repr` and `%g`, and
  `%e` `%E` `%f` of three subnormals, from the oracle; `format_17g` against JDK 25's
  `String.format`).

## 0009 — builtin type and repr names

- Gap: `type(len)` and `type([].clear)` were "function" (Java `builtin_function_or_method`,
  net/starlark/java/eval/BuiltinFunction.java:38); `str(len)` was `len` (Java
  `<built-in function len>`), `str([].clear)` `clear` (Java `<built-in method clear of list
  value>`, BuiltinFunction.java:192); a def printed as `file.f` (Java `<function f>`, plus
  ` from <client data>` when the module has client data, StarlarkFunction.java:222); builtins
  were hashable (Java: not immutable, so "unhashable type").
- Fix: `values/types/function.rs` `BUILTIN_FUNCTION_TYPE` for `NativeFunction` and
  `BoundMethodGen`, their repr, and `name_for_call_stack` (the bare name, so tracebacks still say
  `Error in len`); `eval/compiler/def.rs` Display of `DefGen`: `<function NAME>` and, for a def
  whose defining module is frozen with a non-None extra value, ` from ` + that value's `str`.
- Users: everything that tested `get_type() == "function"` for natives (blaze_starlark json and
  structs updated; see the consumer list in docs/research/05-starlark-rust.md section 9).
- Test: `patch_0009_function_type_and_repr`.

## 0011 — `%s` and `"{}".format` use `str`, not `repr`

- Bug: `"%s" % x` and `"{}".format(x)` with a single non-string `x` called `collect_repr`, so a
  value whose `str` differs from its `repr` printed wrongly (Label: `Label("@@x//:y")` where Bazel
  prints `@@x//:y`; seen in re2's `//python:_re2.so` tags). The general multi-arg paths already
  used `str`.
- Fix: `values/types/string/dot_format.rs` `format_one` and `interpolation.rs` `PercentSFormat::Str`
  use `collect_str` (net/starlark/java/eval/Starlark.java `str`, Printer formatting).
- Test: `patch_0011_percent_s_uses_str` (blaze_starlark label test).

## 0012 — per-thread heap chunk size overflow

- Bug: `next_chunk_size` panicked (`checked_shl(..).unwrap()`) once a bump held 32+ chunks.
  Reused cached chunks can be small, so a long-lived evaluator thread reaches that count without
  growing large (seen compiling `@rules_license//licenses/spdx` during re2 `deps()`).
- Fix: `values/layout/heap/allocator/alloc/per_thread.rs` maps the overflow to the existing
  2 GiB cap.
- Test: none practical (needs 32 chunk allocations on one thread); covered by re2 `deps()`.

## 0013 — per-type unknown-attribute message

- Gap: `x.f` and `getattr(x, "f")` on a value without `f` always failed with starlark-rust's
  "Object of type `T` has no attribute `f`". Bazel asks the value
  (net/starlark/java/eval/Starlark.java:1006 `Starlark.getattr` →
  `Structure.getErrorMessageForUnknownField`), e.g. a provider instance:
  "'MyInfo' value has no field or method 'f'\nAvailable attributes: a, b"
  (lib/packages/StructImpl.java:86).
- Fix: `StarlarkValue::get_attr_error_message(&self, attribute) -> Option<String>` (default
  `None`, so other types keep starlark-rust's text); `Value::get_attr_error_message`; used by
  `eval/compiler/expr.rs` `get_attr_no_attr_error`, `Value::get_attr_error` and the `getattr`
  builtin (`stdlib/funcs/other.rs`).
- Users: blaze_starlark `StarlarkInfo` (struct and provider instances).
- Test: `patch_0013_unknown_field_message`.

## 0014 — reflected `|`

- Gap: `bit_or` had no reflected form, so `{"a": 1} | select({...})` failed in the dict's `|`
  (Bazel: net/starlark/java/eval/EvalUtils.java `binaryOp` tries the built-in cases, then
  `x.binaryOp(op, y, true)`, then `y.binaryOp(op, x, false)`; packages/SelectorList.java
  `binaryOp` handles `thisLeft = false`). `+` already has `radd`.
- Fix: `StarlarkValue::rbit_or(&self, lhs, heap) -> Option<Result>` (default `None`).
  `Value::bit_or` calls the right operand's `rbit_or` when the left operand's `bit_or` fails, and
  keeps the left's error when there is no reflected form. `bit_or_assign`
  (`eval/compiler/stmt.rs`): `dict |= y` with a non-dict `y` tries `y.rbit_or` first (Java
  Eval.inplaceBinaryOp only merges `dict |= map`), and other left operands go through
  `Value::bit_or`.
- Caveat: the reflected form is tried after any failure of the left `bit_or`; built-in `bit_or`s
  only fail on operand types, as in Java.
- Users: blaze_packages `SelectorValue` / `SelectorList`.
- Test: `patch_0014_reflected_bit_or`.

## 0015 — set allocation and iteration

- Gap: no public way to allocate a set (`SetData` is crate-private) or to read a set's elements
  without a heap (`Value::iterate`). blaze_packages needs both for `attr.string_set`-style
  values (lib/packages/Type.java:846 `SetType.copyAndLiftStarlarkValue` →
  `StarlarkSet.immutableCopyOf`, and `SetType.convert` iterating a `Set`).
- Fix: `values/types/set/refs.rs`: `alloc_set(heap, values) -> Result<Value>` (hashes each value,
  drops duplicates, keeps first-insertion order; fails on unhashable values), re-exported as
  `starlark::values::set::alloc_set`; `SetRef::from_value`, `len`, `is_empty`, `iter`.
- Test: `patch_0015_alloc_set`.

## 0016 — immutable lists

- Gap: Java `StarlarkList.immutableCopyOf` (net/starlark/java/eval/StarlarkList.java:168, via
  `copyOf(null, ..)` and `wrap`) makes an `ImmutableStarlarkList` on any thread: a `list` that
  every mutator rejects (Starlark.checkMutable: "trying to mutate a frozen list value") and whose
  `isImmutable()` is `true` without looking at the elements (ImmutableStarlarkList.java:25).
  starlark-rust lists are mutable until their heap freezes, so `cc_internal.freeze(list)` results
  failed depset's "depset elements must not be mutable values".
- Fix: `types/list/value.rs`: `ListData.immutable` flag (Debug output unchanged when unset);
  `check_can_mutate` fails with Java's text before the iteration check (Java's order), which
  covers `append`/`extend`/`insert`/`pop`/`remove`/`clear`, `x[i] = v` and `x += y`.
  `alloc_immutable_list(heap, elems)` (the empty list is the shared frozen empty list, Java
  `StarlarkList.empty()`), `list_is_immutable(value) -> Option<bool>` (frozen or flagged:
  `Some(true)`; other lists `Some(false)`; non-lists `None`); re-exported from
  `starlark::values::list`. Freezing turns a flagged list into an ordinary frozen list. Lists
  stay unhashable, as in Java ("Even a frozen list is unhashable").
- Users: blaze_starlark `list::list_immutable_copy_of` (`cc_internal.freeze`), immutability
  checks of depset elements.
- Test: `patch_0016_immutable_list`.

## 0017 — a function's defining module

- Gap: Bazel reads the module a Starlark function was defined in (net/starlark/java/eval/
  StarlarkFunction.java:195 `getModule`) and the module of the innermost Starlark function on
  the stack (Module.java:121 `ofInnermostEnclosingStarlarkFunction`, StarlarkThread.java:530),
  e.g. `BazelModuleContext.of(fn.getModule())`, `fn.getModule().getGlobal(fn.getName()) != fn`
  (CcStarlarkInternal.checkToplevel, StarlarkActionFactory.validateIsTopLevelStarlarkFunction).
  starlark-rust keeps a def's frozen module privately and exposes no frame functions.
- Fix: `eval/compiler/def.rs` `DefModule` (re-exported as `starlark::eval::DefModule`):
  `of_function(value)` for `def`/`lambda` values, `def_name(value)` (Java `getName`, "lambda"
  for lambdas), `codemap()`, `file_name()` (the compiled file name; identity: Bazel executes each
  compiled file once into one module), `is_frozen()`, `same_module(..)`, `get_global(name,
  eval)` (Java `Module.getGlobal`: a frozen module is read directly, a module still executing
  only through the evaluator executing its top level). `Evaluator::innermost_enclosing_def_module
  (depth)` walks the call stack from the top counting `def`s/`lambda`s, functions the optimizer
  inlined into a call site (from the frame span's inlined frames; `inlined_frame.rs`
  `to_inlined_frames` made `pub(crate)`, `cheap_call_stack.rs` `top_nth_frame_opt`), and the
  bottom frame while `eval_module` runs (Java's toplevel function); natives are skipped.
- Deviation: starlark-rust keeps `load` bindings among a module's names, so `get_global` finds
  loaded names (Java: file-local). For "is `fn` its own module's global `fn.getName()`" this
  cannot change the answer, since a loaded value was defined elsewhere.
- Users: blaze_starlark `defining_module` (module keys for blaze_packages
  `BazelModuleContext::of_filename`).
- Test: `patch_0017_def_module`.

## 0018 — immutable dicts

- Gap: Java `Dict.immutableCopyOf` (net/starlark/java/eval/Dict.java:495, via `copyOf(null, ..)`)
  makes a dict with the frozen `Mutability.IMMUTABLE` on any thread: every mutator calls
  Starlark.checkMutable first ("trying to mutate a frozen dict value"), and `isImmutable()` is
  `mutability().isFrozen()` (Dict.java:180), so keys and values are not looked at. Used by
  `cc_internal.freeze` for dicts.
- Fix: `types/dict/value.rs`: the mutable dict's payload is `MutableDictData { cell:
  RefCell<Dict>, immutable: Cell<bool> }` (was `RefCell<Dict>`; `Dict` itself is unchanged
  because `FrozenDictData` coerces to it). `DictMut::from_value` (`update`, `pop`, `popitem`,
  `setdefault`, `clear`, `|=`) and `set_at` (`d[k] = v`) fail with Java's text before the
  iteration check. `alloc_immutable_dict(heap, Dict) -> Value` (the empty dict is the shared
  frozen empty dict, Java `Dict.empty()`), `dict_is_immutable(value) -> Option<bool>` (frozen
  or flagged: `Some(true)`; other dicts `Some(false)`; non-dicts `None`); re-exported from
  `starlark::values::dict`. Freezing turns a flagged dict into an ordinary frozen dict; dicts
  stay unhashable. `refs.rs` drops its now unused `RefCell` import.
- Users: blaze_starlark `dict::dict_immutable_copy_of` (`cc_internal.freeze`).
- Test: `patch_0018_immutable_dict`.

## 0019 — named `default` in `dict.get` and `dict.setdefault`

- Gap: Java `Dict.get`, `Dict.pop` and `Dict.setdefault` declare `default` with `named = true`
  (net/starlark/java/eval/Dict.java:227, 260, 312), so `d.get(k, default = "")` works;
  starlark-rust made it positional-only for `get` and `setdefault` ("Found `default` extra named
  parameter(s) for call to function"). toolchains_llvm's `llvm_distributions.bzl:236` does
  `rctx.attr.sha256.get(key, default = "")` (workerd's LLVM toolchain repo).
- Fix: `types/dict/methods.rs`: drop `require = pos` from `default` in `get` and `setdefault`
  (`pop` already accepted it). `key` stays positional-only, as in Java.
- Test: `patch_0019_dict_named_default`.

## 0020 — Bazel 9.3.2 type syntax (`DialectTypes::ParseOnly`)

- Gap: `--experimental_starlark_type_syntax` defaults to true at 9.3.2
  (lib/packages/semantics/FlagConstants.java:36) and type checking to false, so
  BzlCompileFunction.java:199-214 parses every non-prelude .bzl with `allowTypeSyntax(true)`,
  `resolveTypeSyntax(false)`, `tolerateInvalidTypeExpressions(true)`: annotations are arbitrary
  expressions (net/starlark/java/syntax/Parser.java:1084 `parseTypeExprWithFallback` calls
  `parseTest`), the Resolver does not visit them (Resolver.java:874, 883, 1030) and the evaluator
  ignores them. starlark-rust's `ParseOnly` still required well-formed type expressions
  (`TypeExprUnpackP::unpack`) and resolved their identifiers (undefined names and locals were
  errors), and has no `cast`, `isinstance`, type alias or type parameter syntax.
- Fix (all only when `enable_types == ParseOnly`; `Disable` and `Enable` are unchanged):
  - `starlark_syntax/src/syntax/grammar_util.rs` `dialect_check_type`: no structural check.
  - `starlark/src/eval/compiler/scope.rs` `resolve_idents_in_type_expr`: not resolved
    (`ModuleScopeBuilder::resolve_type_exprs`).
  - `starlark/src/eval/compiler/module.rs`: annotations are not evaluated at compile time
    (`populate_types_in_stmt` only when `check_types`); `expr_for_type` already ignored them.
  - `starlark_syntax/src/syntax/parser_rd.rs`: `cast` and `isinstance` are keywords
    (Lexer.java:615): `cast(T, e[,])` parses to `e` (Parser.java:558, Eval.java:568),
    `isinstance(e, T[,])` is the resolver error "isinstance() is not yet supported"
    (Resolver.java:897), and neither is accepted as an identifier; `type X[T, ..] = T` at top
    level is a `pass` (Parser.java:1235, Resolver.java:623, Eval.java:322), inside a `def` the
    error "type alias statement not at top level" (Resolver.java:906); `def f[T, U](..)` type
    parameters are parsed and dropped (Parser.java:1255).
- A var statement (`x: T` without a value) was a "not ported" parse error here; patch 0030
  ports it. `...` stays accepted outside annotations (upstream behaviour for every
  non-`Disable` mode; Java: only inside type expressions). Doc comments (`#:`) are comments.
- Users: blaze_starlark `FileKind::dialect_with_options` / `eval::compile_with_options`
  (BZL_COMPILE's `shouldUseTypeSyntax`).
- Test: `patch_0020_bazel_type_syntax`.
- Amendment (with patch 0108's step): the constant `grammar_util::BLAZE_TYPE_SYNTAX_NOT_PORTED`
  (a prefix for type syntax not ported yet) is removed: since patch 0030 nothing produces it, and
  a name search over `crates/`, `third_party/` and `scripts/` found no user.

## 0021 — every binding of a frozen module

- Gap: Java `Module.getGlobals()` returns all global bindings; PackageFunction.java:1068 takes
  the BUILD prelude's (`_x` names and, since the prelude is compiled with `loadBindsGlobally`,
  load-bound names included). `FrozenModule::names()` lists public names only.
- Fix: `starlark/src/environment/modules.rs` `FrozenModule::names_any_visibility()`; values are
  read with the existing `get_any_visibility`.
- Test: `patch_0021_frozen_module_names_any_visibility`.

## 0022 — the extra value of a function's defining module

- Gap: 0017's `DefModule` identifies a module by its compiled file name, but Bazel executes one
  compiled .bzl into several modules (BzlLoadFunction.java:907-918: `KeyForBuild` /
  `KeyForBzlmod` and `KeyForBzlmodBootstrap` with different repo mappings), and reads the
  module's client data from the function itself (`BazelModuleContext.of(fn.getModule())`,
  lib/cmdline/BazelModuleContext.java:163-187).
- Fix: `environment/modules.rs`: `FrozenModuleData` keeps the frozen `extra_value` (also still
  on `FrozenModule`); `eval/compiler/def.rs` `DefModule::frozen_extra_value()`. For a function
  whose module still executes the caller reads `Evaluator::module().extra_value()`.
- Users: blaze_starlark `defining_module::module_extra_value_of_function` /
  `module_extra_value_of_innermost_enclosing_starlark_function`; blaze_packages
  `BazelModuleContext::of_function` / `of_innermost_bzl`; `Label()`.
- Test: `patch_0022_def_module_frozen_extra_value`.

## 0023 — error text for mutating a frozen list or dict

- Gap: Java `Starlark.checkMutable` (net/starlark/java/eval/Starlark.java) fails with "trying to
  mutate a frozen list value" / "... dict value"; starlark-rust says "Immutable" for values on a
  frozen heap (0016 and 0018 already use Java's text for flagged-immutable values). Needed by
  PackageFunctionTest.testPreludeSymbolCannotBeMutated. This is the part of queued patch 0010
  (error texts where a test needs them) for these two types.
- Fix: `types/list/value.rs` (`ListData::from_value_mut`, `FrozenListData::set_at`),
  `types/dict/refs.rs` (`DictMut::from_value`), `types/dict/value.rs` (`FrozenDictData::set_at`).
- Test: `patch_0023_frozen_mutation_text`.

## 0024 — a function's declaration position

- Gap: Bazel names where a function is declared in two errors (net/starlark/java/eval/
  StarlarkFunction.java:172 `getLocation`): "to avoid unintended retention of analysis data
  structures, the map_each function (declared at %s) must be declared by a top-level def
  statement" (analysis/starlark/Args.java:380, TemplateDict.java:72) and the same for
  `resource_set` (StarlarkActionFactory.java:1077). The position is the name of a `def` and the
  `lambda` keyword of a lambda (oracle: `cases.bzl:9:9` for a nested `def inner`, `:21:11` for
  `_lambda = lambda x: x`; crates/blaze_actions/tests/data/map_each_probe/expected.txt).
  starlark-rust keeps only `DefInfo::signature_span`, which for a lambda is the span of its
  parameters, and exposes neither.
- Fix: `eval/compiler/def.rs`: `DefInfo::declaration_span` (the name span of a `def`, the
  expression span of a `lambda`), passed to `Compiler::function` by `compiler/stmt.rs` and
  `compiler/expr.rs`; `DefModule::declaration_span(function) -> Option<FileSpan>`.
  `signature_span` is unchanged.
- Users: blaze_actions `analysis/starlark/args.rs` (`map_each` of `Args` and `TemplateDict`).
- Test: `patch_0024_def_declaration_span`.

## 0025 — immutable sets

- Gap: Java `StarlarkSet.immutableCopyOf` (net/starlark/java/eval/StarlarkSet.java:374, via
  `copyOf(null, ..)`) makes a set with the frozen `Mutability.IMMUTABLE` on any thread: every
  mutator calls Starlark.checkMutable first ("trying to mutate a frozen set value"), and
  `isImmutable()` is `mutability().isFrozen()` (StarlarkSet.java:187), so elements are not looked
  at. Used by `Type.SetType.copyAndLiftStarlarkValue` (lib/packages/Type.java:846). starlark-rust
  sets are mutable until their heap freezes, and a set on a frozen heap said "Immutable"
  (`ValueError::CannotMutateImmutableValue`) where Java says "trying to mutate a frozen set
  value" (the same gap 0023 closed for lists and dicts).
- Fix: `types/set/value.rs`: the mutable set's payload is `MutableSetData { cell:
  RefCell<SetData>, immutable: Cell<bool> }` (was `RefCell<SetData>`; `SetData` itself is
  unchanged because `FrozenSetData` coerces to it; Debug output unchanged when the flag is
  unset). `types/set/refs.rs`: `SetMut::from_value`, the only way to a mutable set (`add`,
  `clear`, `discard`, `pop`, `remove`, `update`; the operators `|`, `&`, `^`, `-` build new
  sets, and the `*_update` methods and in-place operators are queued patch 0007), fails with
  Java's text for a flagged set, before the iteration check (Java's order), and for a set on a
  frozen heap (was "Immutable"). `alloc_immutable_set(heap, values) -> Result<Value>` (same
  arguments as 0015's `alloc_set`: hashes each value, drops duplicates, keeps first-insertion
  order, fails on unhashable values), `set_is_immutable(value) -> Option<bool>` (frozen or
  flagged: `Some(true)`; other sets `Some(false)`; non-sets `None`); re-exported from
  `starlark::values::set`. Freezing turns a flagged set into an ordinary frozen set; equality
  and hashing are unchanged. `refs.rs` drops its now unused `RefCell` import. Not done: Java's
  shared `StarlarkSet.empty()` (an empty immutable set is a flagged set on the heap; the
  vendored crate has no static empty set, and identity is not observable from Starlark).
- Users: blaze_starlark `set::set_is_immutable` (`structs::is_immutable`), blaze_packages
  `types/type_.rs` (`string_set` values lifted by `Type::copy_and_lift_starlark_value`).
- Test: `patch_0025_immutable_set`.

## 0026 — fallible attribute access with the evaluator

- Gap: `StarlarkValue::get_attr` cannot fail or see the thread, but Bazel's
  `Structure.getValue(StarlarkSemantics, String)` throws (`ctx.fragments.cpp` when undeclared:
  "err has to declare 'cpp' as a required fragment ...", RuleContext.java:512) and reads the
  semantics (`--experimental_platforms_api` fields, `enableOnlyWithFlag`). Java
  `Starlark.getattr` (net/starlark/java/eval/Starlark.java:978) returns the default of
  `getattr(x, name, default)` only when the field is missing and propagates the error;
  `Starlark.hasattr` (Starlark.java:967) propagates it too. Blaze's `getattr(.., default)`
  returned the default (oracle: scripts/w4/scenarios/ctx-errors steps 2-3 fail).
- Fix: `values/traits.rs` `get_attr_fallible(&self, Hashed<&str>, &mut Evaluator) ->
  Result<Option<Value>>` (default: `get_attr_hashed`) and `has_attr_fallible(&self, &str, &mut
  Evaluator) -> Result<bool>` (default: `has_attr`); vtable entries (`layout/vtable.rs`);
  `Value::get_attr_fallible` / `has_attr_fallible` (methods first, as `get_attr`).
  `eval/compiler/expr.rs` `get_attr_hashed_raw` / `get_attr_hashed_bind` (used by `x.f`,
  `x.f(...)` and `x.f op= y`) call it; `compile_time_getattr` folds only methods now (a field
  may fail or depend on the thread). `stdlib/funcs/other.rs` `getattr` and `hasattr` call it
  and are no longer `speculative_exec_safe`.
- Rust callers of `Value::get_attr` (no evaluator) still get `get_attr`; a type that overrides
  the fallible form keeps `get_attr` consistent for the fields it can compute without a thread.
- Test: `patch_0026_fallible_attributes`.

## 0027 — `x[i]` and `in` with the evaluator

- Gap: Java `StarlarkIndexable.Threaded` (`getIndex` / `containsKey` with the StarlarkThread)
  lets `ctx.toolchains["//x:type"]` resolve the label against the innermost .bzl on the stack
  (StarlarkToolchainContext.java:106); starlark-rust's `at` / `is_in` get only a heap.
- Fix: `values/traits.rs` `at_with_eval` (default `at`) and `is_in_with_eval` (default `is_in`),
  vtable entries, `Value::at_with_eval` / `is_in_with_eval`; `bc/instr_impl.rs` `InstrArrayIndex`
  (also `x[i] op= y`) and `InstrIn` (now its own instruction, `in` and `not in`) call them.
  Compile-time folding only touches builtin values, which do not override them.
- Test: `patch_0027_index_and_in_with_evaluator`.

## 0028 — Java error locations

- Gap: several errors were located where Java does not locate them (checked against the oracle:
  crates/blaze_starlark/tests/data/locations/*.oracle.txt, recorded by
  `scripts/starlark-locations record`; 17 of 51 cases differed): an argument or recursion error
  of a `def` was reported as a builtin error at the call (Java: inside the callee's frame, at its
  declaration: StarlarkThread.push sets the frame location to StarlarkFunction.getLocation);
  `x[i] = v` and unpacking at the target's start (Java Eval.execAssignment: the `=`); a failed
  method lookup at the call's `(` (Java Eval.evalCall → evalDot: the `.`); `x.f op= y` at the
  operator (Java: the `.` for getattr/setField); an `if` condition at the `if`
  (the optimizer gave the condition the statement's span); `for` over a non-iterable at the
  `for` (Java Eval.evalAsIterable: the collection's start); a dict literal's bad key at the key
  (Java Eval.evalDict: the entry's `:`). The optimizer inlined calls to small frozen functions,
  so their errors were located at the call site with the callee missing from the traceback.
  `int("x")` failed with the lexer's `Parser` kind, which reads as a syntax error of the file.
- Fix: `eval/compiler/def.rs` `at_declaration` (argument binding and the recursion check, moved
  after binding as in StarlarkFunction.java:565-573); `compiler/stmt.rs`
  `IrSpanned<AssignCompiledValue>::located_at` (assignment and `for` targets), `if_stmt` keeps
  the condition's span, `AssignModifyLhs::Dot` carries the `object.field` span
  (`bc/compiler/assign_modify.rs`); `bc/compiler/stmt.rs` `write_for` uses an empty span at the
  collection's start (`FrameSpan::begin_point`); `bc/compiler/call.rs` `write_call_method`: the
  instruction's span is `object.method`, the frame keeps the call span, and
  `bc/instr_impl.rs` `call_method_common` / `call_maybe_known_method_common` locate the call's own
  errors at the call; `bc/compiler/expr.rs` dict keys at `FrameSpan::dict_colon`;
  `compiler/call.rs` does not inline; `types/int/int_or_big.rs` `from_str_radix` maps the lexer
  error to a value error. blaze_starlark maps spans to Java's token (`Location::bazel_position`).
- Remaining (pinned in `traceback_locations_test.rs` KNOWN_DEVIATIONS): calling a non-callable
  value, `f(*x)` with a non-iterable `x`, `f(**x)` with a non-dict `x`.
- Tests: `patch_0028_error_locations`; blaze_starlark `traceback_locations_test` (51 oracle
  cases), `traceback_test::argument_error_is_in_the_callee_frame`,
  `native_call_has_no_builtin_toplevel_frame`.

## 0029 — every unresolved name

- Gap: Java's Resolver reports every undefined name of a file (net/starlark/java/syntax/
  Resolver.java:941 `use`, errors collected and thrown together by Program.compileFile);
  `Evaluator::eval_module` stops at the first (`ModuleScopes::check_module_err`).
- Fix: `eval.rs` `starlark::eval::resolve_errors(&AstModule, &Globals) -> Vec<Error>`: the
  resolver run alone (a scratch `MutableNames` and `FrozenHeap`), every error in source order.
  `eval_module` is unchanged.
- Users: blaze_starlark `eval::resolve` (a syntax error list, Java's compile step).
- Test: `patch_0029_resolve_errors`.

## 0030 — var statements

- Gap: under type syntax Java parses `x: T` without a value as a VarStatement
  (net/starlark/java/syntax/Parser.java:1582): it binds `x` in the enclosing block
  (Resolver.java:562 createBindings) and executing it does nothing (Eval.java:324). 0020 made it
  a "not ported" parse error.
- Fix: `starlark_syntax/src/syntax/parser_rd.rs` parses it as `if 0: x = 0` whose condition, body
  and assignment carry the identifier's span (`AstStmtP::blaze_var_statement` in `ast.rs`
  recognizes that shape; no source text can produce it), so `x` is bound in the same block and
  never assigned (reads fail "referenced before assignment" until assigned). `validate.rs`
  allows it at top level. A non-identifier target fails with Java's "type annotations must have
  a single identifier on the left-hand side" (Parser.java:1586).
  `grammar_util::BLAZE_TYPE_SYNTAX_NOT_PORTED` is no longer produced (removed with patch 0108's
  step: no consumer named it any more).
- Users: blaze_starlark `syntax/resolver.rs` binds it (top-level rebinding, Java's "type
  annotation on 'x' may only appear at its first declaration").
- Test: `patch_0030_var_statement`.

## 0031 — cycle repr

- Gap: a list or dict met again while printing printed `[...]` / `{...}` (other types
  `<T...>`); Java prints `...` for every value (net/starlark/java/eval/Printer.java:191).
- Fix: `types/list/value.rs`, `types/dict/value.rs` and the default
  `StarlarkValue::collect_repr_cycle` (`values/traits.rs`).
- Test: `patch_0031_cycle_repr`.

## 0032 — string literal escapes

- Gap: Bazel's lexer (net/starlark/java/syntax/Lexer.java:322-404 `escapedStringLiteral`) reads
  `\0`..`\377` as one char 0..=0xFF ("octal escape sequence out of range (maximum is \377)" at
  the last digit above that) and rejects `\x`, `\u`, `\U`, `\N` and every other unknown escape
  ("invalid escape sequence: \q. Use '\\' to insert '\'.", at the char after the backslash,
  :402). starlark-rust accepted `\x41`, `\u0041`, `\U...`, octal escapes up to `\777`, and kept
  the backslash of an unknown escape (`"\q"` was two chars). It also dropped carriage returns
  inside string literals (Java keeps them), rejected a backslash before a lone CR (Java: line
  continuation), and read a raw literal's backslash-CRLF as backslash, CR, LF (an error in a
  single-quoted literal; Java: backslash-LF; a backslash-CR alone stays only on Java's quick scan
  of a single-quoted raw literal without backslash-CRLF, :463-474). An unclosed literal said "Parse error: unfinished string literal"
  (Java: "unclosed string literal", :301, at the opening quote). Non-ASCII chars of a literal
  (Latin-1 decoded source) were and are passed through unchanged.
- Fix: `starlark_syntax/src/lexer.rs`: `escape_bazel` (Java's switch, used by `string()` for
  non-raw literals; `escape` stays for f-strings, which Bazel's dialect disables),
  `BazelEscapeError`, `LexemeError::BlazeInvalidEscape` / `BlazeOctalOutOfRange` (Java's texts;
  spans at Java's positions), the raw-literal CR handling (`raw_literal_has_backslash_crlf`), CR
  kept in the slow path, `UnfinishedStringLiteral` text.
- Limitation: Java reports every lexer error of a file; starlark-rust stops at the first.
- Users: every BUILD/.bzl file; blaze_starlark `syntax::resolver` keeps the
  `stringLiteralsAreAsciiOnly` check (.scl).
- Tests: `patch_0032_lexer_escapes`; `java_recorded_latin1` (tests/data/escape_*.star against
  Bazel's interpreter, recorded with crates/starlark_conformance/java/StarlarkProbe.java);
  dialect `bazel_string_escapes`; blaze_starlark `traceback_test::non_ascii_columns_and_source_lines`
  (oracle).

## 0033 — case mapping and character predicates

- Gap: Bazel's string methods (net/starlark/java/eval/StringModule.java) are defined on the
  UTF-16 chars of the string, which in Blaze's internal strings are the bytes of the UTF-8:
  `upper`/`lower` are Guava `Ascii.toUpperCase/toLowerCase` (:174, :182); `capitalize` (:526) is
  `Character.toUpperCase(first) + Ascii.toLowerCase(rest)`; `title` (:542) uses
  `Character.isLetter/isUpperCase/isLowerCase/toLowerCase/toUpperCase` per char; `isalpha`,
  `isalnum`, `isdigit`, `islower`, `isupper`, `istitle` use the matchers `[a-zA-Z]`, javaDigit,
  `[a-z]`, `[A-Z]` (:757-878); `isspace` Guava `CharMatcher.whitespace()`. starlark-rust used
  Rust's Unicode case mapping and properties (`"aé".upper()` changed the bytes of `é`,
  `"aé".islower()` differed; oracle values in docs/research/07-byte-strings.md 2.3).
- Fix: `values/types/string/methods.rs`: the methods above follow Java; helpers `java_is_letter`,
  `java_is_upper_case`, `java_is_lower_case`, `java_to_upper_case`, `java_to_lower_case`,
  `java_is_digit`, `guava_is_whitespace`, `java_matches` (StringModule.matches). For
  U+0000..U+00FF (every char of an internal string) they are Java's `Character` table, checked
  against the JDK of Bazel's install base: `ÿ` U+00FF upper-cases to U+0178 and `µ` U+00B5 to
  U+039C, leaving Latin-1 as in Java; `ß` U+00DF stays `ß` (no one-char upper case); `ª`, `º`,
  `µ`, `ß` are lower case. Above U+00FF (not reachable from Blaze) the nearest Rust property
  stands in, and chars above U+FFFF (a surrogate pair in Java) are uncased non-letters.
- Tests: `patch_0033_case_mapping_and_predicates`; `java_recorded_latin1` (tests/data/
  latin1_chars.star: every Latin-1 char through 31 operations, against Bazel's interpreter);
  starlark_conformance `byte_strings::byte_string_cases_match_oracle` (oracle cases
  `upper_zh`, `lower_E`, `islower_ae`, `capitalize_zh`, `title_ete`).

## 0034 — the byte-strings flag; `strip` whitespace

- Gap: Java reads the semantics flag `-internal_bazel_only_utf_8_byte_strings`
  (StarlarkSemantics.java:267; Bazel sets it from `--internal_starlark_utf_8_byte_strings`,
  default true, BuildLanguageOptions.java:801) in two places: `StringModule.matcher` (:326; `strip`,
  `lstrip`, `rstrip` without `chars` remove ASCII whitespace, :206, when on and Latin-1
  whitespace, :196, when off) and `Json.decode`. starlark-rust has no semantics and stripped Rust
  whitespace (U+0085 and U+00A0, UTF-8 continuation bytes, were stripped; U+001C..U+001F were
  not).
- Fix: `eval/runtime/evaluator.rs`: `Evaluator::set_utf8_byte_strings(bool)` /
  `utf8_byte_strings()` (default true, Bazel's default). `values/types/string/methods.rs`:
  `strip`/`lstrip`/`rstrip` take the evaluator (no longer `speculative_exec_safe`: the result
  depends on the flag) and use `java_strip_matcher` / `java_strip_whitespace`.
- Users: blaze_starlark `eval` sets the flag from `StarlarkSemantics::utf8_byte_strings()` on
  every evaluator it creates; blaze_starlark `json.decode` reads it; starlark_conformance sets it
  per ScriptTest mode. Evaluators created elsewhere get Bazel's default.
- Tests: `patch_0034_strip_whitespace_flag`; `java_recorded_unicode_latin1_chars` (flag off,
  against Bazel's interpreter); ScriptTest_Latin1 string_misc.star:220-222.

## 0035 — string repr

- Gap: Java `Printer.escapeCharacter` (net/starlark/java/eval/Printer.java:239) escapes `"`,
  `\`, `\r`, `\n`, `\t` and other chars below 0x20 (as `\xNN`) and writes every other char
  as it is. starlark-rust also escaped DEL, U+0080..U+00FF (the non-ASCII bytes of every internal
  string: `repr("é")` came out as `"\xc3\xa9"`) and non-alphanumeric chars above (`\uNNNN`,
  `\UNNNNNNNN`). Affects `repr`, `str` of containers, `%r`, error messages that quote a string.
- Fix: `values/types/string/repr.rs` `need_escape` / `push_escape` (the vendored unit tests
  updated to Java's output).
- Users: blaze_starlark `printer::quote` already did the same for Blaze values (Label repr now
  calls it).
- Tests: `patch_0035_repr_escapes`; dialect `bazel_string_repr_escapes_only_control_chars`;
  `byte_string_cases_match_oracle` (`repr_e_ctl`, `str_list`, `pct_s_r`).

## 0036 — string repeat limit counts chars

- Gap: 0002 checked `"s" * n` against `i32::MAX` UTF-8 bytes; Java checks `s.length()` chars
  (EvalUtils.java:433 repeatString), which for an internal string is its byte count. Each
  non-ASCII char of an internal string is two UTF-8 bytes, so the limit and the message's
  length differed.
- Fix: `values/types/string/str_type.rs` `mul` counts chars (`fast_string::len`).
- Test: `patch_0036_repeat_limit_counts_chars`.

## 0037 — lexer whitespace

- Gap: starlark-rust lexed a tab between tokens as an error token ("tabs are not allowed": `x =\t1`,
  `x = 1\t# c`, a tab after a line continuation or inside brackets); Java ignores tabs, spaces
  and carriage returns between tokens (net/starlark/java/syntax/Lexer.java:824-828; inside
  brackets newlineInsideExpression, :191). Java rejects a tab anywhere in the indentation it
  scans (Lexer.computeIndentation, :217-220), which includes blank lines, lines holding only a
  comment and whitespace at the end of the file; starlark-rust only rejected tabs before a
  token. A lone carriage return (between tokens, in a comment, `\r\r\n`, inside brackets) was
  "invalid input"; Java skips it, and a comment runs to the line feed (scanToNewline, :555).
- Fix: `starlark_syntax/src/lexer.rs`: `Token::Tabs` is skipped in `next()`; `calculate_indent`
  remembers the first tab of the whole scan and fails at the position after it (Java's
  position) on every exit; `#[logos(skip r"\r")]`; the comment regex is `#[^\n]*` (a trailing CR
  of a CRLF line is still dropped from the content); `LexemeError::InvalidTab` has Java's text
  "Tab characters are not allowed for indentation. Use spaces instead.".
- Tests: `patch_0037_lexer_whitespace`; `java_recorded_interp` (tests/data/interp/lex_tab_*,
  lex_cr_*, recorded on Bazel's interpreter); `scripts/starlark/interp-diff binary` (the same
  cases as BUILD and .bzl files on the oracle and Blaze). Vendored test updated:
  `tests/uncategorized.rs` `test_tabs_fail`.

## 0038 — number literals

- Gap: `0b101` / `0B1` were binary literals; Bazel's lexer scans them (Lexer.java:945-953) and
  IntLiteral.scan rejects every `0` prefix but `0x`/`0o` ("invalid octal literal: 0b101 (use
  '0ob101')", IntLiteral.java:69-84). A float literal beyond the double range (`1e999`) was
  `+inf`; Java: "floating-point literal too large" (Lexer.java:1005-1008).
- Fix: `starlark_syntax/src/lexer.rs`: `RawBinInt` and a decimal with a leading 0 fail with
  `LexemeError::BlazeInvalidOctalLiteral` (Java's text, also for `01`, which was "integer cannot
  have leading 0"); a non-finite `Float` fails with `BlazeFloatTooLarge`.
- Tests: `patch_0038_number_literals`; interp cases lex_binary_literal*, lex_int_00,
  lex_float_too_large. Vendored golden `lexer_tests/int_lit` updated (binary literals removed,
  the leading-0 text).

## 0039 — `async` and `await`

- Gap: starlark-rust reserved `async` and `await`; Java's keywordMap (Lexer.java:569-599) has
  neither, so `async = 1` is valid in Bazel.
- Fix: `starlark_syntax/src/lexer.rs` `Token::Reserved` regex without them.
- Test: `patch_0039_async_await_identifiers`; interp case lex_async_ident.

## 0040 — no bytes literals in Bazel's dialect

- Gap: `b"abc"`, `br'..'`, `rb".."` were bytes literals; Bazel has no bytes type and its lexer
  reads `b` as an identifier followed by a string literal (Lexer.java:855-877), a syntax error.
- Fix: `starlark_syntax/src/dialect.rs`: `Dialect::enable_bytes_literals` (true in `Standard`,
  `Extended`, `AllOptionsInternal`: upstream behaviour). `lexer.rs`: when false, the prefix is an
  `Identifier` and the quote starts an ordinary (non-raw) string literal
  (`bytes_prefix_as_identifier`), exactly Java's token stream.
- Users: blaze_starlark `FileKind::dialect_with_options` sets it false for every file kind.
- Test: `patch_0040_no_bytes_literals`; interp cases lex_bytes_*.

## 0041 — string index clamping

- Bug: `convert_str_indices` returned `None` ("not found" / `False` / 0) when `start` was past
  the end or after `end`; Java StringModule.substringIndices (StringModule.java:111-126) clamps
  each index (EvalUtils.toIndex) and moves an end before the start to the start, so an empty
  needle is found there: `"abc".find("", 5)` 3 (was -1), `"abc".count("", 2, 1)` 1 (was 0),
  `"abc".startswith("", 5)` True (was False).
- Fix: `starlark_syntax/src/fast_string.rs` `convert_str_indices` is Java's algorithm and always
  returns `Some` (signature unchanged); `convert_str_indices_slow` is unused. Affects `find`,
  `rfind`, `index`, `rindex`, `count`, `startswith`, `endswith` and `s[a:b]` (same clamping as
  Java Starlark.slice for step 1).
- Test: `patch_0041_string_index_clamping`; interp case str_values (with every method's clamping).

## 0042 — `None` bounds in string slices

- Bug: `"abc"[None:2]` failed (the string fast path unpacked the bound as an int); Java
  Starlark.slice treats `None` as the default (Starlark.java:692, :698). Lists, tuples and the
  string stride path already did.
- Fix: `values/types/string/str_type.rs` `slice`.
- Test: `patch_0042_string_slice_none_bounds`; interp case str_values.

## 0043 — no `codepoints`

- Gap: strings had a `codepoints` method; Java's StringModule has none (`dir("")` differed and
  `"abc".codepoints()` was accepted).
- Fix: `values/types/string/methods.rs`: method removed; `iter.rs` `iterate_codepoints` unused.
- Test: `patch_0043_no_codepoints`; interp cases str_codepoints, str_values (`dir("")`).

## 0044 — `int()`

- Gap: `int()` returned 0 (Java: `x` is required, MethodLibrary.java:551-570); a string was
  parsed with base 0 (prefix inference) by default (Java: 10, so `int("0x10")` fails);
  `int("010", 0)` and `int("00", 0)` were 10 and 0 (Java: "cannot infer base when string begins
  with a 0"); `int("1_000")` was 1000 (num-bigint accepts `_`; Java's Long.parseLong /
  BigInteger do not). Texts were starlark-rust's.
- Fix: `values/types/int/globals.rs`: `x` required; `java_parse_int` ports StarlarkInt.parse
  (StarlarkInt.java:99-168) with its texts ("empty string", "invalid base N (want 2 <= base <=
  36)", "invalid base-N literal: \"s\"", "cannot infer base ..."), as value errors; "can't
  convert non-string with explicit base" (MethodLibrary.java:624). Digits are
  `Character.digit`, which for chars up to U+00FF (every char of an internal string) is ASCII
  only; chars above (Unicode digits Java accepts, unreachable from Blaze) are rejected.
  `StarlarkInt::from_str_radix` is unused.
- Test: `patch_0044_int_parse`; interp cases str_int_*, more_i_*, more_values.

## 0045 — `str.format` fields

- Gap: `"{!r}".format(1)` and `"{0!r}".format("a")` used Python's conversions; Java's
  FormatParser has none: the whole field (`!r`, `0!r`, `x!s`, `:d`) is the key, so these fail
  "Missing argument" (FormatParser.java:193 getFieldName). A field of digits and `-` is an index
  when Integer.parseInt accepts it (`{-0}` is index 0, `{-1}` fails "No replacement found",
  `{99999999999}` is a keyword), FormatParser.java:85-100.
- Fix: `starlark_syntax/src/dot_format_parser.rs`: `FormatParser::new` has no conversions;
  `new_with_conversions` (upstream) is used only for f-strings. `values/types/string/dot_format.rs`
  `format_capture` / `FormatArgs::by_index` take Java's numeric rule (i32 index). f-strings
  desugar to `.format`, so `eval/compiler/expr.rs` turns an f-string's `{!r}` field into `{}`
  with the argument `"%r" % (x,)` (`fstring_repr_fields`); f-strings are disabled in Bazel's
  dialect, this keeps upstream's.
- Tests: `patch_0045_format_fields`; interp cases str_format_*, more_f_*; vendored
  `dot_format_parser` tests (`test_parser_bazel_fields_have_no_conversions`) and
  `test_parse_format_one` updated, `format` doc example changed.

## 0046 — `strip(None)`

- Bug: `" a ".strip(None)` (and `lstrip`, `rstrip`) failed; Java's `chars` is String or
  NoneType, default None (StringModule.java:243-320).
- Fix: `values/types/string/methods.rs`: `chars: NoneOr<&str>`.
- Test: `patch_0046_strip_none_chars`; interp case str_values.

## 0047 — `...` only in type expressions

- Gap: with Bazel's type syntax (0020) `x = ...` and `def f(x = ...)` were accepted in .bzl
  files; Java's Parser rejects an ellipsis outside a type expression ("ellipsis ('...') is not
  allowed outside type expressions", Parser.java:775-778; insideTypeExpr is set by
  parseTypeExprWithFallback, :1084-1095, and cleared, not restored, after it). Found by
  `scripts/starlark/interp-diff binary` (oracle rejects the .bzl).
- Fix: `starlark_syntax/src/syntax/parser_rd.rs`: `in_type_expr` set by `parse_type_expr`; an
  `Ellipsis` atom under `type_syntax` outside it is an error (recorded, parsing continues, as in
  Java). `DialectTypes::Disable` (validate.rs) and `Enable` are unchanged.
- Test: `patch_0047_ellipsis_only_in_type_expressions`; interp-diff cases lex_ellipsis,
  lex_ellipsis_in_type, lex_ellipsis_default (.bzl packages).

## 0048 — `cast` and `isinstance` in call arguments

- Bug: under type syntax a call argument starting with `cast` / `isinstance` was parsed as a
  call of a name (`parse_argument` consumed the identifier before 0020's keyword check), so
  `print(cast(int, 3))` failed "Variable `cast` not found" (Bazel prints 3) and `f(cast = 1)` was
  a named argument; `load(":x.bzl", cast = "y")` bound `cast`. In Java both words are keywords
  (Lexer.java:615) and parseArgument / parseLoadStatement expect an IDENTIFIER.
- Fix: `starlark_syntax/src/syntax/parser_rd.rs` `parse_argument` and `parse_load_symbol` take the
  identifier path only when `at_type_keyword()` is `None`.
- Test: `patch_0048_type_keywords_in_arguments`; interp-diff cases lex_cast_argument,
  lex_cast_named_argument (.bzl packages).

## 0049 — Bazel's spelling suggestions

Task: Starlark core-language error texts (docs/decisions.md 2026-11-19: ported where Bazel's tests
and users read them).

- Gap: starlark-rust's `did_you_mean` used strsim Levenshtein with a 1/2 distance limit, case
  sensitive, and the first minimum in its own order. Java `SpellChecker.suggest`
  (net/starlark/java/spelling/SpellChecker.java:89) lowers both sides (`String.toLowerCase`),
  limits the distance to `min(5, (len+1)/2)`, keeps the first strictly better candidate in the
  order it is given, and Resolver.use passes a `HashSet` (Resolver.java:1266 getAllSymbols), so
  ties go to the first in Java's hash-set order.
- Fix: new module `starlark::errors::spell_checker`: `edit_distance`, `suggest`, `did_you_mean`
  (Java's), `java_string_hash_code`, `java_hash_set_order` (bucket = spread hash & (capacity-1),
  capacity 16 doubled above 3/4 full, insertion order within a bucket; a bucket of 8+ that Java
  turns into a tree is not modelled).
- Users: 0050, 0051 (attributes), 0052 (keyword arguments).
- Test: `patch_0049_spell_checker` (Java SpellCheckerTest's cases); the module's unit tests.

## 0050 — name resolution texts

- Gap: "Variable `x` not found[, did you mean `y`?]" (Java: "name 'x' is not defined" and
  " (did you mean 'y'?)", Module.java:256, Resolver.java:950); "Local variable `x` referenced
  before assignment" for locals and globals (Java: "%s variable '%s' is referenced before
  assignment.", Eval.java:825, scope `local`/`global`).
- Fix: `eval/compiler/scope.rs` `ScopeError::NameNotDefined`, candidates in Java's order
  (locals, globals/predeclared/universe, file globals) through `java_hash_set_order`;
  `eval/runtime/evaluator.rs` `EvaluatorError::VariableReferencedBeforeAssignment`. Java says
  `cell`/`free` for a captured variable; starlark-rust's slots do not record it (`local`).
- Users: blaze_packages `builtins::env::undefined_variable_name` parses this text (it still
  expects the old one: see the task report).
- Test: `patch_0050_name_errors`; interp cases err_res_undefined*, err_res_*_before_assign.

## 0051 — value and builtin error texts

- Gap: starlark-rust's texts for every failing operation ("Operation `+` not supported for types
  `int` and `string`", "Index `5` is out of bound", "Key `"b"` was not found", "Value of type `list`
  is not hashable", "Object of type `int` has no attribute `foo`", "Unpacked 2 values but
  expected 3", "This operation mutates an iterable for an iterator while iterating.", ...).
- Fix (Java site at each change):
  - `values/error.rs`: `ValueError::Bazel(String)`; `unsupported_owned` maps its operation names
    to Java's texts (EvalUtils.binaryOp/unaryOp/index, Starlark.compareUnchecked/slice/
    toIterable/getStarlarkCallable, setField, `len`'s parameter check);
    `ValueError::bazel_no_attr` ("'T' value has no field or method 'x'" + suggestion over the
    sorted `dir`), used by `get_attr_error`, the compiled `.` and `getattr`;
    `ControlError::NotHashableValue` "unhashable type: 'T'".
  - `values/index.rs`: `java_to_int` (Starlark.toInt: "got T for WHAT, want int", "got N for
    WHAT, want value in signed 32-bit range"), `java_sequence_index` (EvalUtils.getSequenceIndex);
    sequence/string/list indices, slice bounds and step use Java's names.
  - `eval/bc/instr_impl.rs` sequence assignment (Eval.assignSequence; strings are not
    iterable here), `eval/compiler/expr.rs` duplicate dict key.
  - Mutation during iteration: "T value is temporarily immutable due to active for-loop
    iteration" (list, dict, set).
  - `dict[k]` of an unhashable key is "key [] not found in dictionary" (Dict.getIndex).
  - `values/types/string/interpolation.rs` `percent`: Java's Printer.formatWithList (its order
    of checks and texts); `dot_format.rs` `format`: Java's FormatParser.
  - Builtins: `float()` (MethodLibrary.floatForStarlark with Java's `Double.parseDouble`
    grammar: whitespace, `d`/`f` suffixes, hex floats), `range()` (Java's size check, `step
    cannot be 0`; `Range::length` in 64-bit arithmetic as RangeList), `min`/`max`, list
    `index`/`remove`/`pop`, dict `pop`/`popitem`/`update`/`dict()` (Dict.update's texts), str
    `index`/`rindex`/`partition`/`rpartition`, shifts (`toInt("shift count")`, "negative shift
    count: N", checks before the zero shortcut), repeat counts (`toInt("repeat")`).
  - Semantics the texts depend on: `list += x` extends only for a list (Eval.inplaceBinaryOp;
    otherwise the binary `+` and its error); list/tuple comparison tests element equality first
    (Sequence.compare), so `(None,) < (None,)` is False.
- Not done: Java's TimSort comparison order in `sorted` (which pair fails first), `RangeList`
  slices in 64-bit arithmetic (range.star:41-49), "cell"/"free" scopes.
- Test: `patch_0051_value_errors`; interp cases err_op_*, err_ix_*, err_hash_*, err_mut_*,
  err_call_* (java_recorded_interp).

## 0052 — call argument errors

- Gap: one argument binder with its own texts ("Missing parameter `b` for call to `f`", "Found 1
  extra positional argument(s) for call to ...", "Argument `a` occurs more than once", "Wrong
  number of positional arguments, expected 1, got 2", "Type of parameter `x` doesn't match,
  expected `str`, actual `int (repr: 1)`"); parameter names of the core builtins differed from
  Java's (`len(a)`, `int(a)`, `list.append(el)`, `range(a1, a2)`, `str.find(needle)`, ...).
- Fix:
  - `eval/runtime/params/spec.rs`: `ParametersSpec::java_argument_error` replays Java's argument
    processing (Eval.evalCall order: positional, named, `*args`, `**kwargs`; then the callee's
    `call`) for a failed call and returns Java's first error, in StarlarkFunction's wording for
    a `def`/`lambda` (`java_def_name`, set by `InstrDefImpl`) and BuiltinFunction's otherwise;
    `*args`/`**kwargs` value errors (Eval.java:735-754).
  - `__derive_refs/parse_args.rs` + starlark_derive `render/fun.rs`: the positional-only fast
    path of `#[starlark_module]` functions reports through the same diagnosis.
  - `values/unpack.rs` `BazelParamTypeError`: "in call to F(), parameter 'P' got value of type
    'T', want 'W'" (the function filled in by `NativeFunc::invoke` / `NativeMeth::invoke`);
    `java_allowed_types` gives `W` from the parameter's type (Java's order for the core
    builtins whose order differs; otherwise `NoneType` last); an int beyond int32 is Java's
    `toInt` text; `java_check_iterable` for the parameters Java declares `StarlarkIterable`
    (`all`, `any`, `sorted`, `reversed`, `list`, `tuple`, `set`, `list.extend`, `str.join`);
    `str.join` element text; `startswith`/`endswith` element text (Sequence.cast); `key=None`
    accepted by `sorted`/`min`/`max` (Java: callable or NoneType); `range`'s parameters.
  - Java's parameter names for the core builtins (each renamed parameter is bound to its old
    variable name on the first line of the body).
- Not done: Java checks a builtin's argument types while binding (before arity errors);
  starlark-rust after; `print(sep=)`; the `callable` type check of `key`; a positional argument
  from `*args` that rebinds a named one is accepted by Java (StarlarkFunction.addPositionalArg)
  and rejected here.
- Test: `patch_0052_argument_errors`; interp cases err_def_*, err_call_*.

## 0053 — lexer texts

- Gap: "Parse error: invalid input `$`", "Parse error: incorrect indentation" (at the previous
  line's end), "Parse error: cannot use reserved keyword `import`", `0x`/`1e`/`0o9` lexed as two
  tokens.
- Fix: `starlark_syntax/src/lexer.rs`: Java's texts (Lexer.java:876 "invalid character: 'c'",
  :256 "indentation error" at the last char of the indentation, Parser.java:425 forbidden
  keywords); `Token::BlazeBadNumber` for the number literals Java's lexer rejects ("invalid hex
  literal", "invalid binary literal", "invalid base-8 integer literal: 0o9", "invalid float
  literal"), at the literal's start.
- Test: `patch_0053_lexer_errors`; interp cases err_lex_*, lex_*.

## 0054 — parser texts

- Gap: "Parse error: unexpected X, expected Y".
- Fix: `starlark_syntax/src/syntax/parser_rd.rs`: `error_expected` prints Java's
  `syntax error at 'TOKEN': expected KIND` (Parser.java:334; `tokenString`: a string literal's
  value in double quotes, identifiers and numbers by value, `Double.toString` for floats, else
  TokenKind's text; "indentation error" at an unexpected indent); `expect_java`/`error_java` for
  Java's context messages: list (`expected ',', 'for' or ']'`), comprehensions (`expected ']',
  'for' or 'if'`), call arguments (`expected ,`), load (`expected at least one symbol to load`,
  `expected string`, `expected either a literal string or an identifier`), conditional (`missing
  else clause ...` at the expression), generator expressions, implicit string concatenation,
  `expected an indented block`, non-associative comparisons.
- Limitation: Java's parser recovers and reports every syntax error of a file (plus the
  resolver's errors on the recovered tree, e.g. "contains syntax errors"); starlark-rust's stops
  at the first. Porting it means porting Java's Parser recovery (syncTo/syncPast, error
  expressions) into parser_rd.rs and resolving the partial tree. The first error equals Java's
  in every recorded case but four (a lone backslash twice, an f-string, `x ==` at end of file:
  tests/data/interp/KNOWN_DIFFERENCES).
- Test: `patch_0054_parser_errors`; interp cases err_parse_*.

## 0055 — static-check texts

- Gap: starlark-rust's texts for checks Java's Resolver/Parser make ("positional argument after
  non positional", "repeated named argument", "Parameter after kwargs", "`for` cannot be used
  outside `def` in this dialect", "left-hand-side of assignment must take the form ...",
  "unparenthesized tuple with trailing comma", "type annotations are not allowed in this
  dialect", ...).
- Fix: `syntax/call.rs` (Resolver.java:708 visit(CallExpression), Java's order), `syntax/def.rs`
  (Resolver.java:1049 parameter order and duplicates, bare `*`), `syntax/validate.rs` (top-level
  `for`/`if`, `break`/`continue`, `return`, `load` placement, `...`), `syntax/grammar_util.rs`
  ("cannot assign to 'EXPR'" with the source text standing in for Java's NodePrinter, augmented
  assignment at the operator, trailing comma at the next token, "syntax error at ':': type
  annotations are disallowed" at the `:`/`->`).
- Test: `patch_0055_static_errors`; interp cases err_res_*, err_parse_*.

## 0056 — sorted, min, max, range slices, duplicate keywords

- Gap: `sorted` used Rust's `sort_by`, which compares other pairs than Java's TimSort (the first
  pair that cannot be compared names the error: Bazel says "string <=> int" where Blaze said
  "int <=> string") and panics on the inconsistent order a failed comparison leaves
  (`sorted` of 80 mixed values crashed the probe); `min(..., key=)` compared the kept key with
  the new one (Java's `Stream.max` with `ORDERING.reverse()` compares the new one first);
  `key=` of sorted/min/max accepted any value and failed late ("'int' object is not
  callable"); a range slice whose step times the range's step leaves 32 bits failed with
  "Integer overflow" (Java: one element); a name given twice to a builtin's `**kwargs` said
  "Argument `a` occurs more than once".
- Fix: `stdlib/funcs/java_timsort.rs` (new: java.util.TimSort, stopping at the comparator's first
  error) used by `sorted` with Java's reversed comparator for `reverse=True`
  (MethodLibrary.java:277); `min_max.rs` (MethodLibrary.java:119 findExtreme);
  `values/unpack.rs` `java_check_callable_or_none` ("in call to sorted(), parameter 'key' got
  value of type 'int', want 'callable or NoneType'", BuiltinFunction.java:404 checkParamValue);
  `range_type.rs` slice (RangeList.java:182 getSlice: 64-bit step, clamped, 32-bit `at`);
  `arguments.rs` `FunctionError::RepeatedKwarg`, named by the builtin in
  `BazelParamTypeError::with_function` (BuiltinFunction.java:343 addNamedArg).
- Test: interp cases err_call_sorted_mixed*, err_call_sorted_key_mixed_long,
  err_call_sorted_reverse_mixed, err_call_min_*, err_call_max_key_mixed,
  err_call_sorted_key_noncallable, err_call_dict_dup_*, range_slice_overflow,
  sorted_large_stable (recorded on Bazel). The unit test `java_timsort::tests::sorts_stably`
  does not run in the workspace (vendored crate).

## 0057 — `load()` of a missing symbol

- Gap: `load(":a.bzl", "fooo")` failed with "Module has no symbol `fooo`, did you mean `foo`?",
  and loading a name the loaded file only binds by its own `load` with "Module symbol `foo` is
  not exported" (review 2026-11-25-loading-2 F1).
- Fix: `environment/modules.rs` `load_symbol` (Java Eval.java:261 execLoad): the loaded file's
  global (any visibility, not a `load` binding, Java `Module.getGlobal`), else
  `file 'M' does not contain symbol 'S'` + `SpellChecker.didYouMean` over the file's globals in
  binding order (`FrozenModule::java_globals`, Java `Module.getGlobals().keySet()`; `M` as
  written in the load statement). The names a module binds by `load` are recorded
  (`Module::add_load_bound_name`, `FrozenModuleData::load_bound`): Bazel's load bindings are
  file-local (Resolver.java:1170; only the BUILD prelude binds them globally, and no `load`
  reads the prelude's key). `eval/compiler/module.rs` locates the error one char after the start
  of the original name's string literal (Parser.java:1442/1460). `CannotImportPrivateSymbol`
  carries Java's text (Resolver.java:610; Java's resolver reports it first).
- Test: `patch_0057_load_missing_symbol`; oracle probes in the loading-fix-1 report.

## 0058 — parameter type errors: Java's allowed types

- Gap: the "want '...'" part of "in call to F(), parameter 'P' got value of type 'T', want '...'"
  was derived from starlark-rust's parameter type (0052), which does not keep Java's
  `@Param(allowedTypes)` order or names (`sequence` for a `list | tuple` parameter, Bazel's class
  names) (review 2026-11-25-loading-2 F6).
- Fix: `values/java_param_types.tsv` lists `ParamDescriptor.getTypeErrorMessage` for every
  `@StarlarkMethod` parameter of Bazel 9.3.2 (receiver `@StarlarkBuiltin` name, method,
  parameter, text; `-` for an `Object` parameter), computed by Bazel's own classes from the
  oracle's `A-server.jar` (`scripts/java-param-types/run`). `values/unpack.rs`
  `java_param_type_error_message` takes the receiver's entry (methods: `NativeMeth::invoke`
  passes the receiver's `type()`), else the text all of Bazel's methods of that name agree on,
  else 0052's derivation (a builtin Bazel does not have, or an `Object` parameter).
- Limitation: Java checks named arguments in the order of the call (BuiltinFunction.java:376
  addNamedArg); the derived unpacking checks them in the order of declaration, so a call with
  two ill-typed arguments can name the other one.
- Test: oracle probes in the loading-fix-1 report.

## 0059 — no `[]` on builtin functions

- Gap: `list[int]` and `set[int]` evaluated to starlark-rust type values; Bazel 9.3.2 fails with
  "type 'builtin_function_or_method' has no operator [](builtin_function_or_method)" (oracle
  probe q89 of the loading-fix-1 report). Bazel does not evaluate type expressions (patch 0020).
- Fix: `values/types/function.rs` `NativeFunction::at` is Java's unsupported-index error for
  every builtin (EvalUtils.index); `TypeCompiled::type_list_of`/`type_set_of` kept, unused.
- Test: `patch_0059_builtin_has_no_index`.

## 0060 — comparison nesting guard

- Gap: comparing nested values deeper than 200 levels (debug builds) or 3000 (release) failed
  with "Too many recursion levels"; Java has no limit (Bazel 9.3.2 compares two 5000-deep lists
  with `==`, oracle probe q87; at 5000 `<` overflows the JVM stack and crashes Bazel, q88).
- Fix: `values/stack_guard.rs` `MAX_RECURSION = 20000` in every build: deep enough for what Bazel
  accepts, still a clean error instead of a native stack overflow on Blaze's 256 MiB evaluation
  stack (`blaze_starlark::eval::EVAL_STACK_SIZE`). PORT: the depth where Java gives up depends on
  the JVM's stack; Blaze answers some comparisons Bazel crashes on.
- Test: `patch_0060_deep_comparison` (15000 levels, `==` and `<`, on a 256 MiB stack).

### 0058, round 2 (review loading-2 round 2, R2)

- The table is printed by calling Bazel's code: `ParamTypes.java` reaches the package-private
  `MethodDescriptor.of` and `ParamDescriptor.getTypeErrorMessage` / `getAllowedClasses` by
  reflection, for every class of the server jar with Starlark methods found as
  `CallUtils.buildStarlarkClassDescriptor` finds them (`Class.getMethods()`, so a method a
  builtin class inherits from an unannotated base, as `repository_ctx` and `module_ctx` from
  `StarlarkBaseExternalContext`, is listed under that class). 1,328 rows (the 1,213 of round 1,
  unchanged, plus 115 inherited ones).
- A function call (no receiver) takes the row of receiver `""` (Java's global functions) before
  the "all rows agree" rule: `configure_features(requested_features=)` is `list`.
- Test: `blaze_sky_top` `tests::java_param_types_test` walks every builtin Blaze registers in its
  BUILD, .bzl, MODULE.bazel, builtins and .scl environments (with namespaces and methods
  reachable from them) and requires each typed parameter to have its row or a reasoned
  exception.

### 0060, round 2

- The guard also stops while less than 1 MiB of the current thread's stack is left (glibc
  `pthread_getattr_np`, declared directly; Blaze runs on Linux x86-64 only): Blaze's
  execution-phase evaluator threads have 16 MiB and its gRPC command threads 8 MiB or more, and
  comparison and hashing run there too. Hashing a value is guarded as comparison is (a nested
  tuple's hash recurses).
- Test: `patch_0060_guard_follows_the_thread_stack`.

## 0061 — call-site error locations

- Gap (review loading-2, findings N1 and the three traceback items): Java's `Eval.evalCall`
  looks the callee up before evaluating any argument and fails "'T' object is not callable" in
  the caller; it binds the arguments of a call with named or `*`/`**` arguments with
  `ArgumentProcessor.addPositionalArg` / `addNamedArg`, whose errors leave `evalCall` without a
  location, so the innermost enclosing node that sets one gives it (an assignment's operator, a
  `for` statement's or comprehension clause's `for`, a dict comprehension value's `:`; the `.`
  of `x.f op= y`), else the frame keeps the `(`; `*x` and `**x` fail in the caller at the
  `*`/`**`. starlark-rust located all of these at the `(` with the callee's frame
  (`Error in 1:`, `Error in len:` for `len(*1)`).
- Fix: `eval/runtime/java_call.rs` (new): `JavaCallSpans` (handler, `*`, `**`, positional-only)
  attached to each call expression's `FrameSpan` by the compiler (`Compiler::java_handler`, set
  around assignment right-hand sides, `for` bodies, comprehension clauses and dict values, reset
  in function bodies); `Evaluator::with_call_stack` relocates an error the first time the call
  stack is captured: a binding error (`FunctionError::JavaBinding` from 0052's replay,
  `BazelParamTypeError`, `RepeatedKwarg`, or a host builtin's
  `starlark::values::bazel_argument_binding_error`) gets the handler as the callee's call site,
  a `*`/`**` error (`FunctionError::JavaStar`/`JavaStarStar`) or a non-callable callee
  (`JavaNotCallable`, the default `StarlarkValue::invoke`) loses the callee's frame and is
  located at the `*`/`**`/handler. `starlark_syntax` `Error::call_stack_mut`, `replace_span`.
- Limitations: without a handler Java keeps the frame's last location, which is the `(` of the
  last call evaluated before the error; Blaze uses this call's `(`. Equal for a binding error
  whose arguments contain no call (the call sets its own `(` first); different for a
  non-callable callee in an expression statement (Java shows the previous call's `(`, oracle
  probe t08). Java checks callability
  before evaluating the arguments; Blaze evaluates them first (only an argument that itself
  fails tells the difference).
- Test: oracle probes t01-t26 of the loading-fix-2 report; `traceback_locations_test`.

## 0062 — argument checks in Java's order

- Gap (review loading-2, finding N2): `len(1, 2)` reported the arity; Java checks the bound
  argument's type first (`fastcall`/`addPositionalArg` before `call`), and checks named arguments
  in the order of the call, where starlark-rust unpacks in the order of declaration.
- Fix: `values/types/function.rs` `java_argument_order`: when a native function or method failed
  with an arity/missing-argument error (`FunctionError::Bazel` of 0052's `call`) or a parameter
  type error, the first argument, in Java's order (positional, then named as written), whose
  value is none of the parameter's allowed classes (`values/unpack.rs` `java_param_accepts`, from
  0058's table; the documented derived type where the table has no row) gives Java's type error
  (`NativeFunction::invoke`, frozen native calls, bound methods, known methods).
- Limitation: an unexpected or repeated keyword raised by binding is not reordered against the
  type checks of earlier arguments.
- Test: oracle probes t12-t15 of the loading-fix-2 report.
- Round 2 (review query-2, item 2): the table's class names are matched against Starlark type
  names, which differ for a Java interface: `CqueryNode` (cquery's `build_options(target)`,
  `providers(target)`) is implemented by every configured target class, whose type is `Target`.
  `java_param_accepts` maps `CqueryNode` to `Target` (`BLAZE PATCH 0062 (round 2)`).
- Test (round 2): configured_query_test#test_starlark_build_options_invalid_arg
  (`build_options(target, 'blah')`: Java's arity text).
- Round 3 (query-4): the table's other Java class names that are not Starlark type names.
  `StarlarkValue` is every value but a string or a bool (Java's `String` and `Boolean` are not
  `StarlarkValue`s); `iterable` (Java's `StarlarkIterable`) and `Iterable` (`java.lang.Iterable`)
  are a list, tuple, dict, set or range (round 1 also accepted a depset, which Java's
  `Depset` is not). The provider interfaces are the embedder's: `register_java_interface_matcher`
  takes a `JavaInterfaceMatcher` (`fn(&str, Value) -> Option<bool>`, `None` for a name it does
  not know), and Blaze registers one in `blaze_analysis::starlark::install_hooks` for `Info`,
  `NativeInfo`, `Provider` and `structure` (`blaze_analysis::info::java_interface_matcher`).
  Rows: `cc_common.*(cc_toolchain: Info)`, `java_common.*(java_toolchain, plugin_info: Info)`,
  `java_common.check_provider_instances(provider_type: Provider)`,
  `proto.encode_text(x: structure or NativeInfo)`, `cc_internal.freeze(value: StarlarkValue)`,
  `repository_ctx.download(url: string or Iterable)` and the `module` / override `Iterable`s.

## 0063 — key-tracking immutable dicts

- Gap: Java `Dict.Builder.buildImmutableWithKeyTracking` (net/starlark/java/eval/Dict.java:532)
  makes an `ImmutableKeyTrackingDict` (Dict.java:789): an immutable dict whose overridden
  `containsKey`, `get`, `keySet` and `entrySet` record the keys accessed (present keys only).
  `StarlarkRuleContext.var()` builds `ctx.var` this way when required config fragments are
  tracked, and `lookedUpVariables()` reports the `--define` variables a rule read
  (`cquery --show_config_fragments`).
- Fix: `types/dict/value.rs`: `MutableDictData` gets `accessed_keys: RefCell<Option<Vec<usize>>>`
  (indexes of the keys, in order of first access; `Some` for a key-tracking dict), and the
  `DictLike` trait two hooks (`record_key_index_access`, `record_all_keys_access`, no-ops for
  other dicts). Recorded as Java does: `in` (`is_in`), `d[k]` (`at`) and `d.get(k)` record the key
  when present; iteration (`iterate`, Java `iterator()` = `keySet()`), `repr`/`str` (Java
  `printList(entrySet())`), `d | x` and `x | d`, `x |= d`, `x.update(d)`, `dict(d)` (Java copies
  through `entrySet()`) and `f(**d)` (Java iterates `entrySet()`) record every key. `keys()`,
  `items()`, `values()` and `len` record nothing (Java reads `contents` directly). Round 2:
  `x == d` with the tracking dict on the right is Java's `x.contents.equals(d)`: an `ImmutableMap`
  left side (`java_contents_immutable`) records every key (`entrySet()`), a mutable left side of
  the same size records `d.get(k)` for its own keys in order up to the first mismatch
  (`AbstractMap.equals`), different sizes record nothing; `d == x` records nothing.
  `alloc_immutable_key_tracking_dict(heap, Dict) -> Value`, `dict_accessed_keys(value) ->
  Option<Vec<Value>>` (Java `getAccessedKeys`), `dict_record_all_keys_accessed(value)`; re-exported
  from `starlark::values::dict`. `dict.get`'s receiver is a `Value` (was `DictRef`). Freezing
  drops the tracking (Java reads the keys before the context is closed).
- Native readers: a native that reads a dict through `DictRef` does not record by itself; Blaze
  calls `dict_record_all_keys_accessed` in every native that ports a Java `entrySet()`/
  `keySet()`/`iterator()` read (`Dict.cast`, `Type.DictType.convert`, `json.encode`, ...), and
  blaze_sky_top's `whole_dict_readers_test` fails on a new reader that neither records nor is
  listed with a reason. An empty key-tracking dict is not the shared empty frozen dict (Java's
  builder makes a new dict too).
- Users: blaze_analysis `starlark_rule_context::get_var` / `looked_up_variables`; the native
  readers above.
- Test: `patch_0063_key_tracking_dict`; blaze_sky_top `starlark_ctx_var_read_whole_by_natives`
  and `whole_dict_readers_test`.

## 0064 — the running evaluator's `extra`

- Gap: Java's `Starlark.str(x, semantics)` passes the converting thread's semantics to the value
  (`Label.str`: `--incompatible_unambiguous_label_stringification`); starlark-rust's
  `collect_str` has no evaluator.
- Fix: `eval/runtime/evaluator.rs`: a thread-local holds the `extra` of the evaluator running
  `eval_module` or `eval_function` (a guard sets it on entry and restores the previous one on
  return or unwinding, so nested evaluations see their own); `eval::with_current_extra(f)` gives
  it to `f` (`None` outside an evaluation).
- Users: blaze_starlark `label.rs` (`Label.str` reads the `ThreadContext`'s semantics).
- Test: `patch_0064_current_extra`.


## 0065 — function parameters, docstrings and frozen globals for `starlark_doc_extract`

- Gap: Java's `starlark_doc_extract` reads a function's parameters and documentation
  (`StarlarkFunction.getParameterNames`, `getNumOrdinaryParameters`,
  `getNumKeywordOnlyParameters`, `hasVarargs`, `hasKwargs`, `getDefaultValue`,
  `getDocumentation`) and a module's raw docstring and globals; starlark-rust exposes none of
  them.
- Fix: `eval/compiler/def.rs`: `DefParameterRole`, `DefParameter`, `DefModule::def_parameters`
  (Java's order: ordinary, keyword-only, `*args`, `**kwargs`), `DefModule::def_docstring` (the
  raw docstring) and `DefModule::frozen_globals`; `eval/runtime/params/spec.rs`:
  `blaze_java_parameters`; `FrozenModule::raw_docstring`; re-exports in `eval.rs`.
- Users: crate `blaze_starlarkdocextract` (`starlark_function_info_extractor.rs`,
  `module_info_extractor.rs`).
- Test: through the ported `StarlarkFunctionInfoExtractorTest` and `ModuleInfoExtractorTest`
  (written by the implementer of `sweep-2`; entry added by root from its notes).

## 0066 — native callables with a location

- Gap: Java's `StarlarkThread.push(fn)` gives a frame the callable's `getLocation()`. Most
  builtins have `Location.BUILTIN` (no frame line; the error reads `Error in NAME: ...`), but a
  provider (`StarlarkProvider.getLocation`, its raw constructor) is at its `provider(` call, and
  an exported symbolic macro at its export. Oracle (Bazel 9.3.2): `P = provider(fields = ["a"])`
  then `P(c = 1)` prints a frame `File "t.bzl", line 1, column 13, in P` with the definition's
  source line, then `Error: got unexpected field 'c' in call to instantiate provider P`; with an
  `init` that fails, the provider's frame stands between the caller and the init function.
  starlark-rust's call stack had no location for a native callable: Blaze printed
  `Error in P: ...` and `File "<builtin>", in P`.
- Fix: `values/traits.rs` `StarlarkValue::callable_location(&self) -> Option<FileSpan>` (default
  `None`) with its vtable entry (`values/layout/vtable.rs`); `starlark_syntax/src/frame.rs`
  `Frame::callable_location`, filled by `eval/runtime/cheap_call_stack.rs` `CheapFrame::to_frame`
  from the frame's function (`None` for inlined frames, `eval/runtime/inlined_frame.rs`).
- Users: blaze_packages `StarlarkProvider` and `RawConstructor` (the `provider()` call's span);
  blaze_starlark `EvalError::from_starlark` puts a native frame at its `callable_location` (its
  own entry when it is the innermost callee, the caller's position when it calls Starlark code).
- Test: `patch_0066_native_callable_location`; oracle cases in the server-4 report (provider
  calls at top level, in a `def`, with a failing `init`, loaded from another file, from a BUILD
  file).

## 0067 — a function's module while its module executes

- Gap: Java `StarlarkFunction.repr` (net/starlark/java/eval/StarlarkFunction.java:222) prints
  `<function NAME from CLIENT_DATA>` whenever the function's module has client data; a function
  knows its module from creation. Patch 0009 read the client data (the module's extra value)
  from the frozen module, which a `def` or `lambda` only gets when its module is frozen, so
  `print(f)`, `str(lambda: 0)` or `"%s" % f` during a .bzl file's own execution printed
  `<function f>` (oracle: `<function f from //pkg:file.bzl>`).
- Fix: `eval/compiler/def.rs`: `DefGen::creation_module_extra`, the `str` of the executing
  module's extra value when a function is created by that module's own code (the frozen module
  of the creating function is used otherwise, as before); `Display` uses it while `module` is
  not set.
- Test: `patch_0067_def_repr_during_module_execution`.

## 0068 — native values that are Java `Map`s

- Gap: Java's interpreter accepts any `java.util.Map`, not only a `Dict`, in `dict(m)` and
  `d.update(m)` (`Dict.update`, net/starlark/java/eval/Dict.java:358), `f(**m)`
  (`Eval.evalCall`, Eval.java:747), `m | m` (`EvalUtils.binaryOp`, EvalUtils.java:131),
  `d |= m` (`Eval.inplaceBinaryOp`, Eval.java:499) and the set methods
  (`StarlarkSet.toHashableCollection`, StarlarkSet.java:827). Bazel's `native.existing_rule(...)`
  and `native.existing_rules()` views (`StarlarkNativeModule.DictLikeView`) are such maps; in
  Blaze `dict(native.existing_rule("x"))` failed with "dictionary update sequence element #0 is
  not iterable (string)" (oracle: a dict of the rule's attributes).
- Fix: `StarlarkValue::java_map_entries` (default `None`) gives a value's entries in its
  `entrySet()` order; `dict/globals.rs` (`java_update_pairs`, new `java_map_as_dict`),
  `dict/value.rs` (`bit_or`), `layout/value.rs` (`Value::bit_or` with a map on the left),
  `compiler/stmt.rs` (`bit_or_assign`), `runtime/arguments.rs` (`ArgumentsImpl::java_map_kwargs`,
  called by the five call instructions in `bc/instr_impl.rs` before the callee binds its
  arguments) and `set/methods.rs` (`hashable_collection`) use it.
- Test: `patch_0068_java_map_values`.

## 0069 — dict equality with a Java `Map`; `java_map_entries` for Blaze

- Gap (review 2026-11-26-patches-fixture P1-1, P1-2, P1-3): Java's `Dict.equals`
  (net/starlark/java/eval/Dict.java:209) is `contents.equals(o)`, `AbstractMap.equals`: true for
  any `Map` of the same size whose value for each key equals the dict's. So
  `dict(native.existing_rule("x")) == native.existing_rule("x")` is True (the view's own `equals`
  is identity, so the reverse is False); Blaze compared only with dicts. Blaze's other readers of
  any `Map` (`json.encode`, Json.java:171; dict-typed attribute conversion, Type.java:567 and
  :585; list conversion of a `StarlarkIterable`) could not reach patch 0068's hook from outside
  this crate.
- Fix: `dict/value.rs`: `DictGen::equals` compares with a value that has `java_map_entries`
  (`java_map_equals`: the map's entries are made on a temporary heap, since `equals` has none;
  only lifetimes are cast); public `values::dict::java_map_entries`.
- Test: `patch_0069_dict_equals_java_map`; oracle: cases q32-q34 in
  `crates/blaze_sky_loading/src/tests/existing_rule_view_oracle_test.rs` (expected output
  recorded on the oracle).


## 0075 — `in` on a list or tuple compares the left operand first

(Numbers 0070-0074 are reserved for the debugger's statement hook; this patch was written
before them.)

- Gap (review 2026-11-26-patches-fixture round 2, R2-1): Java's `contains` of a list or tuple
  is `o.equals(elem)` (net/starlark/java/eval/MutableStarlarkList.java:98,
  ImmutableStarlarkList.java:95, RegularTuple.java:70, SingletonTuple.java:57), the left operand
  of `in` first. starlark-rust compared `elem.equals(o)`. Since patch 0069 equality between a
  dict and a native `Map` is asymmetric, so `native.existing_rule("x") in [dict(...)]` was True
  where Bazel gives False, and the reverse False where Bazel gives True.
- Fix: `list/value.rs` and `tuple/value.rs`, `is_in`: `other.equals(elem)`.
- Test: `patch_0075_in_compares_left_operand_first`; oracle: case q75 in
  `crates/blaze_sky_loading/src/tests/existing_rule_view_oracle_test.rs`
  (`False True False True`, recorded on the oracle 2026-12-02).

## 0070 — the debugger's hook before every statement

- Gap (review 2026-12-02-debugger-materializers D-2): Java's `Eval.exec`
  (net/starlark/java/eval/Eval.java:287) sets the frame's location to the statement's start and
  calls the debugger before every statement: assignments, expression statements, flow
  statements (`pass`, `break`, `continue`), `for`, `def`, `if`, `load`, `return`, type aliases
  and var statements. starlark-rust marks only the statements it compiles to bytecode: `pass`,
  expression statements without effect (docstrings), the untaken branch of a constant `if`, a
  `for` over an empty literal compile to nothing, a mark with nothing written after it is lost to
  the next one, top-level `load` runs outside the bytecode, a top-level statement is marked twice
  (its `PossibleGc`), and a one-expression function body can be inlined at its call sites (no
  frame, no statement). A breakpoint on a `load` line, a docstring or `pass` never paused, and
  stepping into a documented function stopped at its second statement.
- Fix: `Evaluator::before_each_statement(f)` installs `f` and sets
  `BeforeStmt::java_statements` (`eval/runtime/before_stmt.rs`, `eval/runtime/evaluator.rs`).
  While it is set, `Compiler::stmt` (`eval/compiler/stmt.rs`) puts a `StmtCompiled::DebugMark`
  at the start of every source statement (blocks excepted), which writes the no-op instruction
  `InstrDebugMark` (`eval/bc/instr_impl.rs`, opcode `DebugMark` in `eval/bc/opcode.rs`), and
  `StmtCompileContext::java_statements` makes `write_bc` (`eval/bc/compiler/stmt.rs`) mark only
  those; a top-level `load` runs a compiled mark first (`eval/compiler/module.rs`
  `eval_statement_mark`). With the hook a function body never starts with `return`, so a
  `return type(x) == "..."` body is not replaced at its call sites (`try_type_is`; other call
  inlining is off since 0028). A lambda's body is marked at the body expression (Java
  `ReturnStatement.make(body)`, Resolver.java:848; review round 2 R2-1). `StmtCompiled::DebugMark`
  is the enum's last variant. Without the hook nothing changes: no mark, no instruction, the same
  spans.
- Test: `patch_0070_hook_before_every_statement`.

## 0071 — the locals of every call-stack entry

- Gap (review 2026-12-02-debugger-materializers D-1): Java's `Debug.getCallStack` gives every
  frame, native ones included, each with its own locals (`StarlarkThread.Frame.getLocals`,
  net/starlark/java/eval/StarlarkThread.java:203; none for a native callable).
  starlark-rust's `local_variables_at_frame(i)` counts native call-stack entries as frames of
  slots, which they are not (only a `def` or `lambda` call allocates one): with `sorted(key = f)`
  on the stack it read the wrong frame, and a debugger listing frames panicked (`slot.0 <
  self.frame().local_count`).
- Fix: `Evaluator::locals_of_call_stack_frames()` (`debug/inspect.rs`) walks the call stack from
  the innermost entry and the frames of slots together, moving to the caller's frame only past
  a `def` or `lambda` entry; native entries give `None`.
- Test: `patch_0071_locals_of_call_stack_frames`.

## 0072 — a debugger statement in a module's globals

- Gap (review 2026-12-02-debugger-materializers D-8): Bazel's debugger runs a statement with
  `Starlark.execFile` in `Module.ofInnermostEnclosingStarlarkFunction(thread)`
  (ThreadHandler.java:307): the frame's locals are not visible, and an assignment becomes a
  global of that module. starlark-rust's `eval_statements` copies the frame's locals and the
  frozen module's globals into the executing module and takes new names out again afterwards
  (with `hide_name`, which also breaks the slot numbering of names added later).
- Fix: `Evaluator::eval_statements_in_module(statements, module_globals)` (`debug/evaluate.rs`):
  with `None` the statements run in the executing module (no locals; assignments stay); with
  another module's globals they are bound while the statements run, the executing module is put
  back afterwards (names added since removed from the end, every slot restored), and the given
  module's globals after the statements are returned. GC stays off for the rest of the
  evaluation, as with `eval_statements`.
- Test: `patch_0072_eval_statements_in_module`.

## 0073 — comprehension and free variables in a frame's locals

- Gap (follow-up of review 2026-12-02-debugger-materializers): Java's `Debug.Frame.getLocals`
  (net/starlark/java/eval/StarlarkThread.java:203) leaves out a comprehension variable unless
  the frame's location is in the comprehension's lexical scope (`Resolver.ComprehensionBinding
  .inScope`, Resolver.java:168: in the comprehension, not in its first iterable), shows of two
  locals with one name the last one, at the first one's place (`buildKeepingLast`), and has no
  free variables (a nested function's references to its parent's locals are `freevars`, not
  locals). The toplevel function's locals are the module's comprehension variables. Patch 0071
  showed every assigned slot: comprehension variables after their comprehension, slots copied
  from the parent, and nothing for the top level (oracle: scenario "followup" of
  scripts/starlark-debug/e2e).
- Fix: the resolver records each comprehension variable's slot with the comprehension's span and
  its first iterable's (`ScopeNames::comprehension_slots`, `eval/compiler/scope.rs`), kept in
  `DefInfo::comprehension_slots` (`eval/compiler/def.rs` `ComprehensionSlot`, registered in
  `values/types/any_array.rs`; the module's in `eval.rs`). `debug/inspect.rs`: a frame's position
  is where it called the next frame (the innermost frame stands at a statement's start, never in
  a comprehension), at the call's `(` (`call_lparen`, Java `CallExpression.getLparenLocation`;
  review round 3 R3-1); slots copied from the parent are left out; `locals_of_module_top_level`
  gives the top level's locals while a module executes.
- Test: `patch_0073_comprehension_and_free_variables_in_locals`.

## 0074 — Java's computation steps

- Gap: Java counts a step for every statement `Eval.exec` executes and every expression
  `Eval.eval` evaluates (net/starlark/java/eval/Eval.java:295, :547; `StarlarkThread.steps`,
  `getExecutedSteps`, `incrementExecutedSteps`, `setMaxExecutionSteps`, the error "Starlark
  computation cancelled: too many steps"). Bazel reads the count of a BUILD file's thread
  (`--max_computation_steps`, PackageFactory.java:381: "BUILD file computation took N steps, but
  --max_computation_steps=M"; package metrics) and limits it per package (TargetDefinitionContext).
  starlark-rust counts nothing.
- Fix: `Evaluator::enable_computation_steps` (`eval/runtime/evaluator.rs`) makes the compiler
  emit the steps of the code it compiles from then on; they are counted on the evaluator that
  runs the code (Java: the thread). `Compiler::expr` (`eval/compiler/expr.rs`) wraps every
  source expression in `ExprCompiled::Steps(1, e)` (a method call `x.f(...)` counts its dot with
  the call: `Steps(2, ...)`; the tuple key of `x[a, b]` counts with `a`), `Compiler::stmt`
  (`eval/compiler/stmt.rs`) puts `StmtCompiled::Steps(1)` before every statement (2 for
  `name op= e`, whose name Java evaluates; a var statement `x: T` is its step only), and a
  top-level `load` runs one first (`eval/compiler/module.rs`). Both write `InstrSteps`
  (`eval/bc/instr_impl.rs`, opcode `Steps`), which counts one step at a time and fails when the
  count reaches the limit (`++steps >= stepLimit`). The wrapper is no constant, no local and not
  pure, so the compile-time shortcuts that would skip evaluating an expression do not apply while
  counting: constant folding of operators and dots, folding of `"a" + "b"` on the syntax tree,
  dropping expression statements without effect, constant `if` conditions, empty `for`
  literals, speculative execution of builtins, `type(x) ==` bodies at call sites, and
  `len`/`type` intrinsics keep their evaluation; the count equals Java's. Without the call to
  `enable_computation_steps` no step is compiled and nothing changes.
- API (for the Bazel side): `enable_computation_steps()`, `executed_steps() -> u64`,
  `increment_executed_steps(u64)`, `set_max_execution_steps(u64)`, `max_execution_steps() -> u64`
  (`u64::MAX`: no limit).
- Test: `patch_0074_computation_steps` (step counts of five BUILD files from the oracle,
  `--max_computation_steps=1`).
- Amendment (review re-check 56, the query thread's `cqstar` case): the location of "too many
  steps". Java's error has no location of its own; it takes the innermost handler whose `try`
  covers the step (`execAssignment` sets the operator, Eval.java:125, also for `n` in `n += 1`;
  `execFor` the `for`'s start, :155), else the frame's location (`fr.loc`: the `(` of its last
  call, else its function's location, StarlarkThread.java:295). The counts were equal; the
  location was each step instruction's own expression (`n += 1` reported at the `1`, where Java
  reports the `+=`). Fix:
  - `ExprCompiled::Steps(n, handler, e)` and `StmtCompiled::Steps(n, handler)` carry the handler
    span the compiler tracks for patch 0061 (`Compiler::java_handler`); `InstrSteps` takes
    `(u32, Option<FrozenFileSpan>)` and puts its error there (`eval/compiler/expr.rs`,
    `eval/compiler/stmt.rs`, `eval/bc/compiler/{expr,stmt,call}.rs`, `eval/bc/instr_impl.rs`,
    `eval/bc/instr_arg.rs` `BcInstrArg for FrozenFileSpan`, `eval/runtime/visit_span.rs`).
  - The batch of `name op= e` is split: the statement's step under the enclosing handler, the
    name's step under the operator; an assignment's target is compiled under the assignment's
    handler (Java's `assign` runs in the same `try`).
  - With no handler, the error stands where the running frame stands
    (`java_call::running_frame_location`: patch 0083's `java_frame_call`, patch 0091's statement,
    the `def`'s name, the file's start).
  - Rows: the oracle, `cquery --output=starlark` (limit 500,000) of ten `format` functions,
    `~/.cache/blaze/work/debugger-fix/steps74/run.sh` (assignments, augmented assignments to a
    name and an index, `for`, `if`, comprehensions, calls, a helper called from a loop, tuple
    swap, conditional expression). Test: `patch_0074_step_limit_locations`.

## 0080 — a subscript's key is a tuple expression

- Gap (found by the step-count rows of 0074): Java parses the key of `x[...]` with `parseExpr`
  (net/starlark/java/syntax/Parser.java:819), so `x[a, b]` indexes with the tuple `(a, b)`.
  starlark-rust parses `x[a, b]` as a two-key index (`ExprP::Index2`, `at2`) that no Bazel value
  supports: `d[1, 2]` on a dict failed with "Operation `[,]` not supported on type `dict`", and
  `x[a, b, c]` and `x[a, b:c]` were syntax errors.
- Fix: `starlark_syntax/src/syntax/parser_rd.rs` `parse_index_or_slice`: outside a type
  expression a key followed by a comma is parsed as an unparenthesized tuple
  (`parse_test_list_tail`, no trailing comma: "Trailing comma is allowed only in parenthesized
  tuples."), then as an index or a slice's start. Assignments and augmented assignments take the
  index target from it. Type expressions keep `Index2` (`dict[str, int]`).
- Test: `patch_0080_tuple_subscript_key` (oracle rows of the round-3 response).

## 0081 — whether a function is global, and a callable's location

- Gap: Bazel's analysis checks `StarlarkFunction.isGlobal()`
  (net/starlark/java/eval/StarlarkFunction.java:91, `module.getGlobal(getName()) == this`) for
  `Args.add_all(map_each = ...)` (Args.java:379), `ctx.actions.map_directory`
  (StarlarkActionFactory.java:1077: "... the function (declared at LOCATION) must be declared by
  a top-level def statement") and providers' identity tokens (StarlarkRuleClassFunctions.java:1591),
  and prints `getLocation()`. Patch 0024 exposed a `def`'s declaration and 0066 a native's
  location; nothing said whether a function is its module's global. (`StarlarkFunction
  .isToplevel()` at the pin is package-private and true only for a file's `<toplevel>`
  function, never for a `def` or `lambda` value.)
- Fix: `DefModule::is_global(function, eval)` (`eval/compiler/def.rs`): the global of the
  function's name in its frozen module, or, while the module still executes, in the module
  `eval` executes, compared by identity; `None` for non-functions. `DefModule::callable_location
  (value)`: `declaration_span` for a `def`/`lambda`, else the native's `callable_location`
  (`None` for Java's `Location.BUILTIN`).
- Test: `patch_0081_function_is_global_and_location`.

## 0082 — the frame's location at an argument binding error

- Gap (review 2026-12-03-map-directory-metrics M-5): Java's `Eval.evalCall` (Eval.java:672) sets
  the frame's location to a call's `(` before the arguments of a call with named or `*`/`**`
  arguments, and again only after them; every call evaluated in an argument sets it to its own
  `(` (Eval.java:715, :762, :788). The callee checks each argument as it is added
  (`addPositionalArg` / `addNamedArg`: a builtin's parameter types, an unexpected or repeated
  keyword, a positional-only name; a `def`'s repeated parameter), so with no enclosing node
  that sets the location (patch 0061's handler: an assignment's `=`, a `for`), the error stands
  at the `(` of the last call that ran in the arguments added so far, else at the call's own
  `(`. Blaze put it at the call's own `(` (oracle: `MaterializedDepsInfo(deps = depset())`
  column 43, Blaze 29).
- First fix (checkpoint 52), STOP in review round 4 (2026-12-02-debugger-materializers): it
  took the last call in the call's text, not the last one that ran (P82-2: `0 and str(2)`,
  `str(1) if False else 0`), placed a positional argument's error after all positional
  arguments, and moved the frame without the error's span, so Blaze printed the builtin as a
  second frame and a method lost `Error in NAME:` (P82-1).
- Fix: the location is a fact of the run.
  - `eval/bc/compiler/call.rs` `write_bc_java`: a call with named or `*`/`**` arguments whose
    arguments after the first may run a call gets `InstrJavaArgsBegin` before its arguments,
    `InstrJavaArgMark` after each (it records `Evaluator::java_frame_call`, patch 0083's
    run-time frame location) and `InstrJavaArgsReady` before the call (`eval/bc/instr_impl.rs`;
    opcodes `JavaArgsBegin`, `JavaArgMark`, `JavaArgsReady`). `with_call_stack` takes the call's
    marks (`Evaluator::java_arg_marks`, `java_arg_marks_ready`, matched by the call's span) and
    drops them when the call returns or fails. Other calls record nothing: no call runs after
    their first argument, so the caller's `java_frame_call` when the callee is entered is the
    frame's location at any of their arguments.
  - `eval/runtime/java_call.rs` `relocate`: for a binding error (kind `Binding`) without a
    handler, `binding_argument` finds the argument whose addition raised it: the named argument
    the error names; for a positional parameter's type error the positional argument bound to it
    (`values/types/function.rs` `java_positional_index`, from the builtin's documented
    parameters) or the `*args` that supplied it; else the `**kwargs`. The frame stands at the
    mark after that argument (without marks: the caller's last call) if that call lies inside
    this call's parentheses, else nothing changes (the call's own `(`).
  - The location is the `(` alone (`lparen_of`): a span that is no call expression, so neither
    Blaze's traceback (`blaze_starlark` `EvalError::from_starlark`, `call_identifier`) nor the
    conformance renderer reads a call out of it. A builtin's error without a span gets the same
    span, so it stays the builtin's error (`Error in NAME:`, one frame); a `def`'s keeps its own.
- Rows (oracle and Bazel's interpreter, `~/.cache/blaze/work/debugger-fix/p82/cases`, 46 cases:
  my ten of `m5/ws`, the reviewer's r1 to r13, the order cases of `order/cases`, `type(x)` as a
  statement). Through the binaries (`scripts/starlark/interp-diff binary`, and every traceback
  of the two stderr files compared per package, `.bzl` ones included): 72 of 92 packages and 48
  of 71 tracebacks identical (checkpoint 51's binary: 59 and 15). Every remaining difference is
  the argument-check order or the callable check before the arguments (separate patches); none
  was identical at checkpoint 51. The whole interp corpus: 1132 of 1132 packages (as at
  checkpoint 51) and 697 of 697 tracebacks (checkpoint 51: 686) identical.
- Test: `patch_0082_builtin_binding_error_frame_location` (Blaze's printed traceback, frame
  lines and the last line: r2, r7 to r11, a failing positional argument before `*args`, and c1
  in a function).

## 0083 — "not callable" at the frame's current location

- Gap: Java raises "'T' object is not callable" (`Starlark.getStarlarkCallable`) in `evalCall`
  before the call sets the frame's location, so the error stands where the frame stood: the
  `(` of its last call, else its function's own location (`StarlarkThread.push`:
  `fn.getLocation()`, the file's start for the top level, a `def`'s name). Patch 0061 used the
  call itself (Java's recorded runs in tests/data/interp: `x = 1; x()` 1:1, after `print(1)`
  1:6, in `def f` 1:5).
- Fix: `Evaluator::java_frame_call` (`eval/runtime/evaluator.rs`) follows Java's frame location
  for calls: `with_call_stack` gives the callee a fresh one and sets the caller's to the call
  when it returns; `eval_module` starts and restores it. `java_call::relocate` puts a
  not-callable error there (`frame_location`), unless a handler sets the location.
- Review round 4 P83-1: calls that pushed no entry did not move the location (`len("a")`,
  `str(type(x))`, a top-level `str(x)`, `[len(str(k)) ...]`: oracle 2:4, 2:4, 2:4, 2:9). Fix:
  the `len` and `type` instructions (`InstrLen`, `InstrType`, `eval/bc/instr_impl.rs`
  `java_intrinsic_call`) set `java_frame_call` to their call; the compiler no longer evaluates
  or drops a call Java makes (`eval/compiler/call.rs` `CallCompiled::call`: no `try_type_is`,
  `try_spec_exec` (the top-level `str(x)`, `x` already set, was evaluated at compile time),
  `try_format`; `is_pure_infallible` is false for every call; `eval/compiler/expr.rs`: `len`
  and `type` of constants and `type(x) == t` stay calls; `eval/compiler/stmt.rs`: `type(x)` for
  effect stays a call). The location is the `(` alone (patch 0082 `lparen_of`).
- Test: `patch_0083_not_callable_at_the_frame_location` (also the P83-1 rows and `type(x)` as a
  statement, as Blaze prints them).
- Callability before the arguments: patch 0089.

## 0084 — Java's string order

- Gap: Java compares strings with `String.compareTo`, the order of UTF-16 code units; starlark-
  rust by UTF-8 bytes (code points). They differ only between a supplementary character and one
  of U+E000..U+FFFF, which only a file read without byte strings
  (`--internal_starlark_utf_8_byte_strings=false`) can hold (ScriptTest `sorted.star:108`:
  `sorted(["\ufffd", "\U0001f33f"])`).
- Fix: `values/types/string/str_type.rs` `java_string_cmp`: byte order unless the first
  differing byte is a lead byte of 0xEE or more, then UTF-16 order; used by `compare` and `Ord`.
- Test: `patch_0084_string_order` (ScriptTest's row; byte strings keep byte order).

## ScriptTest's `freeze()`

The 19 asserts of `dict.star:42-44`, `function.star:127-128` and `set.star` that call
`freeze()` stay failing: `freeze` is a builtin of Bazel's test harness only (ScriptTest.java), not
of Bazel's Starlark environments, so no BUILD or `.bzl` file can call it.

## 0085 — call-stack push and pop hook (CPU profiler)

- Gap: Bazel's `--starlark_cpu_profile` (`CpuProfiler`) samples in `StarlarkThread.push` and `pop`
  (net/starlark/java/eval/StarlarkThread.java:262-330): ticks accrued while a builtin such as
  `sorted` runs are recorded at its pop, with it on the stack. Patch 0070's statement hook sees
  no builtin frame.
- Fix: `eval/runtime/evaluator.rs`: `CallStackEvent { BeforePush, BeforePop }`,
  `CallStackHook<'a> = &'a dyn for<'v1, 'a1, 'e1> Fn(CallStackEvent, &Evaluator<'v1, 'a1, 'e1>)`,
  `Evaluator::set_call_stack_hook(Option<CallStackHook>)`, called by `with_call_stack` right
  before the entry's push and right before its pop (also when the call failed). Every call goes
  through it, builtins included, after its arguments are evaluated, as Java's
  `Starlark.fastcall` pushes after `evalCall` evaluated them. `Evaluator::java_call_stack()`:
  Java's frames, bottom first (the module's top level or the call from Rust: function `None`),
  each a `JavaFrame { function, location }` with Java's `fr.loc` (CpuProfiler.java:430-470
  writes it): an entry below the top stands at the `(` of the call above it, the top entry at
  the `(` of its last call (patch 0083's `java_frame_call`; at `BeforePush` already the call
  being made, as Java sets `fr.loc` before `push`), or `None` before its first call (the
  callable's own location). A location spans from the `(` to the call's end; the `(` is found
  when the call is compiled (`JavaCallSpans::lparen`, `eval/compiler/expr.rs`), so reading the
  stack parses nothing. `Value::callable_name()`
  (`values/layout/value.rs`): Java `StarlarkCallable.getName()`, the call stack's name. Without
  a hook the cost is one `Option` check per call. Exported from `starlark::eval`.
- Review round 4 S3: a push that overflows the stack gave `BeforePush` without `BeforePop`. Fix:
  `CheapCallStack::is_full`: such a push is not shown to the hook, and the caller keeps its
  `java_frame_call`.
- `len` and `type`: patch 0087.
- 2026-12-13, the module's top level: `Evaluator::eval_module` (`eval.rs`) pushed and popped the
  top-level frame without the hook, so the hook saw no push before a module's first call and no
  pop at its end; Blaze's CPU profiler created a module evaluation's state at its first call and
  never ended it (a stale entry in its thread-local map, the thread's previous association not
  restored). Java runs the top level as a call (`Starlark.execFileProgram` ->
  `positionalOnlyCall`, Starlark.java:1164; `fastcall` pushes and pops it, Starlark.java:807-820),
  so `StarlarkThread.push` resets the tick counter and the last pop restores the association.
  Fix: `eval_module` calls the hook with `BeforePush` right before its top-level push and
  `BeforePop` right before its pop, also when the evaluation failed. Tests:
  `patch_0085_call_stack_hook` (the top-level events, failing top level),
  `patch_0087_len_and_type_push_with_a_hook`.
- Test: `patch_0085_call_stack_hook`, `patch_0085_boxed_hook_reads_the_call_stack`.

## 0086 — argument-check order of builtins that are types

- Gap: patch 0062 reorders a builtin's argument errors as Java checks them (each argument's type
  as it is added, then the arity) from the builtin's documented parameters; a builtin that is
  also a type (`#[starlark(as_type = ...)]`: `range`, ...) documents them as the type's
  constructor, which 0062 did not read: `range("a", 2, 3, 4)` reported "range() accepts no more
  than 3 positional arguments but got 4" (Java's recorded run, tests/data/interp
  `err_call_range_type_before_arity`: "in call to range(), parameter 'start_or_stop' got value
  of type 'string', want 'int'").
- Fix: `values/types/function.rs` `java_argument_order` takes a `DocItem::Type`'s constructor.
- Test: `patch_0086_range_type_before_arity`.

## 0087 — `len` and `type` on the call stack when a hook is installed

- Gap: starlark-rust compiles `len(x)` and `type(x)` to instructions that push no call-stack
  entry; Java pushes one for every call (`StarlarkThread.push`), so a CPU profile attributes time
  to them.
- Fix: `eval/bc/instr_impl.rs` `java_intrinsic_call`: with a call-stack hook installed the
  instruction runs inside `with_call_stack` (the hook sees the push and the pop); without a hook
  nothing more than patch 0083's location update.
- Test: `patch_0087_len_and_type_push_with_a_hook`.

## 0088 — UTF-16 code units outside the BMP fail loudly without byte strings

- Gap: with `--internal_starlark_utf_8_byte_strings=false` Java's strings are UTF-16 (Bazel's
  ScriptTest target, `ConsistencyTest`, Blaze's oracle case `scripts/bytes/side/flagoff`): a
  character outside the BMP is two code units, and lengths, indices, slices and positions count
  units. Blaze has one string form (code points), right for every BMP text, so such operations
  gave other results silently (`len("a😹b")` 3, Java 4; `"😹"[:1]` U+FFFD, Java a lone
  surrogate).
- Ruling (2026-12-03): the flag stays accepted; exactly the operations whose result counts UTF-16
  units fail loudly when their string holds a character outside the BMP; everything else behaves
  as before, and the check costs nothing with the flag true.
- Fix: `values/types/string/str_type.rs` `java_utf16_check(eval, s, java)`: with the flag false
  and a 4-byte UTF-8 sequence in `s`, a panic with `unported!`'s text, `blaze: not ported yet:
  <Java method>: UTF-16 code units of a character outside the BMP with
  --internal_starlark_utf_8_byte_strings=false`; with the flag true one test of the evaluator's
  flag. Called by `len` (the `InstrLen` instruction and the builtin), indexing (`InstrArrayIndex`)
  and slicing (`InstrSlice`) of a string, `elems`, `find`, `rfind`, `index`, `rindex`, `count` /
  `startswith` / `endswith` with `start` or `end`, `capitalize` (a first character that is a
  letter outside the BMP: Java maps `charAt(0)`) and `title` (a letter outside the BMP: Java tests
  `Character.isLetter(char)`). `eval/compiler/expr.rs`: such a string is not indexed or sliced at
  compile time (`java_utf16_sensitive`). `blaze_starlark` `json.decode` of a surrogate pair now
  returns the character (the same text as Java's two units; it used to fail).
- Not changed, same result in both forms: `json.encode` (Java encodes code points), `hash`
  (already Java's UTF-16 `hashCode`), ordering (0084), `split`, `replace`, `partition`, `strip`,
  `upper`/`lower` (Java's `String` methods map code points), `is*` (ASCII tests in Java), `+`,
  `==`, `repr`, `str`. A lone surrogate cannot be made: the slice or index that would make one
  fails.
- Rows (`~/.cache/blaze/work/debugger-fix/utf16/cases`, Bazel's interpreter in both modes): BMP
  text and the allowed operations on `"a😹b"` equal Java's; one row per checked operation fails
  loudly without byte strings; in Blaze's mode (one char per byte) every row equals Java's.
- Review re-check 54: O88-1, `strip` / `lstrip` / `rstrip` with `chars` match UTF-16 units
  (`CharMatcher.anyOf`, StringModule.java:213-231): a character outside the BMP in both strings
  can match by a surrogate, so those fail loudly too. O88-2: no `len` runs at compile time
  (patch 0083 removed the folds); a `len` of a constant in a function that never runs does not
  fail (test row).
- Test: `patch_0088_utf16_units_outside_the_bmp` (replaced by patch 0108's test).
- Amendment (patch 0108): the loud check `java_utf16_check` and its callers are replaced by code
  that computes in UTF-16 code units; the folds stay off. Two corrections to the list above:
  `upper` and `lower` are ASCII only in Java (`Ascii.toUpperCase`, StringModule.java:175, :183),
  as in Blaze, so they map nothing outside ASCII; and `count` without `start`/`end` counts units
  as well (`"a😹b".count("")` is 5 in Java; 0088 gave 4 without a failure).

## 0089 — the callable check and the argument checks in Java's order

- Gap (review round 4 A1; the fixer's list): Java's `Eval.evalCall` (Eval.java:669) evaluates
  the function expression (for `x.m(...)`, `evalDot`: `getattr`, "'T' value has no field or
  method 'm'") and checks that it is callable (`Starlark.getStarlarkCallable`, "'T' object is
  not callable") before any argument; then, for a call with named or `*`/`**` arguments, it
  evaluates each argument and adds it at once (`ArgumentProcessor.addPositionalArg` /
  `addNamedArg`): a builtin checks the parameter's type, a named argument's name (unexpected,
  positional-only) and repetition right there (BuiltinFunction.java:309-385; a `def` its
  repeated parameter, StarlarkFunction.java:458), so a later argument is not evaluated after
  such an error; a surplus or missing argument is reported in `call`, after all of them.
  starlark-rust evaluated every argument first, then looked the method up and checked
  callability, then bound the arguments in its own order (patch 0062 moved type errors before
  arity errors only): `x(print(1))` printed, `"a".join(str(1), x = 1)` reported the keyword,
  `"abc".find(1 + len("x"), len("a"), end = 1)` the positional-only `end` (Java: `sub`'s type).
- Fix:
  - `eval/bc/instr_impl.rs` `InstrJavaCallee` (opcode `JavaCallee`), written by
    `eval/bc/compiler/call.rs` before the arguments of a call whose arguments may be observed
    (not all constants or variables): resolves the callee (`java_resolve_callee`: the function's
    slot, a constant, or the method's `getattr`, whose error stands at the `.` as the call's
    did, patch 0028) and, for a value that is not callable, fails as the call itself would
    (`invoke_with_loc`: patch 0083's location). A constant that is callable gets no check.
  - `InstrJavaArgCheck` (opcode `JavaArgCheck`): after an argument of a call with named or
    `*`/`**` arguments, when a later argument may be observed, the error Java raises while adding
    the arguments evaluated so far, raised inside `with_call_stack` of the callee as the call
    would (patch 0082's marks give its location): a builtin's from
    `values/types/function.rs` `java_builtin_binding` (Java's `ArgumentProcessor` replayed over
    the builtin's documented parameters; types only from Java's annotations,
    `java_param_accepts`), a `def`'s from `ParametersSpec::java_add_time_error`
    (`eval/runtime/params/spec.rs`, patch 0052's processor without `call`; the error at the
    `def`, as the callee's).
  - `java_argument_order` (patch 0062, also for methods called through `UnboundValue`,
    `values/types/unbound.rs`): a builtin's failed call returns Java's first error from
    `java_builtin_binding` (types from the table, else the documented type), also when the
    builtin failed with an unexpected or repeated keyword or a `*`/`**` value; for the same
    step as the builtin's own error, the builtin's text (patch 0052's) is kept.
- Covered since: builtin providers without `selfCall` (patch 0092); the host builtins'
  parameters reach the table (`scripts/java-param-types/coverage`: 540 of 542 parameters of
  blaze_packages, blaze_analysis and blaze_repo_rules, 513 typed; before, 539: `ctx.
  target_platform_has_constraint` named its parameter `constraint_value`, Java `constraintValue`,
  renamed; the 2 left are untyped in Java: `ExistingRulesView.get(key)` is `Object`, `path.
  get_child`'s extra positionals are not checked); one lookup of `m` (patch 0093). Still after all
  arguments: a type check a host builtin makes itself on a parameter Java declares `Object`.
- Rows (`~/.cache/blaze/work/debugger-fix/p82/cases`, recorded on Bazel's interpreter, now also
  in tests/data/interp): 55 of 55 equal (the 20 order cases, 9 more: `*`/`**` after a type
  error, a bound method in a variable, a valid method call with an effect, a `def`'s repeated
  parameter with `**`, `dict.get(default = ...)`, a lambda's result called; the reviewer's r1
  to r13 and my c1 to c12).
- Review re-check 54 (STOP, two S1):
  - O89-1: a field the type declares as an attribute (`#[starlark(attribute)]`: `Label.name`,
    `ctx.label`, ...) was called with its arguments dropped and its value returned. Java
    evaluates `x.m` to the value (`Eval.evalDot`) and calls it (`getStarlarkCallable`: "'string'
    object is not callable" before any argument). Fix: `java_resolve_callee` resolves an
    attribute to its value (the check then rejects a value that is not callable, and patch
    0093 keeps the value for the call); `UnboundValue::invoke_method` (`values/types/unbound.rs`)
    calls the attribute's value with the arguments.
  - O89-2: a local not known to be assigned counted as an argument without effect, so its
    "local variable 'y' is referenced before assignment" came before the callable, method or
    type error. Fix: `java_no_effect` takes a local only when the compiler knows it is assigned
    (`BcWriter::try_definitely_assigned`).
  - Rows: interp cases `o89_unassigned_callee`, `o89_unassigned_method`, `o89_unassigned_type`,
    `o89_unassigned_plain` (recorded on Bazel's interpreter); test
    `patch_0089_called_attribute_field` (a host attribute field called with and without
    arguments: "'string' object is not callable", nothing printed, the reviewer's oracle text).
    The `Label` cases through the binaries (`~/.cache/blaze/work/debugger-fix/r54/bin-cases`)
    wait for a buildable tree (blaze_skyframe did not compile at the time).
  - Cost (the reviewer's note): a call with named or `*`/`**` arguments replays the binding after
    each argument that has an observable later one (quadratic in that call's arguments). re2,
    three cold `query //...` loads per binary: checkpoint 51 (before 0089) 10.0 to 10.8 s, with
    0089 9.6 to 10.2 s; not measurably slower, so the replay stays.
- Test: `java_recorded_interp` (the cases above).

## 0090 — the heaps of a debugger statement (K-1)

- Gap (review round 4, K-1): Blaze's table of names a debugger statement binds in a frozen
  module (`blaze_starlarkdebug` `bind_in_frozen_module`) kept frozen values under a heap that
  referenced the module's heap and the file's recorded predeclared `Globals`, on two unchecked
  assumptions: that those `Globals` are the ones the statement was compiled against, and that no
  builtin hands out a frozen value of another heap.
- Fix: `debug/evaluate.rs` `Evaluator::debugger_statement_heaps`: the heap of the `Globals` the
  statement is compiled against (`top_frame_def_info_for_debugger().globals`, what
  `eval_statements_in_module_with_extra` uses), and every heap the evaluator's module and heap
  reference (a builtin hands out another heap's frozen value only through
  `OwnedFrozenValue::owned_value` / `owned_frozen_value`, which add that reference);
  `values/layout/heap/heap_type.rs` `FrozenHeap::referenced_heaps`. The table's heap references
  all of them, so both assumptions hold by construction; ints beyond 64 bits are copied too.
- Test: `blaze_starlarkdebug` `thread_handler::tests::debugger_bindings_in_a_frozen_module`.

## 0091 — the frame's location at every statement with a debugger

- Gap (review round 4, P83-1 note): when a frame has a debugger, Java's `Eval.exec` sets its
  location to each statement's start (Eval.java:289-291); a "not callable" error raised before
  any call of the statement stands there (oracle, `scripts/starlark-debug/e2e --scenario
  stmtloc`: a BUILD file's `x()` after `len("a")` 4:1, a `def`'s 5:5; Blaze printed `len`'s `(`,
  2:4 and 3:8).
- Fix: `eval/runtime/evaluator.rs`: `before_stmt` with the debugger's statement marks (patch
  0070) sets `Evaluator::java_statement_loc` to the statement's start (an empty span) and clears
  `java_frame_call`; `with_call_stack` keeps it per frame; `java_call::frame_location` and
  `java_call_stack` (patch 0085) use it when the frame has made no call since; `eval_module`
  saves and restores it. Without a debugger nothing changes.
- Rows: scenario `stmtloc` equal on both sides; the scenarios `basic`, `review`, `followup` and
  `round2` unchanged (apart from K-1's declared lines; the oracle numbers its threads
  differently between its own runs).
- Test: `patch_0091_statement_location_with_a_debugger`.

## 0092 — values that Java's `getStarlarkCallable` refuses

- Gap: Java's `BuiltinProvider` is no `StarlarkCallable`; one without a `selfCall` method
  (`PlatformInfo`, `ConstraintSettingInfo`, `ConstraintValueInfo`, `AnalysisTestResultInfo`, ...)
  fails "'Provider' object is not callable" in `Starlark.getStarlarkCallable`, before the call's
  arguments and at the frame's location. Blaze's providers share one Rust type whose `invoke`
  refused them, after the arguments (`platform_common.ConstraintValueInfo(print("x"))` printed),
  at the call.
- Fix: `values/traits.rs` `StarlarkValue::java_is_callable` (default true; vtable forwarder in
  `values/layout/vtable.rs`), `Value::java_is_callable` (`values/layout/value.rs`: `invoke`
  implemented and the value accepted), `values::java_not_callable_error` (`values/unpack.rs`, the
  error kind of patch 0083). Patch 0089's callable check and the `callable` parameter type
  (`java_param_accepts`) use it. `blaze_packages` `BuiltinConstructor::NotCallable` (the
  providers without `selfCall`; `java_is_callable` false; the late path raises the same error).
- Rows (`~/.cache/blaze/work/debugger-fix/item2/cases`, oracle through the binaries, `.bzl`
  tracebacks compared): 4 of 4 (no print before the error, the frame at the last call, a provider
  with `selfCall` in Java's argument order).

## 0093 — one lookup of a called field

- Gap: patch 0089 resolves `m` of `x.m(...)` before the arguments and the call looked it up
  again; a host `get_attr` may cost or act (Java's `ctx.outputs.getValue` creates the default
  executable; a configured target's fields allocate providers).
- Fix: `Evaluator::java_method_lookups` (`eval/runtime/evaluator.rs`, traced by the GC): the
  check pushes a field it resolved through `get_attr`; the argument checks and the call
  (`call_method_common`, `eval/bc/instr_impl.rs`) take it; `with_call_stack` and `eval_module`
  drop what a failed evaluation left. A method of the type's method table (a hash lookup without
  effect) is looked up as before. Review re-check 54, O93-1: an entry is matched by the call's
  site too, so a call of the same field inside an argument (`x.m(g())` with `x.m(...)` in `g`)
  is another call and neither takes the other's lookup.
- Test: `patch_0093_one_lookup_of_a_called_field`.

## 0094 — parameters a semantics flag disables

- Gap (review re-check 54, S3): Java's `ArgumentProcessor` skips a positional parameter that a
  semantics flag disables (`getNextEnabledPositionalParam`) and rejects a named one ("in call to
  F(), parameter 'P' is experimental and thus unavailable with the current flags. It may be
  enabled by setting --FLAG", or "deprecated and will be removed soon. It may be temporarily
  re-enabled by setting --FLAG=false"; BuiltinFunction.java:371, ParamDescriptor.java:177) as
  it adds the argument. Patch 0089's replay had no such step: Blaze's builtins check it in their
  body, after all arguments.
- Fix: `values/java_param_flags.tsv`, the parameters with a `conditionalCheck` in the oracle's
  server jar (`scripts/java-param-types/run "" flags`: 5 rows, `use_extension(isolate)`,
  `repository_rule(remotable)`, `rule(outputs)`, `attr.label(materializer)`,
  `attr.label_list(materializer)`); `values/unpack.rs` `java_param_disabled` with
  `StarlarkSemantics.isFeatureEnabledBasedOnTogglingFlags`, reading the flag through
  `register_java_semantics_flag` (the embedder's reader of a `+name` / `-name` key for the running
  evaluation); `values/types/function.rs` `java_builtin_binding` skips or rejects such a
  parameter; `eval/runtime/java_call.rs` locates the error at its named argument.
- Blaze's reader is installed by `blaze_starlark` (`new_evaluator`, the running evaluation's
  `StarlarkSemantics::get_bool_key`), by the sweep thread, 2026-12-04.
- Second fix (2026-12-04, the oracle check of `use_extension(isolate = True)` after the reader
  was installed): the step ran only in the replay, after the builtin had failed with an argument
  error. Blaze's `use_extension` reports the same text from its body, as an ordinary error, so
  no replay ran and the frame stood at the call's `(` (`MODULE.bazel:1:20`) where Java raises it
  in `addNamedArg` and an enclosing assignment locates it at its `=` (patch 0061; oracle
  `MODULE.bazel:1:5`). `values/types/function.rs` `java_disabled_named` runs before the builtin
  on every builtin call path (`NativeFunction::invoke`, `eval/bc/native_function.rs`,
  `BoundMethod::invoke`, `KnownMethod::invoke_method`, `UnboundValue::invoke_method`): when a
  named argument or a `**kwargs` key names a parameter the flags disable, it returns Java's first
  argument error of the call (`java_builtin_binding`), a binding error that `relocate` places as
  Java does, and the builtin does not run. A call without named arguments costs one test; with
  named arguments, a builtin whose name is not in the table costs a comparison with its four
  names.
- Rows (oracle, `~/.cache/blaze/work/debugger-fix/p94loc`, `query //...` of a MODULE.bazel, exit
  48): `ext = use_extension("//:e.bzl", "e", isolate = True)` 1:5;
  `ext = use_extension("//:e.bzl", "e", **{"isolate": True})` 1:5;
  `use_extension("//:e.bzl", "e", isolate = True)` 1:14 (the `(`). Through the binary built
  after the fix (`target/debug/blaze` of 2026-12-04 01:29): the three stderr texts and exit codes
  identical to the oracle's.
- Test: `patch_0094_parameter_disabled_by_a_flag` (the error before a later argument with an
  effect; the three rows' frame lines and `Error in use_extension:` line).

## 0095 — the thread's interrupt status (Java `StarlarkThread.checkInterrupt`)

- Gap (review 2026-12-04-ports-55, F2.1, S1): SIGINT during a long Starlark loop (a rule
  implementation, a `.bzl` load) did not end the command; the oracle exits 8 at once. Java checks
  `if (interruptible && Thread.interrupted()) throw new InterruptedException()` at the start of
  every function body and file top level (Eval.java:66), after every `for` iteration that goes on
  (:142), at every call (:671) and every comprehension clause (:889). starlark-rust polled only
  an embedder's `is_cancelled` hook every 1000 instructions, and Blaze never installed one from
  the thread's interrupt (`EvalOptions::cancelled` is set by a test only, in every checkpoint).
- Fix: `register_java_thread_interrupt(source)` (`eval/runtime/evaluator.rs`) installs the
  embedder's source of the calling thread's status, a `JavaThreadInterrupt`: the flag
  `Thread.interrupt()` sets and the embedder's `Thread.interrupted()`. Each evaluator takes the
  status of the thread that makes it. `Evaluator::java_check_interrupt` loads the flag (relaxed,
  one load); when it is set it calls `interrupted()` (Java clears the status) and fails with
  `EvaluatorError::Cancelled` ("Evaluation cancelled"), which blaze_starlark reports as
  `EvalErrorKind::Cancelled`, Blaze's form of `InterruptedException`. Check points:
  `report_forward_progress` (every call instruction and `InstrContinue`, which ends each
  iteration of a `for` and of a comprehension), `java_intrinsic_call` (`len`, `type`),
  `InstrTypeIs`, `InstrFormatOne`, `InstrIsInstance` (calls compiled to instructions), the body
  of a `def` after its arguments are bound and the recursion check (as `execFunctionBody` after
  `StarlarkFunction.fastcall` binds them; also for a function a builtin calls), and
  `Evaluator::eval_module` (the `<toplevel>` body). Java's `ignoreThreadInterrupts` has no
  caller in Bazel and is not ported.
- Embedder (Blaze): blaze_starlark registers the source (`blaze_shell::thread_interrupt`'s
  `current_flag` and `interrupted`), and its evaluation threads adopt the caller's status.
- Test: `patch_0095_thread_interrupt_stops_the_evaluation` (the flag set from another thread
  after 200 ms during a `for` without calls, a top-level comprehension, a loop of `def` calls,
  and a loop of `len`/`type`: each ends with `Evaluation cancelled` and the status cleared).

## 0096 — Java's argument processing of host callables and of a builtin's own checks

- Gap (review re-check 55, R1-1, R1-2, R1-4; all S1):
  - R1-1. A call of a host callable that Java processes with its own `ArgumentProcessor` (Bazel's
    `selfCall` providers `DefaultInfo`, `TemplateVariableInfo`, `ExecutionInfo`,
    `FeatureFlagInfo`; a `provider()` with or without `init`) evaluated every argument first
    and reported the callable's own error and text: `TemplateVariableInfo(pr(1), bogus =
    pr(2))` printed `pr 2` and reported the keyword where the oracle stops at the type of
    `vars`. Patch 0089's check knew only documented builtins and `def`s.
  - R1-4. A documented builtin's own check (`use_extension`'s `dev_dependency = 1`, text and
    the call's `(`) was not Java's argument error: Java raises it while adding the argument,
    so an enclosing assignment locates it at its `=`.
  - R1-2. `attr.label(materializer = None)` was accepted (the attr module reads None as "not
    given"); Java's annotation allows only a function and rejects it. `attr.label_list(materializer
    = 1)` gave the module's own text.
- Fix:
  - `values/types/function.rs` `JavaArgumentProcessor` and `StarlarkValue::java_argument_processor`
    (default none; vtable `java_argument_processor`, `Value::java_argument_processor`): a host
    callable names Java's processor for its calls: `Builtin { name, receiver, docs }` (a
    `selfCall` method's parameters; the types are Java's, from `java_param_types.tsv` under that
    receiver), `Delegate(callable)` (`ArgumentProcessorWithInit`: the arguments go to the
    provider's `init`), `RejectPositional(make_error)` (`RawArgumentProcessor`: the first
    positional argument fails with the error, which carries the callable's frame).
  - `eval/bc/instr_impl.rs` `InstrJavaArgCheck` (0089) asks a host callable for its processor
    (`java_processor_check`): a `Builtin`'s binding as a documented builtin's, a `Delegate`'s as
    its target's (a `def`'s binding error at the `def`, in its frame), a `RejectPositional`'s error
    as made.
  - `values/layout/vtable.rs` `AValueDynFull::invoke`: when the call of a host callable with a
    `Builtin` processor fails, Java's first argument error of the call replaces the callable's
    own error, if there is one (`java_processor_on_error`).
  - `java_argument_order`: a documented builtin that fails with its own error (no binding
    kind) gets Java's first argument error instead when Java's annotations and its parameter
    names give one (only the table's types; no derived type).
  - `java_disabled_named` (0094's pre-call step): a named argument (or `**` entry) whose value
    is `None` where Java's annotation does not allow `NoneType` makes the call run Java's
    processing before the builtin, as for a disabled parameter.
- Owners: Blaze's provider values must declare their processor (blaze_packages'
  `builtin_provider_type!`/`BuiltinProviderData` for `DefaultInfo`, `TemplateVariableInfo`,
  `ExecutionInfo`; blaze_rules' `FeatureFlagInfo`; blaze_packages' `StarlarkProvider` and
  `RawConstructor`). Until they do, those calls keep their current behaviour.
- Rows (oracle, `~/.cache/blaze/work/review-rechecks-55/out/`): n06, x02, x08, x10 (with mock
  providers of the three kinds), m4 (`ext = use_extension(..., dev_dependency = 1)`, 2:5), x01,
  x11, f09 (flag on).
- Tests: `patch_0096_host_argument_processors`, `patch_0096_materializer_argument_types`, the R1-4
  row in `patch_0094_parameter_disabled_by_a_flag`.
- Amendment (review re-check 56, R1-1d): after the argument replay of a `Builtin` processor
  finds nothing, `java_processor_on_error` applies Java's `call` check (BuiltinFunction.java:419):
  a surplus positional argument fails as a call error at the call's `(` ("got unexpected
  positional argument", or "accepts no more than N positional argument(s) but got M").
  `java_positional_index` also reads a `Builtin` processor's parameters, so a positional
  parameter's error stands at the `*args` argument that supplied it. Rows: the oracle,
  `~/.cache/blaze/work/debugger-fix/r56/oracle.txt` (c1, c3, c5). Test:
  `patch_0096_declared_provider_positionals`.
- Amendment (2026-12-12, S1 in the tree): the replay of a builtin's own error made the table's
  type test (`java_param_accepts`, patch 0062) decide calls it had not decided before, and two
  faults of that test then rejected valid input (`glob(range(3))`: "want 'sequence'";
  `proto.encode_text(struct(...))`: "want 'structure or NativeInfo'"). `values/unpack.rs`:
  `sequence` also accepts a `range` (Java's `RangeList implements Sequence`, RangeList.java:54);
  an embedder interface (`Info`, `NativeInfo`, `Provider`, `structure`) that no registered
  matcher decides gives no answer instead of a comparison with the type name, so no type error
  is made up for it. Rows: the oracle, `~/.cache/blaze/work/debugger-fix/s1-1212/run.sh` (both
  calls fail on their elements, not on the parameter). Tests:
  `patch_0096_type_table_accepts_what_java_accepts`; blaze_sky_loading
  `glob_of_a_range_fails_on_its_elements`, `proto_encode_text_invalid_elements`,
  `test_text_message_invalid_structure`.

## 0097 — a weak reference to a frozen heap

- Gap (review recheck2 N-1b, docs/reviews/2026-12-12-performance-commits-recheck2.md; root's
  ruling 2026-12-12: an identity lives as long as the set, kept with the node or keyed weakly by
  it): blaze_analysis's memo of the depsets it makes from native sets must hold each depset
  without keeping it (and the heap it lives on, and the sets it wraps) alive. starlark-rust has
  only the strong `FrozenHeapRef`.
- Fix: `values/layout/heap/heap_type.rs`: `FrozenHeapRef::downgrade` gives a
  `WeakFrozenHeapRef` (a `Weak` of the heap's `Arc`; `None` for the static heap, which is
  always alive); `upgrade` gives the heap back while a `FrozenHeapRef` holds it (`Weak::upgrade`
  is atomic, so it cannot race the last drop); `is_alive` reads the strong count without taking
  a reference. Re-exported from `starlark::values`. Nothing in starlark-rust takes `get_mut`,
  `try_unwrap` or the strong count of the heap's `Arc`, so a weak reference changes no existing
  path; no existing type changes size, and `FrozenHeapRef`'s `Hash`/`Eq` stay by pointer.
  Proposed by the analysis thread (`~/.cache/blaze/work/ea-8/staged/el-e-starlark.patch`),
  reviewed and applied by the patch owner.
- Embedder: an `upgrade`d reference that is dropped last frees the heap where it is dropped; a
  memo must not hold its own lock across that drop if the heap's values can reach the memo.
- Test: `patch_0097_weak_frozen_heap_ref`.

## 0098 — Java's dynamic type checks

- Gap: with `--experimental_starlark_type_checking`, Java checks the values of a `def` that has a
  static type (`Resolver.Function.getFunctionType`, a `CallableType`) at run time: each default
  value right after it is evaluated (net/starlark/java/eval/Eval.java:186-197
  `Eval.newFunction`: "F(): parameter 'P' has default value of type 'T', declares 'D'"); each
  argument the call bound, after the positional count and the unexpected names and before the
  missing arguments (StarlarkFunction.java:540-560 `ArgumentProcessor.call`: "in call to F(),
  parameter 'P' got value of type 'T', want 'D'"; a parameter left to its default is not checked
  again; `*args`/`**kwargs` are not checked); the return value after the body (:580-586: "F():
  returns value of type 'T', declares 'D'"). starlark-rust had none of them (its own type checks
  do not run under `DialectTypes::ParseOnly`). The oracle: `~/.cache/blaze/work/sweep-2/
  types-oracle-2.txt` (//a return, //c default, //d and //e arguments).
- Fix:
  - `eval/runtime/java_type_check.rs` (new): `JavaFunctionType` (`parameter_count`,
    `check_parameter`, `check_return`: `None`, or Java's `TypeChecker.type(value)` and the
    declared type as their `toString`), `JavaFunctionTypes` (a function's type by the offset of
    its declaration: a `def`'s name, a `lambda`'s keyword, patch 0024's `declaration_span`), the
    flag read through patch 0094's `register_java_semantics_flag` (`values/unpack.rs`
    `java_semantics_flag`, key `-experimental_starlark_type_checking`) at each check, as Java
    reads the thread's semantics; Java's three messages. Exported from `starlark::eval`.
  - `Evaluator::set_java_function_types`: the types of the files compiled from now on;
    `Compiler::function_body` stores a function's type in its `DefInfo`
    (`java_function_type`, not paged); such a function is not inlined.
  - Defaults: bytecode `JavaCheckDefault` after each default of a typed function (its slot, the
    `DefInfo`, the Java position among the parameters that are not `*args`/`**kwargs`, the
    name); its error stands where the running frame stands (patch 0074's
    `running_frame_location`: Java throws without a location, so the frame's `fr.loc`: its last
    call's `(`, else its function's location; the top level's is the file's start).
  - Arguments: `DefGen::invoke_impl` checks after binding (also when binding failed: the type
    error comes before Java's missing-argument error); the explicitly bound values are Java's
    argument processing replayed (`ParametersSpec::java_def_bound_values`, patch 0052's
    `JavaArgs`: positional arguments and `*x` values to the ordinary parameters, named
    arguments and `**x` entries by name); `None`, so no check, when Java fails before the check
    (`JavaArgs::call_before_defaults`, the first part of patch 0052's `call` moved out). The
    error stands at the callee's declaration (patch 0028).
  - Return value: `DefGen::invoke_raw` after the body; the error stands where the callee's frame
    stands (`running_frame_location`).
- Embedder: blaze_starlark gives the evaluator the types of a type-checked file
  (`TypeAnnotations.function_types`) and implements `JavaFunctionType` with
  `type_checker::is_value_subtype_of` / `type_of`.
- Tests: `patch_0098_dynamic_type_checks`, `patch_0098_no_checks_without_the_flag`.
- Amendment (2026-12-13, for blaze_starlark's `type_checker::type_of` of a function value): Java's
  `TypeChecker.type(value)` (net/starlark/java/eval/TypeChecker.java:150) reads
  `getStarlarkType()`, which for a `def` or `lambda` is its static type
  (StarlarkFunction.java:96: `rfn.getFunctionType()`, `Types.ANY` when null). `DefModule::
  def_java_function_type(value)` returns the `JavaFunctionType` the evaluator stored for it
  (`Some(None)` without one, `None` for other values); `JavaFunctionType` has `std::any::Any` as
  a supertrait, so the embedder downcasts it to its own type and reads the `CallableType`. A
  builtin's type (`BuiltinFunction.getStarlarkType`, BuiltinFunction.java:59, from its method
  descriptor) is not starlark-rust's to give. Test: `patch_0098_def_java_function_type`.

## 0099 — repr of a range

- Gap: `repr(range(3))` and `str(range(3))` were `range(3)` (also `"%s" %`, `"%r" %`, inside a
  list), `repr(range(0))` `range(0)`; Java prints `range(0, 3)` and `range(0, 0)`
  (net/starlark/java/eval/RangeList.java:207 `repr`: `range(%d, %d)` when `step == 1`, else
  `range(%d, %d, %d)`). Found by the server thread (an error text "but got range(0, 3)
  (range)"); probe ~/.cache/blaze/work/debugger-fix/range-repr/run.sh, oracle against
  blaze-084c8c4, 2026-12-12.
- Fix: `types/range/range_type.rs` `Display for Range` drops the one-argument form.
- Test: `patch_0099_range_repr` (the probe's nine forms, from the oracle).

## 0100 — the descriptor key of a builtin function value

- Gap: Java's `TypeChecker.type(value)` (net/starlark/java/eval/TypeChecker.java:150) of a builtin
  function or bound method is `BuiltinFunction.getStarlarkType()` (BuiltinFunction.java:59), the
  callable type of its `MethodDescriptor` (MethodDescriptor.java:135-192 `buildStarlarkType`,
  :390), which Java finds by the receiver's class and the method's name. An embedder that holds
  those types in a table (generated from Bazel's annotations) could not tell which builtin a
  function value is: `NativeFunction` and `BoundMethod` are private, and a bound method's
  receiver is not reachable.
- Fix: `values/types/function.rs` `pub fn java_builtin_key(value)`: `(None, name)` for a
  `NativeFunction`, `(Some(type of the bound value), name)` for a `BoundMethod` (live or frozen),
  `None` for other values. The receiver is the value's type name, the `@StarlarkBuiltin` name that
  patch 0058's `java_param_types.tsv` (and `java_builtin_binding`) key their rows by.
- Test: `patch_0100_java_builtin_key` (a global builtin, methods of a list and a string, live and
  after freezing, a `def` and an int).

## 0101 — a builtin function's Java receiver class

- Gap: Java keys a builtin function by the class of the object whose method it is, not by the
  path it is reached by. BUILD `glob` and `native.glob` are one `BuiltinFunction` of
  `StarlarkNativeModule`: `Starlark.addMethods(bindings, new StarlarkNativeModule())`
  (StarlarkNativeModule.java:88) makes `BINDINGS_FOR_BUILD_FILES`, which are BUILD's globals
  (StarlarkGlobalsImpl.java:77) and the fields of the `native` struct
  (BazelStarlarkEnvironment.java:281 `createNativeModule`). Its `MethodDescriptor`, whose callable
  type `BuiltinFunction.getStarlarkType` returns (BuiltinFunction.java:59), is the one of
  `StarlarkNativeModule`, `@StarlarkBuiltin(name = "native")`. Patch 0100's `java_builtin_key`
  gave `(None, name)` for every `NativeFunction`, so an embedder's table keyed as Java's could
  not find `glob` (its rows are under `native`).
- Fix: `NativeFunction.java_receiver` (`values/types/function.rs`), set from the builder at
  `GlobalsBuilder::set_function`. `GlobalsBuilder::java_receiver(receiver, f)`
  (`environment/globals.rs`) registers what `f` adds with that receiver, as `Starlark.addMethods`
  of an annotated class (Starlark.java:1064); `GlobalsBuilder::namespace` gives the functions it
  adds the namespace's name (a namespace is a module object, as `proto`). Both restore the outer
  receiver after `f`. A `#[starlark_module]` makes its functions once in its own static builder
  and copies them into the caller's (`GlobalsStatic::populate`): `populate` gives each function
  without a receiver a copy (`NativeFunction::with_java_receiver`) with the caller's receiver,
  when the caller has one. `java_builtin_key` returns `(java_receiver, name)` for a `NativeFunction`;
  a function registered outside both stays `(None, name)` (Java's global functions, the classes
  without `@StarlarkBuiltin` given to `Starlark.addMethods`: MethodLibrary, Starlark.java:118, and
  StarlarkGlobalsImpl.java:52, :63, :85, :96, :97, :119, :131, :138, :145).
- The embedders' registrations enter the scope in their own crates (the `native` functions of
  `blaze_packages`); this patch changes no key until they do.
- Test: `patch_0101_java_receiver` (a global, a function in a `java_receiver("native")` scope
  reached directly and through a struct, a namespace's function, a function after the scope, a
  namespace inside the scope).

## 0102 — whether a value is a `def`

- Gap: Java tells a `StarlarkFunction` (a `def` or `lambda`) from other callables by its class
  (`getClass().getName()`). starlark-rust's `def` type `DefGen` is `pub(crate)`, and an embedder's
  own callables may share its Starlark type `function` (blaze_packages `MissingAutoload`, another
  Java class), so an embedder could not tell a `def` value from those.
- Fix: `values/types/function.rs` `pub fn is_def(v)`: true for a live or frozen `def`/`lambda`
  value, false for any other value. Nothing else changes.
- Test: `patch_0102_is_def` (a `def`, a `lambda`, live and after freezing; a builtin function, a
  bound method and an int are not).

## 0103 — `string literal + string literal` is one literal

- Gap: Java's parser folds `"a" + "b"` into one `StringLiteral` while parsing
  (net/starlark/java/syntax/Parser.java:1045 `optimizeBinOpExpression`: `+` only, both operands
  string literals, from x's start offset to y's end offset; the result is a literal again, so
  `"a" + "b" + "c"` folds left to right, and a parenthesized literal is the literal itself).
  Every Java check written as `instanceof StringLiteral` sees a literal there: a BUILD file's glob
  patterns (`PackageFactory` glob extraction), a macro call's `name` for the rules'
  `generator_name` (`PackageFactory.java:641 recordGeneratorName`), a docstring-like statement
  before `load` (`Resolver.checkLoadAfterStatement`), `include()` in MODULE.bazel. The parser here
  built `Expr::Op`, so those saw an operation. Oracle (probe-pa/fold-oracle.txt against
  fold-blaze.txt, blaze-f16ce89): a macro `m2(name = "a" + "b")` whose rule is `name + "_x"` got
  `generator_name = "ab_x"` (the rule's own name, `RuleFactory.getGeneratorName`'s fallback)
  where Bazel prints "ab"; a .bzl file starting with `"doc" + "string"` before its `load` failed
  with "load statements must appear before any other statement" where Bazel loads it; and
  `glob(['a' + 'b'])` lost the pattern "ab" (PackageFactoryTest.testGlobPatternExtractor).
- Fix: `starlark_syntax/src/syntax/parser_rd.rs`: the binary-operator loop builds its node with
  `fold_binary_op`, which returns `Expr::Literal(AstLiteral::String(x + y))` spanning x's start to
  y's end for `+` of two string literals, and `Expr::Op` otherwise. The value is the same as
  before (the operation evaluated to the concatenation); bytes literals are not folded (Java has
  none).
- Tests: `patch_0103_string_literal_plus_string_literal_is_one_literal` (the folded node, its span
  and value; left-to-right and parenthesized folds; a non-literal operand or another operator
  stays an operation); blaze_starlark `syntax_test.rs` `test_glob_pattern_extractor`
  (PackageFactoryTest), `folded_name_is_a_generator_name`,
  `folded_docstring_before_load_is_allowed`, `scl_non_ascii_in_a_folded_literal`.

## 0104 — the repr of a builtin method with a Java receiver

- Gap: Java's `BuiltinFunction.repr` (net/starlark/java/eval/BuiltinFunction.java:191-202) prints
  `<built-in method NAME of TYPE value>` when the method's receiver object is a `StarlarkValue`
  (or a String), TYPE being `Starlark.type` of the object, and `<built-in function NAME>`
  otherwise. Patch 0009 gave every `NativeFunction` the second form, so a function of a Java
  `@StarlarkBuiltin` class reached as a plain value (patch 0101's `java_receiver`, a namespace)
  printed as a global: `print(native.glob)` gave `<built-in function glob>` where Java prints
  `<built-in method glob of native value>` (PackageFunctionTest.testPreludeCanAccessBzlDialectFeatures).
- Fix: `values/types/function.rs`: `NativeFunction`'s `Display` (its repr and str) is written by
  hand: the method form with the Java receiver class name when `java_receiver` is set, the
  function form otherwise. Bound methods (`BoundMethodGen`, patch 0009) are unchanged.
- Test: `patch_0104_native_method_repr` (a global, a `java_receiver` function reached directly and
  through a struct field, a namespace function, `str`, `len`; live and after freezing).

## 0105 — named arguments in Java's order, duplicates kept

- Gap: Java's `Eval.evalCall` (net/starlark/java/eval/Eval.java:724-757) hands each explicit named
  argument and then each `**kwargs` entry to the callee's `ArgumentProcessor.addNamedArg`, with
  no duplicate check of its own; the callee's processor chooses the message for a name given
  twice (a provider: `got multiple values for parameter b in call to instantiate provider p`,
  StarlarkInfoNoSchema.java:133, StarlarkInfoWithSchema.java:95). starlark-rust's only public
  view of the named arguments, `Arguments::names_map`, fails on that name itself (patch 0056's
  `got multiple values for keyword argument` text), before the callee sees it.
- Fix: `eval/runtime/arguments.rs` `pub fn java_named_args(&self) -> Vec<crate::Result<(StringValue,
  Value)>>`: the explicit names in call order, then the `**kwargs` entries in the dict's order,
  repeats kept; an `Err` item where Java raises its error (a `**` value that is not a dict after
  the explicit names, Eval.java:747; a key that is not a string at its entry, Eval.java:752).
  Additive: `names_map` and every caller are unchanged.
- Test: `patch_0105_java_named_args` (no arguments; a name repeated through `**`; `**` alone; a
  non-string key after earlier entries; `**` of a list after a named argument).

## 0106 — the names of `*` and `**` parameters (a fix of 0065)

- Gap: patch 0065's `DefModule::def_parameters` took the names of a `def`'s `*` and `**`
  parameters from its `ParametersSpec`, which names them `*args` and `**kwargs` whatever the
  source says, and stripped the stars. Java binds them by their own identifiers, after the
  keyword-only parameters (net/starlark/java/syntax/Resolver.java:1106-1117), and
  `getParameterNames` lists those: for `def h(x, y, *a, k = 1, **kw)`, `StarlarkFunction.toString`
  (StarlarkFunction.java:238) prints `h(x, y, k, a, kw)` where Blaze printed
  `h(x, y, k, args, kwargs)` (found by the config owner through blaze_build_config
  `JavaObject::java_to_string`, where the string becomes an option value).
- Fix: `eval/runtime/params/spec.rs` `blaze_java_parameters` takes the source identifier of the
  star parameters from its caller; `eval/compiler/def.rs` `def_parameters` gives it from the
  def's local slot names (`DefInfo::used`: parameter `i` lives in slot `i`). A bare `*` binds no
  name, in Java (Resolver.java:1108) and here.
- Users whose output changes, each toward Java's `getParameterNames`: blaze_build_config
  `JavaObject::java_to_string`, blaze_repo_rules `debug_print.rs` `starlark_function_to_string`
  (StarlarkFunction.java:238), blaze_starlarkdocextract `parameter_infos`
  (StarlarkFunctionInfoExtractor.java:160, the `*name`/`**name` param infos).
- Test: `patch_0106_def_parameters_star_names` (`h` above, a bare `*`, `*args`/`**kwargs`, a
  lambda's `*xs`; live and after freezing).

## 0107 — type applications of three or more arguments

- Gap: Java's `parseTypeApplication` (net/starlark/java/syntax/Parser.java:1213-1222) takes any
  number of type arguments, one after each comma, so `def f(a: tuple[int, str, bool])` parses and
  `--experimental_starlark_type_checking` checks a tuple of three elements
  (DynamicTypeCheckTest.java:152). starlark-rust's parser reads a type expression as an ordinary
  expression (patch 0047), and its subscript stops at two arguments (`Index2`), so the third
  argument was "syntax error at ',': expected ]" in Blaze's second parse, with type checking and
  without it (Java tolerates the annotation then and Blaze did not).
- Fix: `starlark_syntax` `parser_rd.rs`: inside a type expression, a third and further
  arguments make a new node `ExprP::IndexN(Box<(AstExprP, Vec<AstExprP>)>)`; one and two keep
  `Index` and `Index2`, and patch 0080's tuple key outside type expressions is unchanged. A type
  argument must follow each comma (Parser.java:1218-1219). `type_expr.rs`:
  `TypeExprUnpackP::IndexN(path, args)`. The node's arms in `ast.rs` (Display `a[b, c, d]`),
  `payload_map.rs`, `uniplate.rs`, `typing/ctx.rs`, `typing/fill_types_for_lint.rs` (`tuple` gives
  a tuple type, anything else an approximation) and `eval/compiler/expr.rs` (an internal error:
  the node is never compiled as a value). `eval/compiler/types.rs` (only with
  `DialectTypes::Enable`; Blaze uses `ParseOnly`, where annotations are not evaluated and Java's
  checks run through patch 0098): `tuple[...]` of N arguments is the tuple type of N elements,
  another constructor `TypeIndexOnNonDictOrTuple`.
- Tests: `patch_0107_type_application_of_three_or_more` (the node kinds and Display for 3 and 4
  arguments, nested, and the one- and two-argument forms; ParseOnly evaluation; the trailing
  comma; 0080's tuple key), `patch_0107_enable_dialect_tuple_types` (Enable: 3 and 4 elements,
  a wrong element, a wrong length, `dict` with three arguments); blaze_starlark
  `dynamic_type_check_test.rs` `runtime_typecheck_tuple` (DynamicTypeCheckTest.java:149) and the
  oracle-checked `blaze_only_runtime_typecheck_tuple_of_three_or_more`,
  `blaze_only_type_application_trailing_comma_error` and
  `blaze_only_type_application_of_three_without_type_checking`, and the Java-reading
  `blaze_only_dict_of_three_type_arguments_java_reading` (TypeResolver.java:164, :275).

## 0108 — UTF-16 code units outside the BMP without byte strings

- Gap: with `--internal_starlark_utf_8_byte_strings=false` Java's strings are UTF-16 and a
  character outside the BMP is two code units; patch 0088 made every operation whose result
  counts units fail loudly on such a string. In Bazel such a character gets into a string only
  through `json.decode` of `\u` escapes with the flag false: files are read one char per byte in
  both modes, and the flag is read only at StringModule.java:332 (the strip matcher) and
  Json.java:353, :563, :571 (the decoder).
- Ruling (root, 2026-12-23, option B): compute in code units now; a result that holds an unpaired
  surrogate fails loudly at one site; a string form that keeps code units (option A) is listed
  for the user.
- Fix: `values/types/string/str_type.rs`: `java_utf16_mode(eval, s)` (the flag false and a
  4-byte UTF-8 sequence in `s`; with the flag true one test of the evaluator's flag) and helpers
  over `encode_utf16` units: `java_substring_indices` (StringModule.java:111, EvalUtils.java:63
  `toIndex`), `java_utf16_find` / `java_utf16_string_find` (:568 `stringFind`),
  `java_utf16_count` (:906; an empty `sub` counts `end - start + 1`), `java_utf16_affix`
  (:1071, :988), `java_utf16_len`, `java_utf16_index` (EvalUtils.java:494-497 with
  `getSequenceIndex`, :45: the error text counts units), `java_utf16_slice` (`apply_slice` over
  the units; steps and reversal included), `java_utf16_elems` (:932) and `java_utf16_strip`
  (:213, :222 with `CharMatcher.anyOf`). `java_utf16_string(units, java)` turns units back into
  a string; when they hold an unpaired surrogate it panics with `unported!`'s text, `blaze: not
  ported yet: <Java method>: a result that holds an unpaired surrogate (UTF-16) with
  --internal_starlark_utf_8_byte_strings=false`, the one failure site, with a `PORT: not ported
  yet:` note naming what a string form with code units would also cover: everything done with
  such a value afterwards, including its `json.encode` (U+FFFD, Json.java:306) and its printing
  (`?`). Callers: `InstrLen` and the `len` builtin, `InstrArrayIndex`, `InstrSlice`, `elems`,
  `find`, `rfind`, `index`, `rindex`, `count`, `startswith`, `endswith` (whenever the receiver
  holds such a character, with or without `start`/`end`), and `strip`/`lstrip`/`rstrip` when
  `chars` holds one too. `capitalize` and `title` lose 0088's checks: `java_to_upper_case` and
  `java_is_letter` already treat a character outside the BMP as Java treats its surrogates.
- Amendment (X5 (a), root, 2026-12-23): `replace` (`values/types/string/methods.rs`) runs
  Java's loop over code units (StringModule.java:355-384) whenever the receiver holds such a
  character. With an empty `old`, a non-empty `new` and a count that reaches past a high
  surrogate, Java puts `new` between the two units; that result holds unpaired surrogates and
  fails at the one site (`StringModule.replace`). Every other case gives Java's value. Before
  the amendment Blaze worked in code points and kept the pair whole.
- Folds: `eval/compiler/expr.rs` still does not index or slice such a string at compile time; the
  compiler does not know the evaluator's flag.
- Rows (`~/.cache/blaze/work/debugger-fix/x3-probe/out/oracle-x3.txt`, sha256 5da09add…, the
  oracle with the flag false, strings made by `json.decode`; each value fingerprinted as
  `[len, hash]`, Java's `String.hashCode`): every value row equals the record; each row whose
  result holds an unpaired surrogate fails at the one site.
- Test: `patch_0108_utf16_code_units_outside_the_bmp`.
- Rows of the amendment (`~/.cache/blaze/work/debugger-fix/probe/x5a-record.txt`, sha256
  3ede5f21…, made by `scripts/x5a-replace-probe`: the oracle with the flag false, the receiver
  made by `json.decode`, each result printed with its length): every row without an unpaired
  surrogate equals the record; the four rows with one (counts 3, 4, the default and -1) fail
  at the one site. Test: `patch_0108_replace_counts_code_units`.

## 0109 — the JDK's character data for the chars U+0100..U+FFFF

- Gap (X5 survey, item e2, S1): the 0033 helpers (`values/types/string/methods.rs`) used Rust's
  Unicode properties for the chars U+0100..U+FFFF: `is_numeric` for `Character.isDigit` (which
  is Nd only), `is_alphabetic` for `isLetter` (which excludes Nl and Other_Alphabetic),
  `is_uppercase`/`is_lowercase`, and the full case mapping kept only when it is one char. Such a
  char gets into a string only through `json.decode` of a `\u` escape with
  `--internal_starlark_utf_8_byte_strings=false`. Rows of a run on the oracle's JDK
  (`~/.cache/blaze/work/debugger-fix/x5/latin1-probe.txt`, sha256 78619f6c…): U+2160 and U+2460
  are not digits, U+2160 and U+0345 are not letters, and U+1F80 upper-cases to U+1F88; Rust's
  properties gave the opposite on all of them.
- Ruling (root, 2026-12-23): the JDK's own tables, generated by a tool under scripts/ from the
  oracle's JDK, as a new patch.
- Fix: `values/types/string/java_bmp_tables.rs` (new, generated by
  `scripts/starlark-bmp-char-tables/run` on the oracle's embedded JDK 25.0.2, not edited by
  hand): sorted inclusive `u16` ranges `DIGIT`, `LETTER`, `UPPER_CASE`, `LOWER_CASE` (36, 373,
  608 and 622 ranges) for `Character.isDigit/isLetter/isUpperCase/isLowerCase(char)`, and `CASE`
  (2255 rows) of `(c, toUpperCase(c), toLowerCase(c))` for every char that one of the two maps
  changes. `string.rs` declares the module. In `methods.rs` the U+0100..=U+FFFF arms of
  `java_is_letter`, `java_is_upper_case`, `java_is_lower_case`, `java_to_upper_case`,
  `java_to_lower_case` and `java_is_digit` read the tables (`java_bmp_has`, a binary search
  over the ranges; `java_bmp_case`, a binary search in `CASE`); `single_char` goes. The Latin-1
  arms and the arm above U+FFFF are unchanged. `scripts/starlark-bmp-char-tables/run check`
  regenerates the file and compares it with the tree's.
- Test: `patch_0109_bmp_character_data_matches_the_jdk` checks every char of
  U+0100..U+FFFF except the surrogates through `isdigit`, `isalnum`, `capitalize`, `title` and
  the `title` of `"A" + c`, with the flag false, against blaze_util's tables of the same JDK made
  by another generator (`java_regex/char_tables.rs`, `java_regex/case_table.rs`, read with
  `include_str!`). `patch_0109_jdk_run_rows` asserts the four rows above
  (JDK-run checked, not Bazel-checked).

## 0110 to 0117 — memory of the frozen heaps of an analysis

These patches have no Java counterpart (the JVM's heap has no such parts) and change no Starlark
behaviour. An analysis of the lattice benchmark's tier 4 (916 thousand configured targets) keeps
about a million small frozen heaps, most with one or two values, so a heap's own size and the
memory between heaps counted for more than the values. Tests: `patch_0110_*` to `patch_0117_*`;
their expected values follow from each function's contract, not from an oracle run.

- **0110, the finished heap.** Gap: a frozen heap kept its arena's allocator (current and end
  pointers), a boxed slice of references, a name and a peak size. Fix: `allocator.rs`
  `FinishedChunks` (it cannot allocate), `heap_type.rs` `ThinRefs` and `FrozenHeapInfo`.
  `FrozenHeapRef::{name, peak_allocated_bytes, refs}` answer as before. The rest of a chunk that
  a dropped finished heap had is not given back to the pool: the chunk goes with its last heap.
- **0111, `Module::freeze_values(kept, scratch, cover)`.** Gap: `Module::freeze` freezes every
  variable and the extra value into one heap, so what an analysis needs only for a while lives as
  long as its providers. Fix: `modules.rs`; the heap of `scratch` references that of `kept`; a
  value reachable from both is in `kept`'s; a `def` gets an empty module as `post_freeze` needs
  one. `cover` stands for the references it has itself.
- **0112, two chunk pools.** Gap: a chunk is freed when every heap with a part of it is; a
  dropped heap between two kept ones left its memory unused. Fix: `per_thread.rs`
  `LONG_LIVED_ALLOCATOR` beside the existing pool; `FrozenHeap::new` uses it,
  `FrozenHeap::new_short_lived` the other one.
- **0113, covered references.** `FrozenHeap::drop_covered_references`: references go from newer
  heaps to older ones, so what is left out stays alive through what is not.
- **0114, `OwnedFrozenValue::narrowed`.** Follows single references from the owner until a heap
  that holds the value's address (`Arena::holds`). With several references it stops: any of them
  could be the one.
- **0115, `Freezer::already_frozen`.** A value this freezer has moved holds a forward pointer and
  cannot be read; the depset's `Freeze` asks for the copy.
- **0116, raw parts.** The owner is an `Arc` pointer, null for the static heap.
- **0117, `Module::with_short_lived_heap`.** For the result of a transition function, which is
  read once: it left 70 MiB of holes at tier 4.

Within existing patches, with the same behaviour: 0052 (`JavaArgs::add_named` borrows the
function's name), 0062 and 0094 (the parameter tables use starlark_map's hasher; the allowed type
names are read without a copy), 0089 (`java_builtin_binding` builds no list of the parameters).

## 0118 — unparenthesized tuples as `for`-statement iterables

- Gap: `starlark_syntax::syntax::parser_rd::Parser::parse_for_stmt` parsed the iterable of a
  `for` statement with `parse_test()`, rejecting `for key in "GONOPROXY", "GONOSUMDB":` (used in
  `gazelle` `0.55.0`'s `internal/env.bzl:223`) with `syntax error at ',': expected :`. Java's
  `Parser.parseForStatement` (and `blaze_starlark::syntax::java::parser::Parser::parse_for_statement`)
  calls `parseExpr()`, which parses an unparenthesized tuple (`parseExprList(..., false)`,
  rejecting unparenthesized trailing commas).
- Fix: `starlark_syntax/src/syntax/parser_rd.rs`: `parse_for_stmt` calls `parse_test_list(false)`
  instead of `parse_test()`. Comprehension `for` clauses (`parse_for_clause`) remain `parse_or_test()`
  matching Java's `parseTest(0)`.
- Test: `patch_0118_for_loop_unparenthesized_tuple`.
