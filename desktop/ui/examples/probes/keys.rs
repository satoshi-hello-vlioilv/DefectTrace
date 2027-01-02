//! 方向キーが効くかを測る（`shoot --probe keys`）。
//!
//! 画面ごと（場面と、その前に押す所）に、本物のキーの出来事を流して、画面が変わったかを画像で見比べる。
//! - 効いた: キーを押したら画面が変わった数（何も変わらない＝反応が無い）
//! - 戻る: 逆のキー（↓ のあとの ↑ など）で、押す前の見た目へ戻った数
//! - 裏で動いた: 見えていない画像の選びが変わった数（0 であること）
//!
//! 続けて「通し」（`FLOWS`）で、正しい所へ動いたか・Enter で開いたかまで確かめる。
//!
//! `--scene 場面 --keys @60:262,down,enter --name 名前` で、押す所（@x:y。窓の px）とキーを順に流した後を 1 枚撮る。
//!
//! 1 回ごとに、押してから描き終えるまでの長さも出す（速さは --release で測る）。
//!
//! `--sweep` で、撮影の場面を全部なめる（何も起きない画面・印のおかしい画面を探す）。
//!
//! `--only 名前,名前` で画面を絞る（`--sweep` は場面の名前。通しだけなら `--only flows`）。`--part 1/4` で 4 つに分けて並べて流す。

use super::*;
use dt_ui::model::Mode;
use gpui::{App, Keystroke};

