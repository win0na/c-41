# Working in c-41

Read [README.md](README.md) for what the app is and
[docs/architecture.md](docs/architecture.md) for why it is built this way. This
file covers changing the repository. Docs follow [docs/writing.md](docs/writing.md).

## What this is

C-41 is a native iPhone and iPad film-scan editor. SwiftUI owns the views,
controls, and chrome. Metal draws the canvas. The Rust LightCraft engine owns
decode, develop, and export through a UniFFI boundary. The app covers Library,
Develop, and Print, with a full film lab: C41 and B&W inversion, dust and scratch
removal, grain, scanner ICC, soft proof, and contact sheets.

GitHub Actions builds the app and runs the simulator. Local work uses the
shared Rust, Swift, and docs checks, with `anix ios build` as an optional Linux
build. No Mac is required. The repository and app directory are `c-41`. The app
name is `C-41`.

## Checks

`scripts/check.sh` is the gate locally and in CI:

- `cargo fmt --check` and clippy over `ffi/` and `parity/`.
- `cargo test --locked` for `ffi/` and `parity/`.
- `swift-format lint --strict` over `Sources/`, `Tests/`, and `UITests/`.
- `swift test` for the Swift package.
- The Rust tests for the vendored LightCraft crates under `engine/`.
- `./scripts/parity.sh` for the film table path.
- `./scripts/docs.sh` for the page budgets and Vale at error level.

`./scripts/check.sh --fast` skips the engine tests, parity, and docs. Use it
while editing, and run the full gate before the final commit. Run the narrow
check for the area you changed and say which command you ran.

GitHub Actions adds the simulator job: XcodeGen generates `project.yml` with
Xcode 27.2, then `xcodebuild test` runs `C41EngineTests` and `C41UITests` on an
iPad Pro 13-inch (M5). Screenshots are uploaded as artifacts. The local
simulator is not supported.

To exercise the CLI reference, build `lightcraft-cli` and run
`./scripts/parity.sh cli --cli <path>`.

## Architecture

- SwiftUI owns all UI. Do not draw controls, text, or chrome in Metal or in
  Rust.
- `C41Engine` is the only Swift module that calls Rust. UniFFI generated
  bindings stay in one target, and every other module calls through
  `C41Engine`.
- Metal presents the preview. Keep one command buffer per frame, and never copy
  a full-resolution image through the CPU per frame.
- The engine owns develop and export. C-41 owns film inversion, dust review,
  presentation, and the native interface.
- Follow the Apple Human Interface Guidelines: system navigation, system
  controls, Dynamic Type, VoiceOver, keyboard, and Pencil Pro.
- No downloaded code, no JIT, and no embedded web view.

## Platform

- The target is iOS 26 and iPadOS 26 or newer. The floor is M1 iPad and A17 Pro
  iPhone.
- Xcode 27.2 is the CI toolchain. Do not add a 28.x dependency or project
  setting.
- `project.yml` drives the app target, the framework targets, and the UI test
  target through XcodeGen. The generated `.xcodeproj` is ignored.
- `Package.swift` holds the shared modules and the engine unit tests.
  `anix ios build` is an optional local Linux build with the local SDK.
- GitHub Actions owns the simulator build, the UI tests, and the screenshot
  artifacts. The local simulator is not supported.
- A simulator screenshot or a recorded interaction is the evidence for UI work.
  A build that passes is not.
- The iPad layout sets the bar. The iPhone layout ships when it meets the same
  bar.

## Docs

[docs/writing.md](docs/writing.md) is the style guide. Read it before editing
prose, and change it and the rule it describes in the same commit.

- Second person, imperative for steps, present tense, active voice.
- One idea per sentence. Split anything over 25 words with two "and"s.
- Match `docs/build.md` for how-tos and `docs/architecture.md` for explanation.
- `README.md` is a signpost: positioning, one runnable command, links.
- `docs/reference.md` is generated in part. Never hand-edit its generated
  blocks.
- Edit the section. Never regenerate a whole page, and do not add sections the
  request did not ask for.
- Run a command before you claim it works. If you did not, say so.

The banned words live in `styles/config/vocabularies/House/reject.txt` once the
gate lands. Add a term there instead of writing a new rule.

## Upstream and legal

LightCraft is MIT OR Apache-2.0. Keep the upstream license, the `NOTICE` file,
and the attribution screen intact. A general fix goes upstream first and lands
here as a pinned revision; do not fork.

The LightCraft name appears in legal notices, the `NOTICE` file, and repository
docs. Keep it out of the app name, icon, and store copy. Do not link GPL, AGPL,
or non-commercial dependencies into the app. Do not use ArtCraft brand assets or
the `rawnind` model weights.

## Commits

`type(scope): summary`, lowercase, imperative, no period. The body says why.

Commits are signed. One concern per commit. Do not commit simulator output,
build products, generated projects, or a half-migrated engine boundary.

```text
feat(canvas): draw the preview with one command buffer per frame
```
