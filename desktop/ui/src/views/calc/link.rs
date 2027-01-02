//! 検査データとの結び付け（計算しているロットのロット番号 → 検査計のロット）と、そのロットの転写候補（汚れ位置 A・B の入力の手助け）。
//!
//! - 結び付け（`relink`）: 計算しているロット（引いている間は引いているロット）のロット番号が、開いているロットのロット番号と同じなら、
//!   開いているロットに結び付ける（読まない）。違えば中身に逆引きを頼む（/api/findlot。dt_core::findlot）。LotDsp から読めた後は、
//!   工程の作業日の範囲で探し直す（範囲を書かない探し方は直近 120 日だけなので、古いロットはこちらで見つかる）。
//! - 転写候補（`soil_cands`）: 結び付けたロットの /api/pairs（条件は「転写候補」の見方と同じ: 幅差・長さ差・裏面の反転・基準の面）を、
//!   基準の欠陥の長さ方向順に 1 組 1 行にする。押すと、基準の位置を汚れ位置 A、候補の位置を B に入れて計算する（`pick_cand`）。
//! - 画面に出す所は置き場に依らない（この下の関数を各部が使う）。

use super::{data, CalcView};
use crate::api::{api, q};
use crate::model::{model, Mode};
use crate::prefs::pref;
use crate::views::pairs::{groups_of, sims_of, Defect, PairsData, Sims};
use crate::views::views;
use gpui::{App, Context, Window};
use serde_json::{json, Value};

/// 検査データのロット 1 つ（逆引きの答えの 1 件）。
#[derive(Clone, Debug, PartialEq)]
pub struct InspLot {
    pub path: String,
    pub eq: String,
    /// フォルダの名前（2026_10_25_22_03_53）
    pub name: String,
    /// 2026/10/25
    pub date: String,
    /// 22:03:53
    pub time: String,
    /// 条件の XML のロット番号（逆引きで見つけた物だけ）
    pub lot_no: String,
}

impl InspLot {
    pub fn parse(v: &Value) -> InspLot {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        InspLot { path: s("path"), eq: s("eq"), name: s("name"), date: s("date"), time: s("time"), lot_no: s("lot_no") }
    }

    fn of_open(l: &crate::model::Lot) -> InspLot {
        InspLot { path: l.path.clone(), eq: l.eq.clone(), name: l.name.clone(), date: l.date(), time: l.time(), lot_no: String::new() }
    }

    /// 短い名前（「LS3 2026/10/25 22:03」）。
    pub fn label(&self) -> String {
        format!("{} {} {}", self.eq, self.date, self.time.get(..5).unwrap_or(&self.time))
    }

    /// もっと短い名前（「LS3 10/25 22:03」。年を省く。欄の下の出どころなど狭い所）。
    pub fn short(&self) -> String {
        format!("{} {} {}", self.eq, self.date.get(5..).unwrap_or(&self.date), self.time.get(..5).unwrap_or(&self.time))
    }
}

/// 結び付けの様子。
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    /// 計算しているロットが無い
    None,
    /// 探している
    Finding { lot_no: String },
    /// 見つかった（新しい順。sel: 使っているロット）
    Found { lot_no: String, lots: Vec<InspLot>, sel: usize },
    /// 見つからなかった（読んだ数・範囲を見終えたか・探した範囲の字）
    NotFound { lot_no: String, scanned: u64, complete: bool, range: String },
    /// 探せなかった
    Failed { lot_no: String, message: String },
}

impl Link {
    pub fn lot_no(&self) -> Option<&str> {
        match self {
            Link::None => None,
            Link::Finding { lot_no } | Link::Found { lot_no, .. } | Link::NotFound { lot_no, .. } | Link::Failed { lot_no, .. } => {
                Some(lot_no)
            }
        }
    }

    /// 使っている検査データのロット。
    pub fn lot(&self) -> Option<&InspLot> {
        match self {
            Link::Found { lots, sel, .. } => lots.get(*sel),
            _ => None,
        }
    }
}

/// 汚れ位置の候補 1 つ（検査計の転写候補の組: 基準の欠陥の位置を A、候補の欠陥の位置を B）。
#[derive(Clone, Debug, PartialEq)]
pub struct SoilCand {
    pub a: f64,
    pub b: f64,
    /// 幅差（mm。基準から見た候補）
    pub dx: f64,
    pub base: Defect,
    pub cand: Defect,
    /// 画像の一致率（％。まだ・比べられないときは None）
    pub rate: Option<u8>,
}

