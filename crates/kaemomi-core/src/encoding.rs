use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, SHIFT_JIS, UTF_8};

/// 文字コードの記録がない名前をまとめて見て、文字コードを推定する。
///
/// 1つの名前だけでは短くて判別を誤りやすいため、書庫全体で1つに決める。
pub(crate) fn detect<'a>(names: impl Iterator<Item = &'a [u8]> + Clone) -> &'static Encoding {
    let mut names = names.filter(|name| !name.is_ascii());
    if names.clone().all(|name| std::str::from_utf8(name).is_ok()) {
        return UTF_8;
    }
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    for name in names.clone() {
        detector.feed(name, false);
        detector.feed(b"\n", false);
    }
    detector.feed(b"", true);
    let guess = detector.guess(Some(b"jp"), Utf8Detection::Deny);
    let mut decodes = |encoding: &'static Encoding| {
        names.all(|name| {
            encoding
                .decode_without_bom_handling_and_without_replacement(name)
                .is_some()
        })
    };
    // 推定結果で読めない名前があるときは、日本語の書庫で最も多い Shift_JIS とみなす
    if decodes(guess) { guess } else { SHIFT_JIS }
}

pub(crate) fn decode(name: &[u8], encoding: &'static Encoding) -> String {
    if let Some(text) = encoding.decode_without_bom_handling_and_without_replacement(name) {
        return text.into_owned();
    }
    // 複数の文字コードが混在する書庫もある
    match std::str::from_utf8(name) {
        Ok(text) => text.to_owned(),
        Err(_) => encoding.decode_without_bom_handling(name).0.into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use encoding_rs::EUC_JP;

    fn check(names: &[&str], encoding: &'static Encoding) {
        let raw: Vec<Vec<u8>> = names
            .iter()
            .map(|name| encoding.encode(name).0.into_owned())
            .collect();
        let detected = detect(raw.iter().map(Vec::as_slice));
        let decoded: Vec<String> = raw.iter().map(|name| decode(name, detected)).collect();
        assert_eq!(decoded, names, "{} -> {}", encoding.name(), detected.name());
    }

    #[test]
    fn detects_japanese_encodings() {
        for encoding in [UTF_8, SHIFT_JIS, EUC_JP] {
            check(&["資料/会議の議事録.txt", "readme.txt"], encoding);
            check(&["予定表.xlsx"], encoding);
            check(&["新しいフォルダー/写真.jpg", "見積書.pdf"], encoding);
        }
        check(&["表/ソ.txt", "テスト.txt"], SHIFT_JIS);
        check(&["ascii.txt"], UTF_8);
    }

    #[test]
    fn mixed_encodings_are_decoded_per_name() {
        let sjis = SHIFT_JIS.encode("会議の議事録と資料.txt").0;
        let utf8 = "写真".as_bytes();
        let detected = detect([&*sjis, utf8].into_iter());
        assert_eq!(decode(&sjis, detected), "会議の議事録と資料.txt");
    }
}
