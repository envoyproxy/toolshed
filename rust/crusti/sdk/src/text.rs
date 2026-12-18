//! Text from elsewhere, as it is kept and shown: on one line, without the characters that are
//! not seen but can change how the text around them reads.

/// Whether a character is invisible but can change how nearby text displays, or can carry hidden
/// text. This covers control characters, Unicode format characters (direction marks and
/// zero-width characters), tags, variation selectors, and fillers.
pub fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{0600}'..='\u{0605}'
                | '\u{061C}'
                | '\u{06DD}'
                | '\u{070F}'
                | '\u{0890}'..='\u{0891}'
                | '\u{08E2}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFFB}'
                | '\u{110BD}'
                | '\u{110CD}'
                | '\u{13430}'..='\u{1343F}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

/// Text in its stored form: on one line, with hidden characters removed, and truncated.
pub fn plain(text: Option<&str>, most: usize) -> String {
    let text: String = text.unwrap_or_default().chars().map(|c| if hidden(c) { ' ' } else { c }).collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= most { text } else { format!("{}…", text.chars().take(most.saturating_sub(1)).collect::<String>()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_on_one_line_without_hidden_characters_and_cut_short() {
        assert_eq!(plain(None, 10), "");
        assert_eq!(plain(Some(" a\n\u{202E}b  c "), 10), "a b c");
        assert_eq!(plain(Some("ok \u{2066}x\u{2069} \u{FEFF}y"), 0), "…");
        assert_eq!(plain(Some("ok \u{2066}x\u{2069} \u{FEFF}y"), 10), "ok x y");
        // Tags (which carry invisible text), soft hyphens, joiners, variation selectors, fillers.
        assert_eq!(plain(Some("a\u{E0041}\u{E0042}b\u{00AD}c\u{034F}d\u{FE0F}e\u{3164}f\u{E0100}g"), 50), "a b c d e f g");
    }
}