impl SoilCand {
    /// B − A（m）
    pub fn dy(&self) -> f64 {
        self.b - self.a
    }
}

/// 転写候補の組を、汚れ位置の候補の並びにする（転写候補の一覧と同じ、画像の似ている順。まだ比べていなければ、基準の欠陥の長さ方向順）。front: 表基準。
pub fn soil_cands_of(d: &PairsData, sims: &Sims, front: bool) -> Vec<SoilCand> {
    let mut out: Vec<SoilCand> = groups_of(d, sims, front, false, "y")
        .into_iter()
        .flat_map(|g| {
            let base = d.defects[&g.base].clone();
            g.cands.into_iter().filter_map(move |c| {
                let cand = d.defects.get(&c.d)?.clone();
                Some(SoilCand { a: base.y, b: cand.y, dx: c.dx, base: base.clone(), cand, rate: c.rate() })
            })
        })
        .collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.rate));
    out
}

/// 工程の作業日（「26/09/17 17:16:31」「2026/09/17」）から、検査データを探す日の範囲（最初の日の前日〜最後の日の 30 日後。"YYYY-MM-DD"）。
/// 検査は工程のどこか（多くは終わりの方）で行うので、最後の作業日から少し後まで見る。作業日が 1 つも無ければ None。
pub fn date_window(rows: &[data::Row]) -> Option<(String, String)> {
    let dates: Vec<chrono::NaiveDate> = rows.iter().filter_map(|r| parse_work_date(&data::text(r.get("work_date")))).collect();
    let (lo, hi) = (dates.iter().min()?, dates.iter().max()?);
    let f = |d: chrono::NaiveDate| d.format("%Y-%m-%d").to_string();
    Some((f(lo.pred_opt().unwrap_or(*lo)), f(hi.checked_add_days(chrono::Days::new(30)).unwrap_or(*hi))))
}

/// 作業日の字の日（年が 2 桁なら 2000 年代）。
pub fn parse_work_date(s: &str) -> Option<chrono::NaiveDate> {
    let day = s.split_whitespace().next()?;
    let mut it = day.split(['/', '-']);
    let y: i32 = it.next()?.parse().ok()?;
    let (m, d): (u32, u32) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    chrono::NaiveDate::from_ymd_opt(if y < 100 { 2000 + y } else { y }, m, d)
}

impl CalcView {
    /// 計算している（引いている）ロットのロット番号。まだ何も取り込んでいなければ、読めなかったロット（ログインが要る など。
    /// 読み直せば計算するロットなので、その転写候補を先に出しておく）。
    pub fn calc_lot_no(&self) -> Option<String> {
        self.busy_lot().or_else(|| self.lot_label().map(|l| l.0)).or_else(|| match &self.search {
            super::Search::Failed { lot, .. } if self.lot.is_none() && !lot.is_empty() => Some(lot.clone()),
            _ => None,
        })
    }

    /// 結び付けの様子。
    pub fn link(&self) -> &Link {
        &self.link
    }

    /// 結び付けたロットの汚れ位置の候補（まだ無ければ空）。
    pub fn soil_cands(&self) -> &[SoilCand] {
        &self.cands
    }

    /// 帯に出す候補（「画像ありのみ」なら、基準と候補の両方に画像がある組だけ。転写候補の見方と同じ決まり）。
    pub fn shown_cands(&self, cx: &App) -> Vec<SoilCand> {
        let img_only = views(cx).pairs.read(cx).img_only();
        self.cands.iter().filter(|c| !img_only || (c.base.img.is_some() && c.cand.img.is_some())).cloned().collect()
    }

    /// 転写候補を読んでいるか。
    pub fn cands_loading(&self) -> bool {
        self.cands_task.is_some()
    }

    /// 候補が、いま欄に入っている汚れ位置 A・B と同じか（使っている候補に印を付ける）。
    pub fn cand_in_use(&self, c: &SoilCand, cx: &App) -> bool {
        match (self.input_num(&self.soil_a, cx), self.input_num(&self.soil_b, cx)) {
            (Some(a), Some(b)) => super::same_pair((a, b), c.a, c.b),
            _ => false,
        }
    }

