# DS Mode (FTP) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A second app mode that uploads `.nds`/`.dsi` files to ftpd on the 3DS SD card, with progress and an overwrite question.

**Architecture:** The 3DS worker's handle becomes a shared `Job` (files, progress, phase, cancel, question). A new `ftp` worker produces the same `Job`, so the UI's progress/status code serves both modes. The UI gains a mode switch, per-mode folder/port, and a conflict dialog.

**Tech Stack:** Rust, eframe/egui, egui_extras, `suppaftp` (new, approved).

**Spec:** `docs/superpowers/specs/2026-12-21-ds-ftp-mode-design.md`

## Global Constraints

- New crate: `suppaftp` only (sync API, no TLS features).
- DS extensions: `.nds`, `.dsi` (case-insensitive). 3DS extensions unchanged.
- DS defaults: port `5000`, SD folder `/roms/nds/`. Anonymous login.
- Connect timeout 10 s (same as 3DS mode).
- Conflict choices: Overwrite / Skip / Overwrite all / Skip all.
- Commit only when the user asks.

## Review Focus

1. File names with spaces / unicode on the SD card path — upload must use the exact name.
2. `ds_remote_dir` without leading or trailing `/`, or nested (`/roms/nds/x`) — folders created part by part, existing parts not an error.
3. Cancel while the worker waits for a conflict answer — must end as Cancelled, not hang.
4. Switching mode during a transfer — the switch is disabled while busy.
5. Old config file without the new fields — loads with DS defaults.

---

### Task 1: Config and scan per mode

**Files:** Modify `src/config.rs`, `src/scan.rs`, `src/app.rs` (call sites only)

**Interfaces:**
- Produces: `config::Mode { Fbi, Ds }` (serde lowercase, default `Fbi`); `Config` gains `mode: Mode`, `ds_port: u16` (5000), `ds_folder: Option<PathBuf>`, `ds_remote_dir: String` (`"/roms/nds/"`).
- Produces: `scan::EXT_3DS: [&str; 4]`, `scan::EXT_DS: [&str; 2] = ["nds", "dsi"]`; `scan::list_games(dir: &Path, exts: &[&str]) -> io::Result<Vec<GameFile>>`.

- [x] **Step 1:** Tests: `default_values` extended (mode Fbi, ds_port 5000, ds_remote_dir `/roms/nds/`, ds_folder None); `old_config_gets_ds_defaults` (`{"ip":"1.2.3.4","port":5000}` → DS defaults); `roundtrip` includes `mode: Ds`; `list_games_ds_extensions` (`a.nds`, `B.DSI`, `c.cia` with `EXT_DS` → `["a.nds","B.DSI"]`).
- [x] **Step 2:** `mise exec -- cargo test` → FAIL.
- [x] **Step 3:** Implement; existing scan tests pass `&EXT_3DS`. `mise exec -- cargo test` → PASS.

### Task 2: Shared `Job` handle

**Files:** Modify `src/transfer.rs`, `src/server.rs`, `src/app.rs`

**Interfaces:**
- Produces in `transfer.rs`: `Phase` gains `Asking(String)` (file name) and `is_finished` unchanged; `pub enum Choice { Overwrite, Skip, OverwriteAll, SkipAll }`; `pub struct Job { pub files, pub progress: Arc<Progress>, pub phase: Arc<Mutex<Phase>>, cancel: Arc<AtomicBool>, answer: Arc<Mutex<Option<Choice>>> }` with `phase()`, `cancel()`, `answer(Choice)`, and `pub(crate) fn new(files) -> Job` plus accessors the workers need.
- `server::Progress` gains `skipped: Vec<AtomicBool>`.
- `Transfer::start(...)` returns `Job` (rename the type; behaviour unchanged).

- [x] **Step 1:** Rename/refactor; existing transfer tests compile against `Job`.
- [x] **Step 2:** `mise exec -- cargo test` → PASS (no behaviour change).

### Task 3: FTP upload worker

**Files:** Create `src/ftp.rs`; modify `Cargo.toml`, `src/main.rs`

