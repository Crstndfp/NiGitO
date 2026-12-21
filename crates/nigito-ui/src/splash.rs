use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Context, Image, ImageFormat, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Styled, div, img, px,
};

use crate::shell::NiGiToShell;
use crate::theme::GpuiTheme;

const SPLASH_DARK_WEBP: &[u8] = include_bytes!("../assets/splash_dark.webp");
const SPLASH_LIGHT_WEBP: &[u8] = include_bytes!("../assets/splash_light.webp");

/// Total playback duration before the startup splash auto-dismisses (matches 92 WebP frames).
pub const SPLASH_DURATION: Duration = Duration::from_millis(4_400);

/// Holds the decoded animated transparent WebP image for the startup splash screen.
pub struct StartupSplash {
    image: Arc<Image>,
}

impl StartupSplash {
    #[must_use]
    pub fn new(is_light_theme: bool) -> Self {
        let bytes = if is_light_theme {
            SPLASH_LIGHT_WEBP
        } else {
            SPLASH_DARK_WEBP
        };
        Self {
            image: Arc::new(Image::from_bytes(ImageFormat::Webp, bytes.to_vec())),
        }
    }

    #[must_use]
    pub fn image(&self) -> Arc<Image> {
        Arc::clone(&self.image)
    }
}

/// Renders the transparent animated NiGiTo logo reveal over the active theme's canvas.
pub fn render_startup_splash(
    splash: &StartupSplash,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    div()
        .id("nigito-startup-splash")
        .occlude()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_4()
        .bg(theme.bg_canvas)
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, _win, cx| {
                this.dismiss_startup_splash(cx);
            }),
        )
        .child(
            img(splash.image())
                .w(px(560.0))
                .h(px(315.0)),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child("Click or press Esc to skip"),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_splash_webps_have_valid_animated_webp_headers() {
        for bytes in [SPLASH_DARK_WEBP, SPLASH_LIGHT_WEBP] {
            assert!(bytes.len() > 64, "splash WebP should not be empty");
            assert_eq!(&bytes[0..4], b"RIFF");
            assert_eq!(&bytes[8..12], b"WEBP");
            assert!(
                bytes.windows(4).any(|w| w == b"ANIM"),
                "splash WebP should contain ANIM chunk for animation"
            );
        }
    }
}
