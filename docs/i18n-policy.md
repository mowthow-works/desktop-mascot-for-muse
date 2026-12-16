# 多言語対応（Issue #105）対応方針

2026-12-16 決定。Gemini の現状調査メモ（Issue #105 コメント）とラッキーのレビューを踏まえた方針。

## 順番

- Phase 1: i18n 基盤＋UI 英語化＋`quotes.en.json`＋アダプタ英語 UI 対応
- Phase 2: TTS 多言語化（`speech.cpp` への `qwen3-tts` 追加＋`tts.language`＋英語チャンク分割）
- Phase 3: STT 多言語化（`stt.language` 受け渡し＋内蔵 `speech.cpp` `qwen3-asr` 統合）

## Phase 1 の範囲

- 全部を一度にやらない。まずトレイ・吹き出し・設定の主要導線を英語にし、細部は後追い
  - 理由: `settings.html` 約414行、`main.js` 約501行、`settings.js` 約465行、
    テストの日本語アサート約190箇所を一度にやると長期戦になる
- アダプタの英語 UI 対応は Phase 1 の必須条件
  - `muse_adapter.js` の日本語前提（`自分:` / `リンク済み` / `リセットされます` / `無料プラン`）を解消
  - 英語 UI の Muse / Gemini 実機で DOM 検証する（Computer Use でラッキーが確認）
  - アダプタは `statusText` ではなく `statusCode` を返し、フロント側 i18n で表示文言へ変換する

## 感情表現と言語

- 英語版は、マスコットの絵は感情表現をしつつ、音声は通常運転でよい（2026-12-16 本人）
  - 枠の光と感情パーツは言語に依存しないため、看板は残る
  - タグ解釈層は全エンジン共通。音声側だけ、エンジンごとに効く範囲が違う
  - `qwen3-tts` 系では感情タグをストリップし、絵側の感情表現は維持する

## TTS / STT

- TTS 本命: 内蔵 `speech.cpp` での `qwen3-tts-0.6b` / `1.7b` 解禁
  - 日・英・韓含む10言語。`language` は明示指定（UI ロケール連動を既定）
  - `irodori` 系（参照音声・Voice Design・感情タグ）と `qwen3` 系（プリセット話者）の機能差を UI で分岐
- STT 本命: 内蔵 `speech.cpp` での `qwen3-asr` 統合
  - 外部 `LocalSTTBridge` 導入が不要になり、海外ユーザーの導入障壁が下がる
  - 先行対応として外部ブリッジへの `stt.language` 受け渡しも可
- 言語は自動判定に任せず、UI ロケール連動または明示指定を基本とする

## テスト

- 英語テストは本人ができないため、ラッキーが担当する
  - 英語 UI の DOM 検証と文言確認は Computer Use で実機確認する
  - テスト実行時はロケールを明示固定（`ja` 既存テスト維持＋`en` 切替スモークテスト）

## Gemini 調査結果（2026-12-16、Issue #105 コメント）

## 現状コード（v2.0.0）調査メモ：修正箇所・技術的課題・TTS/STT 多言語対応

> **前提アップデート**: Issue 起票時点では「speech.cpp 移行は検討中」でしたが、現行 v2.0.0 では `speech.cpp v0.17.0` ベースの内蔵音声基盤（`speech_core.rs` / `speech_host.rs`）がすでに実装済みです。

### 1. 修正箇所の洗い出し（将来の韓国語等への拡張前提）

- **i18n 基盤・設定**
  - `src-tauri/src/lib.rs` (`GadgetConfig`): `locale`（`"auto"` / `"ja"` / `"en"` 等）を追加。OS 言語判定と、変更時の全ウィンドウ＋トレイ同期
  - `src/i18n.js`（新規）: ロケール別辞書（`ja.json` / `en.json` 等）と `t(key, params)`・`data-i18n*` 一括適用
  - `src-tauri/src/i18n.rs`（新規）: Rust 側（トレイメニュー、ウィンドウタイトル、OS 通知、エラー文言）用の軽量辞書
- **フロントエンド UI**
  - `src/index.html`（日本語約 57 行）: ヘッダー、ツールチップ、クイック入力欄、マイクモードバッジ等
  - `src/settings.html`（日本語約 414 行）: 3 タブ全体のラベル・説明文＋表示言語 / TTS・STT 言語設定 UI の追加
  - `src/main.js`（日本語約 501 行）: 吹き出しシステム文言、アップデート通知、TTS/STT ステータス、ショートカットチップ、ライブセリフ生成プロンプト（`buildLiveQuotesWakePrompt`）
  - `src/settings.js`（日本語約 465 行）: 動的ステータス、バリデーション、Voice Design 案内・進捗、リップシンク画像編集プロンプト
- **Rust バックエンド**
  - `src-tauri/src/lib.rs`: トレイメニュー（7293〜7385 行付近）と動的 `set_text()` 更新、初回 `quotes.json` シード処理（`ensure_avatar_seeds_in_dir`）、TTS/STT/MCP エラー文言
  - `src-tauri/src/tray_icon.rs`: `format_tray_tooltip` / `format_tray_menu_header`（`⚠ [要確認]` 等）
  - `src-tauri/src/provider.rs`: `settings_window_title`（`- 設定`）、`default_avatar_name`（`"ラッキー"`）
  - `src-tauri/src/speech_core.rs` / `speech_host.rs`: 許可モデル拡張・エラー文言・VRAM 警告
  - `src-tauri/src/safety.rs` / `mcp_server.rs`: レート制限・チャレンジ検知・MCP ツール説明文
