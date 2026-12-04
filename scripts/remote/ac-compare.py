"""Compares two stores written by scripts/remote/ac-compare run (see `scripts/remote/ac-compare help`).

usage: ac-compare.py PROTO_DIR STORE_ROOT_A STORE_ROOT_B
"""
import hashlib
import os
import subprocess
import sys

if len(sys.argv) != 4 or sys.argv[1] in ("help", "-h", "--help"):
    print(__doc__)
    sys.exit(0 if len(sys.argv) > 1 and sys.argv[1] in ("help", "-h", "--help") else 2)
proto_dir, side_a, side_b = sys.argv[1:]
REAPI = "build/bazel/remote/execution/v2/remote_execution.proto"
PKG = "build.bazel.remote.execution.v2"
# The well-known protos (google/protobuf/*.proto) the REAPI protos import.
WELL_KNOWN = os.path.expanduser("~/.cache/blaze/test-deps/protobuf-33.4/src")


def load(store):
    """{'ac': {hash: bytes}, 'cas': {hash: bytes}} of a worker store directory."""
    out = {"ac": {}, "cas": {}}
    for dirpath, _, files in os.walk(store):
        parts = dirpath.split(os.sep)
        kind = "ac" if "ac" in parts[-2:] else "cas" if "cas" in parts[-2:] else None
        if kind is None:
            continue
        for f in files:
            if len(f) == 64:
                with open(os.path.join(dirpath, f), "rb") as fh:
                    out[kind][f] = fh.read()
    return out


def decode(message, data):
    r = subprocess.run(
        ["protoc", "-I", proto_dir, "-I", WELL_KNOWN, "--decode=%s.%s" % (PKG, message), REAPI],
        input=data, capture_output=True, check=False)
    if r.returncode != 0:
        sys.exit("protoc could not decode a %s: %s" % (message, r.stderr.decode().strip()[:500]))
    return r.stdout.decode()


VOLATILE = ("worker:", "_timestamp", "seconds:", "nanos:")


def split_volatile(text):
    """The decoded ActionResult without the execution metadata's timestamps and worker."""
    keep, volatile, depth_stack = [], [], []
    for line in text.splitlines():
        stripped = line.strip()
        in_ts = any(s.endswith("_timestamp {") for s in depth_stack)
        if stripped.endswith("{"):
            depth_stack.append(stripped)
        if stripped == "}":
            closing = depth_stack.pop() if depth_stack else ""
            if closing.endswith("_timestamp {"):
                volatile.append(line)
                continue
        if in_ts or stripped.endswith("_timestamp {") or stripped.startswith("worker:"):
            volatile.append(line)
        else:
            keep.append(line)
    return "\n".join(keep), "\n".join(volatile)


def digest_of(text_block, field):
    """hash/size of `field { hash: ... size_bytes: ... }` in a decoded message."""
    lines = text_block.splitlines()
    for i, line in enumerate(lines):
        if line.strip() == field + " {":
            h = s = None
            for l in lines[i + 1:i + 4]:
                l = l.strip()
                if l.startswith("hash:"):
                    h = l.split('"')[1]
                if l.startswith("size_bytes:"):
                    s = int(l.split(":")[1])
            return h, s
    return None, None


def tree(cas, root_hash, out):
    """Collects the Directory blobs of an input root: {hash: bytes}."""
    if root_hash in out or root_hash not in cas:
        return
    out[root_hash] = cas[root_hash]
    text = decode("Directory", cas[root_hash])
    for line in text.splitlines():
        if line.strip().startswith("hash:") and "directories {" in text:
            pass
    # Follow the `directories { ... digest { hash: ... } }` entries.
    lines = text.splitlines()
    for i, line in enumerate(lines):
        if line.strip() == "directories {":
            for l in lines[i + 1:i + 6]:
                if l.strip().startswith("hash:"):
                    tree(cas, l.strip().split('"')[1], out)
                    break


for mode in ("cache", "exec"):
    a = load(os.path.join(side_a, "store-" + mode))
    b = load(os.path.join(side_b, "store-" + mode))
    print("== %s: action results %d / %d, CAS blobs %d / %d" % (
        mode, len(a["ac"]), len(b["ac"]), len(a["cas"]), len(b["cas"])))
    only_a = sorted(set(a["ac"]) - set(b["ac"]))
    only_b = sorted(set(b["ac"]) - set(a["ac"]))
    for k in only_a:
        print("  AC key only in %s: %s" % (os.path.basename(side_a), k))
    for k in only_b:
        print("  AC key only in %s: %s" % (os.path.basename(side_b), k))
    for k in sorted(set(a["ac"]) & set(b["ac"])):
        ra, rb = a["ac"][k], b["ac"][k]
        ta, tb = decode("ActionResult", ra), decode("ActionResult", rb)
        ka, va = split_volatile(ta)
        kb, vb = split_volatile(tb)
        status = "bytes equal" if ra == rb else (
            "equal apart from timestamps/worker (%d / %d bytes)" % (len(ra), len(rb))
            if ka == kb else "DIFFERENT (%d / %d bytes)" % (len(ra), len(rb)))
        print("  AC %s: %s" % (k[:12], status))
        if ka != kb:
            import difflib
            for line in difflib.unified_diff(ka.splitlines(), kb.splitlines(), "a", "b", lineterm="", n=2):
                print("     " + line)
        if mode == "exec":
            # The AC key is the Action's digest.
            if k in a["cas"] and k in b["cas"]:
                print("    Action: %s" % ("bytes equal" if a["cas"][k] == b["cas"][k] else "DIFFERENT"))
                act = decode("Action", a["cas"][k])
                ch, _ = digest_of(act, "command_digest")
                rh, _ = digest_of(act, "input_root_digest")
                if ch:
                    print("    Command %s: %s" % (ch[:12], "bytes equal" if a["cas"].get(ch) == b["cas"].get(ch) else "DIFFERENT"))
                if rh:
                    ta_, tb_ = {}, {}
                    tree(a["cas"], rh, ta_)
                    tree(b["cas"], rh, tb_)
                    same = ta_ == tb_
                    print("    input root %s: %d directories, %s" % (rh[:12], len(ta_), "bytes equal" if same else "DIFFERENT"))
            else:
                print("    Action blob missing on a side (%s / %s)" % (k in a["cas"], k in b["cas"]))
