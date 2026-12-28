use std::{fmt, io};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// どの形式とも判別できない
    UnknownFormat,
    /// 形式は判別できたが、内容が壊れているか、対応していない構造である
    Invalid(String),
    /// 格納パスが上限を超える（O-08）
    PathTooLong,
    Cancelled,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "I/O error: {e}"),
            Error::UnknownFormat => f.write_str("unknown archive format"),
            Error::Invalid(detail) => write!(f, "invalid archive: {detail}"),
            Error::PathTooLong => f.write_str("entry path is too long"),
            Error::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}
