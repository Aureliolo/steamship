# Security

## Reporting

Report a vulnerability privately through
[GitHub's private reporting](https://github.com/Aureliolo/steamship/security/advisories/new),
not in a public issue. You will get an answer within a week.

Anything that could leak a Steam login token, or run a steamcmd steamship did not verify, is in
scope.

## Supported versions

Only the latest release gets fixes.

## What steamship handles

### No stored password

steamship has no option, variable or file for a password or Steam Guard code. What you type at
`login` is passed directly to steamcmd, never logged or saved. steamcmd keeps a token in its
`config/config.vdf`.

### The token file

steamship restricts steamcmd's `config` folder to your user. It reads `config.vdf` to remove the
token's values from everything it prints or writes. A test plants a token and checks every output
path. `ci` reads the file to set it as a secret.

### The CI secret

`steamship ci` packs `config.vdf` and the account's name into one value. It either hands the
value to `gh` on its input or writes it to a file readable by its owner alone. It never puts the
value on a command line or the screen. In CI, `upload` and `status` write it back where steamcmd
reads it. A value that is not such a secret is refused without being repeated.

### The Web API key

`builds`, `promote`, `branch`, `achievements`, `leaderboards` and `rich-presence` take the
publisher key from `STEAMSHIP_WEB_API_KEY`, or else from the system's credential store. They send
it in the `x-webapi-key` header, never in an address, so that no error which names an address can
name the key. A value that is not a key is refused without being repeated.

A typed key is shown as dots and kept only after Steam has accepted it, one for each steamship
home. Windows keeps it in Credential Manager (this machine only, never roaming). macOS keeps it in
the Keychain (never synchronised to iCloud), and Linux in the Secret Service. `logout` removes it.

On Linux steamship reaches the Secret Service with its own small D-Bus client, fuzzed, rather than
a large third-party stack. The key crosses only the local socket to the session bus, which the
kernel keeps to your user.

### Nothing secret on the command line

A password or Steam Guard code reaches steamship only as typed at `login`, or piped to it. It
never comes as a command-line argument, which other users of the machine can list.

### steamcmd itself

steamship installs steamcmd from Valve's signed manifest at a pinned version. It checks every
package by SHA-256 and, on Windows, every program and library by Valve's code signature. steamcmd
is kept from updating itself and re-checked after every run.

### The MCP server

`steamship mcp` serves an AI app over stdin and stdout and opens no port. By default it uses only
the game folders it is given, or with none given, the current project's folder if it holds a game.
It uploads only to the game's test branch, never the default branch, and has no tool that deletes or
promotes. It runs a game's build command only with `--allow-build true`. Build output from `upload`
and `dry_run` goes to a log file, not to the model. Text from files and from Steam has control and
invisible characters removed and is cut to a size, which does not stop the text itself from
misleading a model.

These limits are not a sandbox. A build command, and the Git settings and hooks of a named folder,
run programs with your rights. `--full-access true` lifts the limits: the assistant can run any
steamship command but `login`, `mcp`, `completions` and `ci --output`, in any folder. That includes
`ci`, which puts the login token in a CI secret. What a build command prints in a run it starts this
way goes to the model. No tool takes a password, Steam Guard code or key.

A way past the default limits through the server's own tools, with full access off and no build
command allowed, is in scope.

### Releases

Releases are built by GitHub Actions from a signed, tagged commit on main, at SLSA Build Level 3.
They come with a SHA-256, an SPDX SBOM and Sigstore attestations for every file. A published
release and its tag cannot be changed.

### Packages

The release writes the Homebrew formula and the Scoop manifest from its checksums, each verified
against the release's attestation first. It installs them on each system before they reach main.
winget's manifest is sent only once its hash matches too.

The GitHub App that lands them on main can change this repository's contents and pull requests
and nothing else. The winget token belongs to an account that owns nothing but a fork of
winget-pkgs. Both are secrets of an environment only release tags can use.
