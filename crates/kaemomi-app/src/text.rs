use std::{cmp::Ordering, path::Path};

use kaemomi_core::{Encryption, Entry, EntryKind, NaiveDateTime, Node};

use crate::strings;

pub fn group_digits(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn date_time(time: NaiveDateTime) -> String {
    time.format("%Y/%m/%d %H:%M:%S").to_string()
}

/// 元の大きさに対する格納サイズの割合（千分率）
pub fn ratio(node: &Node) -> Option<u64> {
    let packed = u128::from(node.packed_size?);
    let size = u128::from(node.size);
    (size > 0).then(|| (packed * 1000 / size).min(u64::MAX.into()) as u64)
}

pub fn kind(node: &Node, entry: Option<&Entry>) -> String {
    let kind = match entry {
        _ if node.is_dir => strings::KIND_FOLDER,
        Some(entry) if entry.kind == EntryKind::Symlink => strings::KIND_SYMLINK,
        Some(entry) if entry.kind == EntryKind::Hardlink => strings::KIND_HARDLINK,
        Some(entry) if entry.kind == EntryKind::Other => strings::KIND_OTHER,
        _ => match Path::new(&node.name).extension() {
            Some(extension) => {
                let extension = kaemomi_core::display_name(&extension.to_string_lossy());
                return strings::kind_with_extension(&extension);
            }
            None => strings::KIND_FILE,
        },
    };
    kind.to_owned()
}

pub fn attributes(node: &Node, entry: Option<&Entry>) -> String {
    let mut out = String::new();
    let attributes = entry.map(|e| e.attributes).unwrap_or_default();
    for (on, letter) in [
        (attributes.read_only, 'R'),
        (attributes.hidden, 'H'),
        (attributes.system, 'S'),
        (node.is_dir, 'D'),
        (attributes.archive, 'A'),
    ] {
        if on {
            out.push(letter);
        }
    }
    out.push_str(match entry.map(|e| e.encryption) {
        Some(Encryption::Legacy) => "G",
        Some(Encryption::Aes) => "G+",
        Some(Encryption::None) | None => "",
    });
    out
}

/// 大文字と小文字を区別せずに名前を比べる。違いがそれだけなら文字コード順
pub fn compare_names(a: &str, b: &str) -> Ordering {
    a.chars()
        .flat_map(char::to_lowercase)
        .cmp(b.chars().flat_map(char::to_lowercase))
        .then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_digits() {
        for (n, text) in [
            (0, "0"),
            (999, "999"),
            (1000, "1,000"),
            (185_879_840, "185,879,840"),
        ] {
            assert_eq!(group_digits(n), text);
        }
    }

    #[test]
    fn names_ignore_case() {
        assert_eq!(compare_names("a", "B"), Ordering::Less);
        assert_eq!(compare_names("README", "readme"), Ordering::Less);
    }
}
