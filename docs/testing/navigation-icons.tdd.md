# ナビゲーションアイコンの検証記録

## 受入条件

- サイドバーの10画面、ホームの8操作、ヘッダーの画面表示に用途に合うSVGアイコンを表示する。
- 同じ画面には同じアイコンを使い、ホームは家、仕訳入力はペン、帳簿は本、試算表は天秤、設定は調整つまみなどで区別する。
- 文字ラベルとボタンのアクセシブル名を維持する。装飾SVGは読み上げとTab移動の対象にしない。
- 年度移動・ヘルプをアイコンにしても、ラベル・キーボード操作・無効状態を保つ。
- 日本語・英語、幅960・1280、明暗テーマで、アイコンとボタン名が収まる。ホームのボタン名は2行以内とする。
- 外部画像・フォント配信を使わず、必要なアイコンとライセンスをアプリへ同梱する。

## REDとGREEN

1. `0fb3774` でアイコン未実装のREDを保存した。AppShellとDashboardPageの10テストが実行され、SVGが存在しない5ケースが失敗、既存5ケースが成功した。
2. `77fd65a` でLucide React 1.72.0を固定して採用した。単体・翻訳テスト16件が成功し、TypeScript検査とViteビルドも成功した。対象3ファイルのカバレッジは文98%、分岐88%、関数95.45%、行97.87%で、既存の80%基準をすべて満たした。
3. 実画面確認で960幅のホームが狭く、ラベルが縦に折り返されることを確認した。`c55cdc5` で追加のREDを保存した。日本語960幅・ダーク・明朝体の1ケースで「仕訳を入力」が5行になり、2行以内という条件に失敗した。
4. ボタン欄のコンテナー幅が36rem以上のときだけ2列にする修正後、関連ヘッドレス12ケースが成功した。日本語・英語、幅960・1280のアイコン8ケースと既存ホーム・ヘルプ4ケースを含む。

最初の型検査でテスト側にPlaywright用の `exact` オプションが混入していることを確認し、Testing Libraryの対応するAPIへ修正した。最初のカバレッジ実行は分岐78%だったため、年度の上限・下限で無効な操作を拒否するケースと、設定画面を選択中のケースを追加して88%になった。基準の引き下げやテストの除外は行っていない。

ブラウザー検証は `playwright.config.ts` の `headless: true` で実行した。スクリーンショットで日本語960幅・ダークと英語1280幅・ライトを確認し、レイアウト修正後は日本語960幅も再確認した。

## 配布と再実行

Lucideの必要な14種類を静的importで使用する。導入前後の主JavaScriptは456.38KBから462.78KB、gzipでは135.34KBから137.90KBになった。ライセンスはパッケージの全文を `public/licenses/lucide.txt` に保存し、パッケージ・public・ビルド後のファイルのSHA256一致を確認した。

```sh
bun run test:coverage -- src/components/AppShell.test.tsx src/pages/DashboardPage.test.tsx src/i18n/i18n.test.ts --coverage.include=src/components/AppShell.tsx --coverage.include=src/components/NavigationIcon.tsx --coverage.include=src/pages/DashboardPage.tsx
bun run test:layout --project=ja-960 --project=en-960 --project=ja-1280 --project=en-1280 --grep 'navigation icons|dashboard and help'
bun run build
bun run lint
```

会計処理・バックアップ・Rustコマンドは変更していない。
