// 24-bit TrueColor Dark Slate Dashboard Palette
pub(super) const RESET: &str = "\x1b[0m";
pub(super) const BOLD: &str = "\x1b[1m";

pub(super) const BG_CANVAS: &str = "\x1b[48;2;15;17;26m"; // #0F111A
pub(super) const BG_SURFACE: &str = "\x1b[48;2;22;25;37m"; // #161925
pub(super) const BG_ELEVATED: &str = "\x1b[48;2;31;36;55m"; // #1F2437
pub(super) const BG_LEFT_TINT: &str = "\x1b[48;2;52;27;38m"; // #341B26
pub(super) const BG_RIGHT_TINT: &str = "\x1b[48;2;25;48;38m"; // #193026
pub(super) const BG_CURSOR_EQ: &str = "\x1b[48;2;125;207;255;38;2;15;17;26;1m";
pub(super) const BG_CURSOR_DIFF: &str = "\x1b[48;2;247;198;99;38;2;15;17;26;1m";
pub(super) const BG_STATUS_BAR: &str = "\x1b[48;2;11;13;20m"; // #0B0D14
pub(super) const BG_BRAND_PILL: &str = "\x1b[48;2;59;91;219;38;2;255;255;255;1m";

pub(super) const FG_PRIMARY: &str = "\x1b[38;2;228;232;245m"; // #E4E8F5
pub(super) const FG_MUTED: &str = "\x1b[38;2;126;136;168m"; // #7E88A8
pub(super) const FG_DIM: &str = "\x1b[38;2;75;84;114m"; // #4B5472
pub(super) const FG_BORDER: &str = "\x1b[38;2;52;60;89m"; // #343C59
pub(super) const FG_BORDER_ACCENT: &str = "\x1b[38;2;95;168;255m"; // #5FA8FF
pub(super) const FG_BORDER_ROSE: &str = "\x1b[38;2;155;78;98m";
pub(super) const FG_BORDER_EMERALD: &str = "\x1b[38;2;72;148;124m";
pub(super) const FG_LEFT: &str = "\x1b[38;2;247;118;142m"; // #F7768E
pub(super) const FG_RIGHT: &str = "\x1b[38;2;115;218;202m"; // #73DACA
pub(super) const FG_GREEN: &str = "\x1b[38;2;158;206;106m"; // #9ECE6A
pub(super) const FG_MOD: &str = "\x1b[38;2;224;175;104m"; // #E0AF68
pub(super) const FG_SKY: &str = "\x1b[38;2;125;207;255m"; // #7DCFFF
pub(super) const FG_VIOLET: &str = "\x1b[38;2;187;154;247m"; // #BB9AF7

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnsiToken<'a> {
    Csi(&'a str),
    Char(char),
}

struct AnsiTokens<'a> {
    rest: &'a str,
}

impl<'a> AnsiTokens<'a> {
    fn new(s: &'a str) -> Self {
        Self { rest: s }
    }
}

impl<'a> Iterator for AnsiTokens<'a> {
    type Item = AnsiToken<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut chars = self.rest.char_indices();
        let (_, ch) = chars.next()?;
        if ch == '\x1b' && self.rest.as_bytes().get(1) == Some(&b'[') {
            chars.next(); // consume '['
            let mut end = self.rest.len();
            for (idx, esc) in chars {
                if ('@'..='~').contains(&esc) {
                    end = idx + esc.len_utf8();
                    break;
                }
            }
            let seq = &self.rest[..end];
            self.rest = &self.rest[end..];
            Some(AnsiToken::Csi(seq))
        } else {
            let len = ch.len_utf8();
            self.rest = &self.rest[len..];
            Some(AnsiToken::Char(ch))
        }
    }
}

/// Count visible 1-column characters while ignoring ANSI CSI escape sequences.
pub(super) fn visible_len(s: &str) -> usize {
    AnsiTokens::new(s)
        .filter(|tok| matches!(tok, AnsiToken::Char(_)))
        .count()
}

/// Fit an ANSI-styled string to an exact visible width under `bg`,
/// restoring `bg` and `FG_PRIMARY` after any internal `\x1b[0m` reset.
pub(super) fn fit_line_bg(s: &str, width: usize, bg: &str) -> String {
    if width == 0 {
        return String::new();
    }
    let mut out = String::with_capacity(s.len() + 48);
    if !bg.is_empty() {
        out.push_str(bg);
        out.push_str(FG_PRIMARY);
    }
    let mut vis = 0usize;

    for token in AnsiTokens::new(s) {
        match token {
            AnsiToken::Csi(seq) => {
                out.push_str(seq);
                if seq == RESET && !bg.is_empty() {
                    out.push_str(bg);
                    out.push_str(FG_PRIMARY);
                }
            }
            AnsiToken::Char(c) => {
                if vis >= width {
                    break;
                }
                out.push(c);
                vis += 1;
            }
        }
    }

    if vis < width {
        out.extend(std::iter::repeat_n(' ', width - vis));
    }
    out.push_str(RESET);
    out
}

pub(super) fn pad_center_bg(s: &str, width: usize, bg: &str) -> String {
    let v = visible_len(s);
    if v >= width {
        return fit_line_bg(s, width, bg);
    }
    let left_pad = (width - v) / 2;
    let right_pad = width - v - left_pad;
    let combined = format!("{}{}{}", " ".repeat(left_pad), s, " ".repeat(right_pad));
    fit_line_bg(&combined, width, bg)
}

#[cfg(test)]
pub(super) fn strip_ansi(s: &str) -> String {
    AnsiTokens::new(s)
        .filter_map(|tok| match tok {
            AnsiToken::Char(c) => Some(c),
            AnsiToken::Csi(_) => None,
        })
        .collect()
}
