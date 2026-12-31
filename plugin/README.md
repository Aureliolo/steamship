# steamship plugin

steamship lets an AI app check your Steam game's build and upload it to its test branch. It runs
on your computer and drives Valve's steamcmd with your own build account.

To install it in Claude Code, type `/plugin install steamship --marketplace Aureliolo/steamship`.

## What to ask

- "Can steamship upload from this computer?" This needs no Steam account: the answer says what is
  missing.
- "Check my game's build scripts, scripts only." This needs no Steam account either, only your
  game's folder.
- "Is my game ready to upload?"
- "Upload this version to the test branch."

## What it runs and fetches

- It needs Node.js 18 or later. The server is started with npx from the
  [@aureliolo/steamship](https://www.npmjs.com/package/@aureliolo/steamship) package, pinned to
  this plugin's version.
- Before an upload, log in once in a terminal with `npx -y @aureliolo/steamship login`. In
  Windows PowerShell the command is `npx.cmd` instead of `npx`. The assistant never takes a
  password or Steam Guard code.
- steamship fetches Valve's steamcmd from Valve's download servers, and connects to Steam, the
  Steamworks Web API, the Steam store and your game's Git remote.
- A game's build command runs only if you allow it.
- It has no telemetry. [Privacy](https://aureliolo.github.io/steamship/privacy.html) lists what it
  keeps and where it connects.

[What the tools do and their limits](https://aureliolo.github.io/steamship/mcp.html). Source and
issues are at [github.com/Aureliolo/steamship](https://github.com/Aureliolo/steamship). Licence:
MIT OR Apache-2.0.
