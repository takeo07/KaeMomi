use std::{
    io::{Cursor, Write},
    time::Instant,
};

use kaemomi_core::{
    Archive, ArchiveReader, ArchiveTree, Confidence, Encoding, Encryption, Entry, EntryKind, Error,
    FormatInfo, FormatProvider, JobContext, OpenOptions, ReadSeek, Registry, Result, Warning,
};

fn open(data: &[u8]) -> Result<Archive> {
    open_with(&Registry::standard(), data, &JobContext::new())
}

fn open_with(registry: &Registry, data: &[u8], ctx: &JobContext) -> Result<Archive> {
    // 拡張子を使わずに判別できることも兼ねて確かめる
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(data).unwrap();
    registry.open(file.path(), &OpenOptions::default(), ctx)
}

fn paths(archive: &Archive) -> Vec<&str> {
    archive.entries().iter().map(|e| e.path.as_str()).collect()
}

fn sjis(text: &str) -> Vec<u8> {
    Encoding::for_label(b"shift_jis")
        .unwrap()
        .encode(text)
        .0
        .into_owned()
}

/// 1項目の ZIP ヘッダの内容。不正な値も作れるように手で組み立てる
struct ZipItem {
    name: Vec<u8>,
    flags: u16,
    host: u8,
    external: u32,
    data: &'static [u8],
}

fn item(name: impl Into<Vec<u8>>) -> ZipItem {
    ZipItem {
        name: name.into(),
        flags: 0,
        host: 0,
        external: 0x20,
        data: b"hello",
    }
}

fn zip(items: &[ZipItem]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for item in items {
        let offset = out.len() as u32;
        let len = (item.data.len() as u32).to_le_bytes();
        let mut common = Vec::new();
        common.extend(20u16.to_le_bytes());
        common.extend(item.flags.to_le_bytes());
        common.extend(0u16.to_le_bytes()); // Store
        common.extend((12u16 << 11 | 34 << 5 | 28).to_le_bytes()); // 12:34:56
        common.extend(((2026u16 - 1980) << 9 | 12 << 5 | 28).to_le_bytes());
        common.extend(0x3610_A686u32.to_le_bytes());
        common.extend(len);
        common.extend(len);
        common.extend((item.name.len() as u16).to_le_bytes());
        common.extend(0u16.to_le_bytes());

        out.extend(b"PK\x03\x04");
        out.extend(&common);
        out.extend(&item.name);
        out.extend(item.data);

        central.extend(b"PK\x01\x02");
        central.extend([20, item.host]);
        central.extend(&common);
        central.extend([0; 6]); // コメント長、ディスク番号、内部属性
        central.extend(item.external.to_le_bytes());
        central.extend(offset.to_le_bytes());
        central.extend(&item.name);
    }
    let start = out.len() as u32;
    let count = (items.len() as u16).to_le_bytes();
    out.extend(&central);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(count);
    out.extend(count);
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0, 0]);
    out
}

fn tar_header(kind: tar::EntryType, name: &[u8], size: u64) -> tar::Header {
    let mut header = tar::Header::new_gnu();
    header.as_old_mut().name[..name.len()].copy_from_slice(name);
    header.set_entry_type(kind);
    header.set_size(size);
    header.set_mode(0o644);
    header.set_mtime(1_700_000_000);
    header.set_cksum();
    header
}

fn sample_tar() -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    let long = format!("docs/{}/終わり.txt", "長い名前".repeat(20));
    let mut add = |kind, name: &str, data: &[u8]| {
        let mut header = tar_header(kind, b"", data.len() as u64);
        builder.append_data(&mut header, name, data).unwrap();
    };
    add(tar::EntryType::Directory, "docs/", b"");
    add(tar::EntryType::Regular, "docs/readme.txt", &[b'x'; 1000]);
    add(tar::EntryType::Regular, &long, b"abc");
    let mut link = tar_header(tar::EntryType::Symlink, b"", 0);
    builder
        .append_link(&mut link, "link", "docs/readme.txt")
        .unwrap();
    builder.into_inner().unwrap()
}

