<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/cattery-logo-vertical-dark.svg">
    <img alt="Cattery" src="assets/logo/cattery-logo-vertical-light.svg" width="240">
  </picture>
</p>

<p align="center">
  A GUI terminal app built on the felis terminal daemon
</p>

<p align="center">
  <a href="https://cattery.lambdalisue.com">Website</a> ·
  <a href="https://cattery.lambdalisue.com/docs/">Documentation</a> ·
  <a href="#install">Install</a> ·
  <a href="https://github.com/lambdalisue/cattery/releases">Releases</a> ·
  <a href="docs/spec/">Specs</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screenshot-dark.png">
    <img src="docs/images/screenshot-light.png" alt="A Cattery window on macOS in which a program has drawn a chart of the day's tides as an image, above a table, a link and a git log" width="720">
  </picture>
</p>

Cattery (a place that houses many cats) is a desktop app for
[felis](https://github.com/felis-terminal/felis) sessions. felis keeps each
session in a daemon and leaves windows to the window manager; Cattery is an
app that owns its windows: it opens a new one from its own menu, has an app
icon, and lets settings be changed in a Preferences window.

> [!NOTE]
> Cattery is early in development. Its behaviour and settings may still
> change from one release to the next.

## Install

On an Apple silicon Mac, with Homebrew:

```sh
brew install --cask lambdalisue/cattery/cattery
```

Each [release](https://github.com/lambdalisue/cattery/releases) also carries
the disk image for macOS and archives for Linux and Windows.
[Install](https://cattery.lambdalisue.com/docs/install/) says how to use them.

With Nix (prebuilt in the `cattery` Cachix cache):

```sh
nix profile add github:lambdalisue/cattery
```

## Usage

A window opens on your login shell. Closing it leaves the session running
in Cattery's daemon, and the command palette (Command-P, or Control-Shift-P
on Linux and Windows) brings it back.
[Getting started](https://cattery.lambdalisue.com/docs/getting-started/)
goes on from there.

## Development

Enter the development shell with `nix develop` (or copy `.envrc.sample` to
`.envrc` and `direnv allow`), then:

```sh
just fmt   # format every source
just ci    # everything CI runs: format check, lint, tests
cargo run  # open Cattery
```

The design lives in [docs/concept.md](docs/concept.md), the decisions behind it
in [docs/adr/](docs/adr/), and the behaviour it promises in
[docs/spec/](docs/spec/). The website is made from them, in
[cattery-site](https://github.com/lambdalisue/cattery-site).

Routine CI runs `just ci` and Linux package builds on Linux. `nix develop .#cross -c just darwin` lints, cross-compiles and links macOS Rust code and tests;
it does not run them. Use the **Native verification** workflow manually for
macOS/Windows runtime tests. Native packaging and signing stay in release
workflows; there are no scheduled native builds.

## License

MIT. See [LICENSE](LICENSE). The themes and the font Cattery ships stay under
their authors' licences; see [crates/cattery/themes/](crates/cattery/themes/)
and [crates/cattery/fonts/](crates/cattery/fonts/).
