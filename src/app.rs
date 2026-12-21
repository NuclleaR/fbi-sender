use crate::config::{self, Config, Mode};
use crate::job::{Choice, Job, Phase};
use crate::rate::Rate;
use crate::scan::{self, GameFile};
use crate::selection::Selection;
use crate::{ftp, transfer, update};
use crate::widgets::progress_bar;
use eframe::egui::{self, Color32, RichText, Vec2};
use egui_extras::{Column, TableBuilder};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const ACCENT: Color32 = Color32::from_rgb(0x3d, 0x8b, 0xe8);
const OK: Color32 = Color32::from_rgb(0x4c, 0xb8, 0x6b);
const WARN: Color32 = Color32::from_rgb(0xe0, 0xa8, 0x3a);
const ERR: Color32 = Color32::from_rgb(0xe0, 0x55, 0x55);
const ROW_H: f32 = 28.0;
const BUTTON_H: f32 = 34.0;

pub struct App {
    cfg: Config,
    cfg_path: PathBuf,
    port_text: String,
    http_port_text: String,
    games: Vec<GameFile>,
    scan_error: Option<String>,
    selection: Selection,
    transfer: Option<Job>,
    /// Mode and SD folder of the current/last job, for its status texts.
    job_mode: Mode,
    job_dir: String,
    rate: Rate,
    show_settings: bool,
    updater: update::Updater,
}

/// Larger text and roomier controls than egui's compact defaults.
pub fn setup_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        use egui::{FontId, TextStyle};
        style.text_styles.insert(TextStyle::Body, FontId::proportional(15.0));
        style.text_styles.insert(TextStyle::Button, FontId::proportional(15.0));
        style.text_styles.insert(TextStyle::Heading, FontId::proportional(18.0));
        style.text_styles.insert(TextStyle::Small, FontId::proportional(12.5));
        style.text_styles.insert(TextStyle::Monospace, FontId::monospace(14.0));
        style.spacing.item_spacing = Vec2::new(10.0, 8.0);
        style.spacing.button_padding = Vec2::new(12.0, 6.0);
        style.spacing.interact_size.y = 30.0;
        style.visuals.selection.bg_fill = ACCENT.gamma_multiply(0.55);
    });
}

impl App {
    pub fn new() -> Self {
        let cfg_path = config::default_path();
        let cfg = config::load(&cfg_path);
        let mut app = App {
            port_text: String::new(),
            http_port_text: cfg.http_port.to_string(),
            job_mode: cfg.mode,
            job_dir: String::new(),
            cfg,
            cfg_path,
            games: Vec::new(),
            scan_error: None,
            selection: Selection::default(),
            transfer: None,
            rate: Rate::default(),
            show_settings: false,
            updater: update::Updater::new(),
        };
        app.port_text = app.port().to_string();
        app.rescan();
        app
    }

    fn save_config(&self) {
        let _ = config::save(&self.cfg_path, &self.cfg);
    }

    fn port(&self) -> u16 {
        match self.cfg.mode {
            Mode::Fbi => self.cfg.port,
            Mode::Ds => self.cfg.ds_port,
        }
    }

    fn set_port(&mut self, p: u16) {
        match self.cfg.mode {
            Mode::Fbi => self.cfg.port = p,
            Mode::Ds => self.cfg.ds_port = p,
        }
    }

    fn folder(&self) -> Option<&PathBuf> {
        match self.cfg.mode {
            Mode::Fbi => self.cfg.folder.as_ref(),
            Mode::Ds => self.cfg.ds_folder.as_ref(),
        }
    }

