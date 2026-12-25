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

## 画像を見る画面の、画像より上に出す物（16 案を 3 回に分けて採点し、案 L に決めた）

決め方の記録: `program/tools/proposals/2026-12-25-main-top.json`。作り: `desktop/ui/src/views/topbar.rs`。上の高さを画像に返すため、効く相手のそばに分けて置く:

- いつも見せる: 開いているロットの札（`LotCard`。名前・送り・サマリ・確認の印・確認済にして次へ）は左の木の上。木を出していない・たたんだ配置と、
  木の欄に余りが無い配置（MAP なども同じ欄に積む「左と中央」など）では、中央の道具の上の 1 段（札がほかのブロックを縮めない）。
  サマリはいつも全部並べ、入らない分は折り返す（中央では、右に全部入れば 1 段・入らなければ次の段にまとめる）。
  余りは窓の高さでなく欄の中身で決める（`shell.rs` が `set_room` で知らせる）。札の高さは、木を縮めずにおもにほかのブロックから取る（`layout::card_room`）
- いつも見せる: 中央の道具の 1 段（`TopBar`。見方・画像の種類・絞り込み・印刷・まとめ）と、一覧の見出しの行（`Tune`。並び・列）。見出しの行は送っても残り、いま見ている CAB・グループの名前になる
- 要るときだけ: 使っている絞りの札（絞っている間）・画像の下の項目の置き場（項目を運んでいる間）
- 小窓: 画像の下の項目（「画像表示 ▾」）・登録した条件
- 詰め方は窓の幅でなく、その欄が実際に取れた幅で決める（`widgets::measure`）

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
- **ロット表を待たせない**: 共有の実績は、表の値が全部そろってから裏で写す（それまでは手元の索引だけで答える。`/api/history` の `hold`）。
  写している最中に次の範囲を選んだときは、写しは 1 MB ごと・索引作りは 4,096 行ごとに手を止め、画面が待っている読みが済んで 0.7 秒静かになるまで
  待つ（`mod.rs` の `Front::rest`）。決まった間に裏で聞く物（心拍など）と先読みは、待っている読みに数えない（`app.rs` の `BEHIND`）。
  範囲を選び直したら、前の範囲のロットの読みは途中でやめる（`lotlist.rs` の `Turn`。問い合わせに `turn` を付ける）。
  `xvfb-run -a cargo run --release -p defecttrace-ui --example tablebench` で測る（共有の遅さを真似た作り物。数の意味は道具の頭）。
  1,000 ロット・38 設備 × 6 万行（233 MB）・往復 8 ms・線 30 MB/秒で、20 ロットの日を選んでから値がそろうまで（2026-12-25。版 5.10.1 → 5.10.2）:

  | とおり | 5.10.1 | 5.10.2 |
  |---|---|---|
  | ロット表に替えて 2 秒後に日を選ぶ（前の範囲の読みが残る） | 2.6 秒（往復 594） | 1.4 秒（往復 305） |
  | 実績を写している最中に次の日を選ぶ | 1.8 秒（写しが 17 MB 割り込む） | 1.3 秒（0 MB。実績なしと同じ） |

  前の版と比べるときは、作業ツリーごとに元のファイルへ `touch` してから組む（組み立て先を共にすると、もう一方の部品が混ざる）。
- 履歴（`history.rs`）は、実績の行からロットを見分ける 4 つの値・設備・作業開始・作業終了だけを作業場所の `quality/history.sqlite3` に写した索引で引く。
  列は名前と中身から見分け、外れるときは「データ元」で決める。
- **ロットの突き合わせ**: ロット番号だけでは 1 年のうちに同じ番号が重なるので、4 つがそろう物だけを同じロットとみなす（`history.rs` の `MATCH`）。

  | 検査計データ | 実績 |
  |---|---|
  | ロットNo | ロット番号 |
  | 検査番号 | 検査番号 |
  | 材質 | 製造材質 |
  | 調質 | 製造調質 |

  比べる前に、全角と半角・大文字と小文字・数の頭の 0 をそろえる（`mark_key`）。どちらかに列や値が無い項目は比べない（無いことは、違うことではない）。
  そのうえで、検査の時刻に近いひと続き（作業の間が 30 日より離れたら別のロット）だけを採る。
  番号も時期も合うのに検査番号・材質・調質が違って外した物は、ロット表に「鍵が違う実績 n ロット」と違った値の例を出す
  （別のロットなら正しい。書き方の違い〈A5182 と 5182 など〉なら、ここで気づける。書き方を推し量ってそろえることはしない）。
- 速さは `cargo run --release -p defecttrace-desktop --example histbench` で測る（本物のフォルダは `--folder`・`--pattern`）。
  38 設備 × 10 万行（89 MB）で、初めての索引 15 秒（裏で作り、できた分から使える）・次の起動の確かめ 0.02 秒・1,000 ロットの履歴 0.07 秒（2026-12-25）。
