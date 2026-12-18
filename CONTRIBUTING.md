# Contributing to termbeam

Thanks for helping improve termbeam.

## Before you start

- Use the GitHub issue templates for bugs and feature requests.
- Report security problems privately as described in [SECURITY.md](SECURITY.md).
- Small fixes and documentation changes can go straight to a pull request.
- For larger changes or new protocol behavior, open an issue first so the
  design can be discussed.

## Development setup

Requirements:

- Rust 1.88 or newer
- Node.js 20 or newer for the browser receiver tests
- `ar`, `tar`, `gzip`, `md5sum` and `readelf` or `objdump` for building the
  Debian package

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

Read [docs/architecture.md](docs/architecture.md) for the crate layout and
[docs/testing.md](docs/testing.md) for test coverage before changing protocol or
renderer code.

`node --test web/tests/*.test.mjs` and `cd web && npm test` run the same web
tests. The Debian package is written to `dist/`.

## Making changes

- Create a topic branch from `main` and keep each pull request focused.
- Add tests for behavior changes and bug fixes.
- Update `README.md`, `PROTOCOL.md`, `docs/` or `CHANGELOG.md` when behavior,
  configuration or the wire format changes.
- Keep messages and public text plain and factual. Do not include secrets,
  private hostnames, real customer data or personal credentials in commits,
  tests, issues or pull requests.
- Use Conventional Commits (`feat:`, `fix:`, `docs:`, `ci:`, `deps:`,
  `chore:`, `style:`, `refactor:`).
- Leave unrelated changes out of the pull request.

## Pull requests

- Describe what changed, why it is needed and how it was tested.
- Make sure the CI checks pass: formatting, clippy, Rust tests, browser
  receiver tests, release build and Debian package build.
- By submitting a pull request you agree to license your contribution under
  the MIT License in [LICENSE](LICENSE). No contributor license agreement is
  required.

## Code of conduct

Participation in this project is governed by
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
