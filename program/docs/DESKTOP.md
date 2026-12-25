# デスクトップ版の作り（版 4.0.0・画面は版 5.0.0 から GPUI）

版 3.8 までは Python の Flask がポート 5050 で画面と API を出し、ブラウザで開いていた（run.bat が Python と部品を探し、
無ければ社内のプロキシを通して pip で入れていた）。版 4.0.0 からは、exe（Rust）がすべてを受け持つ。
版 4.14.0 までは画面を WebView2（Tauri。`program/app/static` の HTML・JS・CSS）で描いていた。版 5.0.0 から画面も Rust（GPUI。GPU で描く）になり、
WebView も要らない。

| 受け持ち | 中身 |
|---|---|
| 画面（`desktop/ui/src`。GPUI） | 問い合わせ（`api.rs`）・開いているロットの状態（`model.rs`）・枠組み（`shell.rs`）・各部（`views/`。1 ファイル 1 機能）・色と部品（`theme.rs`・`widgets.rs`）・この PC の覚え（`prefs.rs`。`%LOCALAPPDATA%\DefectTrace\ui-prefs.json`。無いときは、版 4.x の WebView2 が覚えていた localStorage〈`%LOCALAPPDATA%\local.defecttrace.desktop\EBWebView`〉を 1 回だけ引き継ぐ。読み手は `desktop/src/webstore.rs`） |
| 窓（`desktop/ui/src/exe/`） | 起動と起動画面・1 つだけ起動（`single.rs`）・画面の問い合わせを関数で受ける（`native.rs`）・更新と配布（`updater.rs`）・ショートカット・自己診断（`selftest.rs`） |
| 中身（`desktop/src/lib.rs` の下） | `.dat`（`dat.rs`）・XML（`xml.rs`）・ロット（`lot.rs`）・画像（`images.rs`・`cab.rs`・`thumb.rs`）・転写とピッチ（`analysis.rs`）・表示項目（`pins.rs`）・問い合わせ（`app.rs`） |

画面は問い合わせ（`/api/…`・`/thumb`・`/img`）を HTTP ではなく関数で直接呼ぶ（答えの形は版 3.8 から同じ JSON。正解データの突き合わせがそのまま効く）。
ポートを開かないので、プロキシ・ポートの取り合い・古いサーバーの残りが無い。

`program/app/static/index.html` は画面の部品ではなく配る形の目印（版 4.x の窓がこのファイルで配る形を見分けて取り込むので、消さない）。
中に画面の印 `dt-screen` があり、版 5 の窓はそれを確かめてから画面を開く（無い版は開かず、入れ替えた直後なら前の版へ戻す）。

画面の撮影: `cd desktop && cargo run -p defecttrace-ui --example shoot -- <出力> [--scenes 場面,…] [--sizes 1728x1152,…]`
（窓を出さずに描いて PNG。試験のロットを開いた状態から、各部の `scenes()` が作る状態を撮る。窓だけが答えること〈更新・配布・ショートカット〉は
`desktop/ui/examples/fake.json` の作り物の答え）。

## 版 3.8 と同じ答えか

作業用の道具（`cargo xtask fixture`。`desktop/xtask/src/fixture.rs`。版 4.8.0 までは Python の `fixture_lot.py` で、同じバイトを作る）が検査計の形（`.dat`・Shift_JIS の XML・MSZIP の CAB・8 ビットの BMP）を真似た試験のロットを毎回同じに作り、
正解データを作る道具（`program/tests/make_golden.py`。版 5.0.0 の後に外した。中身は `git show eda89f9:program/tests/make_golden.py`）が、版 3.8 の Flask 版（git の履歴から取り出す）に 106 の問い合わせをして正解データ（`desktop/tests/golden.json`）を作った。正解データは固めた物で、作り直さない。
`desktop/tests/golden.rs` が Rust の答えと突き合わせる（数は 1e-9 の差まで）。違えたのは次の 2 つだけ:
- COND*.xml が `wavedata/cond` の下だけにあるロットでも分類名を読む（版 3.6 の README の約束。版 3.8 は読めていなかった）
- `/api/status` に縮小画像の進み（`thumbs`・`thumbs_total`・`named`）を足した

## 画像の読み込み（7 案を測り、別のエージェントが採点して決めた）

決め方の記録: `program/tools/proposals/2026-10-26-image-loading.md`・`.json`。測る道具: `desktop/examples/imgbench.rs`（案）・`openbench.rs`（作った物）。

