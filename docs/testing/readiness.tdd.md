# 実利用前の修正と検証

2026-10-15。実装確認で挙げた二重起動、入力年度、バックアップ通知、試験用データの分離、CSVの重複取込を修正した。通常利用中のSQLiteや証憑にはアクセスせず、ブラウザのfixtureと一時DB、固有のネイティブ試験プロファイルを使った。

## 保証する動作

| 対象 | 動作 | 検証 |
| --- | --- | --- |
| 保存先の排他 | 永続的なlockfileのOS排他を取得し、復旧・SQLite・WebView初期化より先に同じ保存先の二重起動を拒否する。終了時にOSがロックを解放し、lockfile自体は削除しない | `data_session.rs`の別プロセス・終了・独立保存先のテスト |
| テストプロファイル | `--test-profile NAME`で通常データとSQLite・証憑・既定バックアップ・WebView設定を分離し、画面上部にプロファイル名とDBパスを表示する | session tests、App tests、native smokeの別プロファイル |
| 保存先の検査 | 不正な名前、誤ったオプション、相対root、DB・lockfileの別名リンク、profile/WebViewディレクトリの外部参照を拒否する | session tests |
| 選択年度 | 入力日付のそばに選択年度を表示し、年度外の有効な日付に警告する。意図的な年度外入力は可能 | JournalEntryPage tests、layout tests |
| バックアップ通知 | 保存済みの失敗、実行結果の失敗、IPCエラーを画面共通で表示し、最終成功日時と設定への導線を用意する | scheduler / App tests |
| 状態更新 | 設定保存後に即時再確認し、スケジューラーを直列化する。未実行なら前回エラーを保持し、停止後の応答を無視する | scheduler tests |
| 設定中の編集 | 状態・履歴を更新しても未保存の設定値は保持し、遅れた初回応答でも上書きしない | SettingsPage tests |
| 復元後の画面 | 復元中の移動・終了を止め、成功後の意図した再読み込みだけは終了ガードを通過する | App tests、実設定画面のnative restore |
| CSV再取込 | 同じ帳簿の元仕訳IDと取込元IDをプレビュー時・transaction内で再確認し、全件拒否・ロールバックする。別帳簿への取込は可能 | csv_import tests |
| 通常の終了 | 未保存確認の結果に従ってウィンドウを閉じるため、メインウィンドウに必要な`allow-destroy`だけを追加する | native smokeの実終了とプロセス確認 |

## 起動方法

```text
bun run dev:test
```

既定の`manual`プロファイルはOSのアプリデータ領域の`test-profiles/manual/`を使う。通常利用は従来の`bun run tauri dev`。試験プロファイルを変える場合は次を使う。

```text
bun run tauri dev -- -- --test-profile sample
```

自動検証用の保存先を指定する場合は、`--test-profile`とともに`--test-data-root`へ絶対パスを渡す。実際の保存先はそのrootの`test-profiles/NAME/`になる。`--test-profile=NAME`のような等号形式や不正な指定はエラーにし、通常利用へ黙って切り替えない。試験プロファイルでバックアップ先を手動変更する場合も、試験専用の保存先を選ぶ。

## RED / GREEN

- CSV：手入力仕訳の自己再取込、取込済み仕訳の再出力・再取込、プレビュー、途中での重複の4件が修正前に失敗した。修正後は既存ケースを含め10件成功。
- Session：新しいAPIの未実装でコンパイル失敗を確認し、保存先と別プロセスの排他テストを実装した。Windowsのcanonical path・子プロセス同期のテスト側の修正はREDの根拠には数えない。
- UI：年度文脈、通知、設定の更新、プロファイル表示の10件が修正前に失敗した。追加レビューで、復元後reloadの阻止、no-opでのエラー消去、遅い設定応答の上書きの3件も再現して修正した。
- レイアウト：アプリ本文の外の共通通知を検査していなかったため、文字が切れるボタンを検出するテストを追加して失敗を確認した。通知領域を検査対象に加えた。
- ネイティブ：保存とバックアップは成功したが、実ウィンドウを閉じられず終了待ちが失敗した。実APIの終了確認ハンドラーが`destroy()`を呼ぶのに権限がなかったため、必要な権限を追加して通過した。検証用に終了を要求する`allow-close`はsmoke設定だけに限定した。

REDチェックポイントは`a944115`、`677eff0`、`0608f2b`、`5bb61ba`。最終実装は対応するGREENコミットでまとめる。

## ネイティブ検証

```text
bun run test:native
```

Windowsの実WebView2へlocalhostのCDPで接続し、実Tauri IPCとRust／SQLiteを通す。画面は非表示で、操作に通常データのDBは使わない。Viteの同プロジェクト確認・再利用を行い、起動したプロセスは成功・失敗にかかわらず終了する。プロセス終了を確認してから同じプロファイルを再起動する。

1. 初期設定、確定仕訳と下書きの保存、証憑追加、バックアップ作成。
2. 再起動して保存を確認し、訂正・取消・下書き変更・証憑削除。設定画面の復元ボタンで復元し、余計な終了確認なしでreloadされ、退避バックアップが残ることを確認。
3. 復元後の再起動で、仕訳状態・金額・下書き・証憑IDと実ファイルのSHA-256を再確認。
4. 別プロファイルで初期設定が未完了であり、WebViewのlocalStorageも引き継がれないことを確認。

ログと`latest-result.json`は`test-results/native-smoke/`に残す。Linux実機、配布インストーラー、電源断はこの検証の対象ではない。Windowsのsymlink作成権限がない場合は該当2ケースのリンク作成を実施できないが、hardlink拒否と別プロセス排他は実行する。

## 最終確認

- `bun run test:native`：上記4フェーズ成功。設定画面からの復元、余計な終了確認なしの再読み込み、実ファイル、アプリの終了と再起動を確認。
- `bun run test:layout`：156/156成功。
- `cargo test --offline --manifest-path src-tauri/Cargo.toml`：125件成功。session対象は14件（Windowsのsymlink作成2ケースについては上記制約あり）。
- フロントエンド対象試験：年度警告・共通表示を含む65件成功。その後のレビュー修正と状態整理ではApp・Settings・schedulerの52件成功。
- `bun run test:coverage --maxWorkers=4`：21ファイル・188件成功。statements 84.06%、branches 82.04%、functions 84.57%、lines 88.48%。既存の80%基準は変更していない。
- `bun run build`、`bunx tsc -b`、`bun run lint`：成功。
- `cargo clippy --offline --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`、`cargo fmt --manifest-path src-tauri/Cargo.toml --check`：成功。
- 独立レビュー：プロセスの後片付け、保存先のリンク拒否、バックアップ状態の競合、復元後reload、Tauri終了権限の指摘を修正し、再確認で追加指摘なし。
- 起動したVite・テスト用WebView・排他テストの子プロセスが残っていないことを確認。
