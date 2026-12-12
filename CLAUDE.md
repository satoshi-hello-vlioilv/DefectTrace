# CLAUDE.md

このリポジトリで作業するときの決まり（利用者が決めたこと）。中身の作りは「リポジトリの形」、配り方は `program/docs/DISTRIBUTION.md`。

## 返答・報告・解説は、常に日本語で書く

利用者への返答は、どんなに短くても日本語で書く。英語に戻さない。対象は次の全て:

- 返答と解説
- 途中の一言（いま何をしているか）
- 状況報告（CI の結果、PR の状態、定期確認の結果、マージ、exe の配置）
- PR の説明

## リポジトリの形

| 場所 | 中身 |
|---|---|
| `desktop/` | 窓に依らない中身（Rust。`src/lib.rs` の下: 検査データ・画像・解析・画面の問い合わせ `app.rs`・更新と配布 `update.rs`・`distribute.rs`） |
| `desktop/ui/` | exe（Rust・GPUI）。画面（`src/`: 問い合わせ `api.rs`・状態 `model.rs`・枠組み `shell.rs`・各部 `views/`・色と部品 `theme.rs`・`widgets.rs`）と、窓・起動・更新と配布・自己診断（`src/exe/`）・画面の撮影 `examples/shoot.rs` |
| `desktop/examples/` | 測る道具 `imgbench.rs`・`openbench.rs`・`classbench.rs`（仕分けの当たり具合）・`listbench.rs` |
| `desktop/xtask/` | 作る・配る・試すための作業用の道具（Rust。`cd desktop && cargo xtask` で一覧）: アイコンを描く `icon.rs`（作るとき ui/build.rs が呼ぶ）・試験のロット `fixture.rs`・版の管理 `version.rs`・配る ZIP `bundle.rs`・自己診断 `selftest.rs`・本物の窓での更新の通し `verify.rs` |
| `program/app/` | 配る物: 配る形の目印（`static/index.html`。版 4.x の窓が配る形を見分ける。消さない）・名前（`brand.json`）・版と更新履歴（`version.json`） |
| `program/config/` | 配る設定の既定（利用者の設定は PC の作業場所 `%LOCALAPPDATA%\DefectTrace\config.json`） |
| `program/tests/` | 正解データを版 3.8（Flask）から取り出す `make_golden.py`（試験のロットは `cargo xtask fixture`） |
| `program/tools/` | 採点（`ui_score.py`）・採点の記録（`proposals/`）・実データの確かめ（画面の撮影は `desktop/ui/examples/shoot.rs`） |

使う PC には Python も Flask も WebView2 も要らない（exe だけで動く）。作る・配る・試すのも Rust（`cargo` だけ）で、Python は要らない。
Python が残るのは、正解データを版 3.8 から取り出す `make_golden.py` と、採点の集計・実データの確かめ（`program/tools/` の .py）だけ。

## push の決まり

1. **push の前に、手元で型・構文（typecheck）・lint・test をすべて通す（green にしてから push する）。**
   CI で初めて失敗に気づく push はしない。下の「push 前の確かめ」を全部通してから push する。1 つでも落ちていれば push しない。
   文書だけの変更でも同じ。
2. **レビューの指摘は、1 件ずつ直して push しない。まとめて直し、1 回で push する。**
   届いた指摘をすべて直し、「push 前の確かめ」を通してから 1 回だけ push する。

## push 前の確かめ（CI と同じ物を手元で）

リポジトリの最上位で実行する:

```sh
# 1. 型・構文（Python・Rust）
python -m compileall -q program
(cd desktop && cargo build --locked)
# 2. lint（Python・Rust）
ruff check program
(cd desktop && cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings)
# 3. テスト（Rust。中身・窓と画面 ui・作業用の道具 xtask。版 3.8〈Flask 版〉の答えとの突き合わせ tests/golden.rs・版の管理 xtask/tests/repo.rs を含む）
(cd desktop && cargo test --locked)
```

