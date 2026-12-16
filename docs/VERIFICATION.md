# 動作検証と再現手順

## 対象を固定する

- フォークの基準: [`e0e55e98524643f85aeb0e80bad4411f1a5532a6`](https://github.com/SHIN-DATA-CENTER/TabTPS-PumpkinMC/commit/e0e55e98524643f85aeb0e80bad4411f1a5532a6)（Java 版 `1.4.4-SNAPSHOT`、MIT）
- 検証ホスト: Linux x86_64、Rust 1.100.1、Python 3.12。WASM のロックされた SDK は `pumpkin-plugin-api 0.3.0+26.4-26.70`。
- 検証サーバー: [Pumpkin 公式リリース](https://github.com/Pumpkin-MC/Pumpkin/releases/tag/0.3.0%2B26.4-26.70)の `pumpkin-X64-Linux`。実行ファイルは ZIP に同梱していません。
- サーバー SHA-256: `2faa9a85fe88d8d11769e2d9fd470ca16a649e9d96ca4efbc4be7f8ca9751739`。配布用 WASM は ZIP の `BUILD.txt` と `SHA256SUMS` を参照してください。

## モデル検証

リポジトリ直下または ZIP の `source/` に移動して実行します。

```sh
rustup target add wasm32-wasip3
rustup component add rustfmt clippy
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --lib --target wasm32-wasip3 -- -D warnings
cargo build --locked --release --target wasm32-wasip3
```

ネイティブ試験 [tests/model.rs](../tests/model.rs) では閾値、色・グラデーション、4 種のゲージ、表示プロファイルの順序、設定破損、保存・再読込、カウンターの巻き戻り、計測区間の端数、Ping の順序とページ分けを確認します。計測値と容量推定が食い違う例（MSPT 1、実際は毎秒 10 tick）、目標レート変更、ウォームアップも含みます。負荷モデルは 20 TPS × 24 時間相当の 1,728,000 tick と、256 人 × 3 表示 × 240 回の 184,320 パターンです。**24 時間連続の実サーバー運転や 256 人の同時ログインを意味しません。**

## 実コンポーネントを実サーバーで検証する

`tools/smoke.py` は Python 標準ライブラリのみで Java Edition のプロトコル 778 を実装したテストドライバーです。接続先は自身が一時フォルダーで起動する `127.0.0.1` のサーバーに限定し、テスト用プレイヤーを用います。外部サーバーや実アカウントには接続しません。オフラインの試験設定を公開サーバーに転用しないでください。

```sh
# ビルドしたものを試す場合
python3 tools/smoke.py /path/to/pumpkin-X64-Linux \
    target/wasm32-wasip3/release/tabtps.wasm --soak 65

# ZIP の source/ から配布物そのものを試す場合
python3 tools/smoke.py /path/to/pumpkin-X64-Linux ../plugins/tabtps.wasm --soak 65
```

- 初回起動、設定生成、通常プレイヤー 2 人で表示の独立性を確認。TAB のヘッダー・フッター、ボスバーの追加・タイトル・割合・色・目盛り・削除、アクションバーの更新とクリアを受信パケットから検査します。
- `/ping`、`/ping <名前>`、`/pingall`、`/tabtps help [検索語]`、`/tabtps about`、管理者用コマンド・別名を実行。一般ユーザーの拒否、テストプレイヤーの OP 付与・剥奪、標準 `/tps` の維持を確認します。
- 実行中に設定を差し替え、破損した TOML の拒否と従来表示の維持、破損した個人設定の保護、表示禁止、権限付きプロファイル、初回オン、TAB ヘッダーとボスバー設定の変更を確認します。
- 目標 10 → 20 TPS、`/tick freeze` 時のコマンド値と定期更新の停止、解除後の再開、再接続・サーバー完全再起動での保持を確認します。
- `--soak 65` を付けると追加の一時サーバーで 12 人同時接続を行います。Ping の 10 人＋2 人のページ分け、存在しないページの拒否、個別ボスバー、各プレイヤー・各表示で平均毎秒 2 回以上の受信、実時間 1 分の TPS 窓を確認します。機器や負荷によって所要時間・結果は変動します。
- テスト終了時に全クライアントを切断し、停止処理の終了コードとエラーを確認して一時ワールドを破棄します。未署名 WASM と、コマンドを登録したプラグインの保持に関する Pumpkin 側の警告は、読み込み・動作失敗とは区別します。

## 初回導入先で目視する項目

実クライアントの描画、Bedrock、他プラグインとの競合、公開ネットワークでの遅延、異なる Pumpkin バージョンの互換性までは上の試験に含みません。

1. Java クライアントで入り、`/tabtps toggle tab` を入力して Tab キーを押します。フッターに TPS と MSPT が出ることを確認します。
2. ボスバーとアクションバーを有効にします。数値、単位、色、グラデーション、UI 倍率による見切れを確認します。
3. 各表示をオフにし、以前の文字やボスバーが残らないことを確認します。同じ表示領域を操作する別のプラグインがある場合は重ねて有効にしないでください。

## フォークへ差分を適用する場合

配布 ZIP 内の `patches/port-pumpkin-rust.patch` は上記基準コミット用です。既存の作業フォルダーを上書きせず、基準コミットから切った新しい作業ブランチで確認してください。

```sh
git apply --check /path/to/patches/port-pumpkin-rust.patch
git apply /path/to/patches/port-pumpkin-rust.patch
```

差分は Rust 側の追加とドキュメント変更です。Java のソースとライセンスは維持しています。
