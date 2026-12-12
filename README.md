# c41

A native film-scan editor for iPhone and iPad. SwiftUI owns the interface,
Metal draws the preview, and a Rust engine handles decode, develop, and export.
Library, Develop, and Print cover the film workflow: inversion, dust and scratch,
grain, scanner profiles, soft proof, and contact sheets.

c41 targets iOS 26 and iPadOS 26 on M1 iPad and A17 Pro iPhone or newer. The
daily build runs on Linux through `simbox`; no Mac is required. Xcode 26.6
builds and signs device builds.

[Architecture](docs/architecture.md) · [Writing docs](docs/writing.md)

## Build

```sh
anix ios build
```

## License

MIT OR Apache-2.0. The app uses the open-source LightCraft engine; its license
and notices travel with the binary.
