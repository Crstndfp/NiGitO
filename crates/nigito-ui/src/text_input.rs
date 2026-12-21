use std::collections::HashMap;

use gpui::{AnyElement, IntoElement, KeyDownEvent, ParentElement, Styled, div, px};

use crate::theme::GpuiTheme;

/// Outcome returned when processing a keystroke on an editable text field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextKeyOutcome {
    /// Text content or cursor/selection changed; caller should `cx.notify()`.
    Changed,
    /// Caller should copy `text` to the system clipboard.
    CopyRequested,
    /// Key was not consumed by text editing (e.g., `Enter`, `Escape`, `Tab`).
    Unhandled,
}

#[derive(Debug, Clone, Copy, Default)]
struct FieldCursor {
    byte_offset: usize,
    select_all: bool,
}

/// Manages UTF-8-safe cursor byte offsets and `Ctrl+A` selection state for every text input in NiGiTo.
#[derive(Debug, Default)]
pub struct TextInputCursors {
    cursors: HashMap<&'static str, FieldCursor>,
}

impl TextInputCursors {
    /// Returns `(clamped_byte_offset, select_all)` for `field_key` against `text`.
    /// Defaults to end-of-string when the field has never been edited yet.
    #[must_use]
    pub fn state(&self, field_key: &'static str, text: &str) -> (usize, bool) {
        match self.cursors.get(field_key) {
            Some(entry) => (clamp_to_char_boundary(text, entry.byte_offset), entry.select_all),
            None => (text.len(), false),
        }
    }

    pub fn move_to_end(&mut self, field_key: &'static str, text: &str) {
        self.cursors.insert(
            field_key,
            FieldCursor {
                byte_offset: text.len(),
                select_all: false,
            },
        );
    }

    pub fn clear_field(&mut self, field_key: &'static str) {
        self.cursors.insert(
            field_key,
            FieldCursor {
                byte_offset: 0,
                select_all: false,
            },
        );
    }