**Interfaces:**
- Consumes: `Job`, `Phase`, `Choice`, `GameFile`.
- Produces: `ftp::start(target: SocketAddr, remote_dir: &str, files: Vec<GameFile>, on_change: impl Fn() + Send + 'static) -> Job`; `ftp::dir_parts(remote_dir: &str) -> Vec<String>` (`"/roms/nds/"` → `["/roms", "/roms/nds"]`; `"roms/nds"` same; `"/"` → `[]`).
- Worker: connect with 10 s timeout, `login("anonymous", "anonymous")`, binary, passive; `mkdir` each dir part ignoring "exists" errors; per file: `size(path)` ok → existing → apply sticky choice or set `Phase::Asking(name)` and poll `answer` every 100 ms (checking cancel); skip → `skipped[i] = true`; upload via `put_with_stream` + `std::io::copy` through a counting writer updating `sent[i]`, checking cancel per 64 KiB chunk; `finalize_put_stream`; `quit`. Phase `Sending` while uploading.

- [x] **Step 1:** `mise exec -- cargo add suppaftp --no-default-features` (check the sync client stays available).
- [x] **Step 2:** Tests with a fake FTP server on 127.0.0.1:0 (control loop answering `USER/PASS/TYPE/PASV/MKD/SIZE/STOR/QUIT`, storing uploads in a map): `dir_parts_cases`; `uploads_and_creates_dirs` (2 files, one with spaces; map has both, `MKD /roms` and `MKD /roms/nds` received, `sent == sizes`, Done); `existing_file_asks_then_skip` (map pre-filled; phase becomes `Asking("a.nds")`; `answer(Skip)` → Done, `skipped[0]`, file unchanged); `overwrite_all_asks_once` (2 existing files; one `Asking`, both replaced); `cancel_while_asking` → Cancelled within 1 s; `connection_refused_fails`.
- [x] **Step 3:** `mise exec -- cargo test ftp` → FAIL. (Not observed: tests and worker were written together; see Deviations.)
- [x] **Step 4:** Implement; `mise exec -- cargo test` → PASS.

### Task 4: UI

**Files:** Modify `src/app.rs`

- Mode switch (`selectable_value` pair) left of IP, disabled while busy; switching saves config and rescans the mode's folder with the mode's extensions.
- Port field and folder bind to the mode's `port`/`ds_port` and `folder`/`ds_folder`.
- Settings: HTTP port (3DS) and "SD folder for DS games" (`ds_remote_dir`, empty → `/roms/nds/`).
- `Phase::Asking(name)` → modal window "`name` is already on the SD card" with the four choice buttons → `job.answer(..)`.
- Status texts in DS mode: idle hint "Start ftpd on the 3DS, then enter its IP"; Connecting "Connecting to ftpd…"; Sending "Uploading to <dir>…"; Cancelled "Cancelled — a partly uploaded file may remain on the SD card". Skipped files show their bar as "Skipped".

- [x] **Step 1:** Implement; `mise exec -- cargo build --release` → no warnings; `mise exec -- cargo test` → PASS.
- [ ] **Step 2:** Manual check by the user with ftpd on the 3DS.

### Task 5: Docs

**Files:** Modify `README.md`

- [x] **Step 1:** README Usage: DS mode steps (ftpd, IP/port, `/roms/nds/`, TWiLight Menu++), DS settings field.

## Deviations

- Task 2: `Phase`, `Choice` and `Job` live in a new `src/job.rs` (not `transfer.rs`); `transfer::start` and `ftp::start` both return `Job`. `connect_cancellable` and `TICK`/`CONNECT_TIMEOUT` are shared from `transfer.rs`. Test helpers `game`, `wait_for`, `wait_finished` moved to `job::test_util`.
- Task 3: suppaftp 13 has no `finalize_put_stream`; the upload stream is closed with `TransferStream::finish()`. The FTP tests and worker were written in one step, so their RED run was not observed.
- Task 4: the conflict dialog is an `egui::Modal`. On a click it sets the phase back to `Sending` before handing the answer to the worker, so it cannot overwrite the worker's next `Asking`.
- Task 4 manual check with ftpd on a real 3DS is still open.
