# データベース保存先の変更

## 利用者の操作と受入条件

今回の要望から、保存場所を通常のWindowsパスで表示することと、既存の会計データを引き継いで保存先を変更することを受入条件にした。

- Windowsの長いパスを扱う内部表現を維持し、画面ではドライブ名または通常のUNC形式で表示する。
- 設定画面で空のフォルダーを選び、確認後に次回起動時の変更を予約する。起動中の会計データは動かさず、予約は取り消せる。
- 変更時はSQLiteの整合したスナップショットと、管理している証憑、標準バックアップ、AI設定を引き継ぐ。
- 元のデータを安全用に保持し、既存の移動先データを上書きしない。移動失敗時は元の保存先で継続する。
- 切り替え済みの保存先が利用できないときは、別の場所へ空のDBを作って利用を始めない。

## REDの記録

- `1830eec`: SettingsPageとTauriアダプターの新規6ケースが、保存先選択・予約・取り消しAPIと画面表示の未実装により失敗した。既存43ケースは成功した。
- `fde0afb`: `cargo test --offline --manifest-path src-tauri/Cargo.toml --test data_session database_relocation`で、テストが新たに参照するSessionの保存先予約APIが未実装のためE0599となった。ドライブ・UNC表示の回帰テストも追加した。
- Vitestの一時領域のrename拒否は環境上の失敗として切り分け、`TEMP`と`TMP`をワークスペース内へ向けて実行した結果だけをREDの根拠にした。

## 検証

| 保証すること | 検証 | 結果 |
| --- | --- | --- |
| フォルダー選択、確認の取消、予約、処理中の二重操作防止、失敗表示、予約取消 | SettingsPageとTauriアダプター、翻訳の対象テスト | 52件成功 |
| 日本語・英語で長いパスや予約中の操作がはみ出さない | `test:layout`のsettings対象、ja/enの960px・1280px | 4件成功、headless |
| フロントエンドの型整合性と本番生成 | `bun run build` | 成功 |
| フロントエンドのコードチェック | `bun run lint` | 成功 |
| WAL内の確定済みデータ、保存済み標準／外部バックアップ先、証憑・AI設定・履歴日時の保持、予約後の書込み、失敗時の元データ保持 | `cargo test --offline --manifest-path src-tauri/Cargo.toml --test storage_relocation --test data_session` | 保存先9件・既存のセッション16件成功 |
| Windowsパス表示、空の移動先、バックアップと復元の回帰 | `cargo test --offline --manifest-path src-tauri/Cargo.toml --lib application::backup`、同`application::storage`、`application::relocation` | 10件・3件・2件成功 |
| 有効な復元マーカーと安全用バックアップがある場合の欠落／ゼロバイトDBの復元、旧スキーマの安全用バックアップ | 上記backupテストの復元ケース | 成功、復元後に初期化済みDBを検査 |
| 実IPC・SQLiteを通した保存先変更、再起動後の保存、予約取消、移動先が使用不能になった場合の保持 | `bun run test:native:storage` | 非表示WebView2の3シナリオ成功 |

Rustのハードリンク拒否テストは、制限環境でリンク作成自体が拒否されたため、通常環境で上記25件を実行し直して成功を確認した。通常利用の会計データにはアクセスしていない。

独立レビューで、標準バックアップ先が一時フォルダーを指さないこと、欠落・空DBの新規初期化を防ぐこと、従来のPrepared復元経路と旧スキーマを維持すること、Windowsの書込み可能ハンドルでの同期とUnixのディレクトリ同期順序を確認・修正した。任意の破損した既存DBを削除して復元を強行する処理は追加していない。最終レビューに未解決の重要な指摘はない。

`cargo clippy --offline --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`は、今回変更していない`assistant.rs`、`mcp_bridge.rs`、`assisted_input.rs`にある既存4件（引数数、冗長なパターン、参照のclone、lenとゼロの比較）により失敗した。既存警告を抑止するコード変更は行っていない。Rustの対象テストによるコンパイルと`cargo fmt --check`は成功した。

2026-11-13追記：上記4件を、証憑参照設定の引数整理とRust標準の簡潔な表記への変更で解消した。同じClippyコマンドが警告をエラー扱いにする設定のまま成功し、関連するAI入力補助7件・MCP6件・入力検証2件の単体テストも成功した。警告の抑止設定は追加していない。

Linux実機と物理的な電源断は未検証。Windowsでのファイル書込み・再起動・コピー／設定公開失敗時のロールバックと、Unixのディレクトリ同期の実装順序を検証範囲とした。

SettingsPageとTauriアダプターを対象としたカバレッジは、statements 83.57%、branches 81.37%、functions 82.26%、lines 86.47%。コマンドは次のとおり。

```text
bun run test -- src/pages/SettingsPage.test.tsx src/lib/tauri.test.ts src/i18n/i18n.test.ts --coverage --coverage.include=src/pages/SettingsPage.tsx --coverage.include=src/lib/tauri.ts
```

## 検証の分離

ブラウザーは`headless: true`、ネイティブ試験は`visible: false`と専用テストプロファイルを使用する。通常利用のDBにはアクセスしない。テストで起動したサーバーとアプリは終了時に停止する。

制限環境でlocalhostのテストサーバーが応答しなかったため、その実行で起動したプロセスだけを停止して、同じ非表示設定で通常環境から画面検証を実行した。既存の無関係なプロセスは停止していない。