    pub fn reset_prefix(&mut self, keys: &[&'static str]) {
        for &k in keys {
            self.cursors.remove(k);
        }
    }

    /// Inserts `inserted` at the current cursor position (replacing all text if `Ctrl+A` is active).
    pub fn insert_str(&mut self, field_key: &'static str, text: &mut String, inserted: &str) {
        let (mut pos, select_all) = self.state(field_key, text);
        if select_all {
            text.clear();
            pos = 0;
        }
        text.insert_str(pos, inserted);
        self.cursors.insert(
            field_key,
            FieldCursor {
                byte_offset: pos + inserted.len(),
                select_all: false,
            },
        );
    }

    /// Processes keyboard navigation & editing (`Left`, `Right`, `Ctrl+Left/Right`, `Home`, `End`,
    /// `Backspace`, `Ctrl+Backspace`, `Delete`, `Ctrl+A`, `Ctrl+C`, `Ctrl+V`, and typed characters).
    pub fn handle_key(
        &mut self,
        field_key: &'static str,
        text: &mut String,
        event: &KeyDownEvent,
        clipboard_text: Option<&str>,
        allow_newline: bool,
    ) -> TextKeyOutcome {
        let key = event.keystroke.key.as_str();
        let ctrl = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        let alt = event.keystroke.modifiers.alt;

        if ctrl {
            match key {
                "a" | "A" => {
                    self.cursors.insert(
                        field_key,
                        FieldCursor {
                            byte_offset: text.len(),
                            select_all: !text.is_empty(),
                        },
                    );
                    return TextKeyOutcome::Changed;
                }
                "c" | "C" => {
                    return TextKeyOutcome::CopyRequested;
                }
                "v" | "V" => {
                    if let Some(clip) = clipboard_text
                        && !clip.is_empty()
                    {
                        self.insert_str(field_key, text, clip);
                        return TextKeyOutcome::Changed;
                    }
                    return TextKeyOutcome::Unhandled;
                }
                "left" => {
                    let (pos, _) = self.state(field_key, text);
                    let next = prev_word_boundary(text, pos);
                    self.cursors.insert(
                        field_key,
                        FieldCursor {
                            byte_offset: next,
                            select_all: false,
                        },
                    );
                    return TextKeyOutcome::Changed;
                }
                "right" => {
                    let (pos, _) = self.state(field_key, text);
                    let next = next_word_boundary(text, pos);
                    self.cursors.insert(
                        field_key,
                        FieldCursor {
                            byte_offset: next,
                            select_all: false,
                        },
                    );
                    return TextKeyOutcome::Changed;
                }
                "backspace" => {
                    let (pos, select_all) = self.state(field_key, text);
                    if select_all {
                        text.clear();
                        self.clear_field(field_key);
                        return TextKeyOutcome::Changed;
                    }
                    let start = prev_word_boundary(text, pos);
                    if start < pos {
                        text.drain(start..pos);
                        self.cursors.insert(
                            field_key,
                            FieldCursor {
                                byte_offset: start,
                                select_all: false,
                            },
                        );
                        return TextKeyOutcome::Changed;
                    }
                    return TextKeyOutcome::Changed;
                }
                _ => return TextKeyOutcome::Unhandled,
            }
        }

        if alt {
            return TextKeyOutcome::Unhandled;
        }

        match key {
            "left" => {
                let (pos, select_all) = self.state(field_key, text);
                let next = if select_all {
                    0
                } else {
                    prev_char_boundary(text, pos)
                };
                self.cursors.insert(
                    field_key,
                    FieldCursor {
                        byte_offset: next,
                        select_all: false,
                    },
                );
                TextKeyOutcome::Changed
            }
            "right" => {
                let (pos, select_all) = self.state(field_key, text);
                let next = if select_all {
                    text.len()
                } else {
                    next_char_boundary(text, pos)
                };
                self.cursors.insert(
                    field_key,
                    FieldCursor {
                        byte_offset: next,
                        select_all: false,
                    },
                );
                TextKeyOutcome::Changed
            }
            "home" => {
                self.cursors.insert(
                    field_key,
                    FieldCursor {
                        byte_offset: 0,
                        select_all: false,
                    },
                );
                TextKeyOutcome::Changed
            }
            "end" => {
                self.cursors.insert(
                    field_key,
                    FieldCursor {
                        byte_offset: text.len(),
                        select_all: false,
                    },
                );
                TextKeyOutcome::Changed
            }
            "backspace" => {
                let (pos, select_all) = self.state(field_key, text);
                if select_all {
                    text.clear();
                    self.clear_field(field_key);
                    return TextKeyOutcome::Changed;
                }
                if pos > 0 {
                    let prev = prev_char_boundary(text, pos);
                    text.drain(prev..pos);
                    self.cursors.insert(
                        field_key,
                        FieldCursor {
                            byte_offset: prev,
                            select_all: false,
                        },
                    );
                }
                TextKeyOutcome::Changed
            }
            "delete" => {
                let (pos, select_all) = self.state(field_key, text);
                if select_all {
                    text.clear();
                    self.clear_field(field_key);
                    return TextKeyOutcome::Changed;
                }
                if pos < text.len() {
                    let next = next_char_boundary(text, pos);
                    text.drain(pos..next);
                    self.cursors.insert(
                        field_key,
                        FieldCursor {
                            byte_offset: pos,
                            select_all: false,
                        },
                    );
                }
                TextKeyOutcome::Changed
            }
            "enter" if allow_newline => {
                self.insert_str(field_key, text, "\n");
                TextKeyOutcome::Changed
            }
            _ => {
                if let Some(ref typed) = event.keystroke.key_char
                    && !typed.is_empty()
                    && !typed.chars().all(char::is_control)
                {
                    self.insert_str(field_key, text, typed);
                    TextKeyOutcome::Changed
                } else {
                    TextKeyOutcome::Unhandled
                }
            }
        }
    }
}

fn clamp_to_char_boundary(text: &str, byte_offset: usize) -> usize {
    let mut pos = byte_offset.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

fn prev_char_boundary(text: &str, pos: usize) -> usize {
    let clamped = clamp_to_char_boundary(text, pos);
    text[..clamped]
        .char_indices()
        .next_back()
        .map(|(idx, _)| idx)
        .unwrap_or(0)
}

fn next_char_boundary(text: &str, pos: usize) -> usize {
    let clamped = clamp_to_char_boundary(text, pos);
    if clamped >= text.len() {
        return text.len();
    }
    text[clamped..]
        .chars()
        .next()
        .map(|c| clamped + c.len_utf8())
        .unwrap_or(text.len())
}

fn prev_word_boundary(text: &str, pos: usize) -> usize {
    let clamped = clamp_to_char_boundary(text, pos);
    let mut iter = text[..clamped].char_indices().rev().peekable();
    // Skip trailing whitespace/punctuation before the word
    while let Some(&(_, ch)) = iter.peek() {
        if ch.is_alphanumeric() || ch == '_' {
            break;
        }
        iter.next();
    }
    // Consume word characters
    let mut start = 0;
    while let Some((idx, ch)) = iter.next() {
        if !(ch.is_alphanumeric() || ch == '_') {
            start = idx + ch.len_utf8();
            break;
        }
    }
    start
}

fn next_word_boundary(text: &str, pos: usize) -> usize {
    let clamped = clamp_to_char_boundary(text, pos);
    let slice = &text[clamped..];
    let mut iter = slice.char_indices().peekable();
    while let Some(&(_, ch)) = iter.peek() {
        if ch.is_alphanumeric() || ch == '_' {
            break;
        }
        iter.next();
    }
    while let Some(&(rel_idx, ch)) = iter.peek() {
        if !(ch.is_alphanumeric() || ch == '_') {
            return clamped + rel_idx;
        }
        iter.next();
    }
    text.len()
}

fn caret_bar(theme: GpuiTheme) -> impl IntoElement {
    div()
        .w(px(1.5))
        .h(px(14.0))
        .flex_shrink_0()
        .bg(theme.accent_primary)
}

fn render_single_line_parts(
    before: String,
    after: String,
    is_focused: bool,
    select_all: bool,
    theme: GpuiTheme,
) -> AnyElement {
    if is_focused && select_all {
        let full = format!("{before}{after}");
        return div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .min_w_0()
                    .flex_shrink(1.0)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(
                        div()
                            .flex_shrink_0()
                            .bg(theme.accent_soft)
                            .text_color(theme.text_primary)
                            .child(full),
                    ),
            )
            .child(caret_bar(theme))
            .into_any_element();
    }

    div()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_color(theme.text_primary)
        .when(!before.is_empty(), |el| {
            el.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .min_w_0()
                    .flex_shrink(1.0)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(div().flex_shrink_0().child(before)),
            )
        })
        .children(is_focused.then(|| caret_bar(theme)))
        .when(!after.is_empty(), |el| {
            el.child(
                div()
                    .min_w_0()
                    .flex_shrink(1.0)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(after),
            )
        })
        .into_any_element()
}

