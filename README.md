# TabTPS for Pumpkin · 0.1.0

Rust で実装した Pumpkin 向けの TabTPS です。TAB リスト、ボスバー、アクションバーをプレイヤーごとに切り替え、TPS・MSPT・Ping をゲーム内で確認できます。サーバー内で動く WASI Preview 3 コンポーネントで、Java・Gradle やクライアント MOD は不要です。

- 対象: [Pumpkin 0.3.0+26.4-26.70](https://github.com/Pumpkin-MC/Pumpkin/releases/tag/0.3.0%2B26.4-26.70) / [pumpkin-plugin-api 0.3.0+26.4-26.70](https://crates.io/crates/pumpkin-plugin-api/0.3.0+26.4-26.70)。検証は Java Edition、プロトコル 778。
- 移植元: [TabTPS 1.4.4-SNAPSHOT](https://github.com/SHIN-DATA-CENTER/TabTPS-PumpkinMC/tree/e0e55e98524643f85aeb0e80bad4411f1a5532a6)。Java 版の説明は [docs/UPSTREAM.md](docs/UPSTREAM.md)。このフォークの Java コードは比較用に残しています。配布 ZIP の `source/` は Rust 版を単独でビルドできる構成です。

## 導入する

1. **サーバーを停止**します。既存の `plugins/data/tabtps/` と `pumpkin.toml` があればバックアップします。
2. ZIP の `plugins/tabtps.wasm` **だけ**をサーバーの `plugins/` にコピーします。`.jar` は入れません。
3. このファイルは未署名です。入手元・ハッシュを確認し、起動時に求められた権限を確認してください。無人起動の場合は、サーバーの `pumpkin.toml` に次の設定を追加します。同名の節があれば内容を統合し、サーバー全体の権限確認は無効にしないでください。

```toml
[plugins.overrides.tabtps]
enabled = true
allowed_permissions = ["fs.read.data", "fs.write.data", "sys.info.cpu", "sys.info.ram"]
loopback_only = true
```

4. 起動ログの `Loaded tabtps (0.1.0)` を確認します。初回に `plugins/data/tabtps/tabtps.toml` が生成されます。**初期状態は全表示オフ**です。Java 版のプレイヤーで、使いたい表示のコマンドを入力します。もう一度入力すると消えます。

```text
/tabtps toggle tab
/tabtps toggle bossbar
/tabtps toggle actionbar
```

ファイル権限はプラグインのデータ領域に読み書きするためです。CPU と RAM の権限では論理 CPU 数とホストのメモリー使用量・総量を取得します。プラグインはネットワーク権限を要求せず、更新確認やテレメトリーも行いません。署名必須の環境では運用ポリシーに従って署名・承認してください。

## コマンドと初期権限

| コマンド | 内容 | Pumpkin ノード・既定 |
|---|---|---|
| `/tabtps`、`/tabtps help [検索語]`、`/tabtps about` | 権限に応じたヘルプ・バージョン | `tabtps:use` 全員 |
| `/tabtps toggle tab`、`bossbar`、`actionbar` | 個人の表示切替 | `tabtps:use` ＋対象プロファイル。標準は `tabtps:defaultdisplay` 全員 |
| `/ping` | 自分の Ping | `tabtps:ping.self` 全員 |
| `/ping <名前>`、`/pingall [ページ]` | 指定プレイヤー、または平均と 10 人ずつの一覧 | `tabtps:ping.others` OP 2 |
| `/tickinfo`、`/mspt`、`/tabtps tps` | TPS、MSPT、人数、ホスト情報 | `tabtps:tps` OP 2 |
| `/memory`、`/mem`、`/ram` | ホストのメモリー使用量と総量（MiB） | `tabtps:tps` OP 2 |
| `/tabtps reload` | 設定を読み直す。失敗時は直前の設定で動作 | `tabtps:reload` OP 3 |

`/tabtps …` と `/ping …` の入口には `tabtps:use` も必要です。既存の `/tps` を上書きせず、代わりに `/tabtps tps` を用意しています。Java 版の `tabtps.ping` に相当するノードは `tabtps:ping.self` です。親権限の一括付与で他人の Ping まで見えるのを避けるため、`tabtps:ping` 自体は付与しません。

## 表示を調整する

編集するのはサーバー上の `plugins/data/tabtps/tabtps.toml` です。[初期設定](tabtps.toml) を参照し、編集後 `/tabtps reload` を実行します。

- 例：初回ログイン時に TAB に人数と Ping も出すには、既存の `[profiles.tab]` を次で置き換えます。

```toml
[profiles.tab]
allow = true
enable_on_login = true
update_ms = 500
theme = "default"
separator = " | "
header = ["players"]
modules = ["tps", "mspt", "ping"]
```

- `allow = false` はその表示を強制的に停止します。個人が選んだオン・オフは `players/<UUIDの32桁16進表記>.txt` に保存され、再起動後も `enable_on_login` より優先されます。3 文字は順に TAB、ボスバー、アクションバー（`1`＝オン、`0`＝オフ、`-`＝既定）。破損した設定は上書きせず表示を停止します。
- `[[profiles]]` は上から最初に一致する 1 件が有効です。追加するなら、各表示設定を含む一式を標準設定の**前**に置き、`permission = "tabtps:profile.vip"` のような専用ノードを指定します。追加ノードは明示許可が必要です。無条件の `permission = ""` は最後の 1 件にだけ設定できます。
- モジュールは `tps`、`mspt`、`ping`、`players`、`memory`、`cpu`。`header` は TAB 専用です。`memory` と `cpu` を表示に加えると、そのプロファイルの利用者にホスト情報が見えます。必要な場合だけ権限を絞ったプロファイルで有効にしてください。
- 更新間隔は `update_ms = 50`〜`60000`。実際にはサーバーの tick 境界で更新します。長い間隔のアクションバーは、次回更新前にクライアント側で消えることがあります。
- `[themes.default]` を基に別名のテーマを追加できます。色は Minecraft 標準名または `"#RRGGBB"`、評価色は 2 色のグラデーションです。ボスバーの `fill` は `MSPT`、`TPS`、`REVERSE_MSPT`、`REVERSE_TPS`。`division` は `PROGRESS` または `NOTCHED_6/10/12/20` のいずれかです。
- 表示 TPS は標準で 1 分間の実測です。`tps_window` を `"current"`、`"5s"`、`"1m"`、`"5m"`、`"15m"` から選べます。起動直後・目標 tick レート変更直後など、選んだ時間の観測が揃うまでは Pumpkin の推定値（1000 ÷ MSPT、目標で上限）を使用します。`/tick freeze` 中はサーバーのプラグイン用タイマーも停止します。`/tickinfo` は 0 TPS と凍結状態を返しますが、定期表示は停止し、`/tick unfreeze` で再開します。
- `/tickinfo` は現在の推定値と、tick カウンターの増分から求める 5 秒・1 分・5 分・15 分の実測値（未計測は `warming`）、直近最大 100 tick の処理時間の平均・最小・最大を区別します。計測間隔の境界ではサンプル間を線形補間します。

## 制約と切り戻し

- `.conf`（HOCON）や既存の Java 版プレイヤーデータを直接読み込む仕様ではありません。`main.conf` の優先順と更新間隔はプロファイル順と `update_ms`、`display-configs` は `[[profiles]]`、`themes` は `[themes.*]` に置き換えます。MiniMessage の任意タグ、Java 用の更新確認、翻訳ファイルやセレクター構文は移植していません。
- JVM ではないため、メモリープールや GC は出しません。SDK で取得できるホスト RAM と論理 CPU 数を区別して表示します。CPU 使用率ではありません。ホスト情報は 10 秒間キャッシュします。
- TAB のヘッダー・フッターとアクションバーは他のプラグインと同じ表示領域を使います。併用時は片方の該当表示を無効にしてください。TAB は Java 版専用です。Bedrock、実ゲーム画面での見え方、他のサーバーバージョンは未検証です。
- `/tabtps reload` は設定用です。コマンドを登録するプラグインはこの Pumpkin では停止時に `keeping its library loaded` がログに出ます。本体の入れ替え・取り外しはサーバーを完全に停止してから行い、`plugins/tabtps.wasm` だけを退避または旧版へ戻して再起動してください。設定を初期化する必要はありません。

## ビルド・検証

検証環境は Rust 1.100.1、`wasm32-wasip3`。ロックファイルを使ってください。

```sh
rustup target add wasm32-wasip3
cargo test --locked
cargo build --release --locked --target wasm32-wasip3
python3 tools/smoke.py /path/to/pumpkin target/wasm32-wasip3/release/tabtps.wasm
```

生成物は `target/wasm32-wasip3/release/tabtps.wasm` です。[検証内容と再現手順](docs/VERIFICATION.md) を参照してください。

MIT © 2020–2024 Jason Penilla。原作 [jmanpenilla/TabTPS](https://github.com/jmanpenilla/TabTPS) の [ライセンス](license.txt) を保持しています。この移植は非公式で、Pumpkin 本体は同梱していません。
