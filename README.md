# FBI Sender

A small desktop app that sends `.cia`, `.tik`, `.cetk` and `.3dsx` files to
[FBI](https://github.com/Steveice10/FBI)'s **Remote Install** on a Nintendo 3DS.
It replaces `servefiles.py`: type the 3DS IP once, pick games, press Send,
watch the progress.

## Install (Linux x86_64)

```sh
curl -fsSL https://github.com/NuclleaR/fbi-sender/releases/latest/download/install.sh | bash
```

This puts the latest release in `~/.local/bin/fbi-sender` and adds
"FBI Sender" to the application menu (KDE, GNOME and other XDG desktops).
To remove it:

```sh
curl -fsSL https://github.com/NuclleaR/fbi-sender/releases/latest/download/install.sh | bash -s -- -rm
```

## Releasing

1. Set `version` in `Cargo.toml`, e.g. `0.2.0`, and merge it to the default branch.
2. Tag that commit and push the tag: `git tag v0.2.0 && git push origin v0.2.0`.

The `Release` workflow checks that the tag is on the default branch and matches
`Cargo.toml`, runs the tests, builds the binary and publishes a GitHub release
with `fbi-sender-linux-x86_64`, `fbi-sender.svg` and `install.sh`.

## Building from source

### Requirements

- [mise](https://mise.jdx.dev) — installs Rust and `just` from `mise.toml`
  (`mise install`).

### Commands

| Command          | What it does                                             |
|------------------|----------------------------------------------------------|
| `just`           | Show the list of recipes                                 |
| `just build`     | Release build to `target/release/fbi-sender`             |
| `just run`       | Run a debug build                                        |
| `just test`      | Run the tests                                            |
| `just install`   | Build, then add the app to the application menu (`~/.local/…`) |
| `just uninstall` | Remove the binary, icon and menu entry                   |

`just install` copies the binary to `~/.local/bin/fbi-sender`, the icon to
`~/.local/share/icons/hicolor/scalable/apps/`, the menu entry to
`~/.local/share/applications/fbi-sender.desktop`, and refreshes the menu
(`update-desktop-database`, and `kbuildsycoca6` on KDE).

## Usage

1. On the 3DS open FBI → **Remote Install** → **Receive URLs over the network**.
   FBI shows its IP.
2. In FBI Sender type that IP (port `5000` is FBI's default) and choose the
   folder with your games.
3. Select one game, or several with Ctrl+click / Shift+click, and press **Send**.
4. Each file shows a progress bar. FBI installs while it downloads, so the bar
   tracks the install.

### DS games

FBI cannot install DS games, so FBI Sender uploads them to the SD card instead,
where [TWiLight Menu++](https://github.com/DS-Homebrew/TWiLightMenu) runs them.

1. On the 3DS start **ftpd**. It shows its IP and port (default `5000`).
2. In FBI Sender switch to **DS (FTP)**, type the IP and port, and choose the
   folder with your `.nds` / `.dsi` files.
3. Select games and press **Send**. They go to `/roms/nds/` on the SD card.
   If a file is already there, the app asks: Overwrite / Skip / Overwrite all /
   Skip all.

### Settings

Settings (⚙):

- **HTTP port** — 3DS mode: the port this computer serves the files on (default `8080`).
- **SD folder** — DS mode: where DS games go on the SD card (default `/roms/nds/`).
- **Check for updates** — looks up the latest GitHub release; **Update to vX**
  downloads it over the installed binary, then **Restart** starts the new version.
  The folder with the binary must be writable (it is for `~/.local/bin`).

The mode, 3DS IP, ports, folders and settings are saved in
`~/.config/fbi-sender/config.json`.

The computer and the 3DS must be on the same network, and the firewall must
allow incoming connections on the HTTP port.

## License

[MIT](LICENSE) © NuclleaR
