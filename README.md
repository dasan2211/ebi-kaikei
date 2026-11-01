# EBI Kaikei

Phase 4の消費税、固定資産・減価償却、棚卸・売上原価、証憑については [docs/phase-4.md](docs/phase-4.md) を参照してください。Phase 3のバックアップ、CSV取込、10万件性能試験については [docs/phase-3.md](docs/phase-3.md) を参照してください。

個人事業主・小規模事業者向けの、ローカルファーストな複式簿記デスクトップアプリです。React UIからデータベースへ直接接続せず、用途別のTauriコマンド、Rustアプリケーション層、会計ドメイン、SQLiteリポジトリを順に通します。

「AI・テキスト入力」では、JSON／仕訳CSVの貼り付け、ローカルMCP連携、OpenAI互換APIによる入力補助を利用できます。請求書パスから証憑を関連付ける候補も作れます。候補を検証して下書きとして保存し、確定は仕訳帳から行います。[設定と使い方](docs/assisted-input.md)を参照してください。

事業所得と雑所得は独立した帳簿として切り替えられます。仕訳には必ず帳簿IDを付け、勘定科目の利用可否と集計・帳票は帳簿単位で扱います。バックアップ・復元は全帳簿と証憑を含むデータベース全体を対象にします。

## アプリとして起動する

### 1. 開発環境を準備する

共通で次のツールが必要です。

