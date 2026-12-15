use gpui::{Rgba, rgb};
use nigito_core::{RgbHex, ThemeTokens};

/// Converts a UI-agnostic `RgbHex` token from `nigito-core` into a GPUI `Rgba` color.
#[inline]
#[must_use]
pub fn to_gpui_rgb(hex: RgbHex) -> Rgba {
    rgb(hex.0)
}

/// Resolved GPUI color palette derived directly from `ThemeTokens`.
#[derive(Debug, Clone, Copy)]
pub struct GpuiTheme {
    pub bg_canvas: Rgba,
    pub bg_sidebar: Rgba,
    pub bg_panel: Rgba,
    pub bg_elevated: Rgba,
    pub bg_hover: Rgba,
    pub bg_active: Rgba,
    pub border_subtle: Rgba,
    pub border_strong: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub accent_primary: Rgba,
    pub accent_soft: Rgba,
    pub accent_text_on_solid: Rgba,
    pub git_added: Rgba,
    pub git_modified: Rgba,
    pub git_deleted: Rgba,
    pub git_warning: Rgba,
    pub graph_lanes: [Rgba; 8],
}

impl GpuiTheme {
    /// Deterministic lane color matching `ThemeTokens::lane_color`.
    #[inline]
    #[must_use]
    pub fn lane_color(&self, color_index: usize) -> Rgba {
        self.graph_lanes[color_index % self.graph_lanes.len()]
    }
}

impl From<ThemeTokens> for GpuiTheme {
    fn from(tokens: ThemeTokens) -> Self {
        Self {
            bg_canvas: to_gpui_rgb(tokens.bg_canvas),
            bg_sidebar: to_gpui_rgb(tokens.bg_sidebar),
            bg_panel: to_gpui_rgb(tokens.bg_panel),
            bg_elevated: to_gpui_rgb(tokens.bg_elevated),
            bg_hover: to_gpui_rgb(tokens.bg_hover),
            bg_active: to_gpui_rgb(tokens.bg_active),
            border_subtle: to_gpui_rgb(tokens.border_subtle),
            border_strong: to_gpui_rgb(tokens.border_strong),
            text_primary: to_gpui_rgb(tokens.text_primary),
            text_secondary: to_gpui_rgb(tokens.text_secondary),
            text_muted: to_gpui_rgb(tokens.text_muted),
            accent_primary: to_gpui_rgb(tokens.accent_primary),
            accent_soft: to_gpui_rgb(tokens.accent_soft),
            accent_text_on_solid: to_gpui_rgb(tokens.accent_text_on_solid),
            git_added: to_gpui_rgb(tokens.git_added),
            git_modified: to_gpui_rgb(tokens.git_modified),
            git_deleted: to_gpui_rgb(tokens.git_deleted),
            git_warning: to_gpui_rgb(tokens.git_warning),
            graph_lanes: tokens.graph_lanes.map(to_gpui_rgb),
        }
    }
}