    /// 結び付け直す。force: 同じロット番号でも探し直す（LotDsp から読めて、作業日の範囲が分かったとき）。
    pub(crate) fn relink(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(no) = self.calc_lot_no() else {
            if self.link != Link::None {
                self.link = Link::None;
                self.cands.clear();
                self.link_task = None;
                self.cands_task = None;
            }
            return;
        };
        let open = model(cx).read(cx).lot.clone().filter(|_| super::open_lot_no(cx).is_some_and(|o| norm(&o) == norm(&no)));
        // 開いているロットと同じロット番号: 開いているロットに結び付ける（読まない）
        if let Some(l) = open {
            let il = InspLot::of_open(&l);
            if self.link.lot() != Some(&il) {
                self.link = Link::Found { lot_no: no, lots: vec![il], sel: 0 };
                self.link_task = None;
                self.load_cands(cx);
            }
            return;
        }
        let same = self.link.lot_no().is_some_and(|x| norm(x) == norm(&no));
        let found = matches!(self.link, Link::Found { .. });
        if same && (!force || found) {
            return;
        }
        let window = if force { date_window(&self.rows) } else { None };
        self.link = Link::Finding { lot_no: no.clone() };
        self.cands.clear();
        self.cands_task = None;
        let mut body = json!({"lot_no": no});
        if let Some((f, t)) = &window {
            body["from"] = json!(f);
            body["to"] = json!(t);
        }
        let range = match &window {
            Some((f, t)) => format!("{f}〜{t}"),
            None => format!("直近 {} 日", dt_core::findlot::RECENT_DAYS),
        };
        let t = api(cx).send(cx, "POST", "/api/findlot", body);
        self.link_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                me.link_task = None;
                // 探している間に計算するロットが替わっていたら捨てる
                if me.link.lot_no() != Some(no.as_str()) {
                    return;
                }
                me.link = match r {
                    Ok(v) => {
                        let lots: Vec<InspLot> = v["lots"].as_array().into_iter().flatten().map(InspLot::parse).collect();
                        if lots.is_empty() {
                            Link::NotFound {
                                lot_no: no,
                                scanned: v["scanned"].as_u64().unwrap_or(0),
                                complete: v["complete"] != false,
                                range,
                            }
                        } else {
                            Link::Found { lot_no: no, lots, sel: 0 }
                        }
                    }
                    Err(e) => Link::Failed { lot_no: no, message: e },
                };
                me.load_cands(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// 見つかった検査データのロットのうち、使う物を替える（同じロット番号を何度か検査したとき）。
    pub fn select_link(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Link::Found { lots, sel, .. } = &mut self.link {
            if i < lots.len() && *sel != i {
                *sel = i;
                self.load_cands(cx);
                cx.notify();
            }
        }
    }

    /// 結び付けたロットの転写候補を読む（条件は「転写候補」の見方と同じ物を使う）。
    fn load_cands(&mut self, cx: &mut Context<Self>) {
        self.cands.clear();
        self.rate_task = None;
        let Some(l) = self.link.lot().cloned() else {
            self.cands_task = None;
            return;
        };
        let p = |k: &str, d: &str| pref::<String>(cx, k).unwrap_or_else(|| d.to_string());
        let front = p("pBase", "front") != "back";
        let query = q(&[
            ("lot", &l.path),
            ("g", "img"),
            ("tol", &p("pTol", "5")),
            ("maxdy", &p("pMaxDy", "")),
            ("mirror", &p("pMirror", "0")),
            crate::views::pairs::once_arg(cx),
        ]);
        let t = api(cx).get(cx, "/api/pairs", query);
        self.cands_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                if me.link.lot().map(|x| &x.path) != Some(&l.path) {
                    return;
                }
                me.cands_task = None;
                me.dock_page = 0;
                me.cands.clear();
                if let Ok(v) = r {
                    let d = PairsData::parse(&v);
                    me.cands = soil_cands_of(&d, &Sims::new(), front);
                    me.rate_cands(d, l.path, front, cx);
                }
                cx.notify();
            });
        }));
    }

    /// 候補に画像の一致率を付け、似ている順に並べる（画像を読むので、候補を先に出してから。聞けなければ付けない）。
    fn rate_cands(&mut self, d: PairsData, lot: String, front: bool, cx: &mut Context<Self>) {
        self.rate_task = sims_of(&d, &lot, "img", &Sims::new(), cx).map(|t| {
            cx.spawn(async move |this, cx| {
                let Ok(sims) = t.await else { return };
                let _ = this.update(cx, |me, cx| {
                    if me.link.lot().map(|x| &x.path) == Some(&lot) {
                        me.cands = soil_cands_of(&d, &sims, front);
                        cx.notify();
                    }
                });
            })
        });
    }

    /// 帯に出している候補 i を汚れ位置 A（基準）・B（候補）に入れて計算する。
    pub fn pick_cand(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.shown_cands(cx).get(i).cloned() else { return };
        let r = |v: f64| (v * 1000.0).round() / 1000.0;
        let from = self.link.lot().map(|l| format!("（{}）", l.short())).unwrap_or_default();
        self.set_soil_from(Some(r(c.a)), Some(r(c.b)), Some(format!("転写候補から{from}")), window, cx);
    }

    /// 結び付けたロットを「画像を見る」で開く（木もそこまで開く）。
    pub fn open_linked(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.link.lot().cloned() else { return };
        model(cx).update(cx, |m, cx| m.set_mode(Mode::Images, cx));
        let open = model(cx).read(cx).lot.as_ref().map(|x| x.path.clone());
        if open.as_deref() != Some(l.path.as_str()) {
            views(cx).tree.update(cx, |t, cx| t.reveal(l.path.clone(), true, cx));
        }
    }
}

