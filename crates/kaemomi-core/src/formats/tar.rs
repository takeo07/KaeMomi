//! TAR と、TAR を丸ごと圧縮した形式。
//!
//! 名前や拡張ヘッダの長さを申告どおりに読むとメモリを使い切られるおそれがあるため（S-06）、
//! ヘッダの並びはここで読む。各欄の解釈には `tar` クレートを使う。

use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};

use chrono::{DateTime, Local, NaiveDateTime};
use tar::{EntryType, Header};

use super::codec::Codec;
use crate::{
    ArchiveReader, Attributes, Confidence, Encryption, Entry, EntryKind, Error, FormatInfo,
    FormatProvider, JobContext, OpenOptions, ReadSeek, Result, Warning, encoding,
};

const BLOCK: usize = 512;
/// 長い名前や pax 拡張ヘッダとして読み込む上限
const MAX_EXTENSION: u64 = 1 << 20;

pub(crate) struct Tar {
    codec: Option<Box<dyn Codec>>,
}

impl Tar {
    pub fn plain() -> Self {
        Self { codec: None }
    }

    #[allow(dead_code)] // 圧縮方式の feature をすべて外した場合
    pub fn compressed(codec: impl Codec + 'static) -> Self {
        Self {
            codec: Some(Box::new(codec)),
        }
    }
}

impl FormatProvider for Tar {
    fn info(&self) -> FormatInfo {
        FormatInfo {
            name: match &self.codec {
                None => "TAR".into(),
                Some(codec) => format!("TAR+{}", codec.name().to_uppercase()),
            },
        }
    }

    fn probe(&self, head: &[u8], source: &mut dyn ReadSeek) -> Confidence {
        let Some(codec) = &self.codec else {
            return match first_block(head) {
                Some(FirstBlock::Header) => Confidence::Certain,
                // 空の tar。ゼロで埋まったほかのファイルとは区別できない
                Some(FirstBlock::Zero) if head.len() >= BLOCK * 2 && is_zero(head) => {
                    Confidence::Possible
                }
                _ => Confidence::No,
            };
        };
        if !codec.matches(head) {
            return Confidence::No;
        }
        let mut block = Vec::new();
        let read = codec
            .decoder(Box::new(BufReader::new(source)))
            .and_then(|decoder| decoder.take(BLOCK as u64).read_to_end(&mut block));
        match (read, first_block(&block)) {
            (Ok(_), Some(_)) => Confidence::Certain,
            _ => Confidence::No,
        }
    }

    fn open(
        &self,
        source: Box<dyn ReadSeek>,
        options: &OpenOptions,
        ctx: &JobContext,
    ) -> Result<Box<dyn ArchiveReader>> {
        let mut source = BufReader::with_capacity(1 << 16, source);
        let mut input = match &self.codec {
            None => {
                let len = source.seek(SeekFrom::End(0))?;
                source.rewind()?;
                Input::Seekable { source, len }
            }
            Some(codec) => Input::Stream(BufReader::with_capacity(
                1 << 16,
                codec.decoder(Box::new(source))?,
            )),
        };

        let mut members = Vec::new();
        let mut warnings = Vec::new();
        loop {
            ctx.check()?;
            match next_member(&mut input, ctx) {
                Ok(Some(member)) => {
                    members.push(member);
                    ctx.set_entries_read(members.len());
                }
                Ok(None) => break,
                Err(error) => {
                    ctx.check()?;
                    if members.is_empty() {
                        return Err(match error.kind() {
                            io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData => {
                                Error::Invalid(error.to_string())
                            }
                            _ => Error::Io(error),
                        });
                    }
                    // 途中で切れた書庫でも、読めたところまでは見せる
                    warnings.push(Warning::Damaged);
                    break;
                }
            }
        }

        let encoding = options
            .encoding
            .unwrap_or_else(|| encoding::detect(members.iter().map(|m| m.path.as_slice())));
        let entries = members
            .into_iter()
            .map(|member| self.convert(member, encoding))
            .collect();
        Ok(Box::new(TarReader { entries, warnings }))
    }
}