/// 測る画面: 名前・場面（"lot" は画像の一覧）・先に押す所（1728×1152 の窓の px）・押すキーの組（行き・帰り。帰りが空なら行きだけ）
type Case = (&'static str, &'static str, Option<(f32, f32)>, &'static [(&'static str, &'static str)]);

const UD: &[(&str, &str)] = &[("down", "up")];
const UDLR: &[(&str, &str)] = &[("down", "up"), ("right", "left")];
const LIST: &[(&str, &str)] = &[("down", "up"), ("pagedown", ""), ("home", "end")];

const CASES: &[Case] = &[
    ("画像の一覧", "lot", None, &[("right", "left"), ("down", "up"), ("pagedown", ""), ("end", "home")]),
    ("画像の一覧（続けて選ぶ）", "lot", None, &[("shift-down", ""), ("shift-right", "")]),
    ("ロットの木", "lot", Some((60., 262.)), UD),
    ("気づきで絞った木", "scout-open", Some((120., 381.)), UD),
    ("MAP（中央）", "view-map", None, UDLR),
    ("転写候補", "pairs-list", None, LIST),
    ("ピッチ", "view-pitch", None, &[("down", ""), ("right", "left")]),
    ("ロット比較", "compare", None, UD),
    ("拡大の窓", "viewer-open", None, UDLR),
    ("転写候補を並べる窓", "pair-viewer", None, UDLR),
    ("ロット表", "lot-table", None, UD),
    ("ロット表（列が多い）", "lot-table-full", None, &[("down", "up"), ("right", "left")]),
    ("品質異常", "quality", None, &[("down", "up"), ("pagedown", ""), ("end", "home")]),
    ("品質異常（0 件）", "quality-empty", None, &[("down", "")]),
    ("品質異常（まとめ）", "quality-group", None, UD),
    ("作業実績", "work", None, UD),
    ("設備の流れ", "hist-flow", None, UD),
    ("欠陥の傾向", "trend", None, &[("left", "right"), ("up", "")]),
    ("欠陥の傾向（日ごと）", "trend-day", None, &[("left", "right")]),
    ("欠陥の傾向（設備ごと）", "hist-trend-machine", None, &[("left", "right")]),
    ("幅位置の推移", "pos-many", None, &[("down", "up"), ("right", "left")]),
    ("幅位置の推移（続く所なし）", "pos", None, UD),
    ("転写・ピッチ計算", "calc-linked", None, UD),
    ("計算の表の欄", "calc-edit", None, UD),
    ("設定（頁の並び）", "settings", None, UD),
    ("データ元の並び", "settings-sources", Some((420., 300.)), UD),
    ("変換表の並び", "convs", Some((420., 400.)), UD),
    ("アプリの配布", "release", Some((1100., 600.)), UD),
    ("使用状況", "fleet", Some((1100., 600.)), UD),
    ("印刷の見本", "report-pages", None, UD),
    ("フィルタの窓", "filter-win", None, UD),
    ("データ項目の窓", "data-items", None, UD),
    ("画像表示の小窓", "top-show", None, UD),
    ("選んだ画像のコピーの並び", "grid-select", None, UD),
    ("見出しの右押しの並び", "quality-headmenu", None, UD),
    ("値で絞る並び", "quality-values", None, UD),
    ("絞り込みの並び", "filter-pick", None, &[("down", "")]),
    ("計算の列の並び", "calc-columns", None, UD),
    ("項目の小窓", "pin-edit", None, UD),
    ("設備を選ぶ小窓", "hist-pick", None, UD),
    ("設備を選ぶ小窓（作業実績）", "work-pick", None, UD),
    ("配置の窓", "layout-menu", None, UD),
    ("ブロックの配置の並び", "layout-block-menu", None, UD),
    ("仕分けの共有の小窓", "classify-share", None, UD),
    ("項目を足す（データ項目の置く先）", "data-items-pick", None, UD),
    ("計算の列の窓", "list-fx", None, UD),
    ("条件付きの窓", "list-rule", None, UD),
    ("表示の設定（一覧の項目）", "list-cfg", None, UD),
    ("ロット表の見出しの並び", "lot-table-menu", None, UD),
    ("まとめ方の小窓", "lot-group", None, UD),
    ("プリセットの小窓", "quality-preset", None, UD),
    ("条件の小窓", "quality-cond", None, UD),
    ("条件を作る小窓", "quality-build", None, UD),
    ("表の見せ方の小窓", "quality-look", None, UD),
    ("列で絞る小窓", "quality-modal", None, UD),
    ("権限", "settings-roles", None, UD),
    ("使用の履歴", "settings-history", None, UD),
    ("初めの値に戻す確かめ", "pin-reset", None, &[("right", "left")]),
    ("絞り込みの項目を選ぶ並び", "filter-cols", None, UD),
];

/// キーを 1 回流す。（押してから描き終えるまで, 何もせずに描く 1 回）の ms を返す。
fn press_key(cx: &mut HeadlessAppContext, win: AnyWindowHandle, k: &'static str) -> (f32, f32) {
    let name = k;
    let k = Keystroke::parse(k).expect("キーの名前");
    let draw = |cx: &mut HeadlessAppContext| {
        let t = Instant::now();
        cx.update_window(win, |_, w, cx| w.draw(cx).clear(cx)).expect("描けません");
        t.elapsed().as_secs_f32() * 1000.
    };
    draw(cx);
    let idle = draw(cx);
    let t = Instant::now();
    cx.update_window(win, |_, window, cx| {
        window.dispatch_keystroke(k, cx);
    })
    .expect("キーを流せません");
    let took = t.elapsed().as_secs_f32() * 1000. + draw(cx);
    pump(cx, Duration::from_millis(120), &|_| false);
    if let Some(f) = dt_ui::keys::fault() {
        FAULTS.with_borrow_mut(|v| v.push(format!("{name}: {f}")));
    }
    (took, idle)
}

thread_local! {
    /// キーを押した後の、印の付き方のおかしい所（同じ名前が 2 つ・印が見えない）
    static FAULTS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(vec![]) };
}

/// 溜まったおかしい所を取り出す（あれば、行の終わりに足す字）。
fn faults(sum: &mut usize) -> String {
    let v = FAULTS.take();
    *sum += v.len();
    v.first().map(|f| format!(" 【× {f}（{} 回）】", v.len())).unwrap_or_default()
}

fn look(cx: &mut HeadlessAppContext, win: AnyWindowHandle) -> image::RgbaImage {
    cx.capture_screenshot(win).expect("撮れません")
}

/// 変わった画素の数（薄い揺れは数えない）
fn moved(a: &image::RgbaImage, b: &image::RgbaImage) -> usize {
    a.pixels().zip(b.pixels()).filter(|(p, q)| p.0.iter().zip(q.0).any(|(x, y)| x.abs_diff(y) > 24)).count()
}

