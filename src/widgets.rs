//! Custom widgets, following egui's `toggle_switch.rs` demo pattern.

use eframe::egui::{self, Color32, Vec2};

/// Flat full-width progress bar with centred text. egui's own `ProgressBar`
/// draws a round blob at 0% and puts the text over it.
///
/// `id_salt` keeps each bar's fill animation separate.
pub fn progress_bar_ui(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    fraction: f32,
    text: &str,
    fill: Color32,
) -> egui::Response {
    let desired = Vec2::new(ui.available_width(), ui.spacing().interact_size.y * 0.8);
    let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::hover());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, text)
    });

    if ui.is_rect_visible(rect) {
        let target = fraction.clamp(0.0, 1.0);
        let shown = ui
            .ctx()
            .animate_value_with_time(ui.scope_id().with(id_salt), target, 0.25);
        let visuals = ui.visuals();
        let radius = egui::CornerRadius::same(4);
        let painter = ui.painter();

        painter.rect_filled(rect, radius, visuals.extreme_bg_color);
        let w = rect.width() * shown;
        if w >= 1.0 {
            let done = egui::Rect::from_min_size(rect.min, Vec2::new(w, rect.height()));
            painter.rect_filled(done, radius, fill);
        }
        painter.rect_stroke(
            rect,
            radius,
            visuals.widgets.noninteractive.bg_stroke,
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(13.5),
            visuals.strong_text_color(),
        );
    }
    response
}

/// `ui.add(progress_bar("a.cia", 0.4, "40%", color))`
pub fn progress_bar<'a>(
    id_salt: impl std::hash::Hash + std::fmt::Debug + 'a,
    fraction: f32,
    text: &'a str,
    fill: Color32,
) -> impl egui::Widget + 'a {
    move |ui: &mut egui::Ui| progress_bar_ui(ui, id_salt, fraction, text, fill)
}