- 型検査の道具（mypy）は入れていないので、Python は構文の確かめで代えている。入れたら差し替える。Rust はコンパイラが型を確かめる。
- Python の試験は無い（残っている Python は道具だけ。1・2 で確かめる）。画面は Rust（版 5.0.0 から。JavaScript は無い）で、本物の窓では自己診断 `desktop/ui/src/exe/selftest.rs` が確かめる。
- CI（`.github/workflows/ci.yml`）も同じ物を流す。ruff と Rust（clippy）は手元と同じ版に留める（ruff 0.15.20・Rust 1.100.1。
  版が上がると決まりが増え、手元で通った物が CI で落ちるため）。上げるときは手元と CI を一緒に上げる。
- `program/app`・`program/config` の中身を変えたら、版を上げて（`program/app/version.json` の version と changelog・`desktop/Cargo.toml`・`desktop/ui/Cargo.toml`）
  `cd desktop && cargo xtask release` で `release` を書き直す（`xtask/tests/repo.rs` が止める）。まだ配っていない版を直しただけなら `--amend`。
- 版 3.8（Flask 版）と答えを変えるときは、変える理由を `program/tests/make_golden.py`（正解データの作り方）と `desktop/tests/golden.rs` に書き、
  正解データを作り直す（`pip install flask pillow` のうえで `python program/tests/make_golden.py desktop/tests/golden.json`）。
  試験のロット（`desktop/xtask/src/fixture.rs`）は、版 4.8.0 までの Python の `fixture_lot.py` とバイトまで同じ物を作る（乱数も Python と同じ。`pyrand.rs`）。
  変えると正解データと合わなくなるので、変えるときは正解データも作り直す。
- 窓（`desktop/ui`。GPUI）を Linux で作る・動かすには X とキー配列と字（fontconfig・freetype）と Vulkan が要る（`libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb-xkb-dev libvulkan-dev mesa-vulkan-drivers libasound2-dev libfontconfig1-dev libfreetype-dev pkg-config xvfb`）。
  画面の撮影の日本語の字は IPA フォント（`fonts-ipafont`。`DT_UI_FONT` で替えられる）。
- Windows だけのコード（`#[cfg(windows)]`）は Linux の確かめではコンパイルされない。変えたときは `rustup target add x86_64-pc-windows-msvc` のうえで
  `cargo clippy --target x86_64-pc-windows-msvc --all-targets -- -D warnings` も通す。窓全体が Linux から Windows 向けに組めないときは、その部分だけを
  `windows` クレートに頼る小さな作業用クレートへ写し、`cargo check --target x86_64-pc-windows-msvc` で型を確かめる。
- 起動・更新・配布の流れ（`desktop/src/update.rs`・`distribute.rs`・`install.rs`・`release.rs`・`desktop/ui/src/exe/` の `main.rs`・`updater.rs`・`single.rs`）を変えたら、
  本物の窓で更新の通しを流す: `cd desktop && xvfb-run -a cargo xtask verify-update --exe target/debug/DefectTrace`（Windows は CI）。
- 配った窓（版 4.8.0 まで）は、取り込む版を配る形の `program/app/version.py` で確かめる。配る ZIP にはその写しを作って入れる（`bundle.rs`）。
  外すと古い PC が更新できなくなる（版 4.9.0 で確かめた）。
- 本物の窓での自己診断（`DT_SELFTEST`）は CI が Linux（X の上の Vulkan）と Windows（`.github/workflows/desktop.yml`）で流す。
- 結果は**終了コードと「Ran … / OK / FAILED」「test result」の行で**読む。出力の最後の 1 行だけ（`tail -1` など）で判断しない
  （Python の試験は最後に ResourceWarning が出ることがあり、FAILED の行が隠れる）。
- 失敗が残っているときは push しない。直せない理由があるときは、push せずに利用者へ伝える。

## 改良するときは、別のエージェントが現物を撮って採点し、合格点以上の案に決める

UI/UX に限らず、何かを改良するときは、必ず次の順で設計する。案を文章だけで採点しない。案を作った者が自分の案を採点しない。
利用者に選んでもらうのを待たず、この流れで自律的に 1 案に決めて作る。

1. 今の物を撮り（`cd desktop && cargo run -p defecttrace-ui --example shoot -- <出力>`）、画像を見て、何が使いにくいか・分かりにくいかを、画像で見えたことを根拠に挙げる
   （画面に出ない改良〈速さ・作り・保存の確かさ など〉は、動かして測った数を根拠にする。測る道具を作り、`desktop/examples/` などに残す）
