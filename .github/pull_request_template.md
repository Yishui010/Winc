<!-- Open pull requests against `dev`. Use a `type: subject` title, for example
     `fix: keep the cursor column after undo`. -->

## Summary

<!-- What does this change, and why? Link the issue it resolves, for example "Fixes #123":
     a pull request without one becomes a draft. -->

## Change type

- [ ] Bug fix
- [ ] Feature
- [ ] Performance
- [ ] Refactor
- [ ] Documentation
- [ ] Build / tooling

## Verification

<!-- Check what you ran, and name the platforms you tested on. -->

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo xtask test --all`
- [ ] Tested by hand on: <!-- macOS / Linux / Windows -->

## Screenshots

<!-- For visible changes, add before and after screenshots. Delete this section otherwise. -->

## Checklist

- [ ] The change is focused and does not include unrelated refactoring or formatting.
- [ ] Tests cover high-value behavior without adding low-value tests (see [CONTRIBUTING.md](CONTRIBUTING.md)).
- [ ] New interface text is added in English (`en-US`), Simplified Chinese (`zh-CN`), and Traditional Chinese (`zh-Hant`).
- [ ] Startup time, memory use, and large files are not made slower. For changes to UI drawing, startup, file table/search/go-to-file, terminal, SSH/connections, or vault, run `cargo xtask bench` and record the results (see `docs/adr/0005-performance-gate.md`).
- [ ] New fork features keep connection book/vault work off the startup path (no secret file reads or background tasks when unused) and do not block the UI thread or frame path with IO/decryption/network work.
- [ ] I have read and agree to the [Contributor License Agreement](https://github.com/DEEIX-AI/Winc/blob/HEAD/.github/CLA.md).
