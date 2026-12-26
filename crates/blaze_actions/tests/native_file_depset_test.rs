//! Depsets of `File`s hold only their set of artifacts once they are frozen
//! (`blaze_starlark::depset::NativeElement`). To Starlark they are the depsets they were: each
//! case here is evaluated with `File`s and with their paths as strings, which stay Starlark
//! values, and the two must agree.

use std::any::Any;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, LazyLock};

use blaze_actions::ActionLookupKeyRef;
use blaze_actions::actions::action_lookup::ActionLookupKey;
use blaze_actions::actions::artifact::{Artifact, SpecialArtifactType};
use blaze_actions::actions::artifact_root::{ArtifactRoot, RootType};
use blaze_actions::analysis::starlark::starlark_file::{StarlarkFile, artifact_from_value};
use blaze_cmdline::Label;
use blaze_collect::NestedSet;
use blaze_starlark::depset::{Depset, nested_set_of_array_to_list};
use blaze_starlark::loader::LoadMap;
use blaze_vfs::{DigestHashFunction, Path, PathFragment, UnixFileSystem};
use starlark::environment::FrozenModule;
use starlark::values::{Heap, OwnedFrozenValue, Value};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct NullArtifactOwner;

impl fmt::Display for NullArtifactOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NULL_ARTIFACT_OWNER")
    }
}

impl ActionLookupKey for NullArtifactOwner {
    fn get_label(&self) -> Option<Label> {
        Some(Label::parse_canonical("//null/action:owner").unwrap())
    }
    fn get_configuration_checksum(&self) -> Option<String> {
        None
    }
    fn function_name(&self) -> &'static str {
        "NULL_ARTIFACT_OWNER"
    }
    fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
        other.as_any().is::<NullArtifactOwner>()
    }
    fn key_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

static ROOT: LazyLock<ArtifactRoot> = LazyLock::new(|| {
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let exec_root = Path::create(PathFragment::create("/exec"), &fs);
    ArtifactRoot::as_derived_root(&exec_root, RootType::OUTPUT, &["out"])
});

/// A tree artifact if its name starts with `tree`.
fn artifact(path: &str) -> Artifact {
    let exec_path = ROOT.get_exec_path().get_relative_str(path);
    let owner = ActionLookupKeyRef::new(NullArtifactOwner);
    if path.starts_with("tree") {
        Artifact::create_special_artifact(ROOT.clone(), exec_path, owner, SpecialArtifactType::TREE)
    } else {
        Artifact::create_derived_artifact(ROOT.clone(), exec_path, owner)
    }
}

#[starlark::starlark_module]
fn natives(builder: &mut starlark::environment::GlobalsBuilder) {
    fn file<'v>(path: &str, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        Ok(heap.alloc(StarlarkFile::new(artifact(path))))
    }

    fn args<'v>(eval: &mut starlark::eval::Evaluator<'v, '_, '_>) -> starlark::Result<Value<'v>> {
        let semantics = blaze_starlark::thread::ThreadContext::get(eval)?
            .semantics
            .clone();
        let heap = eval.heap();
        Ok(blaze_actions::analysis::starlark::args::new_args(
            heap, semantics,
        ))
    }

    fn same<'v>(a: Value<'v>) -> starlark::Result<Value<'v>> {
        Ok(a)
    }
}

fn artifacts(depset: Value) -> NestedSet<Artifact> {
    Depset::from_value(depset)
        .unwrap()
        .to_nested_set_cached(&mut |v| Ok(artifact_from_value(v).unwrap()))
        .unwrap()
}

fn eval(code: &str, loads: &LoadMap) -> FrozenModule {
    let semantics = Arc::new(blaze_starlark::StarlarkSemantics::default());
    let globals = blaze_starlark::env::universe_builder(&semantics)
        .with(blaze_starlark::depset::register_depset)
        .with(natives)
        .build();
    let compiled =
        blaze_starlark::eval::compile(blaze_starlark::FileKind::Bzl, "t.bzl", code.to_owned())
            .unwrap();
    let ctx = blaze_starlark::thread::ThreadContext::new(
        blaze_starlark::thread::Phase::BzlLoad,
        semantics,
        Arc::new(blaze_starlark::thread::CollectingEvents::default()),
    );
    blaze_starlark::eval::exec_module(
        compiled,
        &globals,
        loads,
        &ctx,
        &blaze_starlark::eval::EvalOptions::default(),
    )
    .unwrap()
}

