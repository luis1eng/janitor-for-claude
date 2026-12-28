<p align="center"><img src="assets/readme/banner.gif" width="100%" alt="Janitor for Claude. A small blue fluff ball sweeps the floor."></p>

<p align="center">
  <b>Uninstall the plugins, skills, extensions and connectors (MCP) of Claude, along with their data.</b><br>
  Claude Desktop, Cowork and Claude Code · Windows and Linux · 10 languages
</p>

<p align="center"><a href="https://github.com/luis1eng/janitor-for-claude/releases/latest"><img src="assets/readme/download.png" width="340" alt="Download for Windows and Linux"></a></p>

<p align="center"><img src="assets/readme/demo.gif" width="100%" alt="The app uninstalls a plugin and then cleans 769 MB of cache and logs."></p>

## What it does

<table>
  <tr>
    <td align="center" width="33%"><img src="assets/readme/uninstall.gif" width="120" alt=""><br><b>Uninstall</b><br>One or several, with their data.</td>
    <td align="center" width="33%"><img src="assets/readme/restore.gif" width="120" alt=""><br><b>Restore</b><br>It saves a backup first.</td>
    <td align="center" width="33%"><img src="assets/readme/switch.gif" width="120" alt=""><br><b>Turn on and off</b><br>Without uninstalling.</td>
  </tr>
  <tr>
    <td align="center"><img src="assets/readme/search.gif" width="120" alt=""><br><b>Review</b><br>See what their code can do.</td>
    <td align="center"><img src="assets/readme/leftovers.gif" width="120" alt=""><br><b>Find leftovers</b><br>Of plugins that are already gone.</td>
    <td align="center"><img src="assets/readme/clean.gif" width="120" alt=""><br><b>Clean</b><br>Caches, logs and old downloads.</td>
  </tr>
</table>

Your login, settings, projects and conversations are not touched by the cleanup.

## Screenshots

<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/overview-dark.png">
    <img src="assets/readme/overview-light.png" width="100%" alt="Overview: what is installed and where the space goes.">
  </picture>
</p>

<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/plugins-dark.png">
    <img src="assets/readme/plugins-light.png" width="49%" alt="List of plugins, each with its switch and its uninstall button.">
  </picture>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/cleanup-dark.png">
    <img src="assets/readme/cleanup-light.png" width="49%" alt="Cleanup: caches, logs, old versions and leftovers.">
  </picture>
</p>

## How to use it

1. Download the `.zip` for your system from [Releases](https://github.com/luis1eng/janitor-for-claude/releases/latest) and unzip it in its own folder.
2. Close Claude.
3. Open the program. There is nothing to install. It is not signed, so Windows may warn you the first time.

<details>
<summary><b>Good to know</b></summary>

- What comes from your claude.ai account is downloaded again unless you remove it there too.
- Backups are not encrypted and may hold keys that a plugin had saved.
- On Windows, a plugin or project from someone else with a link to another computer can make Windows send it data that helps to guess your password. Keep only the ones you trust.
- The security review looks for words in the code. It is a guide, not an antivirus.

</details>

<details>
<summary><b>Build from source (developers only)</b></summary>

Needs [Rust](https://rustup.rs) and, to run, OpenGL.

```
cargo build --release
```

The compiler writes the path of your user folder into the program. To share it, build it without your user name:

- PowerShell: `$env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~"`
- Linux: `export RUSTFLAGS="--remap-path-prefix=$HOME=~"`

</details>

## Credits

Made by [luis1eng](https://github.com/luis1eng). License: [GPL-3.0](LICENSE). Font: [Figtree](assets/figtree/OFL.txt) (OFL).

Unofficial: not made or endorsed by Anthropic.