2. 改良案を**最低 5 案**出す。案の方向（何で解くか: 置き場・見せ方・減らし方・流れの変え方 など）を並べ、偏っていないかを確かめる
3. **採点に渡す前に、案を作った者が自分で画像を見て確かめる**。案ごとに作業ツリー（`git worktree`）の枝で案を作り、`shoot -- <出力> --sizes 1728x1152,1536x864,1280x720` で撮った画像
   （1728・1536・1280）を自分で開き、案の狙いどおりに見えるか・再現の崩れ（切れ・重なり・折り返し・空白・届かない操作）が無いかを見て、
   崩れていれば案を直して撮り直す。確かめたこと・直したことは採点のファイルの回の `"self_check"` に書く（無ければ `ui_score.py` が判定しない）。
   作った後（7）も、採点に渡す前に自分で前後の画像を見て確かめる
4. 採点は**別のエージェント**（Agent。案を作っていない者）に頼む。採点する者は、自分で案ごとに画面を撮り（案の枝で `shoot`）、
   画像の現物を直接見て採点する（画面に出ない改良は、自分で動かして測る）。採点の物差しは下の加点と減点。結果は採点のファイル（JSON。
   `program/tools/proposals/`）に書き、`python program/tools/ui_score.py <採点.json>` で合計と判定を出す
5. 1 位が**合格点以上**なら、1 位に決める（同じ点なら、重い分類の点が高い方）。合格点は**案出しの回によらず一律 80 点**。
   採点のファイルには決まりの日付 `"rule": "2026-10-17"` を書く
6. 合格点に届かないときは決めない。低い項目と減点を見直し、**案出しからやり直す**（5 案以上。前の回で効いた所は持ち越してよいが、
   新しい案を 3 案以上入れる）。採点はまた別のエージェントが、撮り直した画像で付ける。3 回目でも届かなければ、いちばん高い案に決め、
   足りない点とその理由を利用者に伝える
7. 決めた案を作ったら、作る前と後を `shoot` で撮り（画面に出ない改良は同じ道具で測り）、別のエージェントが同じ物差しで採点する
   （採点のファイルの `"built"`）。作った後も、合格点以上か、減点が残っていないかを確かめ、届かなければ直して撮り直す。
   比べた画像・数は比較のページ（Artifact）で見せる

画面の撮影は、撮影の道具（`desktop/ui/examples/shoot.rs`）が試験のロット（`cargo xtask fixture` と同じ物）を作って開き、窓を出さずに描いて PNG にする
（論理 px を 1.25 倍。各部の `scenes()` が撮る状態を作る。新しい状態を撮るときは場面を足す）。
窓だけが答えること（更新・配布・ショートカット）は、`desktop/ui/examples/fake.json` の作り物の答えで撮る。

**加点**（100 点満点。4 分類・11 項目を 0〜10 で付け、重みを掛けて足す）

| 分類 | 項目（重み） |
|---|---|
| わかりやすさ（32） | 順序（8: 目と手が使う順に流れる）・チャンク（8: まとまりが一目で分かれる）・階層化（8: 最初に見る物が 1 つ・主と従の差）・視覚化（8: 数・状態を形・色・位置で見せる） |
| 使いやすさ（30） | ステップ数（10: 目的までの手が少ない）・考えさせない（10: 探させない・思い出させない・推測させない）・直感的（10: 見た目どおりに動く・慣れた型） |
| 統一感（20） | 形と色（10: 同じ物は同じ形・同じ色）・言葉と置き場（10: 同じ物は同じ言葉・同じ場所） |
| 美しさ（18） | 整列・余白・釣り合い（9）・色と文字の調子（9: 色数・強弱・読みやすさ） |

**減点**（見つけた所ごとに引く。どの画像のどこで見たかを書く）: 機能が消える・届かない −10、見切れ・はみ出し −5、重なり −5、
想定外の折り返し（1 段のはずが 2 段・ボタンの字が折れる） −3、読みにくい字（11px 未満・コントラスト 4.5 未満の本文） −3、
要らないスクロール −3、状態が見えない −3、前より手が増える −2／手、色だけで区別 −2
