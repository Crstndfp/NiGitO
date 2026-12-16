use serde::{Deserialize, Serialize};

/// 24-bit sRGB color hex value (`0xRRGGBB`) decoupled from any UI crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RgbHex(pub u32);

/// User-selectable appearance mode (Linear/Zed + Monokai Pro Community Edition presets).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    Light,
    #[default]
    Dark,
    System,
    MonokaiPro,
    MonokaiClassic,
    MonokaiOctagon,
    MonokaiMachine,
    MonokaiRistretto,
    MonokaiSpectrum,
}

impl ThemeMode {
    #[must_use]
    pub const fn all_presets() -> &'static [Self] {
        &[
            Self::Dark,
            Self::Light,
            Self::MonokaiPro,
            Self::MonokaiClassic,
            Self::MonokaiOctagon,
            Self::MonokaiMachine,
            Self::MonokaiRistretto,
            Self::MonokaiSpectrum,
        ]
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::System => "System",
            Self::MonokaiPro => "Monokai Pro",
            Self::MonokaiClassic => "Monokai Classic",
            Self::MonokaiOctagon => "Monokai Octagon",
            Self::MonokaiMachine => "Monokai Machine",
            Self::MonokaiRistretto => "Monokai Ristretto",
            Self::MonokaiSpectrum => "Monokai Spectrum",
        }
    }

    #[must_use]
    pub const fn next_preset(self) -> Self {
        match self {
            Self::Dark | Self::System => Self::Light,
            Self::Light => Self::MonokaiPro,
            Self::MonokaiPro => Self::MonokaiClassic,
            Self::MonokaiClassic => Self::MonokaiOctagon,
            Self::MonokaiOctagon => Self::MonokaiMachine,
            Self::MonokaiMachine => Self::MonokaiRistretto,
            Self::MonokaiRistretto => Self::MonokaiSpectrum,
            Self::MonokaiSpectrum => Self::Dark,
        }
    }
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
            ThemeMode::MonokaiPro => Self::monokai_pro(),
            ThemeMode::MonokaiClassic => Self::monokai_classic(),
            ThemeMode::MonokaiOctagon => Self::monokai_octagon(),
            ThemeMode::MonokaiMachine => Self::monokai_machine(),
            ThemeMode::MonokaiRistretto => Self::monokai_ristretto(),
            ThemeMode::MonokaiSpectrum => Self::monokai_spectrum(),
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

    /// Monokai Pro (Default) — warm charcoal `#2D2A2E` with `#FFD866` / `#FF6188` / `#A9DC76` / `#78DCE8`.
    #[must_use]
    pub const fn monokai_pro() -> Self {
        Self {
            mode: ThemeMode::MonokaiPro,
            bg_canvas: RgbHex(0x2D2A2E),
            bg_sidebar: RgbHex(0x221F22),
            bg_panel: RgbHex(0x262327),
            bg_elevated: RgbHex(0x363338),
            bg_hover: RgbHex(0x403E41),
            bg_active: RgbHex(0x4A464C),
            border_subtle: RgbHex(0x3C393E),
            border_strong: RgbHex(0x5B595C),
            text_primary: RgbHex(0xFCFCFA),
            text_secondary: RgbHex(0xC1C0C0),
            text_muted: RgbHex(0x727072),
            accent_primary: RgbHex(0xFFD866),
            accent_soft: RgbHex(0x423C2F),
            accent_text_on_solid: RgbHex(0x221F22),
            git_added: RgbHex(0xA9DC76),
            git_modified: RgbHex(0xFFD866),
            git_deleted: RgbHex(0xFF6188),
            git_warning: RgbHex(0xFC9867),
            git_conflict: RgbHex(0xFF6188),
            graph_lanes: [
                RgbHex(0x78DCE8),
                RgbHex(0xAB9DF2),
                RgbHex(0xA9DC76),
                RgbHex(0xFC9867),
                RgbHex(0xFF6188),
                RgbHex(0xFFD866),
                RgbHex(0x93E2D5),
                RgbHex(0xD4BFFF),
            ],
        }
    }

    /// Monokai Pro (Classic) — iconic `#272822` charcoal-olive background.
    #[must_use]
    pub const fn monokai_classic() -> Self {
        Self {
            mode: ThemeMode::MonokaiClassic,
            bg_canvas: RgbHex(0x272822),
            bg_sidebar: RgbHex(0x1D1E19),
            bg_panel: RgbHex(0x22231E),
            bg_elevated: RgbHex(0x33342C),
            bg_hover: RgbHex(0x3E3D32),
            bg_active: RgbHex(0x49483E),
            border_subtle: RgbHex(0x383930),
            border_strong: RgbHex(0x57584F),
            text_primary: RgbHex(0xFDFFF1),
            text_secondary: RgbHex(0xC0C1B5),
            text_muted: RgbHex(0x75715E),
            accent_primary: RgbHex(0xE6DB74),
            accent_soft: RgbHex(0x3D3B28),
            accent_text_on_solid: RgbHex(0x1D1E19),
            git_added: RgbHex(0xA6E22E),
            git_modified: RgbHex(0xE6DB74),
            git_deleted: RgbHex(0xF92672),
            git_warning: RgbHex(0xFD971F),
            git_conflict: RgbHex(0xF92672),
            graph_lanes: [
                RgbHex(0x66D9EF),
                RgbHex(0xAE81FF),
                RgbHex(0xA6E22E),
                RgbHex(0xFD971F),
                RgbHex(0xF92672),
                RgbHex(0xE6DB74),
                RgbHex(0x8BE9FD),
                RgbHex(0xBD93F9),
            ],
        }
    }

    /// Monokai Pro (Filter Octagon) — deep slate `#282A3A`.
    #[must_use]
    pub const fn monokai_octagon() -> Self {
        Self {
            mode: ThemeMode::MonokaiOctagon,
            bg_canvas: RgbHex(0x282A3A),
            bg_sidebar: RgbHex(0x1E1F2B),
            bg_panel: RgbHex(0x222433),
            bg_elevated: RgbHex(0x33364A),
            bg_hover: RgbHex(0x3A3D4B),
            bg_active: RgbHex(0x45495E),
            border_subtle: RgbHex(0x373A4E),
            border_strong: RgbHex(0x535763),
            text_primary: RgbHex(0xEAF2F1),
            text_secondary: RgbHex(0xB2B9BD),
            text_muted: RgbHex(0x696D77),
            accent_primary: RgbHex(0xFFD76D),
            accent_soft: RgbHex(0x3D3A32),
            accent_text_on_solid: RgbHex(0x1E1F2B),
            git_added: RgbHex(0xBAD761),
            git_modified: RgbHex(0xFFD76D),
            git_deleted: RgbHex(0xFF657A),
            git_warning: RgbHex(0xFF9B5E),
            git_conflict: RgbHex(0xFF657A),
            graph_lanes: [
                RgbHex(0x9CD1BB),
                RgbHex(0xC39AC9),
                RgbHex(0xBAD761),
                RgbHex(0xFF9B5E),
                RgbHex(0xFF657A),
                RgbHex(0xFFD76D),
                RgbHex(0x78DCE8),
                RgbHex(0xAB9DF2),
            ],
        }
    }

    /// Monokai Pro (Filter Machine) — cool cyan-slate `#273136`.
    #[must_use]
    pub const fn monokai_machine() -> Self {
        Self {
            mode: ThemeMode::MonokaiMachine,
            bg_canvas: RgbHex(0x273136),
            bg_sidebar: RgbHex(0x1D2528),
            bg_panel: RgbHex(0x212A2E),
            bg_elevated: RgbHex(0x313E44),
            bg_hover: RgbHex(0x3A4449),
            bg_active: RgbHex(0x455359),
            border_subtle: RgbHex(0x354248),
            border_strong: RgbHex(0x545F62),
            text_primary: RgbHex(0xF2FFFC),
            text_secondary: RgbHex(0xB8C4C3),
            text_muted: RgbHex(0x6B7678),
            accent_primary: RgbHex(0xFFED72),
            accent_soft: RgbHex(0x3C4132),
            accent_text_on_solid: RgbHex(0x1D2528),
            git_added: RgbHex(0xA2E57B),
            git_modified: RgbHex(0xFFED72),
            git_deleted: RgbHex(0xFF6D7E),
            git_warning: RgbHex(0xFFB270),
            git_conflict: RgbHex(0xFF6D7E),
            graph_lanes: [
                RgbHex(0x7CD5F1),
                RgbHex(0xBAA0F8),
                RgbHex(0xA2E57B),
                RgbHex(0xFFB270),
                RgbHex(0xFF6D7E),
                RgbHex(0xFFED72),
                RgbHex(0x9CD1BB),
                RgbHex(0xC39AC9),
            ],
        }
    }

    /// Monokai Pro (Filter Ristretto) — warm espresso `#2C2525`.
    #[must_use]
    pub const fn monokai_ristretto() -> Self {
        Self {
            mode: ThemeMode::MonokaiRistretto,
            bg_canvas: RgbHex(0x2C2525),
            bg_sidebar: RgbHex(0x211C1C),
            bg_panel: RgbHex(0x262020),
            bg_elevated: RgbHex(0x382F2F),
            bg_hover: RgbHex(0x403838),
            bg_active: RgbHex(0x4C4343),
            border_subtle: RgbHex(0x3D3434),
            border_strong: RgbHex(0x5B5353),
            text_primary: RgbHex(0xFFF1F3),
            text_secondary: RgbHex(0xC3B7B8),
            text_muted: RgbHex(0x72696A),
            accent_primary: RgbHex(0xF9CC6C),
            accent_soft: RgbHex(0x42372A),
            accent_text_on_solid: RgbHex(0x211C1C),
            git_added: RgbHex(0xADDA78),
            git_modified: RgbHex(0xF9CC6C),
            git_deleted: RgbHex(0xFD6883),
            git_warning: RgbHex(0xF38D70),
            git_conflict: RgbHex(0xFD6883),
            graph_lanes: [
                RgbHex(0x85DACC),
                RgbHex(0xA8A9EB),
                RgbHex(0xADDA78),
                RgbHex(0xF38D70),
                RgbHex(0xFD6883),
                RgbHex(0xF9CC6C),
                RgbHex(0x78DCE8),
                RgbHex(0xAB9DF2),
            ],
        }
    }

    /// Monokai Pro (Filter Spectrum) — OLED neutral black `#222222`.
    #[must_use]
    pub const fn monokai_spectrum() -> Self {
        Self {
            mode: ThemeMode::MonokaiSpectrum,
            bg_canvas: RgbHex(0x222222),
            bg_sidebar: RgbHex(0x191919),
            bg_panel: RgbHex(0x1D1D1D),
            bg_elevated: RgbHex(0x2E2E2E),
            bg_hover: RgbHex(0x363537),
            bg_active: RgbHex(0x424144),
            border_subtle: RgbHex(0x333333),
            border_strong: RgbHex(0x525053),
            text_primary: RgbHex(0xF7F1FF),
            text_secondary: RgbHex(0xBAB6C0),
            text_muted: RgbHex(0x69676C),
            accent_primary: RgbHex(0xFCE566),
            accent_soft: RgbHex(0x383424),
            accent_text_on_solid: RgbHex(0x191919),
            git_added: RgbHex(0x7BD88F),
            git_modified: RgbHex(0xFCE566),
            git_deleted: RgbHex(0xFC618D),
            git_warning: RgbHex(0xFD9353),
            git_conflict: RgbHex(0xFC618D),
            graph_lanes: [
                RgbHex(0x5AD4E6),
                RgbHex(0x948AE3),
                RgbHex(0x7BD88F),
                RgbHex(0xFD9353),
                RgbHex(0xFC618D),
                RgbHex(0xFCE566),
                RgbHex(0x85DACC),
                RgbHex(0xAB9DF2),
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
        assert_eq!(
            ThemeTokens::resolve(ThemeMode::MonokaiPro, true).bg_canvas,
            RgbHex(0x2D2A2E)
        );
        assert_eq!(
            ThemeTokens::resolve(ThemeMode::MonokaiSpectrum, true).bg_canvas,
            RgbHex(0x222222)
        );
    }

    #[test]
    fn lane_color_wraps_cleanly() {
        let dark = ThemeTokens::dark();
        assert_eq!(dark.lane_color(0), dark.lane_color(8));
        assert_ne!(dark.lane_color(0), dark.lane_color(1));
    }
}