    fn exts(&self) -> &'static [&'static str] {
        match self.cfg.mode {
            Mode::Fbi => &scan::EXT_3DS,
            Mode::Ds => &scan::EXT_DS,
        }
    }

    fn ext_list(&self) -> String {
        self.exts().iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join(" / ")
    }

    fn set_mode(&mut self, mode: Mode) {
        if self.cfg.mode == mode {
            return;
        }
        self.cfg.mode = mode;
        self.port_text = self.port().to_string();
        self.transfer = None;
        self.save_config();
        self.rescan();
    }

    fn rescan(&mut self) {
        self.selection.clear();
        self.games.clear();
        self.scan_error = None;
        if let Some(dir) = self.folder() {
            match scan::list_games(dir, self.exts()) {
                Ok(g) => self.games = g,
                Err(e) => self.scan_error = Some(format!("{}: {e}", dir.display())),
            }
        }
    }

    fn busy(&self) -> bool {
        self.transfer.as_ref().is_some_and(|t| !t.phase().is_finished())
    }

    fn target(&self) -> Option<SocketAddr> {
        let ip: Ipv4Addr = self.cfg.ip.trim().parse().ok()?;
        Some(SocketAddr::from((ip, self.port())))
    }

    fn send(&mut self, ctx: &egui::Context) {
        let Some(target) = self.target() else { return };
        let files: Vec<GameFile> = self.selection.items.iter().map(|&i| self.games[i].clone()).collect();
        if files.is_empty() {
            return;
        }
        let ctx = ctx.clone();
        let repaint = move || ctx.request_repaint();
        self.rate = Rate::default();
        self.job_mode = self.cfg.mode;
        self.job_dir = self.cfg.ds_remote_dir.clone();
        self.transfer = Some(match self.cfg.mode {
            Mode::Fbi => transfer::start(target, self.cfg.http_port, files, None, repaint),
            Mode::Ds => ftp::start(target, &self.cfg.ds_remote_dir, files, repaint),
        });
    }

    fn pick_folder(&mut self) {
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = self.folder() {
            dialog = dialog.set_directory(dir);
        }
        if let Some(dir) = dialog.pick_folder() {
            match self.cfg.mode {
                Mode::Fbi => self.cfg.folder = Some(dir),
                Mode::Ds => self.cfg.ds_folder = Some(dir),
            }
            self.save_config();
            self.rescan();
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let busy = self.busy();
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!busy, |ui| {
                let mut mode = self.cfg.mode;
                ui.selectable_value(&mut mode, Mode::Fbi, "3DS (FBI)")
                    .on_hover_text("Install .cia / .tik / .cetk / .3dsx with FBI Remote Install");
                ui.selectable_value(&mut mode, Mode::Ds, "DS (FTP)")
                    .on_hover_text("Upload .nds / .dsi to the SD card through ftpd");
                self.set_mode(mode);
                ui.separator();
                ui.label(RichText::new("3DS IP").strong());
                let ip = ui.add(
                    egui::TextEdit::singleline(&mut self.cfg.ip)
                        .hint_text("192.168.1.50")
                        .desired_width(150.0),
                );
                ui.label(RichText::new("Port").strong());
                let port = ui.add(egui::TextEdit::singleline(&mut self.port_text).desired_width(56.0));
                if port.changed() {
                    if let Some(p) = parse_port(&self.port_text) {
                        self.set_port(p);
                    }
                }
                if port.lost_focus() {
                    self.port_text = self.port().to_string();
                }
                if ip.lost_focus() || port.lost_focus() {
                    self.save_config();
                }
                ui.separator();
                if ui.button("📁 Folder…").clicked() {
                    self.pick_folder();
                }
                if ui.button("⟳").on_hover_text("Rescan folder").clicked() {
                    self.rescan();
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("⚙").on_hover_text("Settings").clicked() {
                    self.show_settings = !self.show_settings;
                }
                if let Some(dir) = self.folder() {
                    ui.add(egui::Label::new(RichText::new(dir.display().to_string()).weak()).truncate());
                }
            });
        });
    }

    fn game_list(&mut self, ui: &mut egui::Ui) {
        if let Some(err) = &self.scan_error {
            ui.centered_and_justified(|ui| ui.colored_label(ERR, err));
            return;
        }
        if self.folder().is_none() || self.games.is_empty() {
            let text = if self.folder().is_none() {
                format!("Choose a folder with {} files", self.ext_list())
            } else {
                format!("No {} files in this folder", self.ext_list())
            };
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() / 2.0 - 40.0);
                ui.label(RichText::new(text).weak());
                if ui.button("📁 Choose folder…").clicked() {
                    self.pick_folder();
                }
            });
            return;
        }

        let busy = self.busy();
        let mut clicked = None;
        ui.add_enabled_ui(!busy, |ui| {
            TableBuilder::new(ui)
                .striped(true)
                .sense(egui::Sense::click())
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::remainder().clip(true))
                .column(Column::exact(100.0))
                .header(ROW_H, |mut h| {
                    h.col(|ui| {
                        ui.strong("Name");
                    });
                    h.col(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.strong("Size");
                        });
                    });
                })
                .body(|body| {
                    body.rows(ROW_H, self.games.len(), |mut row| {
                        let i = row.index();
                        let g = &self.games[i];
                        row.set_selected(self.selection.items.contains(&i));
                        row.col(|ui| {
                            ui.add(egui::Label::new(&g.name).truncate().selectable(false));
                        });
                        row.col(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(RichText::new(human_size(g.size)).weak()).selectable(false));
                            });
                        });
                        if row.response().clicked() {
                            clicked = Some(i);
                        }
                    });
                });
        });
        if let Some(i) = clicked {
            let mods = ui.input(|inp| inp.modifiers);
            self.selection.click(i, mods.shift, mods.command);
        }
    }

    fn progress(&mut self, ui: &mut egui::Ui) {
        let Some(t) = &self.transfer else { return };
        let total: u64 = t.files.iter().map(|f| f.size).sum();
        let sent: Vec<u64> = t
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| t.progress.sent[i].load(Ordering::SeqCst).min(f.size))
            .collect();
        let sent_total: u64 = sent.iter().sum();
        let phase = t.phase();
        if phase == Phase::Sending {
            self.rate.update(Instant::now(), sent_total);
        }

        egui::ScrollArea::vertical().max_height(170.0).show(ui, |ui| {
            for (i, (f, &s)) in t.files.iter().zip(&sent).enumerate() {
                ui.add(egui::Label::new(RichText::new(&f.name).strong()).truncate());
                if t.progress.skipped[i].load(Ordering::SeqCst) {
                    ui.add(progress_bar(&f.name, 0.0, "Skipped — already on the SD card", Color32::GRAY));
                    continue;
                }
                let text = format!(
                    "{:.0}%   {} / {}",
                    fraction(s, f.size) * 100.0,
                    human_size(s),
                    human_size(f.size)
                );
                let fill = if s >= f.size { OK } else { ACCENT };
                ui.add(progress_bar(&f.name, fraction(s, f.size), &text, fill));
            }
        });
        if t.files.len() > 1 {
            let text = format!(
                "Total {:.0}%   {} / {}",
                fraction(sent_total, total) * 100.0,
                human_size(sent_total),
                human_size(total)
            );
            ui.add(progress_bar("total", fraction(sent_total, total), &text, ACCENT));
        }
        if phase == Phase::Sending && sent_total > 0 {
            if let Some(speed) = self.rate.bytes_per_sec() {
                let eta = self
                    .rate
                    .eta(total - sent_total)
                    .map(|d| format!(" · {} left", human_duration(d)))
                    .unwrap_or_default();
                ui.label(RichText::new(format!("{}/s{eta}", human_size(speed as u64))).weak());
            }
        }
    }

    fn bottom_bar(&mut self, ui: &mut egui::Ui) {
        self.progress(ui);
        let busy = self.busy();
        // Fixed-height row: everything is centred on the button's height, so the
        // status text does not sit at the top when the button is taller.
        let row = Vec2::new(ui.available_width(), BUTTON_H);
        ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let (color, text) = self.status();
            if !text.is_empty() {
                status_dot(ui, color);
                ui.add(egui::Label::new(RichText::new(text).color(color)).truncate());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if busy {
                    if ui.add(egui::Button::new("✖ Cancel").min_size(Vec2::new(110.0, BUTTON_H))).clicked() {
                        if let Some(t) = &self.transfer {
                            t.cancel();
                        }
                    }
                } else {
                    let n = self.selection.items.len();
                    let can_send = self.target().is_some() && n > 0;
                    let label = if n > 1 { format!("➡  Send {n} files") } else { "➡  Send".into() };
                    let button = egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
                        .fill(ACCENT)
                        .min_size(Vec2::new(140.0, BUTTON_H));
                    if ui.add_enabled(can_send, button).clicked() {
                        let ctx = ui.ctx().clone();
                        self.send(&ctx);
                    }
                }
            });
        });
    }

    fn status(&self) -> (Color32, String) {
        let weak = Color32::GRAY;
        let Some(t) = &self.transfer else {
            return if self.cfg.ip.trim().is_empty() {
                let hint = match self.cfg.mode {
                    Mode::Fbi => "Enter the IP shown in FBI → Remote Install",
                    Mode::Ds => "Start ftpd on the 3DS, then enter its IP",
                };
                (weak, hint.into())
            } else if self.target().is_none() {
                (ERR, "IP is not valid".into())
            } else if self.selection.items.is_empty() {
                (weak, "Select games to send (Ctrl / Shift for several)".into())
            } else {
                (weak, format!("{} selected", self.selection.items.len()))
            };
        };
        let started = t.progress.sent.iter().any(|s| s.load(Ordering::SeqCst) > 0);
        let ds = self.job_mode == Mode::Ds;
        match t.phase() {
            Phase::Starting => (weak, "Starting…".into()),
            Phase::Connecting if ds => (WARN, "Connecting to ftpd…".into()),
            Phase::Connecting => (WARN, "Connecting to the 3DS…".into()),
            Phase::Sending if ds => (ACCENT, format!("Uploading to {}…", self.job_dir)),
            Phase::Sending if !started => (WARN, "Confirm the install on the 3DS".into()),
            Phase::Sending => (ACCENT, "Installing…".into()),
            Phase::Asking(name) => (WARN, format!("{name} is already on the SD card")),
            Phase::Done => (OK, "Done".into()),
            Phase::Cancelled if ds => (weak, "Cancelled — a partly uploaded file may remain on the SD card".into()),
            Phase::Cancelled => (weak, "Cancelled".into()),
            Phase::Failed(e) => (ERR, e),
        }
    }

    fn settings(&mut self, ctx: &egui::Context) {
        let mut open = self.show_settings;
        egui::Window::new("Settings")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Grid::new("settings").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    ui.label("HTTP port");
                    let r = ui.add(egui::TextEdit::singleline(&mut self.http_port_text).desired_width(70.0));
                    if r.changed() {
                        if let Some(p) = parse_port(&self.http_port_text) {
                            self.cfg.http_port = p;
                        }
                    }
                    if r.lost_focus() {
                        self.http_port_text = self.cfg.http_port.to_string();
                        self.save_config();
                    }
                    ui.end_row();
                    ui.label("");
                    ui.label(RichText::new("3DS mode: port this computer serves the files on. Default 8080.").weak().small());
                    ui.end_row();

                    ui.label("SD folder");
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut self.cfg.ds_remote_dir)
                            .hint_text(config::DEFAULT_DS_REMOTE_DIR)
                            .desired_width(200.0),
                    );
                    if r.lost_focus() {
                        if self.cfg.ds_remote_dir.trim().is_empty() {
                            self.cfg.ds_remote_dir = config::DEFAULT_DS_REMOTE_DIR.into();
                        }
                        self.save_config();
                    }
                    ui.end_row();
                    ui.label("");
                    ui.label(RichText::new("DS mode: folder on the SD card for DS games. Default /roms/nds/.").weak().small());
                    ui.end_row();
                });
                ui.separator();
                self.update_row(ui);
            });
        if !open && self.show_settings {
            self.http_port_text = self.cfg.http_port.to_string();
            if self.cfg.ds_remote_dir.trim().is_empty() {
                self.cfg.ds_remote_dir = config::DEFAULT_DS_REMOTE_DIR.into();
            }
            self.save_config();
        }
        self.show_settings = open;
    }

    /// Settings row: current version and the Update button for its current state.
    fn update_row(&mut self, ui: &mut egui::Ui) {
        let repaint = {
            let ctx = ui.ctx().clone();
            move || ctx.request_repaint()
        };
        ui.horizontal(|ui| {
            ui.label(format!("Version {}", update::CURRENT));
            match self.updater.state() {
                update::State::Idle => {
                    if ui.button("Check for updates").clicked() {
                        self.updater.check(repaint);
                    }
                }
                update::State::Checking => {
                    ui.spinner();
                    ui.label("Checking…");
                }
                update::State::UpToDate => {
                    ui.colored_label(OK, "Up to date");
                    if ui.small_button("Check again").clicked() {
                        self.updater.check(repaint);
                    }
                }
                update::State::Available { version, .. } => {
                    let label = RichText::new(format!("Update to {version}")).strong().color(Color32::WHITE);
                    if ui.add(egui::Button::new(label).fill(ACCENT)).clicked() {
                        self.updater.install(repaint);
                    }
                }
                update::State::Downloading { version, done, total } => {
                    ui.spinner();
                    let size = if total > 0 {
                        format!("{} / {}", human_size(done), human_size(total))
                    } else {
                        human_size(done)
                    };
                    ui.label(format!("Downloading {version}… {size}"));
                }
                update::State::Ready { version } => {
                    ui.colored_label(OK, format!("Updated to {version}"));
                    if ui.button("Restart").clicked() {
                        match update::restart() {
                            Ok(()) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                            Err(e) => {
                                ui.colored_label(ERR, e);
                            }
                        }
                    }
                }
                update::State::Failed(e) => {
                    ui.add(egui::Label::new(RichText::new(e).color(ERR)).wrap());
                    if ui.small_button("Retry").clicked() {
                        self.updater.check(repaint);
                    }
                }
            }
        });
    }

    /// Modal question while the FTP worker waits on an existing file.
    fn conflict_dialog(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.transfer else { return };
        let Phase::Asking(name) = job.phase() else { return };
        egui::Modal::new(egui::Id::unique("conflict")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading("File already on the SD card");
            ui.add_space(4.0);
            ui.label(format!("{name} is already in {}.", self.job_dir));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (label, choice) in [
                    ("Overwrite", Choice::Overwrite),
                    ("Skip", Choice::Skip),
                    ("Overwrite all", Choice::OverwriteAll),
                    ("Skip all", Choice::SkipAll),
                ] {
                    if ui.button(label).clicked() {
                        // Hide the dialog first; the answer goes last, so the
                        // worker's next Asking can't be overwritten by this.
                        job.set_phase(Phase::Sending);
                        job.answer(choice);
                    }
                }
            });
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let margin = egui::Margin::symmetric(14, 10);
        egui::Panel::top("top")
            .frame(egui::Frame::side_top_panel(ui.style()).inner_margin(margin))
            .show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("bottom")
            .frame(egui::Frame::side_top_panel(ui.style()).inner_margin(margin))
            .show(ui, |ui| self.bottom_bar(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(ui.style()).inner_margin(egui::Margin::symmetric(8, 6)))
            .show(ui, |ui| self.game_list(ui));
        if self.show_settings {
            self.settings(&ctx);
        }
        self.conflict_dialog(&ctx);
        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn on_exit(&mut self) {
        if let Some(t) = &self.transfer {
            t.cancel();
        }
        self.save_config();
    }
}

