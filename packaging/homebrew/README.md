# Homebrew tap for `openemr-rust`

Homebrew formula for installing [`openemr-rust`](https://openemr-rust.github.io)
on macOS and Linux (`OS1.14`).

**Status:** research work in progress. Not certified, not in production use,
and not for real patient data (`W0.13`).

## Install

```sh
brew install openemr-rust/tap/openemr-rust
```

This installs the four executables (`openemr-server`, `openemr-first-user`,
`openemr-migrate`, and `openemr-schema`) into Homebrew's `bin` directory and
the static `openemr-web` UI build into `$(brew --prefix)/share/openemr-rust/web`.

Verify the installation:

```sh
brew test openemr-rust/tap/openemr-rust
```

To build from the latest `main` branch instead of a release archive:

```sh
brew install --HEAD openemr-rust/tap/openemr-rust
```

## Source

This repository is published from `packaging/homebrew/` in
[`openemr-rust/openemr-rust`](https://github.com/openemr-rust/openemr-rust)
by `scripts/publish-homebrew.sh`. File issues and pull requests there.

## License

GPL-3.0-or-later, matching OpenEMR (`W0.36`).
