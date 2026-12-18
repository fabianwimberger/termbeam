# Releasing

This project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Until a protocol change says otherwise, keep `PROTOCOL.md` versions compatible
with existing receivers.

## Version locations

- `Cargo.toml` `[workspace.package] version` is the single source for Rust
  crates and the Debian package. `scripts/build-deb.sh` reads it.
- `Cargo.lock` updates local package versions when Cargo runs after a bump.
- `web/package.json` carries its own version; keep it in sync manually.
- `CHANGELOG.md` records user-visible changes under `Unreleased`.

## Release checklist

1. Start from a clean `main` with green GitHub Actions.
2. Move `Unreleased` entries in `CHANGELOG.md` under a dated version heading and
   add a fresh `Unreleased` section.
3. Bump `[workspace.package] version` in `Cargo.toml` and `version` in
   `web/package.json`.
4. Run the full checks:

   ```bash
   cargo fmt --all -- --check
   cargo clippy --locked --workspace --all-targets -- -D warnings
   cargo test --locked --workspace
   node --test web/tests/*.test.mjs
   scripts/build-deb.sh
   scripts/test-deb-packaging.sh
   ```

5. Commit the version bump, create an annotated tag `vX.Y.Z`, and push the
   commit and tag.
6. Build release binaries with `cargo build --locked --release --workspace` and
   attach `dist/termbeam_X.Y.Z_amd64.deb` to the GitHub release. Build the
   package against the declared glibc 2.35 baseline (see below). Release
   packaging is manual; there is no release workflow yet.
7. Deploy `web/` to the HTTPS static host if the browser receiver changed. The
   directory is served as-is, with vendored libraries under `web/vendor/`.
8. Verify the release notes and changelog match the tagged commit.

## Debian package baseline

- The package Maintainer is `Fabian Wimberger <fabian.wimberger@proton.me>`.
  Verify the generated Debian `control` file contains the same maintainer.
- Build release binaries against the glibc 2.35 baseline declared by the
  package `Depends`. If the build host changes, inspect binary symbol versions
  with `readelf --version-info` or `objdump -T` and confirm none require a newer
  glibc before attaching the `.deb`.
- Verify the package permissions and lifecycle: a default install with an empty
  passphrase creates no `/etc/termbeam/termbeam.conf`; a non-empty passphrase
  creates it as `root:termbeam` mode `0640`; reconfigure preserves other lines
  and clears the password on an empty answer; purge removes config and debconf
  data.

## Public repository checks

Before a repository becomes public:

- The current repository and its current history are free of
  `.gitea/workflows/ci.yml` and the private hostname from the former private
  Gitea runner; `.github/workflows/ci.yml` is the CI definition.
- Confirm git history contains no removed private code, private hostnames or
  credentials. Starting from a fresh initial commit is the simplest option if
  history is not needed.
- Confirm `SECURITY.md`, `CODE_OF_CONDUCT.md`, `Cargo.toml`,
  `packaging/deb/copyright` and the Debian `Maintainer` field use the public
  contact address `fabian.wimberger@proton.me`.
- Check that `README.md` links, badges and the repository URL match the public
  repository.

## Protocol compatibility

Do not change existing frame layouts in place. Add a version or documented
extension, update [../PROTOCOL.md](../PROTOCOL.md), update both
`crates/core` and `web/protocol.js`, regenerate vectors, and note the change in
the changelog.
