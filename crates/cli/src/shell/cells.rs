use std::borrow::Cow;

const ELLIPSIS: char = '…';

pub fn char_width(character: char) -> usize {
    if character.is_ascii() {
        return usize::from(!character.is_ascii_control());
    }

    if is_zero_width(character) {
        return 0;
    }

    if is_wide(character) { 2 } else { 1 }
}

pub fn width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

pub fn truncate(text: &str, max_width: usize) -> Cow<'_, str> {
    if width(text) <= max_width {
        return Cow::Borrowed(text);
    }

    if max_width == 0 {
        return Cow::Owned(String::new());
    }

    let limit = max_width - 1;
    let mut used = 0;
    let mut shortened = String::new();
    for character in text.chars() {
        let next = char_width(character);
        if used + next > limit {
            break;
        }

        used += next;
        shortened.push(character);
    }

    shortened.push(ELLIPSIS);
    Cow::Owned(shortened)
}

pub fn padding(text: &str, target_width: usize) -> String {
    " ".repeat(target_width.saturating_sub(width(text)))
}

fn is_zero_width(character: char) -> bool {
    let code = character as u32;
    matches!(
        code,
        0x0080..=0x009F
            | 0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0xFEFF
            | 0xE0100..=0xE01EF
    )
}

fn is_wide(character: char) -> bool {
    let code = character as u32;
    matches!(
        code,
        0x1100..=0x115F
            | 0x231A..=0x231B
            | 0x2329..=0x232A
            | 0x2600..=0x26FF
            | 0x2700..=0x27BF
            | 0x2E80..=0x303E
            | 0x3040..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x2FFFD
            | 0x30000..=0x3FFFD
    )
}