#[test]
fn reads_zip_metadata() {
    let mut locked = item("docs/secret.txt");
    locked.flags = 1;
    locked.external = 0x01 | 0x02 | 0x04;
    let archive = open(&zip(&[item("docs/"), item("docs/a.txt"), locked])).unwrap();
    assert_eq!(archive.format.name, "ZIP");
    assert!(archive.warnings().is_empty());

    let [dir, file, secret] = archive.entries() else {
        panic!()
    };
    assert_eq!(dir.kind, EntryKind::Directory);
    assert_eq!(file.kind, EntryKind::File);
    assert_eq!((file.size, file.packed_size), (5, Some(5)));
    assert_eq!(file.crc32, Some(0x3610_A686));
    assert_eq!(file.method, "Store");
    assert!(file.attributes.archive && !file.attributes.read_only);
    assert_eq!(file.modified.unwrap().to_string(), "2026-12-28 12:34:56");
    assert_eq!(secret.encryption, Encryption::Legacy);
    let attributes = secret.attributes;
    assert!(attributes.read_only && attributes.hidden && attributes.system);
}

#[test]
fn zip_names_without_utf8_flag() {
    // 「表」「ソ」の2バイト目は `\` と同じ値
    let names = ["資料\\会議の議事録.txt", "一覧表", "写真/ソ"];
    let archive = open(&zip(&names.map(|n| item(sjis(n))))).unwrap();
    assert_eq!(
        paths(&archive),
        ["資料/会議の議事録.txt", "一覧表", "写真/ソ"]
    );
    assert!(archive.entries().iter().all(|e| e.kind == EntryKind::File));

    let archive = open(&zip(&[item("資料/議事録.txt")])).unwrap();
    assert_eq!(paths(&archive), ["資料/議事録.txt"]);

    // フラグの付いた項目は推定に左右されない
    let mut flagged = item("写真.jpg");
    flagged.flags = 1 << 11;
    let archive = open(&zip(&[item(sjis("会議の議事録.txt")), flagged])).unwrap();
    assert_eq!(paths(&archive), ["会議の議事録.txt", "写真.jpg"]);
}

#[test]
fn unix_zip_keeps_backslash_and_symlink() {
    let mut file = item("a\\b");
    file.host = 3;
    file.external = 0o100_444 << 16;
    let mut link = item("link");
    link.host = 3;
    link.external = 0o120_777 << 16;
    let archive = open(&zip(&[file, link])).unwrap();
    assert_eq!(paths(&archive), ["a\\b", "link"]);
    assert!(archive.entries()[0].attributes.read_only);
    assert_eq!(archive.entries()[1].kind, EntryKind::Symlink);
}

#[test]
fn self_extracting_and_empty_zip() {
    let mut exe = b"MZ".to_vec();
    exe.resize(10_000, 0x90);
    exe.extend(zip(&[item("a.txt")]));
    assert_eq!(paths(&open(&exe).unwrap()), ["a.txt"]);

    assert!(open(&zip(&[])).unwrap().tree.is_empty());
}

#[test]
fn duplicate_zip_names_are_reported() {
    let archive = open(&zip(&[item("a.txt"), item("a.txt")])).unwrap();
    assert_eq!(archive.warnings(), [Warning::DuplicateNames]);
}

