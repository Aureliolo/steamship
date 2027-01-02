# Releases

## What a person does

Run **Prepare release** from the Actions tab and pick the bump. It waits for CI, CodeQL and
BinSkim to pass on `main`. It raises the version in `Cargo.toml` and `Cargo.lock` on a
`release/vX.Y.Z` branch, in a commit GitHub signs. It opens the pull request as the packaging app
with auto-merge on. The pull request merges itself once every required check has passed.

Those checks do not test, analyse or build the code again, since it differs in nothing but the
version. Nobody types a version twice or makes a tag by hand. Nothing waits on a click once the
run starts.

## What happens on the merge

`release-tag.yml` sees a new version on `main` with no tag, creates `vX.Y.Z` and starts
`release.yml` on it. `release.yml` calls `release-build.yml` for the first six steps, which
build, check and sign. Then it publishes and packages.

### Building

1. **verify** refuses to go on unless the release commit is on `main`, carries a valid
   signature, and the tag names the version in `Cargo.toml`.
2. **build** makes the five binaries, each on its own system. They are for x86-64 Linux, x86-64
   and arm64 Windows, and arm64 and x86-64 macOS.
   - The tests are not run again. `main` takes a pull request only once it is up to date and CI
     has passed on each of these systems.
   - Each binary records every crate it was built from, at its exact version
     (`cargo auditable`).
   - There is no Arm Linux build, because Valve's steamcmd for Linux is x86 only.

### The MCP bundle

**mcpb** packs `steamship-X.Y.Z.mcpb`, which an AI app installs to run `steamship mcp`, and writes
`server.json`, the MCP Registry's entry for it, with the bundle's SHA-256. The programs in it are
those of the release's archives: x86-64 Windows with its ConPTY files, the Linux binary, and one
universal macOS binary that `lipo` joins from the two. `server.json` names the crate too while the
repository variable `CRATES_IO` is `publish`, and the npm package while `NPM_REGISTRY` is.

### Linux packages, SBOM and signing

1. **linux packages** builds the `.deb` and `.rpm` from the Linux archive with nFPM. It runs in
   the Linux build's job once the archive is packed and waits for no other system's build.
   - It lints each with its own system's linter.
   - It installs each on a bare Debian and Fedora, where it installs steamcmd and runs it.
2. **sbom** reads an SPDX SBOM from the five binaries themselves.
   - It checks both packages hold the Linux archive's binary byte for byte.
   - It checks the SBOM lists every crate linked into each binary at its locked version, and
     every file shipped with its SHA-256. An SBOM that lists nothing looks like a passing step.
3. **attest** signs everything through Sigstore and attests the SBOM against each archive and
   package. It gathers both signed attestations into one file.
   - It is the only job that can sign. It runs no code from the repository.

### Publishing

1. **publish** checks every file once more from the file alone, the way you would. Then it
   creates the GitHub release.
2. **crates** publishes the same tagged source, with no stored token, to crates.io. The registry
   trusts this workflow, with a short-lived token as the whole credential.
