# AI apps

`steamship mcp` lets the assistant in your AI app check your game and upload it to its test
branch. Ask "is my game ready to upload?" and it answers from your files and from Steam.

The app starts steamship itself and talks to it over the Model Context Protocol (MCP). There is no
service to host and no new account.

## Before you start

1. [Install steamship](install.md).
2. Log in once, in a terminal. The assistant never takes a password or Steam Guard code.

   ```sh
   steamship login
   steamship login --web-api-key-only
   ```

   The second command keeps a [Web API key](uploading.md#the-web-api-key), which some
   [tools](#tools) need.

   With Node.js, step 1 can be skipped: `npx -y @aureliolo/steamship` is the
   [npm package](install.md#npm), and it takes the place of `steamship` here and in every setup
   below. Log in with `npx -y @aureliolo/steamship login`. In Windows PowerShell the command is
   `npx.cmd` instead of `npx`. In a config file give `npx` as the command, with `-y` and
   `@aureliolo/steamship` ahead of the other arguments.
3. Have your game's folder ready, the one with `steamship.toml` or `steam/app_build.vdf`. Uploading
   needs what [`steamship upload`](games.md#shipping) needs. If something is missing, the check says
   what.

## Set it up

Pick your app. In every example, put your game's folder in place of `C:/games/spacewar`.

### Claude Code

In your game's folder:

```sh
claude mcp add steamship -- steamship mcp
```

With npx, the command is `claude mcp add steamship -- npx -y @aureliolo/steamship mcp`.

steamship uses Claude Code's project folder, if that folder holds the game itself. Add
`--scope user` before `steamship` to have it in every project. `/mcp` shows whether it is connected.

### Claude Code plugin

The plugin starts steamship with npx, so it needs Node.js 18 or later and no install:

```sh
claude plugin marketplace add Aureliolo/steamship
claude plugin install steamship@aureliolo-tools
```

Use it or the command above, not both. It takes no folder or options: it uses Claude Code's project
folder, with the [limits](#the-limits) on. `claude plugin uninstall steamship@aureliolo-tools`
removes it.

### Claude Desktop

On Windows and macOS, install the extension:

1. Download [steamship-{{version}}.mcpb][mcpb].
2. In Claude Desktop, open **Settings > Desktop app** and select **Manage** next to **Extensions**.
3. Drag the file onto the page and select **Install**.
4. Choose your game folders. Leave both switches off to start with.

The extension carries its own steamship. If the assistant asks you to log in, paste the command it
gives into a terminal.

On Linux, or to set environment variables, use a config file instead. Open **Settings >
Developer > Edit Config**, add this, then quit Claude Desktop completely and start it again:

```json
{
  "mcpServers": {
    "steamship": {
      "command": "steamship",
      "args": ["mcp", "C:/games/spacewar"]
    }
  }
}
```

[mcpb]: https://github.com/Aureliolo/steamship/releases/download/v{{version}}/steamship-{{version}}.mcpb

### Codex and the ChatGPT desktop app

The two share one configuration.

```sh
codex mcp add steamship -- steamship mcp C:/games/spacewar
```

In the ChatGPT desktop app without the Codex command: **Settings > MCP servers > Add server**,
choose **STDIO**, give `steamship` as the command and `mcp` and your folder as arguments, then
**Restart**.

To be asked before every upload, add this to `~/.codex/config.toml`:

```toml
[mcp_servers.steamship.tools.upload]
approval_mode = "prompt"
```

ChatGPT in a browser cannot start a program on your computer, so it cannot use steamship.

### Grok Build (Cursor)

In your game's folder, create `.cursor/mcp.json`:

```json
{
  "mcpServers": {
    "steamship": {
      "type": "stdio",
      "command": "steamship",
      "args": ["mcp", "${workspaceFolder}"]
    }
  }
}
```

`upload` ships only a clean tree, so commit and push this file, or add it to `.gitignore`.

### VS Code

For all your workspaces, add this to `~/.copilot/mcp-config.json`:

```json
{
  "mcpServers": {
    "steamship": {
      "type": "stdio",
      "command": "steamship",
      "args": ["mcp", "C:/games/spacewar"],
      "tools": ["*"]
    }
  }
}
```

The same entry works in a `.mcp.json` file at the root of one workspace. Commit and push that file,
or add it to `.gitignore`, since `upload` ships only a clean tree.

### Any other app

Add a local (stdio) server with the command `steamship` and the arguments `mcp` followed by your
game folders. steamship speaks MCP 2026-07-28, 2025-11-25 and 2025-06-18.

## What to ask

- "Can steamship upload from this computer?"
- "Is my game ready to upload?"
- "Rehearse an upload."
- "Upload this version to the test branch."
- "Which build is on each branch?"
- "Do the achievements on Steam match my game's files?"

## Tools

| Tool         | What it does                                                      |
| ------------ | ----------------------------------------------------------------- |
| `status`     | Says whether steamship can upload from this computer              |
| `check`      | Checks scripts, content and records. Uploads and builds nothing   |
| `builds`     | Lists an app's branches and recent builds                         |
| `records`    | Shows or compares achievements, leaderboards and languages        |
| `dry_run`    | Runs the build command and Valve's dry run. Makes no build        |
| `upload`     | Runs the build command and uploads to the test branch             |
| `run_wait`   | Waits for a long check or upload                                  |
| `run_cancel` | Stops a running check or upload                                   |
| `command`    | Runs any steamship command. Only with [full access](#full-access) |

What a tool needs from you:

- A login: `upload`, `dry_run` and `records` for languages.
- A Web API key: `builds`, and `records` for achievements and leaderboards.
- Both: `check` of a game's folder, unless `scripts_only`. A check of a script alone needs
  neither, and uses a key, if there is one, to check the branch.

An answer's `data` holds the `--json` line of the command the tool ran, and a list arrives as
`items`. It is left out when it would make the answer over 20,000 characters, or 40,000 for
`records`. When its `data` alone passes 20,000, `records` leaves out the achievements' icon
addresses.

## The limits

Unless you turn on [full access](#full-access):

- `upload` sets the build live on your game's [test branch](games.md#the-branch), `testing` unless
  `steamship.toml` names another, and describes that branch as `steamship upload` does. It never
  sets the default branch live, even before release.
- It ships only what [`steamship upload`](games.md#shipping) would: a clean, pushed commit that
  passes the checks.
- It uses only the game folders you named. With none named, it uses the folder in
  `CLAUDE_PROJECT_DIR`, or else the current folder, if that folder holds a game itself. For
  `upload` and `dry_run`, content and depot scripts have to be inside the game's folder.
- It runs no build command, unless you [allow it](#build-commands).
- It has no tool to delete, promote or roll back, or to change settings, achievements,
  leaderboards or Workshop items.
- It never asks for a password, Steam Guard code or key.

These limits are steamship's. If your assistant can also run commands in a terminal, what it may
do there is set in your app, not here.

Claude apps ask you before every `upload`. In other apps, their approval settings decide. A run of
Claude Code with nobody to ask, such as `claude -p`, is refused the upload.

A new app has only its default branch until a build is live there. An upload through MCP then
leaves the build live nowhere. [Make the test branch](uploading.md#your-first-upload) first: that
section puts a build on the default branch from a terminal, then creates the branch in Steamworks.

### Build commands

A game whose `steamship.toml` has a `build` command is refused by `upload`, and by `dry_run` unless
it is given an app build script, which runs no build. The refusal shows the exact command. To allow
it, add `--allow-build true` after `mcp`:

```sh
claude mcp add steamship -- steamship mcp --allow-build true
```

In the Claude Desktop extension, turn on **Let it run each game's build command**.

The build command is a program with your rights. It can do anything you can, and the limits above
do not reach inside it. Allow it for builds you would run yourself. Its output goes to a log file
that the answer names, not to the assistant.

### Full access

```sh
claude mcp add steamship -- steamship mcp --full-access true
```

In the other apps, add `"--full-access", "true"` to the arguments. In the Claude Desktop extension,
turn on **Full access**.

This is your choice to make: the assistant may then do what you can do with steamship.

It opens:

- The `command` tool, which runs any steamship command but those under "It keeps": set the default
  branch live, promote, roll back, change branches, write or delete leaderboards, change
  achievements and Workshop items, fetch builds, log out.
- `steamship ci`, which puts your Steam login token in a CI secret.
- Build commands, without `--allow-build`.
- Any folder on the computer, with content from anywhere.
- `upload` no longer requires Claude apps to ask you. Your app's approval settings decide.

It keeps:

- Logging in happens only in a terminal, with you typing. `command` refuses `login`.
- `command` also refuses `mcp` and `completions`, and `ci` with `--output`, which would write your
  login to a file the assistant can read.
- Arguments go to steamship alone, never to a shell.
- steamship's own rules, the same as in a terminal. It sets the default branch live, and deletes
  leaderboards, only while the app is unreleased.
- One run at a time. A call sent during a run waits for its turn and then runs. If it has waited as
  long as `--wait` allows, it is refused and never runs. Once a run has gone on that long, a new
  call is refused at once.
- `upload` and `dry_run` write build output to the log file. A build run through
  `command` prints to the assistant.

Files and Steam carry text that others can write, such as build descriptions. Such text can try to
steer an assistant. With full access, steamship does not stop it from acting on it.

## Remove it

- Claude Code: `claude mcp remove steamship`
- Codex: `codex mcp remove steamship`
- Claude Desktop: uninstall the extension under **Extensions**, or delete the `steamship` entry from
  the config file.
- Any other app: delete the `steamship` entry you added.

Removing the server keeps your login. [Uninstalling](install.md#uninstalling) covers the rest.

[What steamship sends](install.md#what-steamship-sends) lists who it connects to. It has no
telemetry.

## Naming a folder means trusting it

Git can run programs that a folder's own Git settings and hooks name, even during a check.
steamship tells Git to run no file monitor and to use no bare repository inside the folder. Hooks
and the other programs those settings name are not turned off. With build commands allowed, the
folder's build command runs too. Name only folders whose Git settings, hooks and build you would
trust in your own terminal.

## Keep the app open

An upload takes minutes. The assistant waits for it with `run_wait`. Keep the app open until it
reports the BuildID. Quitting the app stops the upload.

After a stop, ask which builds are on the branches before you upload again. The build may already
be on Steam.

## When something is not found

An app started from a dock or a start menu often sees fewer environment variables than your
terminal.

**steamship** itself: give the full path as the command. `which steamship` prints it, or
`(Get-Command steamship).Source` in PowerShell.

**Git or your build tool**: give the server a `PATH` that holds them. It replaces the one the server
had, so include every folder it needs.

```json
"env": { "PATH": "/opt/homebrew/bin:/usr/bin:/bin" }
```

On Windows, separate the folders with semicolons and double each backslash:

```json
"env": { "PATH": "C:\\Program Files\\Git\\cmd;C:\\Windows\\System32" }
```

That line goes inside the `steamship` entry of a JSON config. In Codex, it is
`env = { PATH = "/opt/homebrew/bin:/usr/bin:/bin" }` under `[mcp_servers.steamship]`.

**The Linux keyring**, when `status` says there is no credential store: pass the session bus
through. In Codex:

```toml
[mcp_servers.steamship]
env_vars = ["DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR"]
```

Elsewhere, set `DBUS_SESSION_BUS_ADDRESS` under `env` to the value
`echo $DBUS_SESSION_BUS_ADDRESS` prints in your terminal.

**Your login**, when you set `STEAMSHIP_HOME` in your shell: set it under `env` too, so the server
finds the same [home folder](install.md#the-home-folder).

The Claude Desktop extension takes no environment variables. Use the config file above instead.

## Options

```text
steamship mcp [FOLDER]... [--allow-build [true|false]] [--full-access [true|false]]
              [--wait <SECONDS>]
```

- `FOLDER`: a game's folder it may use. With none, the folder in `CLAUDE_PROJECT_DIR`, or else the
  current folder, if it holds a game itself.
- `--allow-build`: run each game's build command. `false` by default.
- `--full-access`: lift the limits. `false` by default.
- `--wait`: how long a call waits before it answers that the run goes on. 45 seconds by default.

The server also reads `STEAMSHIP_WEB_API_KEY`, `STEAMSHIP_ACCOUNT`, `STEAMSHIP_HOME` and
`CLAUDE_PROJECT_DIR`, as the [environment table](commands.md#environment) describes. The
[command reference](commands.md) lists every command.
