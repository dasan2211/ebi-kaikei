# プロジェクト改善の検証記録

2026-10-01。レビューで挙げた14項目を対象に修正し、追加レビューで見つかった過年度の再償却、旧科目の再有効化、復元後の後片付け、復元中の操作も確認した。コミットは機能別に作成し、Gitの設定済みSSH署名を使用した。

## 保証する動作

| # | 改善内容 | 主な検証 |
|---|---|---|
| 1 | 元帳・試算表は下書きを除外し、元仕訳と逆仕訳を含める。無効化した科目の過去残高も表示する | `reports_repository.rs`, `balance_reconciliation.rs` |
| 2 | 消費税の返品・訂正を売上／仕入方向に応じた符号で相殺する | `phase4.rs`, `ClosingOperationsPage.test.tsx` |
| 3 | 減価償却・棚卸の取消履歴を保持し、有効な計上だけを集計する。取消後の再計上と後年を含む二重償却を制御する | `phase4.rs`, `journal_corrections.rs` |
| 4 | 過去DBをデータを失わず移行し、不明な旧形式を安全に拒否する | `database_migrations.rs` |
| 5 | 復元・証憑削除の途中停止とエラーから回復する。完了後のcleanup再試行は新しい書込を巻き戻さない | `backup.rs` 内のunit tests, `attachment_recovery.rs`, `journal_cleanup.rs` |
| 6 | 同じ下書きを再開・更新・確定・削除し、未保存の移動・終了を確認する | `draft_lifecycle.rs`, `JournalEntryPage.test.tsx`, `ReportsPages.test.tsx`, `App.test.tsx` |
| 7 | 科目追加・編集・利用停止・検索を帳簿別に行う。共通／使用済み科目の構造は保護し、旧無効科目の再有効化を他帳簿へ波及させない | `account_management.rs`, `AccountsPage.test.tsx` |
| 8 | 下書きが残る年度の締めを拒否し、閉じた期間のすべての仕訳書込を制御する | `accounting_periods.rs`, `SettingsPage.test.tsx` |
| 9 | CSVの全体合計オーバーフローを保存前に拒否し、部分取込を残さない | `csv_import.rs` |
| 10 | 証憑と関連付け先仕訳を検索・ページ表示し、501件目以降も選択できる | `evidence_paging.rs`, `AttachmentsPage.test.tsx` |
| 11 | 証憑・CSVはRustでサイズ制限付きで読み込む。CSVの解析量を制限し、選択後の内容変更や別帳簿のトークンを拒否する | `native_files.rs`, `csv_import.rs`, `SettingsPage.test.tsx` |
| 12 | ネイティブ処理をバックグラウンドで実行し、重い画面を遅延読み込みする。復元をまたぐ待機中の操作は拒否する | Rust型検査、handler差分レビュー、`restore_connection_gate.rs`, `App.test.tsx` |
| 13 | 再起動後も現在の表示言語を初回セットアップ言語より優先する | `App.test.tsx` |
| 14 | 本番WebViewにCSPを適用し、開発用のViteインラインスクリプト許可を本番へ持ち込まない | `tauri.conf.json` の設定レビュー、Rust型検査・フロントエンド本番ビルド |

## RED / GREEN

最初から全項目のREDを観測したとは扱わない。以下は実際に修正前の失敗を確認した例で、その他は対象機能の回帰テストとレビューで確認した。

- 言語：再起動時に初回セットアップ言語へ戻るAppテストが失敗し、保存した現在の言語を優先して通過した。
- 旧DB：過去バージョンの移行と未知の列の保持テストが失敗し、構造確認を伴う移行と安全な拒否で通過した。
- 科目／下書き：未実装APIのコンパイルエラーと、科目の検索・作成／同じ下書きの再開テストの失敗を確認した。実装後に対象テストが通過した。
- 過年度償却：後年計上済み資産の取消年度への再計上テストが失敗した。年ごとの累計上限を含む計算へ修正して通過した。
- 旧科目：グローバルで停止された現金科目を一帳簿だけで再有効化するテストが失敗した。帳簿別利用可否へ移す処理で通過し、別帳簿は停止を維持した。
- 復元：ロールバック後のcleanup失敗を再試行するテストが失敗した。ロールバック完了をcleanup前に記録し、その後の書込を再試行で失わないことを確認した。
- 全体確認で、共通化した科目検証のメッセージが既存の下書きエラーテストを壊した。適切な日本語のエラーへ修正し、同じ拒否動作を維持して通過した。
- 復元の排他制御：未実装の接続ゲートと、復元中の画面ロックを求めるテストでREDを確認した。実スレッドを使う待機中の書込拒否・CSV公開順、復元の中断と再開、画面操作の禁止と失敗時解除のテストが通過した。

## 全体検証

全修正後の確認：

- `bun run test:coverage --maxWorkers=4`：21ファイル、162テストが通過。statements 83.02%、branches 80.81%、functions 83.36%、lines 87.52%。既存の80%閾値は変更していない。
- `bun run lint`：通過。
- `bun run build`：TypeScript型検査と本番ビルドが通過。初期JSチャンクを縮小し、決算・証憑・設定・元帳・試算表を別チャンクにした。
- `cargo test --offline --manifest-path src-tauri/Cargo.toml`：107テストが通過。
- `cargo clippy --offline --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`：通過。
- `cargo fmt --manifest-path src-tauri/Cargo.toml --check`：通過。
- `git diff --check`：通過。

Rustビルド等と同時に走らせた全体UI試験では、既存の決算画面テスト1件が5秒の制限で時間切れとなった。対象の単独実行は5件すべて通過し、並列数を4へ抑えた全体カバレッジ試験でも162件が通過した。テストの制限時間やカバレッジ閾値は緩和していない。

## 10万件の性能確認

通常データを変更せず、新規ファイルに10万仕訳・20万明細を生成した。Windows上のreleaseビルド、単一回の代表値であり、性能保証ではない。

```text
cargo run --release --offline --manifest-path src-tauri/Cargo.toml --example generate_performance_database -- ./performance/improvements-20261001.sqlite 100000
```

| 項目 | 結果 |
|---|---:|
| 10万仕訳の生成 | 14,474 ms |
| DB本体 | 159,870,976 bytes |
| 仕訳帳の先頭100件（全件数も取得） | 14 ms |
| 現金元帳の先頭100件（全件数も取得） | 478 ms |
| 試算表の集計 | 1,242 ms |

デスクトップアプリの総RAM 300MB以内、Linux実機、ネイティブダイアログの実画面操作、OSの強制停止や電源断は今回の検証では未測定。障害回復はSQLiteと実ファイルを使ったテストで状態と失敗を再現して検証した。

本番CSPは自己オリジンのスクリプト・スタイル等とTauri IPCに制限し、外部フレーム・object・フォーム送信を禁止している。開発用CSPだけViteのインライン前処理とローカルHMRを許可する。
