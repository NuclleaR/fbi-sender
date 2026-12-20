# FBI Client Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Rust + egui desktop app that sends `.cia`/`.tik`/`.cetk`/`.3dsx` files to FBI Remote Install on a 3DS, with progress, installable into the KDE menu.

**Architecture:** Pure-`std` core modules (config, scan, URL quoting, HTTP server with byte counters, 3DS sender) under unit tests; a worker thread runs one transfer and publishes shared state; the egui UI only renders state and starts/cancels transfers.

**Tech Stack:** Rust stable (via mise), eframe, rfd, serde, serde_json, dirs, just.

**Spec:** `docs/superpowers/specs/2026-12-20-fbi-client-design.md`

## Global Constraints

- Supported extensions: `.cia`, `.tik`, `.cetk`, `.3dsx`.
- 3DS port default `5000`; HTTP serving port default `8080` (settings dialog).
- Payload: `u32` big-endian length + newline-separated `http://<host-ip>:<http-port>/<quoted name>` (Python `urllib.parse.quote` semantics, `/` safe).
- Host IP: UDP socket "connect" toward the 3DS IP, read local address (changed after review, see Deviations).
- Config file: `~/.config/fbi-client/config.json` with `ip`, `port`, `folder`, `http_port`.
- Crates only: `eframe`, `egui_extras` (added 2026-12-21), `rfd`, `serde` (derive), `serde_json`, `dirs`. HTTP server hand-written on `std`.
- All cargo invocations go through mise (`mise exec -- cargo …`); scripting only in `justfile`.
- The folder is not a git repo: no commit steps. Do not `git init` or commit unless the user asks.

## Review Focus

1. File names with spaces, brackets, unicode (`Game (USA) [v1.2].cia`) — URL must be quoted and the server must decode it back to the same file.
2. Wrong / offline 3DS IP — Send must report a connection error, and Cancel must work while connecting.
3. HTTP port already in use — clear error, no panic, nothing sent to the 3DS.
4. Requests for paths that are not in the selected set (`/../etc/passwd`, other files) — 404, never served.
5. Upper-case extensions (`GAME.CIA`) — listed and sent like lower-case ones.

---

### Task 1: Scaffold + config

**Files:**
- Create: `mise.toml`, `Cargo.toml`, `src/main.rs`, `src/config.rs`, `.gitignore` (`/target`)

**Interfaces:**
- Produces: `config::Config { ip: String, port: u16, folder: Option<PathBuf>, http_port: u16 }` (serde, `#[serde(default)]`), `Config::default()` → `ip: ""`, `port: 5000`, `folder: None`, `http_port: 8080`; `config::load(path: &Path) -> Config` (missing/broken file → default); `config::save(path: &Path, cfg: &Config) -> io::Result<()>` (creates parent dirs); `config::default_path() -> PathBuf`.

- [x] **Step 1:** `mise.toml` with `[tools] rust = "stable"`, `just = "latest"`; run `mise install`. Expected: rust and just installed.
- [x] **Step 2:** `Cargo.toml` (package `fbi-client`, edition 2021, the five crates), `main.rs` with `mod config;` and an empty `fn main`.
- [x] **Step 3:** Write tests in `config.rs`: `default_values` (5000 / 8080 / empty ip), `roundtrip` (save to temp dir, load equals), `missing_file_gives_default`, `partial_json_fills_defaults` (`{"ip":"1.2.3.4"}` → port 5000, http_port 8080).
- [x] **Step 4:** `mise exec -- cargo test config` → FAIL (not implemented).
- [x] **Step 5:** Implement; `mise exec -- cargo test config` → PASS.

### Task 2: Game scan + URL quoting + payload

**Files:**
- Create: `src/scan.rs`, `src/urlenc.rs`, `src/payload.rs`

**Interfaces:**
- Produces: `scan::GameFile { name: String, path: PathBuf, size: u64 }`; `scan::list_games(dir: &Path) -> io::Result<Vec<GameFile>>` (non-recursive, files only, extension match case-insensitive, sorted by name case-insensitive); `urlenc::quote(s: &str) -> String` (keep `A-Za-z0-9_.-~/`, percent-encode every other UTF-8 byte upper-hex); `urlenc::unquote(s: &str) -> Option<String>`; `payload::build(host: Ipv4Addr, http_port: u16, names: &[String]) -> Vec<u8>`.