/// A painted dot, centred exactly on the row (a "●" glyph sits on the text baseline).
fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 5.0, color);
}

/// A TCP port from user text; 0 and non-numbers are rejected.
fn parse_port(s: &str) -> Option<u16> {
    s.trim().parse().ok().filter(|&p| p != 0)
}

fn fraction(done: u64, total: u64) -> f32 {
    if total == 0 {
        1.0
    } else {
        done as f32 / total as f32
    }
}

fn human_size(bytes: u64) -> String {
    let mib = bytes as f64 / (1024.0 * 1024.0);
    if mib >= 1024.0 {
        format!("{:.2} GiB", mib / 1024.0)
    } else {
        format!("{mib:.1} MiB")
    }
}

fn human_duration(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}h {:02}m", s / 3600, s % 3600 / 60)
    } else if s >= 60 {
        format!("{}m {:02}s", s / 60, s % 60)
    } else {
        format!("{s}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_port_rejects_bad_values() {
        assert_eq!(parse_port(" 5000 "), Some(5000));
        assert_eq!(parse_port("0"), None);
        assert_eq!(parse_port("abc"), None);
        assert_eq!(parse_port("70000"), None);
    }

    #[test]
    fn human_duration_formats() {
        assert_eq!(human_duration(Duration::from_secs(42)), "42s");
        assert_eq!(human_duration(Duration::from_secs(245)), "4m 05s");
        assert_eq!(human_duration(Duration::from_secs(3725)), "1h 02m");
    }
}
