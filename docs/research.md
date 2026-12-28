# Implementation references

Initial implementation references were checked on 2026-11-11. Toolchain versions were checked on 2026-12-28.

- Moon builds with [Rust 1.101.0](https://blog.rust-lang.org/2026/12/24/Rust-1.101.0/).
- Settings and the website build with [Bun 1.5.0](https://bun.com/blog/bun-v1.5), [TypeScript 7.1.2](https://github.com/microsoft/TypeScript/releases/tag/v7.1.2) and [Playwright 1.66.1](https://github.com/microsoft/playwright/releases/tag/v1.66.1). Vercel runs the download route on [its supported Bun 1.4.x runtime](https://vercel.com/docs/functions/runtimes/bun). The install and build commands pin Bun separately.
- [`cargo-xwin` 0.25.0](https://docs.rs/crate/cargo-xwin/0.25.0/source/README.md) downloads the Windows CRT and SDK and invokes the MSVC-compatible linker.
- Moon uses `windows`, `windows-future`, `windows-numerics` and `windows-registry` 0.101.0 for its native Windows APIs. Wry, Tao and WebView2 also pull in the 0.62 generation through their own dependency requirements. [Microsoft windows-rs release 101](https://github.com/microsoft/windows-rs/releases/tag/101).
- `/MANIFESTINPUT` was tested and requires `mt.exe` when the cross-linker lacks its XML merger. The build now writes one documented `.res` manifest record and links it with `/MANIFEST:NO`, with no external resource tool: <https://learn.microsoft.com/en-us/windows/win32/menurc/resourceheader>. `llvm-readobj --coff-resources` verified resource type 24, ID 1 and the embedded XML in the Windows executable.
- UIAccess requires a trusted signature and a protected installation location: <https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-securityoverview>.
- Application commands are delegated to the existing Explorer desktop automation object so they use Explorer's token: <https://devblogs.microsoft.com/oldnewthing/20131118-00/?p=2643/>.
- Signing uses a code-signing-only certificate with a non-exportable private key: <https://learn.microsoft.com/en-us/powershell/module/pki/new-selfsignedcertificate>.
- Named pipes must reject remote clients and explicitly restrict access: <https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-security-and-access-rights>.
- Low-level keyboard hooks have strict callback deadlines and can be removed silently: <https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc>.

The application-view cloak interface is undocumented. A successful COM call alone is insufficient: each cloak operation must be checked with `DWMWA_CLOAKED`, and failure selects off-screen parking. Windows build-specific behavior is recorded separately in validation evidence.

- CI pins actions/checkout v7.0.1 and actions/upload-artifact v7.0.2 by their release commit hashes. Fuzzing uses cargo-fuzz 0.13.2 with nightly-2026-12-27. [Rust Fuzz CI guide](https://rust-fuzz.github.io/book/cargo-fuzz/ci.html).

### Background process handles (12 November 2026)

The native redirected-launch integration exposed an inherited output pipe held by
an otherwise detached child. Rust 1.99.1's Windows `Command` implementation passes
`bInheritHandles = TRUE`; it duplicates selected standard streams but also inherits
existing inheritable handles. `inherit_handles` and `spawn_with_attributes` remain
nightly-only APIs in the current stable documentation. Before an internal spawn,
moon clears `HANDLE_FLAG_INHERIT` on its original standard handles; Rust then
creates inheritable duplicates for the explicitly selected child streams.

- [Rust 1.99.1 process implementation](https://github.com/rust-lang/rust/blob/1.99.1/library/std/src/sys/process/windows.rs)
- [Current Windows CommandExt stability](https://doc.rust-lang.org/std/os/windows/process/trait.CommandExt.html)
- [SetHandleInformation](https://learn.microsoft.com/en-us/windows/win32/api/handleapi/nf-handleapi-sethandleinformation)