- [x] **Step 1:** Tests: `list_games_filters_and_sorts` (temp dir with `b.cia`, `A.CIA`, `x.txt`, `sub/c.cia`, `d.3dsx` → `["A.CIA","b.cia","d.3dsx"]`); `quote("Game (USA) [v1.2].cia") == "Game%20%28USA%29%20%5Bv1.2%5D.cia"`; `quote("Ґра.cia") == "%D2%90%D1%80%D0%B0.cia"`; `unquote(quote(x)) == Some(x)` for both; `unquote("%zz") == None`; `payload::build(192.168.1.5, 8080, ["a b.cia","c.cia"])` == `[0,0,0,len] + b"http://192.168.1.5:8080/a%20b.cia\nhttp://192.168.1.5:8080/c.cia\n"` (trailing newline per line, like the script's directory mode).
- [x] **Step 2:** `mise exec -- cargo test` → FAIL.
- [x] **Step 3:** Implement; `mise exec -- cargo test` → PASS.

### Task 3: HTTP server with progress

**Files:**
- Create: `src/server.rs`

**Interfaces:**
- Consumes: `urlenc::unquote`, `scan::GameFile`.
- Produces: `server::Progress { sent: Vec<AtomicU64> }` (index = file index); `server::Server::start(http_port: u16, files: Vec<GameFile>, progress: Arc<Progress>) -> io::Result<Server>`; `Server::stop(self)`.
- Behaviour: binds `0.0.0.0:http_port` with `std::net::TcpListener::bind`; a bind error is returned as `io::Error`. Non-blocking accept loop polling a stop flag every 50 ms; one thread per connection. `GET`/`HEAD /<quoted name>`: match decoded name exactly against `files[i].name` → `200`, `Content-Length`, `Content-Type: application/octet-stream`, stream in 64 KiB chunks adding to `sent[i]`; anything else → `404`. Port `0` allowed (tests).

- [x] **Step 1:** Tests (server on port 0, `std::net::TcpStream` client): `serves_selected_file_and_counts_bytes` (file with spaces in name, body equals file, `sent[0] == size`); `unknown_path_is_404` (`/other.cia`, `/../etc/passwd`); `head_has_length_no_body`; `port_in_use_is_error` (bind a listener first, `start` on its port → `Err`).
- [x] **Step 2:** `mise exec -- cargo test server` → FAIL. (Skipped: tests and code were written together; see Deviations.)
- [x] **Step 3:** Implement; expose the bound port (`Server::port(&self) -> u16`) for tests. `mise exec -- cargo test server` → PASS.

### Task 4: Transfer worker

**Files:**
- Create: `src/transfer.rs`

**Interfaces:**
- Consumes: `server::Server`, `server::Progress`, `payload::build`, `scan::GameFile`.
- Produces: `transfer::Phase { Starting, Connecting, Sending, Done, Failed(String), Cancelled }`; `transfer::Transfer { pub files: Vec<GameFile>, pub progress: Arc<Progress>, pub phase: Arc<Mutex<Phase>>, cancel: Arc<AtomicBool> }`; `Transfer::start(target: SocketAddr, http_port: u16, files: Vec<GameFile>, host_ip: Option<Ipv4Addr>, on_change: impl Fn() + Send + 'static) -> Transfer` (spawns worker; `host_ip: None` → detect); `Transfer::cancel(&self)`; `transfer::detect_host_ip() -> io::Result<Ipv4Addr>`.
- Worker: start server → `Connecting` → connect (in a helper thread so cancel can abandon it) → write payload → `Sending` → read with 100 ms read timeout until a byte arrives or EOF, checking cancel → stop server → `Done`. Any error → `Failed(msg)` and server stopped. Cancel → close socket, stop server, `Cancelled`.

- [x] **Step 1:** Tests with a fake 3DS (`TcpListener` on 127.0.0.1:0) and `host_ip: Some(127.0.0.1)`, `http_port: 0`-style free port: `full_flow` (fake reads length+payload, GETs each URL, then sends 1 byte → `Done`, `sent == sizes`); `connection_refused_fails` (closed port → `Failed`); `cancel_while_waiting` (fake accepts but never replies; `cancel()` → `Cancelled` within 1 s).
- [x] **Step 2:** `mise exec -- cargo test transfer` → FAIL.
- [x] **Step 3:** Implement (server must expose real port so the payload uses it when 0 is passed). `mise exec -- cargo test transfer` → PASS.

### Task 5: egui UI

**Files:**
- Create: `src/app.rs`; Modify: `src/main.rs`

**Interfaces:**
- Consumes: everything above.
- Layout: top bar — `IP` text field, `Port` field (u16, default 5000), `Folder…` button (rfd), ⚙ button (settings window with `HTTP port`, default 8080). Centre — table of games (name, size in MiB); click selects one, Ctrl+click toggles, Shift+click selects range. Bottom — `Send` (enabled when IP parses and ≥1 selected, no active transfer), `Cancel` (during transfer), status line from `Phase`, per-file progress bars for the sending files plus an overall bar.
- Config: load on start, save on change of ip/port/folder/http_port; rescan folder on start and after `Folder…`; also a `Refresh` button.
- Window title `FBI Client`, app id `fbi-client` (matches `.desktop` `StartupWMClass`).

- [x] **Step 1:** Implement; `mise exec -- cargo build --release` → no warnings.
- [x] **Step 2:** `mise exec -- cargo test` → all PASS.
- [ ] **Step 3:** Manual check: run, pick `/home/serhii/games/3ds`, verify list, Ctrl/Shift selection, settings persist after restart. Real 3DS send is checked by the user.

### Task 6: just + KDE install + README

**Files:**
- Create: `justfile`, `assets/fbi-client.svg`, `assets/fbi-client.desktop`, `README.md`

- [x] **Step 1:** `justfile` recipes: `build` (`mise exec -- cargo build --release`), `run`, `test`, `install` (build, then `install -Dm755` binary → `~/.local/bin/fbi-client`, `install -Dm644` svg → `~/.local/share/icons/hicolor/scalable/apps/fbi-client.svg`, desktop → `~/.local/share/applications/fbi-client.desktop`, then `kbuildsycoca6` if present), `uninstall` (remove those three files, refresh).
- [x] **Step 2:** `.desktop`: `Name=FBI Client`, `Comment=Send games to FBI on 3DS`, `Exec=fbi-client` (absolute `~/.local/bin` path written by the recipe), `Icon=fbi-client`, `Categories=Game;Utility;`, `StartupWMClass=fbi-client`. Validate with `desktop-file-validate` if available.
- [ ] **Step 3:** `just install`; check the app appears in the KDE menu; `just uninstall` removes it.
- [x] **Step 4:** README: what it is, requirements (mise), `just` recipes, how to use (FBI → Remote Install → Receive URLs over the network).

## Deviations

- Extension match is case-insensitive (script was case-sensitive). Reason: Review Focus 5.
- Task 3: server tests were written in the same step as the code, so the RED run was not observed.
- Task 4: the 3DS confirms with one byte. If it closes the connection without that byte, the transfer is `Failed("3DS closed the connection without confirming")`. The script would hang forever in that case.
- Final review fixes: host IP is detected toward the 3DS, not 8.8.8.8 (`host_ip_faces_the_target`); the scan follows symlinks and skips unreadable entries (`follows_symlinks_and_skips_broken_ones`); selection moved to `src/selection.rs`, and Shift+click with no anchor sets one (`shift_click_without_anchor_sets_it`); port fields reject 0 and reset invalid text on focus loss (`parse_port_rejects_bad_values`).
- User decision (2026-12-21): connect timeout to the 3DS is 10 s (`transfer::CONNECT_TIMEOUT`); write timeout for a 3DS that stops reading mid-download is 30 s (`server::WRITE_TIMEOUT`). Not covered by tests: a reliable timeout needs an address that silently drops packets.
- UI redesign after the first run (user: the UI looked crude), see the spec's UI section. Speed comes from `src/rate.rs`: a sample every ≥0.5 s, smoothed with weight 0.3 for the newest sample (Claude's call, tests in `rate.rs`).
- egui's `ProgressBar` drew a round blob at 0% with text over it; replaced by a custom widget `src/widgets.rs::progress_bar` (pattern from egui's `toggle_switch.rs` demo): flat bar, centred text, 0.25 s fill animation.
- Icon redrawn: open blue 3DS with a download arrow and a progress bar, checked at 256 px and 32 px.
- Renamed `fbi-client` → `fbi-sender` (user, 2026-12-21, to match the GitHub repo): package, binary, window title/app id, `.desktop`, icon, config dir. No migration of the old `~/.config/fbi-client/` (user removed it). Paths in the tasks above keep the old name as a record.
- Release CI (user, 2026-12-21): `.github/workflows/release.yml` on `v*` tags, Linux x86_64 only, on ubuntu-22.04 (user confirmed: glibc 2.35 keeps Debian 12, Ubuntu 22.04 and SteamOS 3 working; 24.04's glibc 2.39 would not). It fails if the tag is not on the default branch or does not match `Cargo.toml` `version`. Assets: bare binary `fbi-sender-linux-x86_64`, `fbi-sender.svg`, `scripts/install.sh` (for `curl … | bash`). Release is created with `gh release create` (no third-party actions); Rust comes from the runner's rustup, not mise.
- `rust = "stable"` in mise goes through the system rustup: `mise install` updated the stable toolchain from 1.98.1 to 1.100.1.
