# FBI Sender — design

(Named "FBI Client" / `fbi-client` until 2026-12-21; renamed to match the
GitHub repo `fbi-sender`.)

## Intent

A desktop GUI replacement for `servefiles.py` (FBI "Remote Install" sender).
Like an FTP client: type the 3DS IP once, pick games from a list, press Send,
watch progress. Ships as one binary, optionally wrapped as an AppImage.

## What the script does today (behaviour to keep)

1. Serves the chosen `.cia` / `.tik` / `.cetk` / `.3dsx` files over HTTP from
   the host (default port 8080).
2. Opens a TCP connection to the 3DS (port 5000, FBI default) and sends
   `u32 big-endian length` + newline-separated URLs
   `http://<host-ip>:<http-port>/<url-quoted filename>`.
3. Waits until the 3DS sends a byte / closes the connection (install done),
   then stops the HTTP server.

## Goals

- Top bar: 3DS IP field + port field (default 5000). Both remembered between runs.
- "Folder…" button; the list shows every supported file in that folder
  (non-recursive, like the script), with size. Last folder remembered.
- Select one or several games (click, Ctrl+click, Shift+click), press "Send".
- Progress: per file (bytes the 3DS has downloaded / file size) and overall.
  FBI installs while it downloads, so this tracks install progress.
- Clear status/errors: cannot connect to 3DS, file missing, port busy.
- "Cancel" stops the HTTP server and closes the 3DS connection.
- Settings dialog (gear button): HTTP serving port, default 8080. Saved in config.
- Scripting via a `justfile`:
  - `just build` / `just run` — release build / run.
  - `just install` — builds a release binary and installs the app into the KDE
    menu (binary to `~/.local/bin/fbi-sender`, icon to
    `~/.local/share/icons/hicolor/scalable/apps/fbi-sender.svg`, `.desktop` file
    to `~/.local/share/applications/fbi-sender.desktop`), then refreshes the menu
    (`kbuildsycoca6` when present).
  - `just uninstall` — removes the same files.
- Toolchain via mise: `mise.toml` in the repo pins `rust` and `just`; recipes
  call cargo through mise.

## Non-goals

- No recursive scan, no game metadata/icons/titles parsing.
- No Android build.
- No discovery of the 3DS on the network.

## Approaches

- **Rust + egui (eframe)** — chosen by the user. One self-contained binary,
  simple immediate-mode UI with built-in progress bars, easy to wrap in an AppImage.
- Go + Fyne — also one binary, but cgo/OpenGL build deps and slower builds.
- Python + tkinter/Qt — rejected: the user wants a compiled binary.

## Design

- `eframe` window; UI thread only renders state.
- Send runs on a worker thread:
  1. Detect host IP (UDP "connect" toward the 3DS IP, read local addr). The script
     used 8.8.8.8; routing toward the 3DS picks the right interface with a VPN or
     two NICs and works on a LAN with no internet route.
  2. Start an HTTP server (`std::net::TcpListener`, hand-written minimal
     GET/HEAD handler, `Content-Length`, streamed in chunks) serving only the
     selected files. Each chunk updates a shared byte counter per file.
  3. Connect to `<3DS IP>:<port>` (10 s timeout), send the payload, wait for the
     reply/close. The HTTP server drops a 3DS that stops reading for 30 s.
  4. Stop the server, report done.
- Shared state via `Arc<Mutex<…>>` / atomics; UI calls `request_repaint`.
- Config: `~/.config/fbi-sender/config.json` with `ip`, `port`, `folder`, `http_port`.

### UI (redesign, 2026-12-21)

- Larger text (15 px body) and roomier controls than egui defaults; English labels.
- Games in a striped table (Name / Size), whole row clickable.
- Progress: full-width bar per file with `NN%  sent / size`, an overall bar for
  several files, and a `speed/s · time left` line.
- Status line with a coloured dot. While FBI waits for the user to confirm on the
  3DS (nothing downloaded yet) it says "Confirm the install on the 3DS".
- Accent-coloured Send button at the bottom right; Cancel in its place while busy.

### Crates

- `eframe` — UI
- `egui_extras` — the games table (approved 2026-12-21)
- `rfd` — native folder picker
- `serde` + `serde_json` — config file
- `dirs` — config directory path

Everything else (HTTP server, URL quoting, host IP) is hand-written on `std`.

## Calls made by Claude (correct if wrong)

- Host IP auto-detected, not shown in the UI.
- No HTTP Range support (FBI downloads files whole).
- Config as JSON in `~/.config/fbi-sender/`.
- No AppImage (user: a binary is enough).
- `mise.toml` pins `rust = "stable"` and `just = "latest"`.

## Left to the builder

- Exact layout spacing, column widths, window size, icon artwork.