/// Renders a single-line display string (plain or already masked with `•`) with a visible caret
/// positioned at `cursor_char_index` (in Unicode scalar values). Automatically slides overflowing
/// text to the left so the caret and newly typed characters stay visible.
pub fn render_single_line_by_char_index(
    display_text: &str,
    placeholder: &str,
    cursor_char_index: usize,
    is_focused: bool,
    select_all: bool,
    theme: GpuiTheme,
) -> AnyElement {
    if display_text.is_empty() {
        return div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .children(is_focused.then(|| caret_bar(theme)))
            .child(div().text_color(theme.text_muted).child(placeholder.to_string()))
            .into_any_element();
    }

    let split_byte = display_text
        .char_indices()
        .nth(cursor_char_index)
        .map(|(b, _)| b)
        .unwrap_or(display_text.len());
    let before = display_text[..split_byte].to_string();
    let after = display_text[split_byte..].to_string();
    render_single_line_parts(before, after, is_focused, select_all, theme)
}

/// Renders a single-line text input's contents with a visible caret (`|`) when focused.
/// Supports masked secrets (PAT / SSH passphrase) by mapping the cursor byte offset to character count,
/// and automatically slides overflowing text to the left so the caret stays visible.
pub fn render_single_line_text(
    raw_text: &str,
    masked: bool,
    placeholder: &str,
    cursor_byte: usize,
    is_focused: bool,
    select_all: bool,
    theme: GpuiTheme,
) -> AnyElement {
    if raw_text.is_empty() {
        return div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .children(is_focused.then(|| caret_bar(theme)))
            .child(div().text_color(theme.text_muted).child(placeholder.to_string()))
            .into_any_element();
    }

    let clamped = clamp_to_char_boundary(raw_text, cursor_byte);
    let (before, after) = if masked {
        let before_chars = raw_text[..clamped].chars().count();
        let total_chars = raw_text.chars().count();
        (
            "•".repeat(before_chars),
            "•".repeat(total_chars.saturating_sub(before_chars)),
        )
    } else {
        (raw_text[..clamped].to_string(), raw_text[clamped..].to_string())
    };
    render_single_line_parts(before, after, is_focused, select_all, theme)
}