/// `$` before a string stands for the element.
const LOWER: &str = "\
abc = depset([$'a', $'b', $'c'])
one = depset([$'o'])
none = depset()
over = depset([$'d', $'b'], transitive = [abc, one])
shared = depset(transitive = [abc], order = 'postorder')
pre = depset([$'p'], transitive = [over], order = 'preorder')
top = depset([$'t', $'a'], transitive = [depset([$'x', $'y'], order = 'topological'), abc], order = 'topological')
";

const UPPER: &str = "\
load('lower', 'abc', 'one', 'none', 'over', 'shared', 'pre', 'top')
again = depset(transitive = [abc])
both = depset([$'z'], transitive = [abc, shared, over, one, none])
one_more = depset([$'o', $'a'], transitive = [one])
post = depset([$'q', $'c'], transitive = [shared, over], order = 'postorder')
topmost = depset([$'t', $'n'], transitive = [top, abc], order = 'topological')
hidden = depset([$'h', $'i'], transitive = [both, pre])
lists = [d.to_list() for d in [abc, over, shared, pre, top, again, both, one_more, post, topmost]]
equal = [abc == again, abc == shared, over == pre, abc == abc, len({abc: 1, shared: 3})]
";

const LOWER_NAMES: [&str; 7] = ["abc", "one", "none", "over", "shared", "pre", "top"];
const UPPER_NAMES: [&str; 6] = ["hidden", "again", "both", "one_more", "post", "topmost"];

fn modules(files: bool) -> (FrozenModule, FrozenModule) {
    let code = |code: &str| {
        // `$'a'` becomes `file('a')` or `same('out/a')`.
        let mut out = String::new();
        let mut parts = code.split("$'");
        out.push_str(parts.next().unwrap());
        for part in parts {
            let (path, rest) = part.split_once('\'').unwrap();
            if files {
                out.push_str(&format!("file('{path}')"));
            } else {
                out.push_str(&format!("same('out/{path}')"));
            }
            out.push_str(rest);
        }
        out
    };
    let lower = eval(&code(LOWER), &LoadMap::new());
    let mut loads = LoadMap::new();
    loads.insert("lower", lower.clone());
    let upper = eval(&code(UPPER), &loads);
    (lower, upper)
}

/// A `File` by its path, any other value by its repr.
fn show(v: Value) -> String {
    match artifact_from_value(v) {
        Some(a) => format!("{:?}", a.get_exec_path_string()),
        None => match starlark::values::list::ListRef::from_value(v) {
            Some(l) => format!("{:?}", l.iter().map(show).collect::<Vec<_>>()),
            None => v.to_repr(),
        },
    }
}

