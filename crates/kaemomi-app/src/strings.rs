//! 画面に出す文字列。翻訳できるように、ほかのコードには直接書かない。

use kaemomi_core::{Error, Warning};

pub const APP_NAME: &str = "KaeMomi";
pub const UNTITLED: &str = "無題";

pub const MENU_FILE: &str = "ファイル(F)";
pub const MENU_EDIT: &str = "編集(E)";
pub const MENU_VIEW: &str = "表示(V)";
pub const MENU_HELP: &str = "ヘルプ(H)";
pub const OPEN: &str = "開く";
pub const CLOSE: &str = "閉じる";
pub const QUIT: &str = "終了";
pub const SELECT_ALL: &str = "すべて選択";
pub const GO_UP: &str = "上へ";
pub const REFRESH: &str = "最新の情報に更新";
pub const TREE: &str = "ツリー";
pub const TOGGLE_TREE: &str = "フォルダツリーの表示切り替え";
pub const ABOUT: &str = "バージョン情報";
pub const CANCEL: &str = "中断";

pub const FOLDERS: &str = "フォルダ";
pub const DROP_HINT: &str = "書庫をここにドロップするか、「開く」で選んでください";
pub const EMPTY_FOLDER: &str = "このフォルダは空です";
pub const CANNOT_OPEN: &str = "書庫を開けませんでした";

pub const COL_NAME: &str = "名前";
pub const COL_SIZE: &str = "サイズ";
pub const COL_KIND: &str = "種類";
pub const COL_MODIFIED: &str = "更新日時";
pub const COL_PACKED: &str = "格納サイズ";
pub const COL_RATIO: &str = "圧縮率";
pub const COL_METHOD: &str = "圧縮方式";
pub const COL_ATTRIBUTES: &str = "属性";
pub const COL_CRC: &str = "CRC32";

pub const KIND_FOLDER: &str = "フォルダ";
pub const KIND_FILE: &str = "ファイル";
pub const KIND_SYMLINK: &str = "シンボリックリンク";
pub const KIND_HARDLINK: &str = "ハードリンク";
pub const KIND_OTHER: &str = "特殊ファイル";

pub fn kind_with_extension(extension: &str) -> String {
    format!("{} ファイル", extension.to_uppercase())
}

pub fn loading(name: &str, entries: u64) -> String {
    format!(
        "{name} を読み込んでいます… {} 項目",
        crate::text::group_digits(entries)
    )
}

pub fn totals(size: &str, folders: &str, files: &str, total: &str) -> String {
    format!("{size} バイト　フォルダ: {folders}　ファイル: {files}　総数: {total}")
}

pub fn selected_one(path: &str, size: &str, modified: &str) -> String {
    format!("{path}　{size} バイト　{modified}")
}

pub fn selected_many(count: &str, size: &str) -> String {
    format!("{count} 個を選択　{size} バイト")
}

pub fn warning(warning: Warning) -> &'static str {
    match warning {
        Warning::Damaged => {
            "書庫が途中で切れているか、壊れています。読み取れた項目だけを表示しています。"
        }
        Warning::DuplicateNames => {
            "同じ名前の項目が複数あります。それぞれ最後の1つだけを表示しています。"
        }
    }
}

pub fn error(error: &Error) -> String {
    match error {
        Error::Io(e) => format!("ファイルを読み取れません。({e})"),
        Error::UnknownFormat => "対応している書庫ではありません。".into(),
        Error::Invalid(detail) => {
            format!("書庫が壊れているか、対応していない構造です。({detail})")
        }
        Error::PathTooLong => "格納パスが長すぎる項目があるため、開きません。".into(),
        Error::Cancelled => "中断しました。".into(),
    }
}