#[test]
fn reads_tar_with_every_codec() {
    let tar = sample_tar();
    let gzip = {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), Default::default());
        e.write_all(&tar).unwrap();
        e.finish().unwrap()
    };
    let bzip2 = {
        let mut e = bzip2::write::BzEncoder::new(Vec::new(), Default::default());
        e.write_all(&tar).unwrap();
        e.finish().unwrap()
    };
    let xz = liblzma::encode_all(&*tar, 6).unwrap();
    let lzma = {
        let options = liblzma::stream::LzmaOptions::new_preset(6).unwrap();
        let stream = liblzma::stream::Stream::new_lzma_encoder(&options).unwrap();
        let mut e = liblzma::write::XzEncoder::new_stream(Vec::new(), stream);
        e.write_all(&tar).unwrap();
        e.finish().unwrap()
    };
    let zstd = zstd::encode_all(&*tar, 3).unwrap();

    for (name, data) in [
        ("TAR", tar.clone()),
        ("TAR+GZIP", gzip),
        ("TAR+BZIP2", bzip2),
        ("TAR+XZ", xz),
        ("TAR+LZMA", lzma),
        ("TAR+ZSTD", zstd),
    ] {
        let archive = open(&data).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(archive.format.name, name);
        assert!(archive.warnings().is_empty(), "{name}");
        let [dir, readme, long, link] = archive.entries() else {
            panic!("{name}: {:?}", paths(&archive))
        };
        assert_eq!(dir.kind, EntryKind::Directory);
        assert_eq!((readme.size, &*readme.path), (1000, "docs/readme.txt"));
        assert_eq!(readme.packed_size.is_some(), name == "TAR");
        assert!(readme.modified.is_some());
        assert!(long.path.ends_with("/終わり.txt"), "{}", long.path);
        assert_eq!(link.kind, EntryKind::Symlink);
    }
}

#[test]
fn tar_pax_headers_and_sjis_names() {
    let record = |key: &str, value: &str| {
        let body = format!(" {key}={value}\n");
        let mut len = body.len() + 1;
        while len != body.len() + len.to_string().len() {
            len = body.len() + len.to_string().len();
        }
        format!("{len}{body}")
    };
    let pax = record("path", "pax/日本語.txt") + &record("mtime", "86400.75");
    let mut tar = Vec::new();
    let mut add = |kind, name: &[u8], data: &[u8]| {
        tar.extend(tar_header(kind, name, data.len() as u64).as_bytes());
        tar.extend(data);
        tar.resize(tar.len().next_multiple_of(512), 0);
    };
    add(tar::EntryType::XHeader, b"x", pax.as_bytes());
    add(tar::EntryType::Regular, b"ignored", b"abc");
    let archive = open(&tar).unwrap();
    assert_eq!(paths(&archive), ["pax/日本語.txt"]);
    assert!(
        archive.entries()[0]
            .modified
            .unwrap()
            .to_string()
            .starts_with("1970-01-0")
    );

    let tar = tar_header(tar::EntryType::Regular, &sjis("会議の議事録.txt"), 0);
    assert_eq!(paths(&open(tar.as_bytes()).unwrap()), ["会議の議事録.txt"]);
}

#[test]
fn damaged_archives_do_not_panic() {
    let tar = sample_tar();
    let archive = open(&tar[..1200]).unwrap();
    assert_eq!(archive.warnings(), [Warning::Damaged]);
    assert_eq!(paths(&archive), ["docs/"]);

    // 1バイトずつ壊した書庫と、途中で切った書庫。誤りになってもよいが、異常終了はしない
    let zip = zip(&[item("docs/"), item(sjis("会議.txt")), item("b.txt")]);
    for good in [&zip[..], &tar[..tar.len().min(4096)]] {
        for i in (0..good.len()).step_by(3) {
            let mut bad = good.to_vec();
            bad[i] ^= 0xFF;
            let _ = open(&bad);
            let _ = open(&good[..i]);
        }
    }
}

#[test]
fn oversized_declarations_are_rejected() {
    // 8GB の名前を申告する、数百バイトの tar
    let mut tar = tar_header(tar::EntryType::Regular, b"a", 0)
        .as_bytes()
        .to_vec();
    tar.extend(tar_header(tar::EntryType::GNULongName, b"L", 8 << 30).as_bytes());
    assert_eq!(open(&tar).unwrap().warnings(), [Warning::Damaged]);

    let long = item("a/".repeat(3000) + "b");
    assert!(matches!(open(&zip(&[long])), Err(Error::PathTooLong)));
}

