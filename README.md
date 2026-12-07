# Blaze

Blaze is a Rust port of the [Bazel](https://github.com/bazelbuild/bazel) build system for Linux x86-64, aiming for feature completeness with **Bazel 9.3.2**.

## Why Blaze?

The original inspiration for this project was noticing how much memory Bazel's JVM server takes up on small VMs. Rewriting Bazel in Rust seemed like an easy way to get a meaningful efficiency boost and make it much more runnable for small projects on small machines.

## How It Works

Blaze is a faithful port of Bazel 9.3.2 rather than a clean-room reimplementation with different semantics:

- **Starlark evaluation** runs on a vendored, patched [starlark-rust](https://github.com/facebook/starlark-rust).
- **Everything else** — Bzlmod module resolution, repository fetching, Skyframe evaluation, loading, analysis, configuration and transitions, action execution, sandboxing, persistent workers, remote caching and execution, Build Event Protocol, queries (`query`, `cquery`, `aquery`), and the client/server architecture — is ported from Bazel 9.3.2's Java source.
- **Verification** uses the real Bazel 9.3.2 binary as a referee, comparing outputs, build graphs, lockfiles, execution logs, and artifacts directly against Bazel, alongside Bazel's own integration test suite and real-world projects like [brotli](https://github.com/google/brotli), [re2](https://github.com/google/re2), and [workerd](https://github.com/cloudflare/workerd).

For detailed porting progress, parity scores, and remaining gaps, see [docs/porting-status.md](docs/porting-status.md) and [docs/STATUS.md](docs/STATUS.md).

## How Did I Make This?

Like most things these days, the answer is ridiculous amounts of LLM usage! I set
up a port similar to [ts-rust](https://github.com/pingdotgg/ts-rust) and let it
rip. In this case, I had the LLM match the following:

- The build graphs (`query`, `cquery`, `aquery`), lockfiles, and execution logs
  had to be byte-perfect matches against Bazel 9.3.2.
- The output build artifacts of Blaze had to be byte-perfect for real-world
  projects: [brotli](https://github.com/google/brotli),
  [re2](https://github.com/google/re2), and
  [workerd](https://github.com/cloudflare/workerd) (~44k targets across C++,
  Rust, and V8).
- Claude went file by file through the Bazel repository to port things to Rust.
- Finally, I did a pass with Gemini Neon to fix some performance issues.

## Known Wins!

1. Cold starts. Since Blaze doesn't need to wait for the JVM to spool up, cold
   starts are significantly faster. This disproportionately benefits smaller projects
   and places where you aren't running the persistent server.

   ![Cold Start Time: Blaze vs Bazel 9.3.2](assets/bench-cold-start.png)

2. Below 400k targets, Blaze runs things significantly faster and with less memory
   than Bazel.

   ![Cold Analysis Elapsed Time Across Project Sizes: Blaze vs Bazel 9.3.2](assets/bench-elapsed.png)

## Known Issues

1. The port is not complete. I'm at about 95% on this port, and I'm waiting for
   my limits to recover.
2. Memory consumption on very large projects. Blaze currently keeps the full
   build graph and per-target Starlark heaps resident with 64-bit pointers,
   whereas Bazel's JVM uses 4-byte Compressed Oops and actively evicts temporary
   Skyframe state under memory pressure. As a result, projects with more than
   ~400,000 targets use more memory than Bazel.

   ![Peak Memory (RSS) Across Project Sizes: Blaze vs Bazel 9.3.2](assets/bench-memory.png)

## Building from Source

Blaze currently targets **Linux x86-64** and requires:

- **Rust 1.97** (pinned in [`rust-toolchain.toml`](rust-toolchain.toml))
- System **zlib** (used so gzip outputs match Bazel's JDK byte-for-byte)
- An extracted **Bazel 9.3.2 install base** at build time, which gets embedded into the `blaze` binary (set `BLAZE_ORACLE_INSTALL_BASE` or run Bazel 9.3.2 once so it exists under `~/.cache/blaze/oracle-out/ur/install/`; see [`crates/blaze/build.rs`](crates/blaze/build.rs))

```sh
cargo build --release -p blaze
# or, using the repo's CPU/memory-capped wrapper:
scripts/cargo-capped build --release -p blaze
```

This produces `target/release/blaze` (omit `--release` for a faster-compiling debug build). You can invoke it inside a Bazel workspace just like `bazel`:

```sh
target/release/blaze version
cd /path/to/your/workspace && /path/to/blaze/target/release/blaze build //...
```

## Project Layout

- `crates/` — Cargo workspace organized by Bazel subsystem ([`docs/crates.md`](docs/crates.md))
- `third_party/starlark-rust/` — vendored `starlark-rust` with a numbered patch queue ([`PATCHES.md`](third_party/starlark-rust/PATCHES.md))
- `scripts/` — referee comparison tools (`scripts/oracle`) and upstream test runners (`scripts/upstream-tests`)
- [`docs/porting-status.md`](docs/porting-status.md) — feature-by-feature porting status, referee scores, and parity measurements
- [`docs/STATUS.md`](docs/STATUS.md) — live porting checkpoints and current work
- [`docs/not-ported.md`](docs/not-ported.md) — JVM-specific and out-of-scope features intentionally not ported
- [`PORTING.md`](PORTING.md) & [`AGENTS.md`](AGENTS.md) — porting contract and contributor/agent rules

## FAQ

**Q: Do you know that Blaze is the internal name at Google for Bazel?**

A: I am perfectly aware of that, and I think it's very funny to anagram it back externally. If it becomes a big enough problem, I'll probably rename this to `blaze-rs`.

**Q: Is this 100% feature-complete?**

A: Currently there are still a few outstanding unimplemented features in the code. A separate markdown file tracks this in detail: [docs/porting-status.md](docs/porting-status.md) (along with live checkpoints in [docs/STATUS.md](docs/STATUS.md)). There are also some Java/JVM-specific features that don't make sense to port over to Rust (listed in [docs/not-ported.md](docs/not-ported.md)). The plan is to get to 100% when my Claude limits reset.

**Q: What's the ultimate goal here?**

A: I'd like to have something that's fully feature-complete with Bazel, and I'd also like to make a sister project called `blaze-light` where most of the features in a full Bazel build are thrown out to make a smaller, meaner, lighter-weight version of this. I don't think I'll maintain this, but if it does become popular, I'll maintain it.

## License

Blaze is licensed under the [Apache License, Version 2.0](LICENSE). See [NOTICE](NOTICE) for upstream attribution to [Bazel](https://github.com/bazelbuild/bazel) and [starlark-rust](https://github.com/facebook/starlark-rust).
