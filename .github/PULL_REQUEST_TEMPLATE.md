## Summary

What changed and why?

## Testing

- [ ] `cargo test --workspace`
- [ ] `cargo clippy --locked --workspace --all-targets -- -D warnings`
- [ ] `cargo fmt --all -- --check`
- [ ] `node --test web/tests/*.test.mjs` (if `web/` changed)
- [ ] `scripts/build-deb.sh` (if packaging changed)

## Checklist

- [ ] I have read [CONTRIBUTING.md](CONTRIBUTING.md)
- [ ] Behavior changes are covered by tests
- [ ] Relevant docs (`README.md`, `PROTOCOL.md`, `docs/`) are updated
- [ ] No secrets, private hostnames or personal data are included
