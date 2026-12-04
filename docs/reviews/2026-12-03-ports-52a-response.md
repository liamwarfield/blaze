# Response: ports at checkpoint 52, review 52a

## Item 5: tag attributes and aspect integers (server-5)

Implementer: server-5 (Opus 5.5). Tree: HEAD a65d3e86 plus uncommitted work. Binary:
`~/.cache/blaze/work/server-5/blaze-rel` (release build of that tree, 2026-12-03). Oracle:
`~/.cache/blaze/oracle/bazel-9.3.2-linux-x86_64`. Probe: `~/.cache/blaze/work/server-5/probe-ap.sh`
(workspace `ws10`, one output root per side, `--max_idle_secs=60`, shut down at the end); records
`probe-ap-bazel.txt` and `probe-ap-blaze.txt` in that directory, equal byte for byte (16 cases).

### AP-1: big ints in `values` — fixed

What Java does with an attribute int at the pin:

| Path | Java | Size |
|---|---|---|
| a value in a BUILD file, a default (`attr.int(default=)`, `attr.int_list(default=)`), an `int_list` element | `Type.INTEGER.convert` (Type.java:357; a list converts each element) | signed 32-bit: "got N, want value in signed 32-bit range" |
| an element of `values = [...]` | `new AllowedValueSet(values)` (StarlarkAttrModule.java:455, Attribute.java:218): the Starlark values themselves, `Starlark.checkValid` only | any `StarlarkInt` (and any valid Starlark value) |
| an aspect parameter from `--aspects_parameters` | `StarlarkInt.parse` (StarlarkDefinedAspect.java:272, :394) | any size |
| the check | `AllowedValueSet.apply`: `ImmutableSet.contains`, `StarlarkInt.equals` by value | |

