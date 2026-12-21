mod app;
mod config;
mod ftp;
mod job;
mod payload;
mod rate;
mod scan;
mod selection;
mod server;
mod transfer;
mod update;
mod urlenc;
mod widgets;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("FBI Sender")
            .with_app_id("fbi-sender")
            .with_inner_size([720.0, 520.0])
            .with_min_inner_size([480.0, 320.0]),
        ..Default::default()
    };
    eframe::run_native(
        "FBI Sender",
        options,
        Box::new(|cc| {
            app::setup_style(&cc.egui_ctx);
            Ok(Box::new(app::App::new()))
        }),
    )
}