/// 試験のロットを開き、場面まで進めた窓。場面が無ければ None。
fn open(beds: &Beds, font: &str, i: usize, scene: &str) -> Option<(HeadlessAppContext, AnyWindowHandle)> {
    let Bed { backend, home, lot } = beds.of(scene);
    let scenes = dt_ui::views::all_scenes();
    let (mut cx, win) = probe_window(backend.clone(), home.join(format!("ui-prefs-keys-{i}.json")), font);
    let l = Lot::from_path(&lot.to_string_lossy(), "LS3");
    cx.update(|cx| model(cx).update(cx, |m, cx| m.open_lot(l, cx)));
    let since = std::cell::Cell::new(None::<Instant>);
    pump(&mut cx, Duration::from_secs(60), &|cx| {
        let (all, base) = cx.update(|cx| {
            let m = model(cx).read(cx);
            (m.load().all, m.phase.link.fin() && m.st["finished"] == true)
        });
        if base && since.get().is_none() {
            since.set(Some(Instant::now()));
        }
        all || since.get().is_some_and(|t| t.elapsed() > Duration::from_secs(3))
    });
    if scene != "lot" {
        let s = scenes.iter().find(|s| s.name == scene)?;
        cx.update_window(win, |_, window, cx| (s.run)(window, cx)).expect("場面を動かせません");
        pump(&mut cx, Duration::from_millis(s.settle_ms), &|_| false);
    }
    Some((cx, win))
}

fn tap(cx: &mut HeadlessAppContext, win: AnyWindowHandle, x: f32, y: f32) {
    let p = point(px(x), px(y));
    send(cx, win, mv(p, false));
    send(cx, win, press(p));
    send(cx, win, release(p));
    pump(cx, Duration::from_millis(120), &|_| false);
}

/// キーの通し: 場面・することの並び（k: キー・t: 押す所）・終わったときに確かめること。
struct Flow {
    name: &'static str,
    scene: &'static str,
    steps: &'static [Step],
    want: &'static str,
    ok: fn(&App, &State) -> bool,
}

