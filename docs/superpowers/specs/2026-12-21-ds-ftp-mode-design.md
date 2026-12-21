# DS mode (FTP to ftpd) — design

## Intent

FBI cannot install DS games (`.nds`). On a 3DS they run from the SD card through
TWiLight Menu++. The user wants to put `.nds` files on the SD card from the same
FBI Sender window, over Wi-Fi, instead of moving the card by hand.

DS and 3DS games are sent in separate sessions, so the app gets two modes.

## Decided with the user

- Two modes: **3DS** (today's FBI Remote Install) and **DS** (FTP upload to ftpd).
- DS files go to `/roms/nds/` on the SD card by default; the path can be changed
  in Settings.
- If a file with the same name is already on the SD card, the app asks.
- Each mode remembers its own folder on the computer.
- FTP through the `suppaftp` crate.

## Approaches

- **`suppaftp` crate** — chosen by the user. Full, tested FTP client; progress
  comes from wrapping the upload stream.
- Hand-written FTP client on `std` — no new dependency, consistent with the HTTP
  server, but only proven against ftpd.

## Design

- Mode switch at the top left: `3DS (FBI) | DS (FTP)`. The rest of the top bar
  stays: IP, port, folder, rescan, settings.
- The 3DS IP is shared by both modes (same console). The port is per mode:
  3DS default 5000 (FBI), DS default 5000 (ftpd).
- DS list shows `.nds` and `.dsi` files from the DS folder.
- Send in DS mode, on a worker thread:
  1. Connect to `<IP>:<DS port>` (10 s timeout), log in anonymously, binary mode,
     passive mode.
  2. Create the SD folder if missing (each path part).
  3. For each file: check whether it exists on the SD card (`SIZE`). If yes, the
     worker pauses and the UI asks: Overwrite / Skip / Overwrite all / Skip all.
  4. Upload with `STOR`, counting bytes for the progress bar, speed and time left.
  5. `QUIT`. Phase becomes Done / Failed / Cancelled, same as the 3DS mode.
- Cancel closes the data and control connections; a partly uploaded file stays
  on the SD card under its name (FTP has no undo); the status says so.
- Config gains: `mode`, `ds_port` (5000), `ds_folder`, `ds_remote_dir`
  (`/roms/nds/`). The current `folder` and `port` stay the 3DS ones.
- Status hint in DS mode before sending: "Start ftpd on the 3DS".

## Calls made by Claude (correct if wrong)

- The IP is shared, the port is per mode.
- DS extensions: `.nds` and `.dsi`.
- The ask dialog also has "… all" choices, so a batch does not ask per file.
- Anonymous login only (ftpd's default); no user/password fields.
- ftpd default port is 5000.

## Non-goals

- No forwarder (NDSForwarder) creation.
- No browsing or deleting files on the SD card.
- No mixing DS and 3DS files in one send.