/// The order, the direct elements and the lists of the transitive members, as the debugger
/// shows them, and all elements.
type Shown = (&'static str, Vec<String>, Vec<Vec<String>>, Vec<String>);

fn shown(depset: &OwnedFrozenValue) -> Shown {
    // SAFETY: `depset` keeps the value for this call.
    let v = unsafe { depset.unchecked_frozen_value() };
    let mapped = Depset::from_value(v.to_value()).unwrap().map_elements(show);
    Heap::temp(|heap| {
        let d = Depset::from_value(v.to_value()).unwrap();
        let shown = |list: Vec<Value>| list.into_iter().map(show).collect::<Vec<_>>();
        let (order, directs, transitives) = d.debug_attributes(heap);
        let transitives = transitives
            .into_iter()
            .map(|t| shown(nested_set_of_array_to_list(t, d.order()).unwrap()))
            .collect();
        let elements = shown(d.to_list(heap).unwrap());
        assert_eq!(elements, mapped.unwrap());
        (order, shown(directs), transitives, elements)
    })
}

#[test]
fn a_frozen_depset_of_files_reads_as_the_depset_it_was() {
    let files = modules(true);
    let strings = modules(false);
    let compare = |of: fn(&(FrozenModule, FrozenModule)) -> &FrozenModule, name: &str| {
        let (f, s) = (
            of(&files).get(name).unwrap(),
            of(&strings).get(name).unwrap(),
        );
        assert_eq!(shown(&f), shown(&s), "{name}");
        let (f, s) = (
            Depset::from_value(f.value()).unwrap(),
            Depset::from_value(s.value()).unwrap(),
        );
        assert_eq!(f.order(), s.order(), "{name}");
        assert_eq!(f.approx_depth(), s.approx_depth(), "{name}");
        assert_eq!(f.is_empty(), s.is_empty(), "{name}");
        assert_eq!(f.is_singleton(), s.is_singleton(), "{name}");
        // Another element type: from the elements as values, with the same structure.
        let convert = |d: &Depset| d.to_nested_set_cached(&mut |v| Ok(show(v))).unwrap();
        assert_eq!(convert(f).to_list(), convert(s).to_list(), "{name}");
        assert_eq!(convert(f).identity(), f.identity(), "{name}");
        assert_eq!(
            convert(f).get_approx_depth(),
            convert(s).get_approx_depth(),
            "{name}"
        );
    };
    for name in LOWER_NAMES {
        compare(|m| &m.0, name);
    }
    for name in UPPER_NAMES {
        compare(|m| &m.1, name);
    }
    for name in ["lists", "equal"] {
        let (f, s) = (files.1.get(name).unwrap(), strings.1.get(name).unwrap());
        assert_eq!(show(f.value()), show(s.value()), "{name}");
    }
}

/// A set handed to Starlark and back is the set it was, with its identity, and the arrays of a
/// depset are shared by the depsets over it.
#[test]
fn the_set_of_a_depset_of_files_is_kept() {
    let (lower, _) = modules(true);
    let depset = |name: &str| lower.get(name).unwrap();
    let set = |name: &str| artifacts(depset(name).value());
    assert_eq!(set("abc").node_id(), set("shared").node_id());
    assert_ne!(set("abc").identity(), set("shared").identity());
    for name in LOWER_NAMES {
        let d = depset(name);
        let identity = Depset::from_value(d.value()).unwrap().identity();
        assert_eq!(set(name).identity(), identity, "{name}");
        Heap::temp(|heap| {
            let again = Depset::of_native(heap, &set(name));
            assert_eq!(Depset::from_value(again).unwrap().identity(), identity);
            assert_eq!(artifacts(again).node_id(), set(name).node_id());
            assert_eq!(again.to_repr(), d.value().to_repr(), "{name}");
        });
    }
}

/// The directories of an `Args` are found in its depsets, by each `Args` that has them.
#[test]
fn directories_are_found_in_frozen_depsets() {
    let mut loads = LoadMap::new();
    let lower = "\
plain = depset([file('a'), file('b')])
trees = depset([file('tree1'), file('c')], transitive = [plain])
over = depset([file('tree2'), file('tree1')], transitive = [trees, plain], order = 'topological')
inner = depset([file('tree1'), file('x')], order = 'topological')
twice = depset([file('tree1'), file('tree3')], transitive = [inner], order = 'topological')
";
    loads.insert("lower", eval(lower, &LoadMap::new()));
    let upper = "\
load('lower', 'over', 'plain', 'trees', 'twice')
def add(*depsets):
    a = args()
    for d in depsets:
        a.add_all(d)
    return a
first = add(trees)
second = add(plain, trees, over)
third = add(plain)
fourth = add(twice)
";
    let upper = eval(upper, &loads);
    let directories = |name: &str| -> Vec<String> {
        let built = blaze_actions::analysis::starlark::args::build_args(
            &upper.get(name).unwrap(),
            &mut || (*blaze_cmdline::repository_mapping::EMPTY).clone(),
        )
        .unwrap();
        let directories = built.directory_artifacts.iter();
        directories
            .map(|a| a.get_exec_path_string().to_string())
            .collect()
    };
    assert_eq!(directories("first"), ["out/tree1"]);
    assert_eq!(directories("second"), ["out/tree1", "out/tree2"]);
    assert_eq!(directories("third"), [""; 0]);
    assert_eq!(directories("first"), ["out/tree1"]);
    // Java's order: `twice.to_list()` is tree3, tree1, x.
    assert_eq!(directories("fourth"), ["out/tree3", "out/tree1"]);
}

/// The elements a conversion to another type is given live as long as the depset, as those of a
/// depset that holds values do, and a second conversion is given the same ones.
#[test]
fn converted_elements_live_as_long_as_the_depset() {
    let (lower, _) = modules(true);
    for name in LOWER_NAMES {
        let depset = lower.get(name).unwrap();
        let d = Depset::from_value(depset.value()).unwrap();
        let elements = || {
            let mut elements = Vec::new();
            d.to_nested_set(&mut |v| {
                elements.push(v);
                Ok(show(v))
            })
            .unwrap();
            elements
        };
        let first = elements();
        // Memory that was given back would be used again here.
        let other: Vec<_> = (0..64).map(|_| modules(true)).collect();
        let shown: Vec<String> = first.iter().map(|v| show(*v)).collect();
        assert_eq!(shown.len(), first.len(), "{name}");
        assert!(
            first.iter().zip(elements()).all(|(a, b)| a.ptr_eq(b)),
            "{name}"
        );
        let mut listed = d.map_elements(show).unwrap();
        let mut shown = shown;
        listed.sort();
        shown.sort();
        shown.dedup();
        assert_eq!(shown, listed, "{name}");
        drop(other);
    }
}
