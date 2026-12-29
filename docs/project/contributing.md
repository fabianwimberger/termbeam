---
icon: lucide/git-pull-request
---

# Contributing

The repository files are authoritative:
[CONTRIBUTING.md](https://github.com/fabianwimberger/termbeam/blob/main/CONTRIBUTING.md)
covers issues, development setup, commit conventions and the pull request
process, and
[CODE_OF_CONDUCT.md](https://github.com/fabianwimberger/termbeam/blob/main/CODE_OF_CONDUCT.md)
covers community expectations. Report security problems privately as described
in [SECURITY.md](https://github.com/fabianwimberger/termbeam/blob/main/SECURITY.md).

## Local checks

Build and test from the repository root:

```bash
cargo build --release
cargo test --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
node --test web/tests/*.test.mjs
scripts/build-deb.sh
scripts/test-deb-packaging.sh
```

Read [Architecture](../architecture.md) for the crate layout and
[Testing](../testing.md) for test coverage before changing protocol or renderer
code.

## Documentation site

The site is built with Zensical from `docs/` and configured in `zensical.toml`.
For documentation changes, build it with strict warnings as errors:

```bash
uvx --from zensical==0.1.8 zensical build --clean --strict
```

The [Pages workflow](https://github.com/fabianwimberger/termbeam/blob/main/.github/workflows/pages.yml)
deploys the receiver at `/` and the documentation at `/docs/`.
