use super::Key;

/// Outcome of applying a normalized keystroke to a [`LinePrompt`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PromptEdit {
    /// Key was not handled by line editing or produced no state change.
    Ignored,
    /// Cursor moved within the text without changing text contents.
    CursorMoved,
    /// Text contents changed (insert, backspace, delete, or clear).
    TextChanged,
}

/// UTF-8-safe single-line prompt buffer with an invariant-checked byte cursor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct LinePrompt {
    text: String,
    cursor: usize,
}

impl LinePrompt {
    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
    }

    /// Character index of the cursor within `self.as_str().chars()`.
    pub fn cursor_char_index(&self) -> usize {
        self.text[..self.cursor].chars().count()
    }

    /// Apply a line-editing keystroke (character insertion, backspace, delete,
    /// clear, left/right, home/end) while preserving UTF-8 char-boundary invariants.
    pub fn handle_key(&mut self, key: Key) -> PromptEdit {
        match key {
            Key::Char(ch) => {
                if ch.is_control() {
                    return PromptEdit::Ignored;
                }
                self.text.insert(self.cursor, ch);
                self.cursor += ch.len_utf8();
                PromptEdit::TextChanged
            }
            Key::Backspace => {
                if self.cursor == 0 {
                    return PromptEdit::Ignored;
                }
                let prev = prev_char_boundary(&self.text, self.cursor);
                self.text.remove(prev);
                self.cursor = prev;
                PromptEdit::TextChanged
            }
            Key::Delete => {
                if self.cursor >= self.text.len() {
                    return PromptEdit::Ignored;
                }
                self.text.remove(self.cursor);
                PromptEdit::TextChanged
            }
            Key::Ctrl('u' | 'U') => {
                if self.text.is_empty() {
                    return PromptEdit::Ignored;
                }
                self.clear();
                PromptEdit::TextChanged
            }
            Key::Left => {
                if self.cursor == 0 {
                    return PromptEdit::Ignored;
                }
                self.cursor = prev_char_boundary(&self.text, self.cursor);
                PromptEdit::CursorMoved
            }
            Key::Right => {
                if self.cursor >= self.text.len() {
                    return PromptEdit::Ignored;
                }
                self.cursor = next_char_boundary(&self.text, self.cursor);
                PromptEdit::CursorMoved
            }
            Key::Home => {
                if self.cursor == 0 {
                    return PromptEdit::Ignored;
                }
                self.cursor = 0;
                PromptEdit::CursorMoved
            }
            Key::End => {
                let len = self.text.len();
                if self.cursor == len {
                    return PromptEdit::Ignored;
                }
                self.cursor = len;
                PromptEdit::CursorMoved
            }
            _ => PromptEdit::Ignored,
        }
    }
}

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 {
        i -= 1;
        if s.is_char_boundary(i) {
            return i;
        }
    }
    0
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i < s.len() {
        i += 1;
        if s.is_char_boundary(i) {
            return i;
        }
    }
    s.len()
}