- 名前は CAB の頭だけを読んで先に出す（開いた瞬間に全部のカードの枠と数）
- CAB は exe の中で 1 回だけ読み、伸ばしながら縮小画像を作る（expand.exe を起こさない・原寸をディスクへ書かない）
- 縮小画像は画面の並びの順に、PC の芯の数だけ並べて作る。いま開いたロットが先・画面が欲しがった CAB は最優先へ割り込む・2 つ以上前に開いたロットの残りはしない
- 作業場所には縮小画像だけを書く（`%LOCALAPPDATA%\DefectTrace\cache`。新しいロットから `cache_keep_lots` 個）
- 原寸は開いたときに CAB をメモリで伸ばし、最近の CAB を `memory_mb`（既定 160MB）まで覚える
- 読めない形の CAB（Quantum など）は、Windows の expand（ほかは cabextract）で読む

## 設定（`%LOCALAPPDATA%\DefectTrace\config.json`）

無ければ配る物の `program/config/config.json` を写して作る。版 3.8 の config.json の項目はそのまま使える（`port` は使わない）。足した項目:
`update_source`（更新の置き場）・`release_users`（配布できる人。空ならだれでも）・`memory_mb`・`workers`（0 = 芯の数）。
表示項目（`pins.json`）も同じ場所に置く（版 3.8 の pins.json を写せばそのまま使える）。

**壊れたとき**（`desktop/src/keep.rs`）: 利用者の決めた物（`config.json`・`pins.json`・`filters.json`・`ui-prefs.json`・`classes.json`・`scales.json`・`lot-marks.json`・`housekeep.json`・`sources.json`）は、
読めたとき・書いたときに控えを `backup\<名前>` に置き、壊れていたり消えていたりしたら控えで続ける（初めからにするときは控えも消す）。壊れた物は消さず `backup\<名前>.broken-<日時>` へ移す（新しい 5 つまで）。
人が直す `config.json` はその場に置いたまま、何行目かを画面の帯で知らせる（直して開き直すと反映される）。

**異常終了（panic）**（`desktop/src/guard.rs`）: 画像 1 枚・問い合わせ 1 回の仕事の中で受け止め、窓は続ける。場所と理由は `logs\desktop.log` の `PANIC` の行に残る。

## 品質と作業実績のデータ元（`desktop/src/quality/`。版 5.10.0）

「⚙ 設定」の「データ元」で、読み込むデータごとに扱いを決める（決めた物は `sources.json`。無ければ `config.json` の `quality` を引き継ぐ）。

- **品質**: 「品質異常」の一覧と、画像を見る所の品質の欄に出す。**実績**: 「作業実績」の一覧と、ロットごとの設備の履歴に使う。
- 登録のしかたは 2 つ: 1 つのファイル／フォルダと名前の決まり（`実績_*` の `*` が設備の名前。何十ファイルでも 1 件の登録で済む）。
  読めるのは Parquet と SQLite。同じ名前の両方があれば Parquet を使う。工程のまとまりは「名前: 設備の書き方」の並びで、書いた順が通る順。
  既定の分け方は `source.rs` の `GROUPS`（鋳造〜外注と、撤去済み・稼働停止中の 8 つ・41 台）。
- 共有のファイルは作業場所へ写してから読む（`mirror.rs`。元が変わったときだけ、1 ファイルを 1 度だけ開いて写し直す。一覧・索引・値は写しだけを読む）。
- **ロット表を待たせない**: 表が値を読み始めるまでは手元の索引だけで答え（`/api/history` の `hold`）、共有の実績はその後に裏で写す。
  画面が待っている読みがある間は、裏の写しを 1 本ずつにする（`mod.rs` の `Front`）。ロットNo は表に読んだ値を使い、表に無い分だけを後から読む。
  `xvfb-run -a cargo run --release -p defecttrace-ui --example tablebench` で測る（1,500 ロット・38 設備 × 3 万行・共有の往復 8 ms の作り物。2026-12-25）:
  1 画面目の値がそろうまで 初めて 3.7 → 0.7 秒・次の起動 3.2 → 0.1 秒、画面の止まりの合計 9.5 → 0 秒。
- 履歴（`history.rs`）は、実績の行からロット番号・設備・作業開始・作業終了だけを作業場所の `quality/history.sqlite3` に写した索引で引く。
  ロット番号・作業開始などの列は名前と中身から見分け、外れるときは「データ元」で決める。番号は年で一周することがあるので、
  検査の時刻に近いひと続き（作業の間が 30 日より離れたら別のロット）だけを採る。
- 速さは `cargo run --release -p defecttrace-desktop --example histbench` で測る（本物のフォルダは `--folder`・`--pattern`）。
  38 設備 × 10 万行（89 MB）で、初めての索引 15 秒（裏で作り、できた分から使える）・次の起動の確かめ 0.02 秒・1,000 ロットの履歴 0.07 秒（2026-12-25）。
