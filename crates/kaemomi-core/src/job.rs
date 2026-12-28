use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
};

use crate::{Error, Result};

/// 別スレッドで進む処理への、中断の指示と進捗の受け渡し。複製は同じ処理を指す。
#[derive(Clone, Default)]
pub struct JobContext(Arc<State>);

#[derive(Default)]
struct State {
    cancelled: AtomicBool,
    entries: AtomicU64,
}

impl JobContext {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.cancelled.store(true, Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Relaxed)
    }

    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }

    /// これまでに読み取った項目の数
    pub fn entries_read(&self) -> u64 {
        self.0.entries.load(Relaxed)
    }

    pub(crate) fn set_entries_read(&self, count: usize) {
        self.0.entries.store(count as u64, Relaxed);
    }
}

/// 中断されたら読み取りを失敗させる。外部クレートの処理中でも止められるようにする。
pub(crate) struct Cancellable<R> {
    pub inner: R,
    pub ctx: JobContext,
}

impl<R> Cancellable<R> {
    fn check(&self) -> io::Result<()> {
        // ErrorKind::Interrupted は呼び出し側で再試行されるため使えない
        self.ctx.check().map_err(io::Error::other)
    }
}

impl<R: Read> Read for Cancellable<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.check()?;
        self.inner.read(buf)
    }
}

impl<R: Seek> Seek for Cancellable<R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.check()?;
        self.inner.seek(pos)
    }
}
