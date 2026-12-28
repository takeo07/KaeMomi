use std::borrow::Cow;

use chrono::NaiveDateTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
    Hardlink,
    /// デバイスファイルなど
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Attributes {
    pub read_only: bool,
    pub hidden: bool,
    pub system: bool,
    pub archive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Encryption {
    #[default]
    None,
    /// ZIP 2.0 互換など
    Legacy,
    Aes,
}

/// 書庫に格納された1項目。大きさはヘッダの申告値で、信用してはならない。
#[derive(Debug, Clone)]
pub struct Entry {
    /// 復号済みの格納パス。区切りは `/`。`..` なども書庫に書かれたまま残す
    pub path: String,
    pub kind: EntryKind,
    pub size: u64,
    /// 項目単位の格納サイズ。tar.gz のように全体を圧縮する形式では `None`
    pub packed_size: Option<u64>,
    /// 現地時刻での更新日時
    pub modified: Option<NaiveDateTime>,
    pub method: Cow<'static, str>,
    pub attributes: Attributes,
    pub crc32: Option<u32>,
    pub encryption: Encryption,
}
