# Contributing

C-41 is an open-source native film-scan editor for iPhone and iPad. Read
[docs/architecture.md](docs/architecture.md) before you change the engine
boundary. It explains where Swift ends and Rust begins.

## Set up

The engine is a git submodule. After a fresh clone, run:

```sh
git submodule update --init
```

XcodeGen reads `project.yml`. The generated `.xcodeproj` is ignored.

## Run the checks

The gate needs Rust, Swift, `swift-format`, and Vale. Run it before your final
commit:

```sh
./scripts/check.sh
```

It runs Rust format, clippy, crate tests, Swift format, Swift unit tests, the
engine tests, the film parity harness, and the docs gate. Use the fast gate
while editing:

```sh
./scripts/check.sh --fast
```

The fast gate skips the engine tests, parity, and docs. Run the full gate before
you open a pull request. You do not need a Mac for either gate.

## Build the app

An optional Linux build uses the local SDK:

```sh
anix ios build
```

CI is authoritative. It pins Xcode 27.2 exactly on a GitHub-hosted macOS runner,
builds the simulator app, and runs the unit and UI tests. The local simulator is
not supported. For interface work, attach a simulator screenshot from the CI
artifacts to the pull request. A passing build is not enough.

## Repository layout

| Path | Contents |
| --- | --- |
| `Sources/C41App` | App target |
| `Sources/C41UI` | Shared views |
| `Sources/C41Engine` | UniFFI boundary |
| `Tests/C41EngineTests` | Engine unit tests |
| `UITests` | UI tests |
| `ffi/` | Rust `C41-ffi` crate |
| `parity/` | Film parity harness |
| `engine/` | LightCraft submodule |
| `scripts/` | Local checks |
| `project.yml` | XcodeGen project |
| `Package.swift` | Swift package |

## Licensing

C-41 is MIT OR Apache-2.0. LightCraft is MIT OR Apache-2.0. Keep its attribution
and `NOTICE` intact. Do not add GPL, AGPL, or non-commercial dependencies.

## Commits

Sign every commit. Use `type(scope): summary`, lowercase and imperative, with no
period at the end. One concern per commit. The body says why.

```text
feat(canvas): draw the preview with one command buffer per frame
```

Do not commit a broken engine boundary, build products, generated projects, or
simulator output.

## Pull requests

Push a branch and open a pull request against `main`. `main` requires green
checks, signed commits, a linear history, and no force-push.

There are no issue or pull request templates. Describe the change in your own
words and include the command you ran with its result. Changes to the interface
need simulator evidence from GitHub Actions.