Blaze before: `values` took only an `i32` ("unsupported allowed value of type 'int'", a text that
is not Java's), and the aspect check treated a parameter beyond 32 bits as matching nothing.

Changes:
- `attr_module.rs` `allowed_value`: an int is `AttrValue::Int` in the 32-bit range, else
  `AttrValue::WideInt` (the canonical form, so equal ints are equal values). Values of other
  types: see "Completion" below (first an `unported!`, now ported).
- `aspect.rs` `CastedParameter::to_attr_value`: a parameter beyond 32 bits is `WideInt` and is
  checked against the set; its doc comment claimed the opposite, and it is corrected.
- `attribute.rs` `java_to_string` (used by `getErrorReason`): `WideInt` prints its digits (it
  printed the Rust debug form).
- `attr_value.rs`: the doc of `WideInt` names its two sources.
- The converted paths keep Java's 32-bit check, and all of them already matched the oracle.

Oracle against Blaze (all the same): aspect `values = [1, BIG, -BIG]` with `n` = BIG, -BIG, 1,
`0x56BC75E2D630FFFFF` (prints BIG), and the error for 2 and for BIG-1 ("has to be one of '1',
'99999999999999999999', or '-99999999999999999999' instead of '2'"); an aspect with `default = 1,
values = [1, BIG]` with and without `n=BIG`; a rule with `values = [1, BIG, -BIG, 1]` (the
duplicate is dropped from the message); `attr.int(default = BIG)`, a BUILD file passing BIG,
an `int_list` element BIG, and `attr.int_list(default = [1, BIG])` (the 32-bit texts).

Tests (`blaze_packages/src/starlark_defs/tests.rs`): `test_attr_int_values_of_any_size`,
`aspect_int_parameter_of_any_size_in_values`. Before the fix, the first fails and the second
cannot load its `.bzl`.

### TA-1 — fixed

`repo_spec.rs` `serialize_object`: the two texts "Unable to parse StarlarkInt to Integer: ..." no
longer carry `net.starlark.java.eval.EvalException: ` (`EvalException.toString` is its message when
there is no call stack, EvalException.java:135). The oracle prints the same text (`mv4`).

### TA-2 — fixed for floats

A float tag value now fails with Java's text, `Unsupported type: class
net.starlark.java.eval.StarlarkFloat` (AttributeValuesAdapter.java:105). The comment that claimed
the type check runs first is corrected. Other value types keep `unported!` (their Java class is not
ported).

Tests (`blaze_bzlmod_model/tests/attribute_values_adapter_test.rs`): `serialize_int_beyond_64_bits`,
`serialize_int_beyond_32_bits`, `serialize_float`.

### Runs

`blaze_packages` (all its test targets): 471 passed, 0 failed, 156 ignored. `blaze_bzlmod_model`
(all its test targets): 141 passed, 0 failed, 10 ignored.

### Completion (root's order after AP-1): `values` elements of every type

Java keeps every valid Starlark value of `values` (`AllowedValueSet`, compared with
`candidate.equals(target)`). Only `attr.int` and `attr.string` take `values`
(StarlarkAttrModule.java:685, :711; `attr.string_dict(values = ...)` fails on both sides with
"string_dict() got unexpected keyword argument 'values'"). So the attribute value it is compared
with is a string or a `StarlarkInt`.

Oracle (`~/.cache/blaze/work/server-5/probe-av.sh`, workspace `ws11`; records `probe-av-bazel.txt`
and `probe-av-blaze.txt`, equal byte for byte):

| `values` | Value | Oracle (and Blaze) |
|---|---|---|
| `["a", 1.5, None, [1, "x"], (1,), {"k": "v"}, struct(x = 1)]` (`attr.string`) | `"a"` / `"b"` | accepted / "has to be one of 'a', '1.5', 'None', '[1, "x"]', '(1,)', '{"k": "v"}', or 'struct(x = 1)' instead of 'b'" |
| `[1.0, 2]` (`attr.int`) | 1, 2 / 3 | accepted (1.0 equals 1) / "one of '1.0' or '2'" |
| `[1, 1.0, 2, 2]` | 3 | "one of '1' or '2'" (equal elements dropped, the first stays) |
| `[None]` (`attr.string`) | unset / `"x"` | accepted (the check is on set values) / "one of 'None'" |
| `[1e20, 0.1, nan, nan, inf, -0.0, 3]` | 3 / 4 | accepted / "one of '1e+20', '0.1', 'nan', '+inf', '-0.0', or '3'" (NaN equals NaN) |
| `["a", _f, len, depset([1])]` | `"b"` | "one of 'a', '_f()', 'len', or 'depset([1])'" (`StarlarkFunction.toString` is `name(params)`, `BuiltinFunction.toString` the name) |
| `["a", Label("//x:y"), [Label("//x:y")], {Label("//x:y"): (1, None)}]` | `"b"` | "one of 'a', '//x:y', '[Label("//x:y")]', or '{Label("//x:y"): (1, None)}'" |
| `[2147483648.0, 1e300]` (`attr.int`) | 1 | "one of '2147483648.0' or '1e+300'" |
| aspect `attr.string(default = "x", values = ["x", 1.5, None])` | `p=x` / `y`, `1.5`, `None` | runs / "one of 'x', '1.5', or 'None' instead of '<p>'" (the string "1.5" does not equal the float 1.5) |
| `starlark_doc_extract` of these rules | | `values` rendered as `reprWithoutLabelConstructor`: `"\"a\""`, `"1.5"`, `"<function _f from //d:defs.bzl>"`, `"<built-in function len>"`, `"[\"//x:y\"]"`, `"{\"//x:y\": (1, None)}"`, ... |

Port:
- `AttrValue::StarlarkObject(Arc<AllowedStarlarkValue>)` (`types/attr_value.rs`). It holds three
  things. The value's Java `toString`, taken when `attr.*` is called:
  - `None`;
  - a float's repr;
  - a Label's canonical form;
  - the repr of a list, tuple, dict, set, depset or struct;
  - `name(params)` for a def;
  - the name for a builtin or a bound method.

  Its float (`StarlarkFloat.equals`: the exact `intEqualsFloat`, StarlarkInt.java:750). And the
  value as data (`StarlarkData`), rebuilt for doc extraction. Any other value is kept as its repr;
  only one that holds a Label inside is `unported!` there. The variant is never an attribute's
  value: the four exhaustive matches over attribute values say so with `unreachable!`.
- `attr_module.rs`: drops equal elements first, keeping the first (`ImmutableSet.copyOf`; Starlark
  equality, with NaN equal to NaN as in `StarlarkFloat.equal`). Then it converts each element.
- `AllowedValueSet::apply` calls `candidate.equals(target)`; `getErrorReason` prints each
  element's `toString`.
- What stays `unported!`: `toString` of a value whose Java class has no `toString` of its own
  (`Object.toString` prints the class and an identity hash: a provider, a rule, an aspect, an
  attribute descriptor, `select`). Java's text there cannot be reproduced. It is reached only when
  such a value is in `values` *and* a target sets a value not in the list, which is an error in
  both. A valid `.bzl` with any element type, used with valid values, does not reach it.
- Declared (PORT note): a NaN inside a list or a tuple in `values` compares as Starlark's `==`
  does (unequal) when duplicates are dropped; Java's `Sequence.sameElems` would treat it as equal.

Tests (`blaze_packages/src/starlark_defs/tests.rs`, oracle rows): `test_attr_values_of_other_types`,
`test_attr_int_values_with_floats` (plus Java-derived rows: `1e20` matches the parameter
100000000000000000000, `-0.0` matches 0). Runs: `blaze_packages` 473 passed, 0 failed, 156 ignored;
`blaze_starlarkdocextract` 77 passed, 0 failed.

Seen on the way (not this item; for root): `probe-ap.sh` case "aspect a2
n=0x56BC75E2D630FFFFF" printed the aspect's DEBUG line again in the oracle and in the first AP-1
run of Blaze. On the tree of 2026-12-03 ~20:00 Blaze no longer prints it, twice in a row. The
same key requested again is not re-printed on either side with small ints
(`probe-replay.sh`, three orders, equal), so the oracle's re-print is specific to the big
parameter. My change does not reach that path (an all-int `values` list converts exactly as at the
AP-1 run). Not found yet.
