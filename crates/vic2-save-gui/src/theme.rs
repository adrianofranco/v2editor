//! Skin "Victoria 2" para o egui (Fase 1 do plano de UX): paleta de
//! pergaminho/madeira escura com acentos dourados, para aproximar a ferramenta
//! da cara do jogo. Apenas cosmético — não toca em parse/serialize.

use eframe::egui::{self, Color32, CornerRadius, Stroke};

// --- Paleta (reusada pelos painéis de domínio) ----------------------------

/// Fundo escuro principal (madeira/couro).
pub const INK: Color32 = Color32::from_rgb(28, 23, 18);
/// Fundo de painel, um tom acima do INK.
pub const PANEL: Color32 = Color32::from_rgb(38, 31, 24);
/// Fundo de cartão/realce suave.
pub const CARD: Color32 = Color32::from_rgb(48, 40, 31);
/// Dourado/latão — acentos, seleção, títulos.
pub const GOLD: Color32 = Color32::from_rgb(206, 162, 74);
/// Dourado claro (hover).
pub const GOLD_BRIGHT: Color32 = Color32::from_rgb(224, 184, 96);
/// Texto principal (pergaminho).
pub const PARCHMENT: Color32 = Color32::from_rgb(232, 220, 196);
/// Texto secundário/apagado.
pub const FAINT: Color32 = Color32::from_rgb(166, 150, 120);

/// Aplica o tema ao contexto egui. Chamar uma vez na criação do app.
pub fn apply(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();

    visuals.override_text_color = Some(PARCHMENT);
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = INK;
    visuals.faint_bg_color = CARD;
    visuals.hyperlink_color = GOLD_BRIGHT;
    visuals.selection.bg_fill = GOLD.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0, GOLD_BRIGHT);

    let w = &mut visuals.widgets;
    let radius = CornerRadius::same(3);
    for style in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        style.corner_radius = radius;
    }
    w.noninteractive.bg_fill = PANEL;
    w.inactive.bg_fill = CARD;
    w.inactive.weak_bg_fill = CARD;
    w.inactive.fg_stroke = Stroke::new(1.0, PARCHMENT);
    w.hovered.bg_fill = CARD.gamma_multiply(1.3);
    w.hovered.weak_bg_fill = CARD.gamma_multiply(1.3);
    w.hovered.fg_stroke = Stroke::new(1.0, GOLD_BRIGHT);
    w.hovered.bg_stroke = Stroke::new(1.0, GOLD.gamma_multiply(0.6));
    w.active.bg_fill = GOLD.gamma_multiply(0.5);
    w.active.fg_stroke = Stroke::new(1.0, INK);

    ctx.set_visuals(visuals);

    ctx.style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        use egui::{FontFamily, FontId, TextStyle};
        style.text_styles = [
            (
                TextStyle::Heading,
                FontId::new(24.0, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(15.0, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(15.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(13.0, FontFamily::Monospace),
            ),
            (
                TextStyle::Small,
                FontId::new(12.0, FontFamily::Proportional),
            ),
        ]
        .into();
    });
}