- **WebView アダプタ**
  - `src-tauri/src/adapters/muse_adapter.js` / `gemini_adapter.js`: 英語 UI DOM 対応、`statusText` / エラー `reason` の脱日本語ハードコード
- **アセット・インストーラー・テスト**
  - `src-tauri/assets/avatars/plugin/quotes.json`: 英語デフォルト（`quotes.en.json` 等）を追加
  - `src-tauri/tauri.conf.json`: NSIS `languages` は `["Japanese", "English"]` 設定済み（`displayLanguageSelector` の要否や将来の `Korean` 追加を確認）
  - `tests/`: 日本語文言を直接アサートしている箇所の調整（`mascot.spec.js` 約 80 箇所、`main_logic.test.js` 約 73 箇所、`session_bridge.test.js` 約 24 箇所、`docs_sync.test.js` 約 15 箇所、Rust 単体テスト）

### 2. 技術的な課題

1. **Rust ⇔ 複数ウィンドウ間のロケール同期とエラー翻訳設計**
   - `GadgetConfig.locale` を Single Source of Truth とし、OS ロケール判定は Rust 側で一元化。
   - トレイメニューは Rust 側辞書で動的 `set_text()` 更新し、画面内エラーはエラーコード化または Rust 側辞書で統一。
2. **英語 UI の Muse / Gemini に対するアダプタの DOM 互換性**
   - `muse_adapter.js` に日本語前提が残存（`自分:` / `アシスタントメッセージ:`、`リンク済み`、`リセットされます`、`無料プラン`）。英語 UI 実機での DOM 検証が必要。
   - アダプタからは日本語 `statusText` ではなく `statusCode` を返し、フロント側の `i18n` で表示文言へ変換する設計へ寄せるのが望ましい。
3. **TTS テキスト前処理・チャンク分割の日本語前提（`src/main.js`）**
   - `splitTextIntoTtsChunks` が英語ピリオド `.` で分割しない（小数点・略語に配慮した文分割が必要）。
   - 文字数基準（先頭 24 / 通常 50 / 最小 10 文字）が日本語前提のため、非 CJK 言語向けのしきい値調整と結合時スペース補完が必要。
   - `shouldSpeakBubbleText` の日本語文字列マッチ（`送信エラー:` / `」を送信中…`）を `kind` ベース判定へ変更が必要。
4. **既存ユーザーの `quotes.json` 保護とライブセリフプロンプト**
   - 既存環境は上書きせず、新規シード時のみロケール別テンプレートを書き出す。`buildLiveQuotesWakePrompt` もロケール連動（英語は文字数目安を 80〜100 文字程度に緩和）。
5. **テストの日本語文字列依存**
   - テスト実行時はロケールを明示固定（`ja` 既存テスト維持＋`en` 切替スモークテスト）しつつ、脆い文言依存を `data-testid` や状態属性へ移行。

### 3. TTS / STT の英語・多言語対応

#### TTS（対応可：内蔵 `speech.cpp` を活用）
- **内蔵 `speech.cpp` での `qwen3-tts-0.6b` / `qwen3-tts-1.7b` 解禁（最有力）**
  - 同梱済みの `speech.exe` で日・英・韓含む 10 言語・9 プリセット話者・フレーム単位ストリーミングに対応可能。
  - `speech_core.rs` の `ALLOWED_SPEECH_MODELS` と VRAM 見積もりを拡張し、`SpeakRequest` に `language` を追加して worker JSON へ渡す。
  - `irodori` 系（参照音声・Voice Design・感情タグ対応）と `qwen3` 系（プリセット話者・`language` 明示指定・感情タグは確実にストリップ・`1.7b` のみ `instructions` 対応）の機能差を UI/内部で分岐。
  - `setting.json` に `tts.language`（既定: UI ロケール連動、または明示指定）を追加。
- **外部ブリッジ互換**: `lib.rs` の `build_tts_request_json` にオプショナルな `language` を透過送信できるよう拡張。

#### STT（対応可：2 アプローチ）
- **本命：内蔵 `speech.cpp` での `qwen3-asr-0.6b` / `1.7b` 統合**
  - 同梱済みの `speech.exe` で 30 言語対応・`--language` 明示指定が可能。外部 `LocalSTTBridge` 導入が不要になり海外ユーザーの導入障壁が大幅に下がる。
  - 4 GB VRAM 環境（GTX 1650 等）で TTS と競合しないよう、オンデマンド実行や CPU 実行／自動アンロードの設計が必要。
- **先行・併用対応：外部 `LocalSTTBridge` への言語受け渡し**
  - `setting.json` に `stt.language`（既定: UI ロケール連動、または明示指定）を追加し、`POST /stt?language=...` または `X-STT-Language` ヘッダで送信。現行の日本語専用ブリッジ接続時は UI 上で日本語のみ対応と明示。

### 4. 推奨実装ステップ

- **Phase 1**: i18n 基盤＋UI 英語化＋`quotes.en.json`＋アダプタ英語 UI 対応（音声は UI 上で対応言語を明記）
- **Phase 2**: TTS 多言語化（`speech.cpp` への `qwen3-tts` 追加＋`tts.language`＋英語チャンク分割）
- **Phase 3**: STT 多言語化（`stt.language` 受け渡し ＋ 内蔵 `speech.cpp` `qwen3-asr` 統合）
