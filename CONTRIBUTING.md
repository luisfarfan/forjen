# Contributing

Thank you for looking. FORJEN is pre-release and the repository is not public yet; this document
describes how changes are made so that it is ready when it is.

## Build and test

```sh
cargo build
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo fmt --all --check
cargo deny check                 # licences, advisories, sources
```

The toolchain is pinned in `rust-toolchain.toml`. `Cargo.lock` is committed and builds use `--locked`.
FORJEN verifies itself: `forjen verify` must pass on your change.

## Ground rules

- **The constitution comes first.** [PRODUCT_CONSTITUTION.md](PRODUCT_CONSTITUTION.md) decides what belongs
  in FORJEN; the pull request template asks its admission test.
- **Behaviour is specified by cases.** A change to what the ratchet reports comes with a conformance
  case (`conformance/README.md`). A bug report is best expressed as a failing case.
- **Languages are data.** Do not add per-language branches to the analyzer. Extend the language
  definition schema if a language needs something new, and add cases.
- **The static crate executes nothing.** No new process, network call or file write there. The only
  process is `git`, read-only, in `vcs.rs`.
- **Every path goes through `safe::resolve`.** Every write goes through the materializer.
- **No stubs.** A command or option exists only when it works and is tested. Unfinished work is listed
  in `docs/limitations.md`, not hidden behind a flag.
- **Contracts are versioned.** Changing a type in `forjen-contract` regenerates `schemas/`
  (`FORJEN_WRITE_SCHEMAS=1 cargo test -p forjen-contract schemas_are_current`). A change old documents
  cannot survive raises `SCHEMA`.
- **Messages teach.** A finding without a remedy in `remediation.toml` is incomplete.
- No telemetry, no network access, no hosted dependency. The binary's own life cycle (`forjen self`) is the
  exception, run only when a person asks, and it reaches the network through `curl`, not a client of ours.

## Commits

[Conventional Commits](https://www.conventionalcommits.org), in English, imperative, lower case, no
trailing period, header of at most 72 characters. One logical change per commit.

## Adding a language

1. Add the tree-sitter grammar crate and register it in `crates/forjen-static/src/lang.rs`.
2. Write `packs/core/lang/<name>.toml`. Loading validates every node kind and field against the grammar.
3. Add analyzer tests and conformance cases for the constructs that are specific to the language.
   Add a `[mutation]` section (operators as data, checked against the grammar too) to get `forjen mutate`;
   its mutants are pinned in `crates/forjen-static/tests/mutate.rs`.
4. State the provenance of the definition and of the default limits in `packs/core/pack.toml`.

## Licence

By contributing you agree that your contribution is licensed under Apache-2.0. Do not contribute code,
text or data you do not have the right to license that way, and say where knowledge comes from: nothing
enters a pack without provenance.
