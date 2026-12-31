# <img src="docs/theme/ship.svg" width="32" align="absmiddle" alt=""> steamship

[![CI](https://github.com/Aureliolo/steamship/actions/workflows/ci.yml/badge.svg)](https://github.com/Aureliolo/steamship/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/steamship?style=flat)](https://crates.io/crates/steamship)
[![steamship MCP server](https://glama.ai/mcp/servers/Aureliolo/steamship/badges/score.svg)](https://glama.ai/mcp/servers/Aureliolo/steamship)
[![Latest release](https://img.shields.io/github/v/release/Aureliolo/steamship?style=flat)](https://github.com/Aureliolo/steamship/releases/latest)
[![Cargo downloads](https://img.shields.io/crates/d/steamship?style=flat&label=cargo%20downloads)](https://crates.io/crates/steamship)
[![Docs](https://img.shields.io/badge/docs-aureliolo.github.io-0e7490?style=flat)](https://aureliolo.github.io/steamship/)
[![Scorecard](https://api.scorecard.dev/projects/github.com/Aureliolo/steamship/badge)](https://scorecard.dev/viewer/?uri=github.com/Aureliolo/steamship)
[![SLSA Build 3](https://img.shields.io/badge/SLSA-Build%20L3-2f6f4e?style=flat)](.github/release-process.md#slsa)
[![SBOM](https://img.shields.io/badge/SBOM-SPDX-2f6f4e?style=flat)](.github/release-process.md#what-a-release-carries)
[![Signed releases](https://img.shields.io/badge/releases-Sigstore%20signed-2f6f4e?style=flat)](https://aureliolo.github.io/steamship/install.html#verifying-a-download)
[![Rust 1.101.0](https://img.shields.io/badge/rust-1.101.0-b7410e?style=flat&logo=rust)](rust-toolchain.toml)
[![Licence: MIT OR Apache-2.0](https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-blue)](#licence)

steamship uploads your game's builds to Steam, and checks them before anything is sent. Run it at a
terminal, from CI, or let an AI app run it through its MCP server.

- A script that would upload the wrong content, such as a depot of another app, is refused before
  anything is sent, whoever started the upload.
- It runs Valve's own steamcmd with your own `app_build` and `depot_build` scripts. It sets steamcmd
  up for you, pinned and verified, and checks it again after every run.
- Each upload ends in its BuildID, or the reason it failed, read from Valve's build log rather than
  from console output.
- You log in once, at a terminal, and steamship never saves your Steam password. It redacts the
  login token from everything it prints. The token stays in
  [steamship's home](docs/install.md#the-home-folder) on your machine. `steamship ci` copies it into
  a CI secret or a file you name.

It works with any engine that exports a folder of files per platform.

## Install

```sh
# macOS and Linux
brew tap aureliolo/steamship https://github.com/Aureliolo/steamship
brew install aureliolo/steamship/steamship
# Windows
winget install Aureliolo.steamship
# with Node.js: Linux, Windows and macOS
npm install -g @aureliolo/steamship
# anywhere Rust is installed
cargo install --locked steamship
```

Every way to install, verify a download and
[uninstall](https://aureliolo.github.io/steamship/install.html#uninstalling) is on the
[install page](https://aureliolo.github.io/steamship/install.html). steamship has no telemetry:
[What steamship sends](https://aureliolo.github.io/steamship/install.html#what-steamship-sends)
lists who it connects to.

## Quick start

This is for an app that already has a build on Steam. For a new app, follow
[Your first upload](docs/uploading.md#your-first-upload).

```sh
# once, with a Steam account that may upload the app
steamship login
steamship check steam/app_build.vdf
steamship upload steam/app_build.vdf --version 1.4.0 --dry-run
steamship upload steam/app_build.vdf --version 1.4.0
```

`steam/app_build.vdf` and its depot scripts are Valve's own format. If you already upload with
steamcmd, you already have them. If not, `steamship init <app ID> --depot <depot ID>=<build folder>`
writes them, as [Starting scripts](docs/uploading.md#starting-scripts) shows. The build's description
names the version and the Git commit the scripts are at, or without Git the time of the upload.
`--dry-run` computes the whole build with Valve's tool and uploads nothing.

`steamship ci` sets up the same upload from GitHub Actions.

Once your game is in Git, `steamship upload` alone can build, check and ship the pushed commit.
[Shipping a game](docs/games.md#what-you-need) lists what it needs. For a first upload, name the
script as above.

## With an AI app

`steamship mcp` is an MCP server, so an assistant such as Claude, Codex or Copilot can check your
game and upload it. In Claude Code, after `steamship login`, run this in your game's folder:

```sh
claude mcp add steamship -- steamship mcp
```

This adds it for that folder alone. Put `--scope user` before `steamship` to have it in every
project. `/mcp` in Claude Code shows whether it is connected. Then ask "is my game ready to
upload?".

By default it uploads only to your game's test branch, never the default branch, and runs no build
command until you allow it. `--full-access true` lifts the limits.
[AI apps](https://aureliolo.github.io/steamship/mcp.html) covers the other apps and what each
setting opens.

Its name in the MCP Registry is `mcp-name: io.github.Aureliolo/steamship`.

## Documentation

The site is <https://aureliolo.github.io/steamship>:

- [Uploading](https://aureliolo.github.io/steamship/uploading.html)
- [Shipping a game](https://aureliolo.github.io/steamship/games.html)
- [Uploading from CI](https://aureliolo.github.io/steamship/ci.html)
- [AI apps](https://aureliolo.github.io/steamship/mcp.html)
- [Commands](https://aureliolo.github.io/steamship/commands.html)

Security issues go through [SECURITY.md](.github/SECURITY.md).

## Licence

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT licence](LICENSE-MIT), at your option. Unless you say otherwise, any contribution you submit
for inclusion is licensed the same way, without any additional terms.

steamship is not affiliated with or endorsed by Valve. Steam and Steamworks are trademarks of Valve
Corporation.