enum Step {
    K(&'static str),
    T(f32, f32),
}
use Step::{K, T};

/// 始めたときの様子（終わりと比べる）。
struct State {
    cur: Option<usize>,
    lot: Option<String>,
}

fn state(cx: &App) -> State {
    let m = model(cx).read(cx);
    State { cur: m.cur, lot: m.lot.as_ref().map(|l| l.path.clone()) }
}

fn viewer(cx: &App) -> bool {
    dt_ui::views::views(cx).viewer.read(cx).open
}

fn mode(cx: &App) -> Mode {
    model(cx).read(cx).mode
}

const FLOWS: &[Flow] = &[
    Flow {
        name: "↓ は真下の画像へ（5 列なら 5 枚先）",
        scene: "lot",
        steps: &[K("down")],
        want: "6 枚目",
        ok: |cx, _| state(cx).cur == Some(5),
    },
    Flow {
        name: "短い段を通っても、元の列へ戻る",
        scene: "lot",
        steps: &[K("right"), K("right"), K("right"), K("down"), K("down")],
        want: "3 段目の 4 列目（12 枚目）",
        ok: |cx, _| state(cx).cur == Some(11),
    },
    Flow {
        name: "Space で続きの画像を出し、→ で隣の続きへ",
        scene: "match-once",
        steps: &[K("space"), K("right")],
        want: "続きを出し、次の 1 枚を選んでいる",
        ok: |cx, s| {
            let m = model(cx).read(cx);
            let (a, b) = (s.cur.map(|i| m.items[i].mkey()), m.current().map(|i| i.mkey()));
            a != b && a.zip(b).is_some_and(|(a, b)| !m.once.folded(&a) && m.once.group(&a) == m.once.group(&b))
        },
    },
    Flow {
        name: "並べ替えても、続きは代表のすぐ後ろに並ぶ",
        scene: "match-once-sort",
        steps: &[K("right"), K("right"), K("right")],
        want: "3 つ進んでも同じ欠陥の 4 枚目",
        ok: |cx, s| {
            let m = model(cx).read(cx);
            let (a, b) = (s.cur.map(|i| m.items[i].mkey()), m.current().map(|i| i.mkey()));
            a.zip(b).is_some_and(|(a, b)| m.once.nth(&a) == 1 && m.once.nth(&b) == 4 && m.once.group(&a) == m.once.group(&b))
        },
    },
    Flow {
        name: "Space をもう一度押すと、たたむ",
        scene: "match-once-open",
        steps: &[K("space")],
        want: "代表を選んだまま、続きが隠れる",
        ok: |cx, s| {
            let m = model(cx).read(cx);
            m.cur == s.cur && m.current().is_some_and(|i| m.once.folded(&i.mkey()))
        },
    },
    Flow {
        name: "End は最後の画像・その先へは行かない",
        scene: "lot",
        steps: &[K("end"), K("down"), K("right")],
        want: "24 枚目",
        ok: |cx, _| state(cx).cur == Some(23),
    },
    Flow {
        name: "Shift+↓ は続けて選ぶ",
        scene: "lot",
        steps: &[K("shift-down")],
        want: "6 枚を選んでいる",
        ok: |cx, _| dt_ui::views::views(cx).grid.read(cx).picked_count() == 6,
    },
    Flow {
        name: "Enter で拡大・↓ で次の画像・Esc で閉じる",
        scene: "lot",
        steps: &[K("enter"), K("down"), K("escape")],
        want: "2 枚目・拡大は閉じている",
        ok: |cx, _| state(cx).cur == Some(1) && !viewer(cx),
    },
    Flow {
        name: "ロット表: 行を選んで Enter でそのロットを開く",
        scene: "lot-table",
        steps: &[K("down"), K("down"), K("enter")],
        want: "2 行目のロット・画像の画面",
        ok: |cx, s| mode(cx) == Mode::Images && state(cx).lot != s.lot && !viewer(cx),
    },
    Flow {
        name: "品質異常: 行を選ばずに Enter を押しても、裏の画像を開かない",
        scene: "quality",
        steps: &[K("enter")],
        want: "拡大は開かない",
        ok: |cx, _| mode(cx) == Mode::Quality && !viewer(cx),
    },
    Flow {
        name: "品質異常: 行を選んで Enter でそのロットの計算へ",
        scene: "quality",
        steps: &[K("down"), K("enter")],
        want: "計算の画面",
        ok: |cx, _| mode(cx) == Mode::Calc,
    },
    Flow {
        name: "小窓は Esc で閉じ、次の ↓ は画像へ",
        scene: "filter-pick",
        steps: &[K("down"), K("escape"), K("down")],
        want: "6 枚目",
        ok: |cx, _| state(cx).cur == Some(5),
    },
    Flow {
        name: "木を押すと木が動き、画像は動かない",
        scene: "lot",
        steps: &[T(60., 262.), K("down"), K("up")],
        want: "画像はそのまま",
        ok: |cx, s| state(cx).cur == s.cur,
    },
    Flow {
        name: "木で選んで Enter でロットを開く",
        scene: "lot",
        steps: &[T(60., 262.), K("down"), K("enter")],
        want: "下のロット",
        ok: |cx, s| state(cx).lot != s.lot,
    },
    Flow {
        name: "木から Enter で開いた後も、↑ は木を動く（続けて次のロットを選べる）",
        scene: "lot",
        steps: &[T(60., 262.), K("down"), K("enter"), K("up")],
        want: "木に印が残る",
        ok: |cx, s| state(cx).lot != s.lot && dt_ui::keys::zone().as_deref() == Some("tree") && dt_ui::keys::marked(),
    },
    Flow {
        name: "木の行を押してすぐ Enter を押しても、画像の拡大は開かない（木の行に効く）",
        scene: "lot",
        steps: &[T(60., 320.), K("enter")],
        want: "拡大は開かない・木がキーを受けている",
        ok: |cx, _| !viewer(cx) && dt_ui::keys::zone().as_deref() == Some("tree") && dt_ui::keys::marked(),
    },
    Flow {
        name: "探す欄で打って Enter を押しても、画像の拡大は開かない",
        scene: "lot",
        steps: &[T(60., 247.), K("2"), K("6"), K("enter")],
        want: "拡大は開かない",
        ok: |cx, _| !viewer(cx),
    },
    Flow {
        name: "所見を打って Enter を押しても、画像の拡大は開かない・Esc の後の ↓ は画像へ",
        scene: "lot",
        steps: &[T(1500., 153.), K("a"), K("enter"), K("escape"), K("down")],
        want: "6 枚目・拡大は開いていない",
        ok: |cx, _| state(cx).cur == Some(5) && !viewer(cx),
    },
    Flow {
        name: "設定: 名前を打っている途中の ↓ は次の欄へ（頁は替わらず、書きかけが残る）",
        scene: "settings-sources",
        steps: &[T(420., 255.), T(815., 255.), K("z"), K("down")],
        want: "印は右の欄の中",
        ok: |_, _| dt_ui::keys::marked_at().is_some_and(|p| f32::from(p.x) > 600.),
    },
    Flow {
        name: "データ項目: 探した字から ↓ は結果の行へ（字は消えない）",
        scene: "data-items",
        steps: &[T(800., 236.), K("a"), K("down")],
        want: "印は中の並び",
        ok: |_, _| dt_ui::keys::marked_at().is_some_and(|p| f32::from(p.x) > 500. && f32::from(p.y) > 260.),
    },
    Flow {
        name: "計算: 直した後の Esc・↓ は、直した行の下から",
        scene: "calc-linked",
        steps: &[K("down"), K("down"), K("enter"), K("5"), K("enter"), K("escape"), K("down")],
        want: "4 行目",
        ok: |_, _| dt_ui::keys::marked_at().is_some_and(|p| (240. ..270.).contains(&f32::from(p.y))),
    },
    Flow {
        name: "計算: 直している途中で左の欄へ Tab したら、↓ は表の行へ飛ばない",
        scene: "calc-linked",
        steps: &[K("down"), K("down"), K("enter"), K("5"), K("tab"), K("9"), K("down")],
        want: "表の欄を打っていない",
        ok: |cx, _| !dt_ui::views::views(cx).calc.read(cx).is_editing(),
    },
    Flow {
        name: "設定: 登録を押した後の ↓ は、その並びから（頁は替わらない）",
        scene: "settings-sources",
        steps: &[T(420., 215.), K("down")],
        want: "印は登録の並び",
        ok: |_, _| dt_ui::keys::marked_at().is_some_and(|p| (320. ..540.).contains(&f32::from(p.x))),
    },
    Flow {
        name: "データ項目: 分類を押した後の ↓ は、次の分類へ",
        scene: "data-items",
        steps: &[T(300., 254.), K("down")],
        want: "印は左の分類",
        ok: |_, _| dt_ui::keys::marked_at().is_some_and(|p| f32::from(p.x) < 500.),
    },
    Flow {
        name: "拡大の窓: Tab は所見へ・後ろの欄へは行かない",
        scene: "viewer-open",
        steps: &[K("tab"), K("escape"), K("down")],
        want: "6 枚目・木は受けない",
        ok: |cx, _| state(cx).cur == Some(5) && dt_ui::keys::zone().is_none(),
    },
    Flow {
        name: "窓の中の Tab は、幕の後ろの欄へ行かない",
        scene: "data-items",
        steps: &[T(800., 236.), K("a"), K("tab"), K("escape"), K("down")],
        want: "木は受けない",
        ok: |cx, _| dt_ui::keys::zone().as_deref() != Some("tree") && state(cx).cur == Some(5),
    },
    Flow {
        name: "木の行を押してすぐ ← で親の行へ",
        scene: "lot",
        steps: &[T(60., 340.), K("left"), K("left")],
        want: "印が上へ動く",
        ok: |_, _| dt_ui::keys::marked_at().is_some_and(|p| f32::from(p.y) < 325.),
    },
    Flow {
        name: "木から Esc で画像へ戻る",
        scene: "lot",
        steps: &[T(60., 262.), K("down"), K("escape"), K("down")],
        want: "画像が動く",
        ok: |cx, s| state(cx).cur != s.cur && state(cx).lot == s.lot,
    },
    Flow {
        name: "探す欄から ↓ で木へ・空白は欄に入る",
        scene: "lot",
        steps: &[T(60., 247.), K("space"), K("down"), K("enter")],
        want: "画像はそのまま",
        ok: |cx, s| state(cx).cur == s.cur && !viewer(cx),
    },
    Flow {
        name: "品質異常: PageDown は 1 画面ぶん（1 行だけでない）",
        scene: "quality",
        steps: &[K("down"), K("pagedown")],
        want: "表が 500px より多く送られる",
        ok: |cx, _| dt_ui::views::views(cx).quality.read(cx).sent() > 500.,
    },
    Flow {
        name: "配置の小窓で ↓ を続けても、後ろの一覧は送られない",
        scene: "layout-menu",
        steps: &[K("down"), K("down"), K("down"), K("down"), K("down")],
        want: "画像の一覧は上のまま",
        ok: |cx, s| state(cx).cur == s.cur && dt_ui::views::grid::scroll_probe(cx).offset < 1.,
    },
    Flow {
        name: "画像表示の札は Enter で名前と書式の小窓・Esc で戻る",
        scene: "top-show",
        steps: &[K("down"), K("enter"), K("escape")],
        want: "小窓が閉じ、画像はそのまま",
        ok: |cx, s| state(cx).cur == s.cur && !viewer(cx) && dt_ui::keys::modal_open(),
    },
    Flow {
        name: "仕分け: グループを作ると、続けて名前を打てる・Enter で決まり、続きから矢印で動ける",
        scene: "lot",
        steps: &[T(200., 762.), K("down"), K("enter"), K("a"), K("enter"), K("down")],
        want: "名前は「a」・拡大は開かない・印は仕分けの欄",
        ok: |cx, _| {
            (0..9).any(|i| dt_ui::views::classify::group_head(i, cx).is_some_and(|h| h.2 == "a"))
                && !viewer(cx)
                && dt_ui::keys::marked_at().is_some_and(|p| p.x < gpui::px(300.))
        },
    },
    Flow {
        name: "履歴: → を押しても、行の印は動かない",
        scene: "hist-flow",
        steps: &[K("down"), K("down"), K("right"), K("down")],
        want: "3 行目",
        ok: |_, _| dt_ui::keys::marked_at().is_some_and(|p| (280. ..312.).contains(&f32::from(p.y))),
    },
    Flow {
        name: "使用の履歴: 図から PageDown を続けても、左の頁は替わらず、終わりの欄へ着く",
        scene: "settings-history",
        steps: &[K("right"), K("right"), K("pagedown"), K("pagedown"), K("pagedown")],
        want: "「記録を残す日数」の段",
        ok: |_, _| dt_ui::keys::marked_at().is_some_and(|p| f32::from(p.x) > 300. && f32::from(p.y) > 900.),
    },
    Flow {
        name: "棒の図の Home は左の端の棒へ（上のボタンへ行かない）",
        scene: "hist-trend-machine",
        steps: &[K("left"), K("home")],
        want: "左の端の棒",
        ok: |_, _| dt_ui::keys::marked_on(("tr-bin", 0usize)),
    },
    Flow {
        name: "棒の図の End は右の端の棒へ",
        scene: "hist-trend-machine",
        steps: &[K("left"), K("home"), K("end"), K("left")],
        want: "右の端の 1 つ左の棒",
        ok: |_, _| dt_ui::keys::marked_at().is_some_and(|p| f32::from(p.x) > 1600.),
    },
    Flow {
        name: "150 本の棒を End・Home で行き来しても、印の棒まで送られる",
        scene: "hist-trend-machine",
        steps: &[T(445., 177.), K("left"), K("end"), K("home"), K("end")],
        want: "右の端の棒（図の中）",
        ok: |_, _| {
            dt_ui::keys::marked_on(("tr-bin", 149usize))
                && dt_ui::keys::marked_at().is_some_and(|p| (1600. ..1680.).contains(&f32::from(p.x)))
        },
    },
    Flow {
        name: "木のロットを押して開いたら、すぐ → で画像が進む",
        scene: "lot",
        steps: &[T(100., 400.), T(100., 380.), K("right")],
        want: "2 枚目",
        ok: |cx, _| state(cx).cur == Some(1),
    },
    Flow {
        name: "変換表がまだ無い頁: → で中へ・もう 1 度 → で隣のボタンへ",
        scene: "settings",
        steps: &[K("down"), K("down"), K("right"), K("right")],
        want: "中央のボタン",
        ok: |_, _| dt_ui::keys::marked_at().is_some_and(|p| f32::from(p.x) > 700.),
    },
];

/// 通しを流す（part/parts で分ける）。全部通れば true。
fn flows(beds: &Beds, font: &str, part: usize, parts: usize, only: &Option<Vec<String>>) -> bool {
    let (mut ok, mut all, mut bad) = (0, 0, 0);
    for (i, f) in FLOWS.iter().enumerate() {
        if i % parts != part - 1 || only.as_ref().is_some_and(|o| !o.iter().any(|x| x == "flows")) {
            continue;
        }
        let Some((mut cx, win)) = open(beds, font, 100 + i, f.scene) else {
            println!("| 通し: {} | 場面がありません |", f.name);
            all += 1;
            continue;
        };
        let s0 = cx.update(|cx| state(cx));
        for s in f.steps {
            match *s {
                K(k) => drop(press_key(&mut cx, win, k)),
                T(x, y) => tap(&mut cx, win, x, y),
            }
        }
        pump(&mut cx, Duration::from_millis(500), &|_| false);
        let good = cx.update(|cx| (f.ok)(cx, &s0));
        println!("| 通し: {} | {} {} |{}", f.name, if good { "○" } else { "×" }, f.want, faults(&mut bad));
        all += 1;
        ok += usize::from(good);
    }
    println!("合計（通し）: {ok}/{all}・印のおかしい所 {bad}");
    ok == all
}

/// 選べる物が 1 つも無い場面（起動できない知らせ・候補が 0 件の転写候補）
const NOTHING: [&str; 2] = ["splash-fail", "view-pairs"];

/// 撮影の場面を全部なめて、矢印を押しても何も起きない画面・印のおかしい画面・裏の画像が動く画面を探す（測る画面の足し忘れを見つける）。
fn sweep(beds: &Beds, font: &str, only: Option<&[String]>, part: usize, parts: usize) -> bool {
    let (mut n, mut dead) = (0, 0);
    let names: Vec<&str> = dt_ui::views::all_scenes().iter().map(|s| s.name).collect();
    for (i, scene) in names.iter().enumerate().filter(|(i, _)| i % parts == part - 1) {
        if only.is_some_and(|o| !o.iter().any(|x| x == scene)) {
            continue;
        }
        let Some((mut cx, win)) = open(beds, font, 1000 + i, scene) else { continue };
        pump(&mut cx, Duration::from_millis(400), &|_| false);
        let cur = |cx: &mut HeadlessAppContext| {
            cx.update(|cx| (model(cx).read(cx).cur, model(cx).read(cx).mode == Mode::Images, dt_ui::keys::modal_open()))
        };
        let (c0, images, modal) = cur(&mut cx);
        let still: Vec<&str> = ["down", "up", "right", "left"]
            .into_iter()
            .filter(|k| {
                let a = look(&mut cx, win);
                press_key(&mut cx, win, k);
                moved(&a, &look(&mut cx, win)) == 0
            })
            .collect();
        let mut t = String::new();
        if still.len() == 4 && !NOTHING.contains(scene) {
            t += "【× 矢印で何も起きない】";
        }
        if (!images || modal) && c0 != cur(&mut cx).0 {
            t += "【× 裏の画像が動いた】";
        }
        t += &faults(&mut 0);
        n += 1;
        dead += usize::from(!t.is_empty());
        println!("| {scene} | 動かないキー: {} |{t}", still.join(" "));
    }
    println!("合計（全場面）: {n} 場面・おかしい {dead}");
    dead == 0
}

pub fn run(beds: &Beds, out: &std::path::Path, font: &str) -> bool {
    let args: Vec<String> = std::env::args().collect();
    let arg = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).cloned();
    let only: Option<Vec<String>> = arg("--only").map(|s| s.split(',').map(str::to_string).collect());
    let (part, parts) =
        arg("--part").and_then(|s| s.split_once('/').map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap()))).unwrap_or((1, 1));
    let shot = args.iter().any(|a| a == "--shots");
    // 好きなキーを流して 1 枚撮る
    if let Some(keys) = arg("--keys").map(|k| &*k.leak()) {
        let scene = arg("--scene").unwrap_or_else(|| "lot".into());
        let Some((mut cx, win)) = open(beds, font, 900, &scene) else {
            eprintln!("場面 {scene} がありません");
            return false;
        };
        for k in keys.split(',').filter(|k| !k.is_empty()) {
            match k.strip_prefix('@').and_then(|p| p.split_once(':')) {
                Some((x, y)) => tap(&mut cx, win, x.parse().expect("x"), y.parse().expect("y")),
                None => {
                    let (took, idle) = press_key(&mut cx, win, k);
                    println!("{k}: {took:.1} ms（何もせずに描く 1 回 {idle:.1} ms）");
                }
            }
        }
        pump(&mut cx, Duration::from_millis(700), &|_| false);
        let f = out.join(format!("{}.png", arg("--name").unwrap_or_else(|| "play".into())));
        look(&mut cx, win).save(&f).expect("画像を書けません");
        println!("{}", f.display());
        return true;
    }
    if args.iter().any(|a| a == "--sweep") {
        return sweep(beds, font, only.as_deref(), part, parts);
    }
    let (mut hit, mut all, mut back, mut backs, mut hidden, mut bad) = (0, 0, 0, 0, 0, 0);
    for (i, &(name, scene, at, keys)) in CASES.iter().enumerate() {
        if i % parts != part - 1 || only.as_ref().is_some_and(|o| !o.iter().any(|x| x == scene || x == name)) {
            continue;
        }
        let Some((mut cx, win)) = open(beds, font, i, scene) else {
            println!("| {name} | 場面 {scene} がありません |");
            continue;
        };
        if let Some((x, y)) = at {
            tap(&mut cx, win, x, y);
        }
        pump(&mut cx, Duration::from_millis(400), &|_| false);
        // 見えていない画像の選び: 画像の画面でないか、重ねた窓がある（拡大・転写候補の窓は、画像の選びを動かしてよい）
        let state = |cx: &mut HeadlessAppContext| cx.update(|cx| (model(cx).read(cx).cur, model(cx).read(cx).mode));
        let own = scene.contains("viewer") || (matches!(scene, "lot" | "grid-select" | "classify-share") || scene.starts_with("view-"));
        let mut line = vec![];
        for (go, ret) in keys {
            let (a, c0) = (look(&mut cx, win), state(&mut cx).0);
            press_key(&mut cx, win, go);
            let b = look(&mut cx, win);
            let n = moved(&a, &b);
            all += 1;
            hit += usize::from(n > 0);
            let mut t = format!("{go} {}", if n > 0 { "○" } else { "×" });
            if !ret.is_empty() {
                // 1 度目で並びの端に印が付くので、もう 1 つ進めてから戻す
                press_key(&mut cx, win, go);
                let b = look(&mut cx, win);
                press_key(&mut cx, win, ret);
                let ok = n > 0 && moved(&b, &look(&mut cx, win)) > 0;
                backs += 1;
                back += usize::from(ok);
                t += &format!("・{ret} {}", if ok { "○" } else { "×" });
            }
            let (c1, mode) = state(&mut cx);
            // 行って戻ると選びが元に戻るので、行きだけでも見る
            let went = {
                press_key(&mut cx, win, go);
                let c = state(&mut cx).0;
                if !ret.is_empty() {
                    press_key(&mut cx, win, ret);
                }
                c
            };
            if (c0 != c1 || c1 != went) && (mode != Mode::Images || !own) {
                hidden += 1;
                t += "【裏の画像が動いた】";
            }
            if shot {
                let f = out.join(format!("keys-{i:02}-{scene}-{go}.png"));
                b.save(&f).expect("画像を書けません");
            }
            line.push(t);
        }
        // 寄り道: 横へも動かし、印が見える所に 1 つだけ付いているか
        for k in ["down", "right", "right", "down", "left", "end", "right"] {
            press_key(&mut cx, win, k);
        }
        println!("| {name} | {} |{}", line.join(" / "), faults(&mut bad));
    }
    println!("合計: 効いた {hit}/{all}・戻る {back}/{backs}・裏で動いた {hidden}・印のおかしい所 {bad}");
    let good = flows(beds, font, part, parts, &only);
    good && hit == all && back == backs && hidden == 0 && bad == 0
}
