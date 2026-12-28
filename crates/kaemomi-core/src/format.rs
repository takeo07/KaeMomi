use std::{
    fs::File,
    io::{Read, Seek},
    path::Path,
};

use encoding_rs::Encoding;

use crate::{ArchiveTree, Entry, Error, JobContext, Result, formats, job::Cancellable};

/// 形式の判別に使う先頭部分の長さ
const HEAD_LEN: u64 = 4096;

pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatInfo {
    /// タイトルバーなどに出す名前
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence {
    No,
    /// 可能性がある（自己解凍書庫のように、先頭以外で見つかった場合など）
    Possible,
    Certain,
}

#[derive(Debug, Clone, Default)]
pub struct OpenOptions {
    /// ファイル名の文字コード。`None` なら自動判別する
    pub encoding: Option<&'static Encoding>,
}

/// 1つの書庫形式。[`Registry`] に加えるだけで、判別と閲覧の対象になる。
pub trait FormatProvider: Send + Sync {
    fn info(&self) -> FormatInfo;
    /// 内容から判別する。`source` の位置は呼び出し側が戻す。
    fn probe(&self, head: &[u8], source: &mut dyn ReadSeek) -> Confidence;
    fn open(
        &self,
        source: Box<dyn ReadSeek>,
        options: &OpenOptions,
        ctx: &JobContext,
    ) -> Result<Box<dyn ArchiveReader>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Warning {
    /// 途中で読めなくなった。項目は読めたところまで
    Damaged,
    /// 同じ格納パスの項目が複数あり、最後の1つだけを示している
    DuplicateNames,
}

pub trait ArchiveReader: Send {
    fn entries(&self) -> &[Entry];
    fn warnings(&self) -> &[Warning] {
        &[]
    }
}

/// 開いた書庫
pub struct Archive {
    pub format: FormatInfo,
    pub tree: ArchiveTree,
    reader: Box<dyn ArchiveReader>,
}

impl Archive {
    pub fn entries(&self) -> &[Entry] {
        self.reader.entries()
    }

    pub fn warnings(&self) -> &[Warning] {
        self.reader.warnings()
    }
}

/// 対応する形式の登録表
pub struct Registry {
    providers: Vec<Box<dyn FormatProvider>>,
}

impl Registry {
    pub fn empty() -> Self {
        Self {
            providers: Vec::new(),
        }
    }

    /// 組み込みの形式をすべて登録した表
    pub fn standard() -> Self {
        let mut registry = Self::empty();
        formats::register(&mut registry);
        registry
    }

    pub fn register(&mut self, provider: impl FormatProvider + 'static) {
        self.providers.push(Box::new(provider));
    }

    /// 拡張子ではなく内容で形式を判別して開く。時間がかかるので、画面のスレッドで呼ばない。
    pub fn open(&self, path: &Path, options: &OpenOptions, ctx: &JobContext) -> Result<Archive> {
        let result = self.open_source(Box::new(File::open(path)?), options, ctx);
        // 中断による失敗は、途中のクレートを通るうちに別の種類の誤りになっている
        ctx.check()?;
        result
    }

    fn open_source(
        &self,
        source: Box<dyn ReadSeek>,
        options: &OpenOptions,
        ctx: &JobContext,
    ) -> Result<Archive> {
        let mut source: Box<dyn ReadSeek> = Box::new(Cancellable {
            inner: source,
            ctx: ctx.clone(),
        });
        let mut head = Vec::new();
        source.by_ref().take(HEAD_LEN).read_to_end(&mut head)?;

        let mut best: Option<(Confidence, &dyn FormatProvider)> = None;
        for provider in &self.providers {
            source.rewind()?;
            let confidence = provider.probe(&head, &mut source);
            if confidence > best.map_or(Confidence::No, |(c, _)| c) {
                best = Some((confidence, &**provider));
            }
            if confidence == Confidence::Certain {
                break;
            }
        }
        let (_, provider) = best.ok_or(Error::UnknownFormat)?;
        source.rewind()?;
        let reader = provider.open(source, options, ctx)?;
        let tree = ArchiveTree::build(reader.entries())?;
        Ok(Archive {
            format: provider.info(),
            tree,
            reader,
        })
    }
}
