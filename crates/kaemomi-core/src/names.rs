/// 文字の並ぶ向きを変える制御文字。拡張子の偽装に使われる
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// 拡張子を偽装している疑いのある名前か（L-11、S-04）
pub fn is_deceptive(name: &str) -> bool {
    name.chars().any(is_bidi_control)
}

/// 画面に出しても表示が崩れたり偽装されたりしない形にする
pub fn display_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if is_bidi_control(c) {
            out.push_str(&format!("[U+{:04X}]", c as u32));
        } else if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
            out.push('\u{FFFD}');
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rlo_is_flagged_and_made_visible() {
        let name = "photo\u{202E}gpj.exe";
        assert!(is_deceptive(name));
        assert_eq!(display_name(name), "photo[U+202E]gpj.exe");
        assert!(!is_deceptive("写真.jpg"));
        assert_eq!(display_name("a\nb"), "a\u{FFFD}b");
    }
}
