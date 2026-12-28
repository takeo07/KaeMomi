#[cfg(feature = "tar")]
mod codec;
#[cfg(feature = "tar")]
mod tar;
#[cfg(feature = "zip")]
mod zip;

use crate::Registry;

/// 形式を追加するときは、実装を書いてここに1行加える。
#[allow(unused_variables)]
pub(crate) fn register(registry: &mut Registry) {
    #[cfg(feature = "zip")]
    registry.register(zip::Zip);
    #[cfg(feature = "tar")]
    registry.register(tar::Tar::plain());
    #[cfg(feature = "gzip")]
    registry.register(tar::Tar::compressed(codec::Gzip));
    #[cfg(feature = "bzip2")]
    registry.register(tar::Tar::compressed(codec::Bzip2));
    #[cfg(feature = "xz")]
    registry.register(tar::Tar::compressed(codec::Xz));
    #[cfg(feature = "xz")]
    registry.register(tar::Tar::compressed(codec::Lzma));
    #[cfg(feature = "zstd")]
    registry.register(tar::Tar::compressed(codec::Zstd));
}
