use crate::core::config::AccentTheme;
use egui::{
    Color32, FontFamily, FontId, Frame, Margin, Rounding, Stroke, Style, TextStyle, Visuals,
};

#[derive(Clone, Copy)]
pub struct SigmaPalette {
    pub bg_canvas: Color32,
    pub bg_sidebar: Color32,
    pub bg_card: Color32,
    pub bg_card_hover: Color32,
    pub bg_input: Color32,
    pub border: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_dim: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
}

impl SigmaPalette {
    pub fn from_theme(theme: AccentTheme) -> Self {
        let [r, g, b] = theme.rgb();
        let accent = Color32::from_rgb(r, g, b);
        let accent_dim = Color32::from_rgba_unmultiplied(r, g, b, 38);
        Self {
            bg_canvas: Color32::from_rgb(20, 22, 28),
            bg_sidebar: Color32::from_rgb(26, 28, 36),
            bg_card: Color32::from_rgb(31, 34, 44),
            bg_card_hover: Color32::from_rgb(39, 43, 56),
            bg_input: Color32::from_rgb(16, 18, 24),
            border: Color32::from_rgb(52, 57, 74),
            text_primary: Color32::from_rgb(240, 243, 250),
            text_secondary: Color32::from_rgb(176, 184, 204),
            text_muted: Color32::from_rgb(120, 128, 150),
            accent,
            accent_dim,
            success: Color32::from_rgb(74, 214, 128),
            warning: Color32::from_rgb(245, 181, 68),
            danger: Color32::from_rgb(228, 66, 82),
        }
    }
}

pub fn apply_sigma_style(ctx: &egui::Context, theme: AccentTheme) -> SigmaPalette {
    let p = SigmaPalette::from_theme(theme);
    let mut style = Style::default();
    let mut visuals = Visuals::dark();

    visuals.window_fill = p.bg_sidebar;
    visuals.panel_fill = p.bg_canvas;
    visuals.faint_bg_color = p.bg_sidebar;
    visuals.extreme_bg_color = p.bg_input;
    visuals.code_bg_color = Color32::from_rgb(13, 15, 20);

    visuals.selection.bg_fill = p.accent_dim;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);

    visuals.widgets.noninteractive.bg_fill = p.bg_card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.noninteractive.rounding = Rounding::same(5.0);

    visuals.widgets.inactive.bg_fill = Color32::from_rgb(35, 38, 50);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.rounding = Rounding::same(5.0);

    visuals.widgets.hovered.bg_fill = p.bg_card_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, p.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, Color32::WHITE);
    visuals.widgets.hovered.rounding = Rounding::same(5.0);

    visuals.widgets.active.bg_fill = p.accent;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::from_rgb(12, 16, 22));
    visuals.widgets.active.rounding = Rounding::same(5.0);

    visuals.window_rounding = Rounding::same(8.0);
    visuals.window_stroke = Stroke::new(1.5_f32, p.border);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.window_margin = Margin::same(12.0);
    // Solid, always-visible, responsive scrollbars (fixes thin/invisible floating scroll glitches!)
    style.spacing.scroll.floating = false;
    style.spacing.scroll.bar_width = 10.0;
    style.spacing.scroll.handle_min_length = 26.0;
    style.spacing.scroll.bar_inner_margin = 4.0;
    style.spacing.scroll.bar_outer_margin = 2.0;

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(19.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(13.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.0, FontFamily::Monospace),
    );

    ctx.set_style(style);
    p
}

pub fn card_frame(p: &SigmaPalette) -> Frame {
    Frame::none()
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(Rounding::same(6.0))
        .inner_margin(Margin::same(10.0))
}

pub fn accent_button(text: &str, p: &SigmaPalette) -> egui::Button<'static> {
    egui::Button::new(
        egui::RichText::new(text.to_string())
            .strong()
            .color(Color32::from_rgb(12, 16, 22)),
    )
    .fill(p.accent)
    .stroke(Stroke::NONE)
    .rounding(Rounding::same(5.0))
}

pub fn danger_button(text: &str, p: &SigmaPalette) -> egui::Button<'static> {
    egui::Button::new(
        egui::RichText::new(text.to_string())
            .strong()
            .color(Color32::WHITE),
    )
    .fill(p.danger)
    .stroke(Stroke::NONE)
    .rounding(Rounding::same(5.0))
}

pub fn pill_badge(ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32) {
    Frame::none()
        .fill(bg)
        .rounding(Rounding::same(4.0))
        .inner_margin(Margin::symmetric(7.0, 2.0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.0).strong().color(fg));
        });
}
