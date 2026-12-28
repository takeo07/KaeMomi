# KaeMomi

Rust と gpui で作る Windows 用アーカイバです。仕様は [docs/SPEC.md](docs/SPEC.md) にあります。

現在は書庫の閲覧ができます。対応形式は ZIP、TAR、TAR+gzip / bzip2 / xz / lzma / zstd です。

```console
cargo run -- "archive.zip"              # 書庫を開く（引数は省略できる）
cargo test --workspace                  # テスト
cargo test --release -p kaemomi-core -- --ignored  # 10万件の書庫を開く時間の確認
```
