# C-41

[![CI](https://github.com/win0na/c-41/actions/workflows/ci.yml/badge.svg)](https://github.com/win0na/c-41/actions/workflows/ci.yml)

C-41 is an open-source native film-scan editor for iPhone and iPad. SwiftUI owns
the interface, Metal draws the preview, and the Rust LightCraft engine owns
decode, develop, and export through a UniFFI boundary. The film lab covers
colour-negative and B&W inversion, dust and scratch removal, grain, scanner ICC,
soft proof, and contact sheets.

## Status

C-41 is in release preparation. The app opens to four tabs: Library, Develop,
Print, and Settings. Develop carries the film lab and writes a 16-bit TIFF or
an sRGB JPEG. Print lays out a contact sheet and writes a PDF with the output
profile. Library imports by reference and keeps the film fields in an XMP
sidecar. `C41-ffi` and the parity harness pass, and GitHub Actions runs the
simulator build and the UI tests.

## Local checks

Run the local gate:

```sh
./scripts/check.sh
```

It runs Rust format, clippy, crate tests, Swift format, Swift unit tests, the
engine tests, the film parity harness, and the docs gate.
`./scripts/check.sh --fast` skips the engine tests, parity, and docs.

## Requirements

C-41 targets iOS and iPadOS 26 or newer. The device floor is M1 iPad and A17 Pro
iPhone. CI pins Xcode 27.2 exactly on a GitHub-hosted macOS runner. The
simulator build and screenshots come from GitHub Actions. The local simulator
is not supported.

## Docs

- [Architecture](docs/architecture.md)
- [Roadmap](docs/roadmap.md)
- [Contributing](CONTRIBUTING.md)
- [Security](SECURITY.md)
- [Support](SUPPORT.md)
- [Code of conduct](CODE_OF_CONDUCT.md)

## License

MIT OR Apache-2.0 ([MIT](LICENSE-MIT), [Apache-2.0](LICENSE-APACHE)). LightCraft
is MIT OR Apache-2.0. Its attribution and `NOTICE` travel with the app.