/// Renders a multi-line text area (e.g. Commit Description) with a visible caret on the exact active line.
pub fn render_multiline_text(
    raw_text: &str,
    placeholder: &str,
    cursor_byte: usize,
    is_focused: bool,
    select_all: bool,
    theme: GpuiTheme,
) -> AnyElement {
    if raw_text.is_empty() {
        return div()
            .flex()
            .flex_row()
            .items_center()
            .children(is_focused.then(|| caret_bar(theme)))
            .child(div().text_color(theme.text_muted).child(placeholder.to_string()))
            .into_any_element();
    }

    if is_focused && select_all {
        return div()
            .bg(theme.accent_soft)
            .text_color(theme.text_primary)
            .child(raw_text.to_string())
            .into_any_element();
    }

    let clamped = clamp_to_char_boundary(raw_text, cursor_byte);
    let mut lines_col = div().flex().flex_col().gap_0p5().w_full();
    let mut offset = 0usize;

    for segment in raw_text.split('\n') {
        let seg_start = offset;
        let seg_end = offset + segment.len();
        let caret_here = is_focused && clamped >= seg_start && clamped <= seg_end;

        if caret_here {
            let rel = clamped - seg_start;
            let before = segment[..rel].to_string();
            let after = segment[rel..].to_string();
            lines_col = lines_col.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .min_h(px(16.0))
                    .text_color(theme.text_primary)
                    .when(!before.is_empty(), |el| el.child(before))
                    .child(caret_bar(theme))
                    .when(!after.is_empty(), |el| el.child(after)),
            );
        } else {
            lines_col = lines_col.child(
                div()
                    .min_h(px(16.0))
                    .text_color(theme.text_secondary)
                    .child(if segment.is_empty() {
                        " ".to_string()
                    } else {
                        segment.to_string()
                    }),
            );
        }

        offset = seg_end + 1; // +1 for '\n'
    }

    lines_col.into_any_element()
}

use gpui::prelude::FluentBuilder;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_and_edits_utf8_text_at_cursor_safely() {
        let mut cursors = TextInputCursors::default();
        let mut text = "hola mundo".to_string();
        let key = "test_field";

        // Default cursor is at end (10)
        assert_eq!(cursors.state(key, &text), (10, false));

        // Move left by word -> start of "mundo" (5)
        let prev = prev_word_boundary(&text, 10);
        assert_eq!(prev, 5);
        cursors.cursors.insert(
            key,
            FieldCursor {
                byte_offset: prev,
                select_all: false,
            },
        );

        // Insert UTF-8 Spanish word at cursor
        cursors.insert_str(key, &mut text, "ñandú ");
        assert_eq!(text, "hola ñandú mundo");

        // Move left 1 char over ' ' then 'ú' (multi-byte UTF-8)
        let (pos, _) = cursors.state(key, &text);
        let p1 = prev_char_boundary(&text, pos);
        let p2 = prev_char_boundary(&text, p1);
        assert!(text.is_char_boundary(p2));
        assert_eq!(&text[p2..p1], "ú");

        // Next word boundary from start of "ñandú"
        let next_w = next_word_boundary(&text, 5);
        assert_eq!(&text[5..next_w], "ñandú");
    }
}