impl Tar {
    fn convert(&self, member: Member, encoding: &'static encoding_rs::Encoding) -> Entry {
        let path = encoding::decode(&member.path, encoding);
        let kind = match member.kind {
            EntryType::Directory => EntryKind::Directory,
            EntryType::Symlink => EntryKind::Symlink,
            EntryType::Link => EntryKind::Hardlink,
            EntryType::Char | EntryType::Block | EntryType::Fifo => EntryKind::Other,
            // 古い形式では、フォルダを末尾の `/` だけで表す
            _ if path.ends_with('/') => EntryKind::Directory,
            _ => EntryKind::File,
        };
        Entry {
            path,
            kind,
            size: member.size,
            packed_size: self.codec.is_none().then_some(member.stored_size),
            modified: member.modified,
            method: self.codec.as_ref().map_or("Store", |c| c.name()).into(),
            attributes: Attributes {
                read_only: member.mode.is_some_and(|mode| mode & 0o222 == 0),
                ..Default::default()
            },
            crc32: None,
            encryption: Encryption::None,
        }
    }
}

struct TarReader {
    entries: Vec<Entry>,
    warnings: Vec<Warning>,
}

impl ArchiveReader for TarReader {
    fn entries(&self) -> &[Entry] {
        &self.entries
    }
    fn warnings(&self) -> &[Warning] {
        &self.warnings
    }
}

enum Input<'a> {
    Seekable {
        source: BufReader<Box<dyn ReadSeek>>,
        len: u64,
    },
    Stream(BufReader<Box<dyn Read + 'a>>),
}

impl Read for Input<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Input::Seekable { source, .. } => source.read(buf),
            Input::Stream(source) => source.read(buf),
        }
    }
}

