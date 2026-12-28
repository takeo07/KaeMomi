use std::{
    borrow::Cow,
    io::{BufReader, Read, SeekFrom},
};

use chrono::{NaiveDate, NaiveDateTime};
use zip::{
    CompressionMethod, HasZipMetadata, System, ZipArchive, read::ZipFileEntry, result::ZipError,
};

use crate::{
    ArchiveReader, Attributes, Confidence, Encryption, Entry, EntryKind, Error, FormatInfo,
    FormatProvider, JobContext, OpenOptions, ReadSeek, Result, Warning, encoding,
};

/// 汎用フラグのうち、名前が UTF-8 であることを示すもの
const FLAG_UTF8: u16 = 1 << 11;
/// 終端レコードの長さと、その後ろに付くコメントの最大長
const EOCD_SEARCH_LEN: u64 = 22 + 0xFFFF;

pub(crate) struct Zip;

impl FormatProvider for Zip {
    fn info(&self) -> FormatInfo {
        FormatInfo { name: "ZIP".into() }
    }

    fn probe(&self, head: &[u8], source: &mut dyn ReadSeek) -> Confidence {
        if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
            return Confidence::Certain;
        }
        // 自己解凍書庫のように、ほかのデータの後ろに付いた ZIP
        match has_end_record(source) {
            Ok(true) => Confidence::Possible,
            _ => Confidence::No,
        }
    }

    fn open(
        &self,
        source: Box<dyn ReadSeek>,
        options: &OpenOptions,
        ctx: &JobContext,
    ) -> Result<Box<dyn ArchiveReader>> {
        let archive =
            ZipArchive::new(BufReader::with_capacity(1 << 16, source)).map_err(convert)?;
        let files = (0..archive.len())
            .map(|index| archive.by_index_data(index).map_err(convert))
            .collect::<Result<Vec<_>>>()?;
        let encoding = options.encoding.unwrap_or_else(|| {
            encoding::detect(
                files
                    .iter()
                    .filter(|file| !is_utf8(file))
                    .map(|file| file.name_raw()),
            )
        });

        let mut entries = Vec::with_capacity(files.len());
        for file in &files {
            ctx.check()?;
            entries.push(read_entry(file, encoding));
        }
        ctx.set_entries_read(entries.len());

        let warnings = if archive.has_duplicate_names() {
            vec![Warning::DuplicateNames]
        } else {
            Vec::new()
        };
        Ok(Box::new(ZipReader { entries, warnings }))
    }
}

struct ZipReader {
    entries: Vec<Entry>,
    warnings: Vec<Warning>,
}

impl ArchiveReader for ZipReader {
    fn entries(&self) -> &[Entry] {
        &self.entries
    }
    fn warnings(&self) -> &[Warning] {
        &self.warnings
    }
}

fn convert(error: ZipError) -> Error {
    match error {
        ZipError::Io(e) if e.kind() != std::io::ErrorKind::UnexpectedEof => Error::Io(e),
        other => Error::Invalid(other.to_string()),
    }
}

fn has_end_record(source: &mut dyn ReadSeek) -> std::io::Result<bool> {
    let len = source.seek(SeekFrom::End(0))?;
    source.seek(SeekFrom::Start(len.saturating_sub(EOCD_SEARCH_LEN)))?;
    let mut tail = Vec::new();
    source.take(EOCD_SEARCH_LEN).read_to_end(&mut tail)?;
    Ok(tail.windows(4).any(|bytes| bytes == b"PK\x05\x06"))
}

fn is_utf8(file: &ZipFileEntry) -> bool {
    file.flags().as_u16() & FLAG_UTF8 != 0
}

fn read_entry(file: &ZipFileEntry, encoding: &'static encoding_rs::Encoding) -> Entry {
    let encoding = if is_utf8(file) {
        encoding_rs::UTF_8
    } else {
        encoding
    };
    let mut path = encoding::decode(file.name_raw(), encoding);
    let is_unix = matches!(file.system(), System::Unix | System::OsDarwin);
    // `\` を区切りに使う古いツールがある。Shift_JIS では文字の2バイト目にも現れるため、
    // 置き換えとフォルダの判定は復号した後に行う
    if !is_unix {
        path = path.replace('\\', "/");
    }

    let dos = file.external_attributes() as u8;
    let kind = if path.ends_with('/') || (!is_unix && dos & 0x10 != 0 && file.size() == 0) {
        EntryKind::Directory
    } else if file.is_symlink() {
        EntryKind::Symlink
    } else {
        EntryKind::File
    };
    let is_aes = file.get_metadata().aes_settings().is_some();

    Entry {
        path,
        kind,
        size: file.size(),
        packed_size: Some(file.compressed_size()),
        modified: file.last_modified().and_then(convert_time),
        method: method_name(file.compression()),
        attributes: Attributes {
            read_only: dos & 0x01 != 0 || (is_unix && file.is_read_only()),
            hidden: dos & 0x02 != 0,
            system: dos & 0x04 != 0,
            archive: dos & 0x20 != 0,
        },
        // AES では CRC を記録せず 0 にすることがある
        crc32: (kind != EntryKind::Directory && !(is_aes && file.crc32() == 0))
            .then(|| file.crc32()),
        encryption: match (file.encrypted(), is_aes) {
            (false, _) => Encryption::None,
            (true, false) => Encryption::Legacy,
            (true, true) => Encryption::Aes,
        },
    }
}

fn convert_time(time: zip::DateTime) -> Option<NaiveDateTime> {
    NaiveDate::from_ymd_opt(time.year().into(), time.month().into(), time.day().into())?
        .and_hms_opt(
            time.hour().into(),
            time.minute().into(),
            time.second().into(),
        )
}

#[allow(deprecated)] // 未対応の方式の番号を得る手段がほかにない
fn method_name(method: CompressionMethod) -> Cow<'static, str> {
    let id = match method {
        CompressionMethod::Stored => 0,
        CompressionMethod::Unsupported(id) => id,
        other => return other.to_string().into(),
    };
    match id {
        0 => "Store",
        1 => "Shrink",
        2..=5 => "Reduce",
        6 => "Implode",
        8 => "Deflate",
        9 => "Deflate64",
        12 => "BZip2",
        14 => "LZMA",
        20 | 93 => "Zstandard",
        94 => "MP3",
        95 => "XZ",
        96 => "JPEG",
        97 => "WavPack",
        98 => "PPMd",
        _ => return format!("#{id}").into(),
    }
    .into()
}