#[test]
fn other_files_are_not_archives() {
    for data in [&b""[..], b"hello", &[0; 4096][..1000], &[0xFF; 5000]] {
        assert!(matches!(open(data), Err(Error::UnknownFormat)));
    }
    let mut e = flate2::write::GzEncoder::new(Vec::new(), Default::default());
    e.write_all(&[b'x'; 2000]).unwrap();
    assert!(matches!(
        open(&e.finish().unwrap()),
        Err(Error::UnknownFormat)
    ));
}

#[test]
fn cancelled_job_stops() {
    let ctx = JobContext::new();
    ctx.cancel();
    for data in [zip(&[item("a")]), sample_tar()] {
        let result = open_with(&Registry::standard(), &data, &ctx);
        assert!(matches!(result, Err(Error::Cancelled)));
    }
}

#[test]
fn tree_merges_folders_and_sums_sizes() {
    let names = ["b/c/1.txt", "b/2.txt", "b/", "./x.txt", "/abs/../y.txt"];
    let archive = open(&zip(&names.map(item))).unwrap();
    let tree = &archive.tree;
    let names = |id: usize| -> Vec<&str> {
        let children = tree.node(id).children.iter();
        children.map(|&c| tree.node(c).name.as_str()).collect()
    };
    assert_eq!(names(ArchiveTree::ROOT), ["b", "x.txt", "abs"]);
    let b = tree.find_dir(&["b"]);
    assert_eq!(names(b), ["c", "2.txt"]);
    assert_eq!(tree.node(b).size, 10);
    assert!(tree.node(b).entry.is_some());
    assert_eq!(tree.node(ArchiveTree::ROOT).packed_size, Some(20));
    let c = tree.find_dir(&["b", "c", "消えたフォルダ"]);
    assert_eq!(tree.path(c), ["b", "c"]);
    assert!(tree.node(c).entry.is_none());
    // 上の階層を指す名前も、たどらずにただの名前として見せる
    assert_eq!(names(tree.find_dir(&["abs", ".."])), ["y.txt"]);
}

/// 登録表に加えるだけで新しい形式を開けること（11.5）
#[test]
fn custom_format_needs_only_registration() {
    struct Dummy;
    struct DummyReader(Vec<Entry>);
    impl ArchiveReader for DummyReader {
        fn entries(&self) -> &[Entry] {
            &self.0
        }
    }
    impl FormatProvider for Dummy {
        fn info(&self) -> FormatInfo {
            FormatInfo {
                name: "DUMMY".into(),
            }
        }
        fn probe(&self, head: &[u8], _: &mut dyn ReadSeek) -> Confidence {
            if head.starts_with(b"DUMMY") {
                Confidence::Certain
            } else {
                Confidence::No
            }
        }
        fn open(
            &self,
            _: Box<dyn ReadSeek>,
            _: &OpenOptions,
            _: &JobContext,
        ) -> Result<Box<dyn ArchiveReader>> {
            Ok(Box::new(DummyReader(Vec::new())))
        }
    }
    let mut registry = Registry::standard();
    registry.register(Dummy);
    let archive = open_with(&registry, b"DUMMY", &JobContext::new()).unwrap();
    assert_eq!(archive.format.name, "DUMMY");
}

/// 11.2 の目標（10万件の ZIP を2秒以内）。`cargo test --release -- --ignored --nocapture`
#[test]
#[ignore]
fn opens_100k_entries_quickly() {
    // ZIP64 が要る件数なので zip クレートで作る
    let mut writer = ::zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = ::zip::write::SimpleFileOptions::default()
        .compression_method(::zip::CompressionMethod::Stored);
    for i in 0..100_000 {
        let name = format!("フォルダ{}/ファイル{i}.txt", i / 100);
        writer.start_file(name, options).unwrap();
    }
    let data = writer.finish().unwrap().into_inner();
    let start = Instant::now();
    let archive = open(&data).unwrap();
    let elapsed = start.elapsed();
    println!("100k entries: {elapsed:?}");
    assert_eq!(archive.entries().len(), 100_000);
    assert!(elapsed.as_secs_f64() < 2.0);
}