fn norm(s: &str) -> String {
    dt_core::findlot::norm(s)
}

/// ロット番号 lot_no の転写・ピッチ計算へ移る（ロット番号を押したとき）。計算しているロットがそのロットでなければ LotDsp から引く。
/// 開いているロットと同じロット番号なら、引く間も開いているロットの転写候補が出る（結び付けは `relink`）。
pub fn go_calc(lot_no: &str, window: &mut Window, cx: &mut App) {
    let no = lot_no.trim().to_string();
    if no.is_empty() {
        return;
    }
    let calc = views(cx).calc;
    calc.update(cx, |c, cx| {
        // 引いている・取り込んだロットが同じなら引き直さない（読めなかったロットは、押し直したら引き直す）
        let same = c.busy_lot().or_else(|| c.lot_label().map(|l| l.0)).is_some_and(|x| norm(&x) == norm(&no));
        if !same {
            c.set_lot_no(&no, window, cx);
            c.search(false, cx);
        }
    });
    model(cx).update(cx, |m, cx| m.set_mode(Mode::Calc, cx));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_dates_give_a_window() {
        assert_eq!(parse_work_date("26/09/17 17:16:31"), chrono::NaiveDate::from_ymd_opt(2026, 9, 17));
        assert_eq!(parse_work_date("2026-09-17"), chrono::NaiveDate::from_ymd_opt(2026, 9, 17));
        assert_eq!(parse_work_date(""), None);
        let row = |d: &str| {
            let mut m = data::Row::new();
            m.insert("work_date".into(), json!(d));
            m
        };
        let rows = vec![row("26/09/19 11:10:45"), row(""), row("26/09/17 17:16:31"), row("26/09/26 21:15:23")];
        assert_eq!(date_window(&rows), Some(("2026-09-16".into(), "2026-10-26".into())));
        assert_eq!(date_window(&[row("")]), None);
    }

    #[test]
    fn pairs_become_soil_positions_in_length_order() {
        let def = |i: i64, side: i64, y: f64| json!({"i": i, "no": i, "side": side, "x": 10.0, "y": y, "a": 1.5, "kname": "穴", "kmark": "●", "kcolor": "red", "img": null});
        let d = PairsData::parse(&json!({"ok": true, "front": 1, "back": 2, "nf": 2, "nb": 2,
            "defects": [def(0, 1, 30.0), def(1, 1, 10.0), def(2, 2, 31.0), def(3, 2, 12.0)],
            "pairs": [[0, 2, 0.5, 1.0], [1, 2, -0.2, 21.0], [1, 3, 0.1, 2.0]]}));
        let c = soil_cands_of(&d, &Sims::new(), true);
        // 基準（表）の長さ方向順、基準ごとに長さ差の小さい順。A は基準・B は候補の位置
        assert_eq!(c.iter().map(|c| (c.a, c.b)).collect::<Vec<_>>(), vec![(10.0, 12.0), (10.0, 31.0), (30.0, 31.0)]);
        assert_eq!(c[0].dy(), 2.0);
        // 裏基準なら A は裏の欠陥
        let c = soil_cands_of(&d, &Sims::new(), false);
        assert_eq!(c.first().map(|c| (c.a, c.b)), Some((12.0, 10.0)));
    }
}
