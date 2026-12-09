# Working on Moon

Keep portable window-state transitions in [moon-core](crates/moon-core) and Windows API calls and hooks in [moon-win](crates/moon-win). Use [Contributing](CONTRIBUTING.md#build-and-test) for native builds, WSL setup and website checks. Work on a review branch: a successful push to `main` triggers a release.

## Choose the check that observes the change

- Portable Rust: run `cargo test --workspace --locked`. For config or IPC schema changes, regenerate the checked-in reference files with the commands in the [core CI job](.github/workflows/check.yml).
- Embedded Settings frontend: run `just settings-test` and commit the regenerated `apps/settings/dist` alongside the source. These browser tests do not exercise the native Settings host.
- Window management: run [desktop integration](docs/validation-integration.md) on a disposable Windows desktop. Describe what happened to the other windows and what Moon restored on exit. Redact personal window titles and paths from evidence you share.

Report native results by architecture and revision. A green installer or CI job does not establish that a foreground keyboard check ran. For game switching, use the [per-architecture Alt+Tab evidence](docs/gaming-mode.md#verification); report a skipped or untested path as such.
