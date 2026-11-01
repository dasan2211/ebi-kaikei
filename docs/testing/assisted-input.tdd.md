# AI・テキスト入力の検証記録

## 対象と受入条件

| 機能 | 期待する動作 | 主な検証先 |
| --- | --- | --- |
| JSON／CSV取込 | 帳簿を指定して科目コードを解決し、保存前に仕訳と証憑を確認できる | `AssistantPage.test.tsx`、`assisted_input.rs` |
| 確認内容の固定 | 編集すると確認結果を破棄し、保存時は帳簿に結び付いたトークンだけを送る | `AssistantPage.test.tsx`、`assistant.test.ts` |
| 会計データの保護 | 貸借、科目、税区分、会計期間をRustで検証し、確定は行わない | `assisted_input.rs`、`assisted_safety.rs` |
| 重複防止 | 同じsourceIdと内容は同じ結果を返し、内容の変更やCSV入口をまたぐ重複を拒否する | `assisted_input.rs`、`assisted_safety.rs` |
| 証憑の関連付け | 許可した範囲の実ファイルだけをコピーし、途中失敗ではDBと先行ファイルを取り消す | `assisted_safety.rs`、native smoke |
| 復元との競合 | 復元前の確認トークンは、復元終了後も無効のままにする | `assisted_safety.rs` |
| MCP | ローカル認証を通した用途別ツールだけを提供し、無効化後はアクセスを拒否する | `mcp_bridge`の単体テスト、native smoke |
| AI API | 科目・仕訳・証憑を参照して提案を返し、生成だけでは書き込まない | `assistant`の単体テスト、native smoke |
| 日本語・英語UI | 最小幅960pxで入力・プレビュー・MCP設定に重なりやはみ出しがない | 対象Playwrightテスト |

## REDと実装

画面の受入テストを先に作成し、未実装の`AssistantPage`へのimport失敗を確認した後、`514c078`に記録しました。Rustの基本取込テストは`62773a5`に分けて記録しています。画面・IPC・翻訳の実装後に対象テストを通しました。

独立レビューで、復元世代の保持、証憑の途中失敗時の清掃、ブリッジのロック、API応答の解析、Windowsの正規化パス、CSV重複、JSONスキーマ、TLSプロバイダーなどを確認しました。修正後は復元・権限・コピー失敗の回帰テストと、実アプリでの一連の操作を検証しました。最終の読み取りレビューに未解決の指摘はありません。

## 実施した確認

- フロントエンドの型検査、対象ファイルのlint、本番Viteビルド。
- Vitest：画面、IPC、翻訳、ナビゲーション、アプリの関連テスト。入力画面・IPC・翻訳は最終変更後にも対象12件を確認。
- Playwright：`ja-960`と`en-960`の`assisted entry and document proposal review`、2件成功。
- Rust取込：JSON／CSVと科目解決、下書き保存、同一要求の再送、入口をまたぐCSV重複、既存下書きへの証憑追加。
- Rust AI単体7件、MCP単体6件が成功。模擬APIのツール連携、PDF送信の明示許可、TLSクライアント生成、エラーからの秘密情報除去、スキーマ、UTF-8、JSON-RPCのエラー処理とバージョン交渉を確認。
- Rust安全性：復元、ファイル変更、許可取り消し、範囲外パス、ファイル形式、別帳簿、確認事項、sourceId競合、締め済み期間、科目無効化、2件目の証憑保存失敗。Windowsで6件成功。
- 既存の関連Rust回帰テスト：マイグレーション8件、CSV取込10件、会計期間4件、証憑復旧1件、バックアップ9件の計32件が成功。
- `bun run test:native:assistant`：非表示のWebView2から実Tauri IPCとSQLiteを通す検証。3つのシナリオすべて成功。

native検証では、テキスト入力の保存と再送、証憑コピー、MCP認証失敗、二重有効化・無効化、バージョン交渉、stdio経由のプレビュー・保存、無効化後のアクセス拒否を確認しました。模擬Chat Completions APIでは、科目一覧、既存下書き検索、証憑の参照、関連付け候補の作成から保存までを通しています。ファイル内容の送信を許可しない場合に、PDFのBase64をリクエストに含めないことも確認しています。

テストは専用データプロファイルで行い、通常の会計データと実際のAI APIキーは使用していません。実際の提供先への接続は、利用者がモデルとAPIキーを設定して行います。

## 再実行

```text
bun run test -- src/pages/AssistantPage.test.tsx src/lib/assistant.test.ts src/i18n/i18n.test.ts
bun run test:layout --project=ja-960 --project=en-960 --grep "assisted entry"
cargo test --manifest-path src-tauri/Cargo.toml --test assisted_input --test assisted_safety
bun run test:native:assistant
```

Windowsの制限された実行環境で一時領域のrenameが拒否される場合は、`TEMP`と`TMP`をワークスペース内の`test-results/tmp`へ向けて検証します。localhost通信を制限する環境では、模擬APIとブラウザーの検証に通常環境での実行が必要です。

検証で起動したアプリ、接続用プロセス、開発サーバーは検証の終了処理で停止します。既存の同プロジェクトの開発サーバーがあれば再利用し、検証のために起動していないプロセスは停止しません。