impl Input<'_> {
    fn skip(&mut self, mut count: u64, ctx: &JobContext) -> io::Result<()> {
        match self {
            Input::Seekable { source, len } => {
                if count > len.saturating_sub(source.stream_position()?) {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                // len はファイルの長さなので、i64 に収まる
                source.seek_relative(count as i64)
            }
            Input::Stream(source) => {
                while count > 0 {
                    ctx.check().map_err(io::Error::other)?;
                    let available = source.fill_buf()?.len();
                    if available == 0 {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                    let step = count.min(available as u64);
                    source.consume(step as usize);
                    count -= step;
                }
                Ok(())
            }
        }
    }

    /// 1ブロック読む。ちょうど終わりに達していれば `None`
    fn block(&mut self) -> io::Result<Option<[u8; BLOCK]>> {
        let mut block = [0; BLOCK];
        let mut filled = 0;
        while filled < BLOCK {
            match self.read(&mut block[filled..]) {
                Ok(0) if filled == 0 => return Ok(None),
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => filled += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(Some(block))
    }

    fn extension(&mut self, size: u64, ctx: &JobContext) -> io::Result<Vec<u8>> {
        if size > MAX_EXTENSION {
            return Err(invalid("tar extension header is too large"));
        }
        let mut data = Vec::new();
        self.by_ref().take(size).read_to_end(&mut data)?;
        if (data.len() as u64) < size {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.skip(padding(size), ctx)?;
        Ok(data)
    }
}

struct Member {
    path: Vec<u8>,
    kind: EntryType,
    size: u64,
    stored_size: u64,
    modified: Option<NaiveDateTime>,
    mode: Option<u32>,
}

/// 次の項目のヘッダを読み、その内容を読み飛ばす
fn next_member(input: &mut Input, ctx: &JobContext) -> io::Result<Option<Member>> {
    let mut long_name = None;
    let mut pax = Pax::default();
    loop {
        // 終端のブロックを省いて終わる tar もある
        let Some(block) = input.block()? else {
            return Ok(None);
        };
        if is_zero(&block) {
            return Ok(None);
        }
        let header = Header::from_byte_slice(&block);
        if !has_valid_checksum(header) {
            return Err(invalid("tar header checksum mismatch"));
        }
        let kind = header.entry_type();
        let declared = header.entry_size()?;
        match kind {
            EntryType::GNULongName => {
                let mut name = input.extension(declared, ctx)?;
                if let Some(end) = name.iter().position(|&b| b == 0) {
                    name.truncate(end);
                }
                long_name = Some(name);
                continue;
            }
            EntryType::XHeader => {
                pax = Pax::parse(&input.extension(declared, ctx)?);
                continue;
            }
            EntryType::GNULongLink | EntryType::XGlobalHeader => {
                input.extension(declared, ctx)?;
                continue;
            }
            _ => {}
        }

        let mut size = pax.real_size;
        if kind == EntryType::GNUSparse
            && let Some(gnu) = header.as_gnu()
        {
            size = size.or(gnu.real_size().ok());
            let mut extended = gnu.is_extended();
            while extended {
                ctx.check().map_err(io::Error::other)?;
                let block = input.block()?.ok_or(io::ErrorKind::UnexpectedEof)?;
                // 穴の一覧の続き。末尾の近くに、さらに続くかどうかの印がある
                extended = block[504] == 1;
            }
        }

        // リンクなどは、大きさが書かれていても内容を持たない
        let has_data = !matches!(
            kind,
            EntryType::Link
                | EntryType::Symlink
                | EntryType::Char
                | EntryType::Block
                | EntryType::Directory
                | EntryType::Fifo
        );
        let stored_size = if has_data {
            pax.size.unwrap_or(declared)
        } else {
            0
        };
        let member = Member {
            path: pax
                .path
                .or(long_name)
                .unwrap_or_else(|| header.path_bytes().into_owned()),
            kind,
            size: size.unwrap_or(stored_size),
            stored_size,
            modified: pax
                .mtime
                .or_else(|| i64::try_from(header.mtime().ok()?).ok())
                .and_then(local_time),
            mode: header.mode().ok(),
        };
        let skip = stored_size
            .checked_add(padding(stored_size))
            .ok_or_else(|| invalid("tar entry is too large"))?;
        input.skip(skip, ctx)?;
        return Ok(Some(member));
    }
}

/// pax 拡張ヘッダのうち、一覧に要るもの
#[derive(Default)]
struct Pax {
    path: Option<Vec<u8>>,
    size: Option<u64>,
    real_size: Option<u64>,
    mtime: Option<i64>,
}

impl Pax {
    /// `長さ キー=値\n` の繰り返し。値は改行を含みうるので、長さに従って区切る
    fn parse(mut data: &[u8]) -> Self {
        let mut pax = Self::default();
        let mut sparse_name = None;
        while let Some(space) = data.iter().position(|&b| b == b' ') {
            let Some(len) = parse::<usize>(&data[..space]) else {
                break;
            };
            if len <= space + 1 || len > data.len() {
                break;
            }
            let record = &data[space + 1..len - 1];
            data = &data[len..];
            let Some(equal) = record.iter().position(|&b| b == b'=') else {
                continue;
            };
            let value = &record[equal + 1..];
            match &record[..equal] {
                b"path" => pax.path = Some(value.to_vec()),
                b"GNU.sparse.name" => sparse_name = Some(value.to_vec()),
                b"size" => pax.size = parse(value),
                b"GNU.sparse.realsize" | b"GNU.sparse.size" => pax.real_size = parse(value),
                b"mtime" => pax.mtime = parse::<f64>(value).map(|t| t.floor() as i64),
                _ => {}
            }
        }
        // sparse では path に仮の名前が入る
        pax.path = sparse_name.or(pax.path);
        pax
    }
}

fn parse<T: std::str::FromStr>(value: &[u8]) -> Option<T> {
    std::str::from_utf8(value).ok()?.parse().ok()
}

enum FirstBlock {
    Header,
    Zero,
}

fn first_block(data: &[u8]) -> Option<FirstBlock> {
    let block = data.get(..BLOCK)?;
    if is_zero(block) {
        Some(FirstBlock::Zero)
    } else {
        has_valid_checksum(Header::from_byte_slice(block)).then_some(FirstBlock::Header)
    }
}

fn has_valid_checksum(header: &Header) -> bool {
    let Ok(expected) = header.cksum() else {
        return false;
    };
    let sum = |value: fn(u8) -> i64| -> i64 {
        header
            .as_bytes()
            .iter()
            .enumerate()
            // チェックサム欄自身は空白とみなして足す
            .map(|(i, &b)| {
                if (148..156).contains(&i) {
                    32
                } else {
                    value(b)
                }
            })
            .sum()
    };
    // 符号付きで足していた古い実装もある
    i64::from(expected) == sum(i64::from) || i64::from(expected) == sum(|b| (b as i8).into())
}

fn is_zero(data: &[u8]) -> bool {
    data.iter().all(|&b| b == 0)
}

fn padding(size: u64) -> u64 {
    size.wrapping_neg() % BLOCK as u64
}

fn local_time(seconds: i64) -> Option<NaiveDateTime> {
    Some(
        DateTime::from_timestamp(seconds, 0)?
            .with_timezone(&Local)
            .naive_local(),
    )
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
