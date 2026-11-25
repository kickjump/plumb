# Plumb

**Is the story plumb?** Plumb is a reality checker on a 3D globe. Take something reported about the real world, such as a rocket launch, an explosion, or a journey, and test each claim in it against physics: what it would take, where the difficulty lies, and how much room the uncertainty leaves.

Every finding reads "consistent or inconsistent under these assumptions", never "the truth".

## Status

The project is being rebuilt on [LeptosKit](https://github.com/leptoskit/leptoskit) for the web, iOS, Android, HarmonyOS, macOS, Linux, Windows, and a browser extension. This commit is the clean base that the rebuild lands on.

## Layout

| Path       | What it holds                               |
| ---------- | ------------------------------------------- |
| `crates/`  | Library crates, added as the rebuild lands  |
| `xtask/`   | Project tasks, run with `cargo xtask <task>` |

## Develop

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo xtask --help
```
