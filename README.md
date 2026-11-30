# personal-apps

Small Windows programs written to replace apps that do too much. Each one does
only the part that gets used, follows the same keys as the rest of the desktop,
and is built for this PC rather than for sharing.

| App                              | Replaces | What it does                                         |
| -------------------------------- | -------- | ---------------------------------------------------- |
| [wLauncher](apps/wlauncher/)     | Raycast  | Launch apps, find files, sums, web search, clipboard |

## Layout

The repo is one Cargo workspace. Every folder in `apps/` is a program with its
own README, `install.ps1` and tests. Cargo builds all of them into the shared
`target` folder at the root, and the release settings in the root `Cargo.toml`
apply to all of them.

Code that two apps need goes into a crate under `crates/` once the second app
needs it, not before.

## Build and test

Rust is installed with the GNU host (`stable-x86_64-pc-windows-gnu`), because
this PC has no MSVC Build Tools. From the root:

```powershell
cargo test                               # every app
cargo test -p wlauncher                  # one app
cargo clippy --all-targets -- -D warnings
```

To install or update an app, run its `install.ps1`, for example
`.\apps\wlauncher\install.ps1`.

## Configs and keys

The apps' configs and the hotkeys that open them belong to the dotfiles repo
(`D:\Projects\windows-dotfiles`), which links configs into place and binds keys
for every program on this PC.