- [Bun](https://bun.sh/docs/installation)（このプロジェクトでは `package.json` で Bun 1.3.14を指定）
- [Rust stable](https://www.rust-lang.org/tools/install) と Cargo
- Git

インストール後、ターミナルで利用できることを確認します。

```text
bun --version
rustc --version
cargo --version
```

Windowsでは、さらに次の環境が必要です。

- Microsoft C++ Build Toolsの「C++によるデスクトップ開発」ワークロード
- Microsoft Edge WebView2 Runtime

LinuxではWebKitGTKなどのシステムパッケージが必要です。Debian／Ubuntuの場合は次のように導入できます。

```bash
sudo apt update
sudo apt install libwebkit2gtk-4.1-dev \
  build-essential \
  curl \
  wget \
  file \
  libxdo-dev \
  libssl-dev \
  libayatana-appindicator3-dev \
  librsvg2-dev
```

ほかのLinuxディストリビューションについては、[Tauri 2のPrerequisites](https://v2.tauri.app/start/prerequisites/)を参照してください。

### 2. 依存関係をインストールする

プロジェクトのルートディレクトリで実行します。

```text
bun install --frozen-lockfile
```

依存関係を更新する場合だけ `bun install` を使用し、更新された `bun.lock` の内容も確認してください。

### 3. デスクトップアプリを起動する

```text
bun run tauri dev
```

実利用の前に、通常の会計データと分離して試す場合は次を使います。

```text
bun run dev:test
```

`manual`というテストプロファイルで起動し、SQLite・証憑・バックアップの既定保存先とWebViewの設定を通常利用から分離します。画面上部にテスト利用中の表示とデータベースの保存先が出ます。テストデータは終了後も残るので、再起動して確認できます。別のプロファイル名を使う場合は `bun run tauri dev -- -- --test-profile sample` とします。

同じ保存先を使うアプリの二重起動は、DBを開く前に拒否します。自動バックアップの状態・最終成功日時・失敗は各画面の上部で確認できます。自動バックアップは設定画面で有効にしてください。

Viteの開発サーバーとRust側がビルドされ、EBI Kaikeiがデスクトップウィンドウとして起動します。通常は `bun run dev` を別ターミナルで実行する必要はありません。終了するときは、起動したターミナルで `Ctrl+C` を押します。

初回起動時は、次の流れを確認できます。

1. 日本語または英語を選択する（言語を選ぶまで通常画面には進めません）。
2. 選択言語に対応した初期勘定科目が作成される。
3. 画面上部の帳簿セレクターで「事業所得」と「雑所得」を切り替える。
4. 「仕訳を入力」の「かんたん入力」では、「経費・カード代金を支払った」「売上が発生した」「貸し借り」の3つから取引を選び、支払・入金方法や金額を入力して下書きまたは確定仕訳として保存する。「貸し借り」では、債権回収、債務支払い、貸付、借入、クレジットカード代金の引き落としを入力できる。カード代金の引き落としは「経費・カード代金を支払った」からも入力できる。複合仕訳は「複式入力」を使用する。
5. 「勘定科目」で科目を検索・追加・編集し、帳簿ごとの表示名と利用可否を設定する。
6. 「決算・税務」で消費税集計、減価償却、棚卸調整を行う。
7. 「証憑」で仕訳に領収書・請求書のファイル、または保存要件を満たす外部保管先URLを関連付ける。

会計データはOSのアプリデータ領域にあるSQLiteへ保存されます。初回セットアップをやり直す目的でデータベースを削除すると、保存済みの会計データもすべて失われるため注意してください。

仕訳帳から下書きを再開し、同じ仕訳を編集・確定・削除できます。編集中の画面移動や終了には未保存内容の確認があります。元帳・試算表・消費税集計は下書きを除き、元仕訳と逆仕訳の両方を含めて計算します。

設定画面では帳簿・年度ごとの会計期間を締められます。下書きが残る年度は締められません。締めた年度への仕訳入力、訂正、削除、CSV取込、減価償却、棚卸計上は拒否され、再開すると編集可能になります。

今回の改善範囲と検証結果は [docs/testing/project-improvements.tdd.md](docs/testing/project-improvements.tdd.md) にまとめています。

## テストとコードチェック

Windowsでは、非表示の実WebView2とTauri IPCを使って保存・再起動・訂正・取消・証憑付き復元を検証できます。

```text
bun run test:native
```

固有のテストプロファイルを `test-results/native-smoke/` 内に作成し、通常の会計データにはアクセスしません。既存の同プロジェクトのViteを再利用し、検証で起動したアプリ・サーバーは終了時に停止します。結果とログは同ディレクトリに残ります。[実利用前の修正と検証記録](docs/testing/readiness.tdd.md)を参照してください。

ボタンの潰れ、文字のはみ出し、操作領域の重なり、不自然な改行は実ブラウザで検証します。

```text
bunx playwright install chromium
bun run test:layout
```

日本語・英語の主要画面とダイアログを、最小幅960pxから1440pxまで確認します。テスト用データを使うため、保存済みの会計データにはアクセスしません。起動済みのViteを再利用し、テストが起動したサーバーと非表示ブラウザは終了時に停止します。失敗時の寸法と画像は `test-results/` に保存されます。

一部だけ確認する場合は、例えば `bun run test:layout --project=en-960 --grep "template journal"` を使えます。検証内容の詳細は [レイアウト回帰テスト](docs/testing/layout-regression.md) を参照してください。

フロントエンドの単体・コンポーネントテストを実行します。

```text
bun run test
```

TypeScript／Reactコードのlintを実行します。

```text
bun run lint
```

Rustのドメイン、SQLiteマイグレーション、帳簿分離のテストを実行します。

```text
cargo test --manifest-path src-tauri/Cargo.toml
```

フロントエンドの型チェックと本番ビルドを実行します。

```text
bun run build
```

変更した範囲の型検査・lint・対象テストから確認してください。会計処理や保存処理を広く変更した場合は、上記の全体検証と `bun run test:coverage`、`cargo clippy --all-targets -- -D warnings` も実行してください。

## 配布用アプリをビルドする

インストーラーを含むTauriの配布物を生成します。

```text
bun run tauri build
```

成果物は通常、`src-tauri/target/release/bundle/` 以下のOS別ディレクトリに出力されます。フロントエンドだけを検証する `bun run build` とは用途が異なります。

現在の範囲とユーザージャーニーは [docs/phase-1.md](docs/phase-1.md) を参照してください。

UI翻訳の追加方法は [docs/i18n.md](docs/i18n.md) を参照してください。
