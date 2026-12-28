//! 書庫を読み取る。画面には依存しない。

mod encoding;
mod entry;
mod error;
mod format;
mod formats;
mod job;
mod names;
mod tree;

pub use entry::{Attributes, Encryption, Entry, EntryKind};
pub use error::{Error, Result};
pub use format::{
    Archive, ArchiveReader, Confidence, FormatInfo, FormatProvider, OpenOptions, ReadSeek,
    Registry, Warning,
};
pub use job::JobContext;
pub use names::{display_name, is_deceptive};
pub use tree::{ArchiveTree, Node, NodeId};

pub use chrono::NaiveDateTime;
pub use encoding_rs::Encoding;
