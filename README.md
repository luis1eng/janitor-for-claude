# Janitor for Claude

<img src="assets/icon.png" width="96" alt="">

Lists the plugins, skills, extensions and connectors (MCP) of Claude Desktop, Cowork and Claude Code, and uninstalls them along with their data. For Windows and Linux, in ten languages.

- Uninstall one or several, with a backup that can be restored.
- Turn them on and off, and see what their code can do.
- Find leftovers of plugins that are already gone, and remove unused marketplaces.
- Clean caches, logs and old downloads. Your login, settings, projects and conversations are not touched.

Close Claude before uninstalling or cleaning.

## Download

Get the `.zip` for your system from [Releases](../../releases), unzip it in its own folder and open the program. There is nothing to install. It is not signed, so Windows may warn you the first time.

## Build from source (developers only)

Needs [Rust](https://rustup.rs) and, to run, OpenGL.

```
cargo build --release
```

The compiler writes the path of your user folder into the program. To share it, build it without your user name:

- PowerShell: `$env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~"`
- Linux: `export RUSTFLAGS="--remap-path-prefix=$HOME=~"`

## Good to know

- What comes from your claude.ai account is downloaded again unless you remove it there too.
- Backups are not encrypted and may hold keys that a plugin had saved.
- On Windows, a plugin or project from someone else with a link to another computer can make Windows send it data that helps to guess your password. Keep only the ones you trust.
- The security review looks for words in the code. It is a guide, not an antivirus.

## Credits

Made by [luis1eng](https://github.com/luis1eng). License: [GPL-3.0](LICENSE). Font: [Figtree](assets/figtree/OFL.txt) (OFL).

Unofficial: not made or endorsed by Anthropic.
