# Support

## Ask a question or report a bug

Use GitHub Issues:

https://github.com/win0na/c-41/issues

For a bug, include the command you ran, its output, and your platform. For a
build problem, include the result of `./scripts/check.sh`.

## Build and interface questions

The local simulator is not supported. The simulator build and screenshots come
from [GitHub Actions](https://github.com/win0na/c-41/actions). The local gate runs
the Rust and Swift checks, the engine tests, the parity harness, and the docs
gate:

```sh
./scripts/check.sh
```

## Read the docs

- [Architecture](docs/architecture.md) explains the app and engine boundary.
- [Contributing](CONTRIBUTING.md) covers the local gate and pull requests.
- [README](README.md) covers the project and requirements.

## Report a security issue

Do not open a public issue for a vulnerability. Follow [SECURITY.md](SECURITY.md).

## Code of conduct

Follow [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) in every project space.
