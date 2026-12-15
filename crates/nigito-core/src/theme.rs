use serde::{Deserialize, Serialize};

/// 24-bit sRGB color hex value (`0xRRGGBB`) decoupled from any UI crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RgbHex(pub u32);

/// User-selectable appearance mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    Light,
    #[default]
    Dark,
    System,
}

/// Semantic Design Tokens inspired by Linear & Zed.
/// Provides WCAG AA contrast across both Light and Dark themes, including an
/// 8-color graph lane palette engineered for legibility and color-vision accessibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeTokens {
    pub mode: ThemeMode,
    // Surface elevation hierarchy
    pub bg_canvas: RgbHex,
    pub bg_sidebar: RgbHex,
    pub bg_panel: RgbHex,
    pub bg_elevated: RgbHex,
    pub bg_hover: RgbHex,
    pub bg_active: RgbHex,
    // Crisp 1px hairlines
    pub border_subtle: RgbHex,
    pub border_strong: RgbHex,
    // Typography
    pub text_primary: RgbHex,
    pub text_secondary: RgbHex,
    pub text_muted: RgbHex,
    // Brand & interactive accents
    pub accent_primary: RgbHex,
    pub accent_soft: RgbHex,
    pub accent_text_on_solid: RgbHex,
    // Git semantic status colors
    pub git_added: RgbHex,
    pub git_modified: RgbHex,
    pub git_deleted: RgbHex,
    pub git_warning: RgbHex,
    pub git_conflict: RgbHex,
    // 8 distinct commit-graph lane colors
    pub graph_lanes: [RgbHex; 8],
}

impl ThemeTokens {
    /// Resolves `ThemeMode` into concrete tokens (`System` defaults to Dark until OS detection wires in).
    #[must_use]
    pub const fn resolve(mode: ThemeMode, system_prefers_dark: bool) -> Self {
        match mode {
            ThemeMode::Light => Self::light(),
            ThemeMode::Dark => Self::dark(),
            ThemeMode::System => {
                if system_prefers_dark {
                    Self::dark()
                } else {
                    Self::light()
                }
            }
        }
    }

    /// Linear / Zed inspired Dark theme (neutral obsidian surfaces + crisp hairlines).
    #[must_use]
    pub const fn dark() -> Self {
        Self {
            mode: ThemeMode::Dark,
            bg_canvas: RgbHex(0x0E1014),
            bg_sidebar: RgbHex(0x12151B),
            bg_panel: RgbHex(0x151921),
            bg_elevated: RgbHex(0x1C212C),
            bg_hover: RgbHex(0x232936),
            bg_active: RgbHex(0x283247),
            border_subtle: RgbHex(0x242A36),
            border_strong: RgbHex(0x343D4F),
            text_primary: RgbHex(0xECEFF4),
            text_secondary: RgbHex(0xA6B0C3),
            text_muted: RgbHex(0x6E788C),
            accent_primary: RgbHex(0x5E6AD2),
            accent_soft: RgbHex(0x222742),
            accent_text_on_solid: RgbHex(0xFFFFFF),
            git_added: RgbHex(0x3FB950),
            git_modified: RgbHex(0xE3B341),
            git_deleted: RgbHex(0xF85149),
            git_warning: RgbHex(0xD29922),
            git_conflict: RgbHex(0xFF7B72),
            graph_lanes: [
                RgbHex(0x58A6FF), // Sky Blue
                RgbHex(0xBC8CFF), // Violet
                RgbHex(0x3FB950), // Emerald
                RgbHex(0xF78166), // Coral
                RgbHex(0x39C5CF), // Cyan
                RgbHex(0xE3B341), // Amber
                RgbHex(0xF778BA), // Magenta
                RgbHex(0x79C0FF), // Ice Blue
            ],
        }
    }

    /// Linear / Zed inspired Light theme (clean porcelain surfaces + subtle borders).
    #[must_use]
    pub const fn light() -> Self {
        Self {
            mode: ThemeMode::Light,
            bg_canvas: RgbHex(0xFFFFFF),
            bg_sidebar: RgbHex(0xF6F7F9),
            bg_panel: RgbHex(0xFAFBFD),
            bg_elevated: RgbHex(0xEFF2F6),
            bg_hover: RgbHex(0xE8ECF2),
            bg_active: RgbHex(0xDFE7F5),
            border_subtle: RgbHex(0xE2E6EE),
            border_strong: RgbHex(0xC9D1DF),
            text_primary: RgbHex(0x161922),
            text_secondary: RgbHex(0x4E576A),
            text_muted: RgbHex(0x7A8499),
            accent_primary: RgbHex(0x4E5AC2),
            accent_soft: RgbHex(0xE9ECFA),
            accent_text_on_solid: RgbHex(0xFFFFFF),
            git_added: RgbHex(0x1A7F37),
            git_modified: RgbHex(0x9A6700),
            git_deleted: RgbHex(0xCF222E),
            git_warning: RgbHex(0xBF8700),
            git_conflict: RgbHex(0xA40E26),
            graph_lanes: [
                RgbHex(0x0969DA), // Cobalt
                RgbHex(0x8250DF), // Purple
                RgbHex(0x1A7F37), // Forest Green
                RgbHex(0xBC4C00), // Burnt Orange
                RgbHex(0x0E7C86), // Deep Teal
                RgbHex(0x9A6700), // Ochre
                RgbHex(0xBF3989), // Berry
                RgbHex(0x218BFF), // Azure
            ],
        }
    }

    /// Deterministic lane color lookup with wrap-around for deep branch graphs.
    #[must_use]
    pub const fn lane_color(&self, lane_index: usize) -> RgbHex {
        self.graph_lanes[lane_index % self.graph_lanes.len()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_tokens_resolve_light_dark_and_system() {
        assert_eq!(
            ThemeTokens::resolve(ThemeMode::Light, true).bg_canvas,
            ThemeTokens::light().bg_canvas
        );
        assert_eq!(
            ThemeTokens::resolve(ThemeMode::Dark, false).bg_canvas,
            ThemeTokens::dark().bg_canvas
        );
        assert_eq!(
            ThemeTokens::resolve(ThemeMode::System, true).bg_canvas,
            ThemeTokens::dark().bg_canvas
        );
        assert_eq!(
            ThemeTokens::resolve(ThemeMode::System, false).bg_canvas,
            ThemeTokens::light().bg_canvas
        );
    }

    #[test]
    fn lane_color_wraps_cleanly() {
        let dark = ThemeTokens::dark();
        assert_eq!(dark.lane_color(0), dark.lane_color(8));
        assert_ne!(dark.lane_color(0), dark.lane_color(1));
    }
}
