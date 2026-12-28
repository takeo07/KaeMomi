//! 書庫形式から独立した、単体の圧縮方式。

use std::io::{self, BufRead, Read};

/// 展開に使ってよいメモリの上限。ヘッダの申告どおりに確保させない（S-06）
#[cfg(feature = "xz")]
const MEMORY_LIMIT: u64 = 1 << 30;

pub(crate) trait Codec: Send + Sync {
    fn name(&self) -> &'static str;
    fn matches(&self, head: &[u8]) -> bool;
    fn decoder<'a>(&self, source: Box<dyn BufRead + 'a>) -> io::Result<Box<dyn Read + 'a>>;
}

#[cfg(feature = "gzip")]
pub(crate) struct Gzip;

#[cfg(feature = "gzip")]
impl Codec for Gzip {
    fn name(&self) -> &'static str {
        "gzip"
    }
    fn matches(&self, head: &[u8]) -> bool {
        head.starts_with(&[0x1F, 0x8B, 0x08])
    }
    fn decoder<'a>(&self, source: Box<dyn BufRead + 'a>) -> io::Result<Box<dyn Read + 'a>> {
        Ok(Box::new(flate2::bufread::MultiGzDecoder::new(source)))
    }
}

#[cfg(feature = "bzip2")]
pub(crate) struct Bzip2;

#[cfg(feature = "bzip2")]
impl Codec for Bzip2 {
    fn name(&self) -> &'static str {
        "bzip2"
    }
    fn matches(&self, head: &[u8]) -> bool {
        head.starts_with(b"BZh")
    }
    fn decoder<'a>(&self, source: Box<dyn BufRead + 'a>) -> io::Result<Box<dyn Read + 'a>> {
        Ok(Box::new(bzip2::bufread::MultiBzDecoder::new(source)))
    }
}

#[cfg(feature = "xz")]
pub(crate) struct Xz;

#[cfg(feature = "xz")]
impl Codec for Xz {
    fn name(&self) -> &'static str {
        "xz"
    }
    fn matches(&self, head: &[u8]) -> bool {
        head.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0])
    }
    fn decoder<'a>(&self, source: Box<dyn BufRead + 'a>) -> io::Result<Box<dyn Read + 'a>> {
        use liblzma::stream::{CONCATENATED, Stream};
        let stream = Stream::new_stream_decoder(MEMORY_LIMIT, CONCATENATED)?;
        Ok(Box::new(liblzma::bufread::XzDecoder::new_stream(
            source, stream,
        )))
    }
}

#[cfg(feature = "xz")]
pub(crate) struct Lzma;

#[cfg(feature = "xz")]
impl Codec for Lzma {
    fn name(&self) -> &'static str {
        "lzma"
    }
    fn matches(&self, head: &[u8]) -> bool {
        // 固有の識別子がない。実際に展開して tar かどうかを見るため、ここでは緩く判定する
        head.len() > 13 && head[0] < 225
    }
    fn decoder<'a>(&self, source: Box<dyn BufRead + 'a>) -> io::Result<Box<dyn Read + 'a>> {
        let stream = liblzma::stream::Stream::new_lzma_decoder(MEMORY_LIMIT)?;
        Ok(Box::new(liblzma::bufread::XzDecoder::new_stream(
            source, stream,
        )))
    }
}

#[cfg(feature = "zstd")]
pub(crate) struct Zstd;

#[cfg(feature = "zstd")]
impl Codec for Zstd {
    fn name(&self) -> &'static str {
        "zstd"
    }
    fn matches(&self, head: &[u8]) -> bool {
        head.starts_with(&[0x28, 0xB5, 0x2F, 0xFD])
    }
    fn decoder<'a>(&self, source: Box<dyn BufRead + 'a>) -> io::Result<Box<dyn Read + 'a>> {
        Ok(Box::new(zstd::stream::read::Decoder::with_buffer(source)?))
    }
}
