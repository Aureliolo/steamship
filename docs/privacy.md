# Privacy

steamship is a program that runs on your computer. It has no telemetry: no usage statistics and no
crash reports. It has no server of its own, and its author receives no data from it.

## What it keeps, and where

| What | Where |
| --- | --- |
| steamcmd and your Steam login token | [steamship's home folder](install.md#the-home-folder) |
| The build account's name, also in steamcmd's logs | The home folder |
| Build output, build logs, records of builds and fetched builds | The home folder |
| Player saves that a Workshop upload could not put back | The home folder |
| The update check's last answer | The home folder |
| Your Web API key and branch passwords | Your system's credential store |
| Files that commands write for your game | The folders you work in |

`steamship ci` also puts your login token where you tell it to: a secret in your CI, or a file.

## How long

steamship keeps these until you delete them, with two exceptions. `steamship mcp` deletes its build
logs older than seven days when it starts. An install clears its own working folders.

`steamship logout` removes the saved login, the account name, the Web API key and the branch
passwords. [Uninstalling](install.md#uninstalling) covers the rest.

## Who it connects to

[What steamship sends](install.md#what-steamship-sends) lists every connection and what goes there:
Steam and Valve's servers, your game's Git remote, and GitHub. Your game's own build command may
connect anywhere. Valve's
[privacy policy](https://store.steampowered.com/privacy_agreement/) and GitHub's
[privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)
cover what they receive. Installing with npm or npx downloads the package from npm.

## AI apps

`steamship mcp` answers the AI app that started it. An answer can hold details of your game, such as
file paths, app and build IDs and achievement names. What the app does with them is covered by the
app's own privacy terms.

## This website

This site is served by GitHub Pages and loads its fonts from Google Fonts, so GitHub and Google
receive your browser's requests.

## Questions

Ask in [an issue on GitHub](https://github.com/Aureliolo/steamship/issues).