3. **npm** packs the [npm packages](#npm) from the release's archives, checked against their
   attestation, runs them on each system and publishes them when that is turned on.
4. **registry** lists the release in the [MCP Registry](#mcp-registry), when that is turned on.
5. **action** uses the GitHub Action from the tag on each system, as a game's workflow would. It
   installs the release just published, checked by SHA-256 and attestation, then runs it.
6. **site** builds <https://aureliolo.github.io/steamship> from the tag and publishes it. Only
   `v*` tags can publish it, since the `github-pages` environment admits nothing else.
   - The site always describes the latest release, with its version, its archives and its
     commands.

### Packaging

1. **packages** writes the Homebrew formula, the Scoop manifest and the winget manifests from the
   release's checksums. Each is verified against the attestation first.
   - It installs them as a user would, with Homebrew on Linux and macOS. On x86-64 and Arm
     Windows it installs with Scoop, by the release's address and as a bucket.
   - It opens a pull request putting the formula and the Scoop manifest on `main`, as the
     packaging app. It merges the pull request once every required check has passed.
   - A check that fails, or anything else that keeps the pull request from merging, fails the job
     with the reason.
2. **winget** starts `winget.yml` on the release's tag once the release is published and
   **packages** has installed it with winget. That run submits it, as [winget](#winget) says.

## What a release carries

- An archive per system, holding the binary, the README and both licences. The Linux binary,
  linked statically against musl, runs on any x86-64 Linux whatever its glibc. The Windows
  archives also hold Microsoft's conpty.dll and OpenConsole.exe with their licence, LICENSE-CONPTY.
- A `.deb` for Debian and Ubuntu and an `.rpm` for Fedora, holding the Linux binary, its man
  pages and completions. Both depend on the 32-bit C libraries Valve's steamcmd loads.
- A SHA-256 checksum for each archive and package.
- `steamship.json`, the Scoop manifest, which `scoop install` reads by the release's address.
- `steamship-X.Y.Z.mcpb`, the bundle for AI apps, and `server.json`, its MCP Registry entry.
- An SPDX SBOM of the five binaries.
- A Sigstore build-provenance attestation over all of these, and an SBOM attestation tying the
  SBOM to each archive and package, both in `steamship-X.Y.Z.intoto.jsonl`. They are keyless,
  with no signing key anywhere.

Releases are immutable. A published one cannot be edited or replaced. No release tag can be moved
or deleted.

## Verifying a release

```sh
VERSION=X.Y.Z
ARCHIVE=steamship-${VERSION}-x86_64-linux-musl.tar.gz
gh release download "v${VERSION}" --repo Aureliolo/steamship
sha256sum -c "${ARCHIVE}.sha256"
gh attestation verify "${ARCHIVE}" --repo Aureliolo/steamship \
  --bundle "steamship-${VERSION}.intoto.jsonl" \
  --signer-workflow Aureliolo/steamship/.github/workflows/release-build.yml \
  --source-ref "refs/tags/v${VERSION}" \
  --deny-self-hosted-runners
```

The checksum proves the bytes are the ones the release lists. The attestation proves GitHub
Actions built them from this repository, by the steps in `release-build.yml` at that tag, on a
GitHub-hosted runner. A checksum cannot prove that, since one made beside a tampered archive
agrees with it perfectly.

## SLSA

SLSA Build Level 3 on GitHub Actions means the build runs in a reusable workflow. The certificate
then names the build steps rather than whatever called them. `release-build.yml` is that
workflow. A verifier that passes `--signer-workflow` is requiring its exact steps at the tag.

The build and the signing are separate jobs. The runners are GitHub's and used once. The release
build restores no cache, which is the one way another run could reach into it.

## The packaging app

A pull request a workflow opens with its own token has its checks held until someone with write
access approves them. A merge made with that token starts no workflow on `main`. A GitHub App
installed on this repository avoids both, because its pull requests run their checks like
anyone's. The **packages** job opens and merges its pull request as the app. **Prepare release**
opens the release pull request as the app, with auto-merge on.

Each run makes an installation token for each change it makes, for this repository with those two
permissions. Each token lasts an hour. The waiting in between uses the job's own token, which only
reads. When main moves while the checks run, the branch is brought up to date and the checks run
again. If it moves a second time, the job fails and a re-run picks the pull request up where it
is.

### Setting it up, once

1. Create two environments under Settings, Environments, before anything goes into them:
   `packages`, limited to tags matching `v*`, and `release-prepare`, limited to the branch
   `main`. A job can then read the app's key only on a release tag or when preparing a release.
2. Create a GitHub App under Settings, Developer settings, GitHub Apps, with no webhook.
   - Its only repository permissions are **Contents: read and write** and **Pull requests: read
     and write**.
   - It subscribes to no events and installs only on this account.
   - The app can serve other repositories too, since each run's token is for this repository
     alone.
3. Install it on the repositories it serves, chosen one by one, never on all of them.
   `Aureliolo/steamship` is one.
4. Put the app's client ID in each environment's variable `PACKAGING_APP_CLIENT_ID`.
5. Generate a private key and put its contents in each environment's secret `PACKAGING_APP_KEY`.
   Then delete the key file.

## npm

The main package, `@aureliolo/steamship`, is a launcher. It depends, optionally, on one package
per system, such as `@aureliolo/steamship-linux-x64`, which holds that system's program from the
release's archive, and npm installs only the one that fits. No package runs a script or downloads
anything when it is installed.

Three jobs run on each release:

- **npm (pack)** runs `.github/release-npm.sh`, which verifies each archive's attestation and packs
  the six packages. The workflow run keeps them for a week.
- **npm (linux)** and its siblings install the packed files on each of the five systems, then start
  the MCP server from the installed program and through `npx`.
- **npm** runs once the repository variable `NPM_REGISTRY` is `publish`. It publishes each version
  npm does not have yet with provenance, the main package last. npm can accept a package minutes
  before it serves it, and installs the main package without a system package it cannot find, so
  the job publishes the main package only once npm serves the other five. It ends once npm serves
  the main package too. Each wait fails after 30 minutes and names what is missing. Re-running the
  job is safe. The login is GitHub's OIDC token, so there is no secret.

While `NPM_REGISTRY` is `publish`, `server.json` names the npm package and **registry** waits for
**npm**. The release page then lists `npm install` too.

### Setting up npm, once

npm trusts a workflow only for a package that already exists, so the six names are first published
by hand, empty. Trust that no release uses within two days lapses, so do this shortly before a
release. It needs npm 11.15 or later and two-factor authentication on the account.

1. Log in, then publish a placeholder under each name:

   ```sh
   npm login
   empty="$(mktemp -d)"
   for system in "" -linux-x64 -win32-x64 -win32-arm64 -darwin-arm64 -darwin-x64; do
     printf '{"name":"@aureliolo/steamship%s","version":"0.0.0"}' "${system}" > "${empty}/package.json"
     npm publish "${empty}" --access public
   done
   ```

2. Trust `release.yml` for each. At the first prompt, choose to skip two-factor authentication for
   the next five minutes.

   ```sh
   for system in "" -linux-x64 -win32-x64 -win32-arm64 -darwin-arm64 -darwin-x64; do
     npm trust github "@aureliolo/steamship${system}" --file release.yml \
       --repo Aureliolo/steamship --env npm --allow-publish --yes
     sleep 2
   done
   ```

3. Create an environment named `npm` under Settings, Environments, limited to tags matching `v*`.
4. Set the repository variable `NPM_REGISTRY` to `publish`.

## MCP Registry

The **registry** job runs once the repository variable `MCP_REGISTRY` is `publish`. It runs after
**publish**, after **crates** unless that job failed, and while `NPM_REGISTRY` is `publish` only
once **npm** has published. It takes `server.json` from the published
release and verifies its attestation. Then `.github/mcp-publish.sh` validates it, logs in, publishes
it and reads the entry back. A version already listed with the same content is left alone, and one
listed with other content fails the job, since the registry never changes a version.

The login is GitHub's OIDC token, so there is no secret. It allows only names under
`io.github.Aureliolo/`. The name is in `.github/mcpb/server.json`. While `CRATES_IO` is `publish`,
the registry also asks for `mcp-name:` and that name as visible text in the README the
crate was published with.

## winget

winget takes packages only through a pull request to `microsoft/winget-pkgs`, which its
moderators review. The release workflow's **winget** job starts `winget.yml` on each release's tag,
which submits the release. To repeat a failed submission, run it on that tag:

```sh
gh workflow run winget.yml --ref v1.0.0
```

Run on a release's tag, `winget.yml` checks the manifest schema, then writes the winget manifests
from the release's signed checksums. It checks each installer against its signed archive, its
hash and the path of the program inside it. It validates them with `winget validate`, then
submits them with `.github/winget-submit.sh`. GitHub signs that commit, and no pull request is
opened unless it reports the commit as verified. Run on a branch, it checks the schema alone.

The pull request is opened from a fork with a **classic** token. GitHub lets no fine-grained token
open a pull request on a repository its owner is not a member of. `wingetcreate` is not used,
because its newest release cannot read the manifest schema `.github/packages.sh` writes.

`.github/packages.sh` writes the manifests whole, one installer for each Windows archive. They are
not raised with `wingetcreate update`, which keeps only the installers the last version had. They
carry the day the release was published and the changes its page lists, without the install steps. The
first version is submitted by hand, once, for a moderator to review.

### Setting up the token

1. Fork `microsoft/winget-pkgs` to the account that will own the token. No separate account is
   needed, and it needs no access to this repository. The fork is never synced: each submission
   builds on its newest commit, so the token needs no `workflow` scope.
2. On that account, create a classic token with only the `public_repo` scope.
3. Create an environment named `winget`, limited to tags matching `v*`. Put the token in its
   secret `WINGET_TOKEN`.

A missing or expired token fails the submit job.

The job pushes branch `Aureliolo.steamship-<version>` to the fork and opens one pull request from
it. A re-run opens nothing new when `microsoft/winget-pkgs` already holds the version or a pull
request for it is open. A branch left by a failed run is reused. A token whose account has no
fork fails the job.

## When a release fails

Re-running the release workflow on the tag is safe. A release the tag already carries, with
exactly its files, is taken as done. **Tag release** can be run by hand to start the release again
on a tag that exists. A version whose tag exists cannot be released again, since the tag cannot be
moved. Raise the version past it.
