//! 撮影に使う作り物のロット（shoot の場面 pos-many・pos-work）。

use super::*;

impl PosView {
    /// 撮影: 作り物の 48 ロット（決まった幅位置に続く筋を 3 本混ぜる）を入れ、筋の 1 つに指を乗せた様子にする。
    pub(in super::super) fn pretend(&mut self, cx: &mut Context<Self>) {
        let k = |n: &str, c: &str, m: &str| posmap::Kind { name: n.into(), color: c.into(), mark: m.into() };
        let kinds = vec![k("汚れ", "#2577dd", "▲"), k("周期", "#c77800", "★"), k("キズ", "#2a9d4b", "■")];
        let from = chrono::NaiveDate::from_ymd_opt(2026, 10, 9).unwrap_or_default();
        self.lots = (0..48u64)
            .map(|i| {
                let r = |k: u64| (i * 7919 + k * 104_729 + 13) % 997;
                let mut cells: Vec<(i64, usize, i64, i64)> = (0..14 + r(1) % 12)
                    .map(|j| ((r(j) % 2) as i64, (r(j + 40) % 3) as usize, (r(j * 3 + 7) % 164) as i64 - 82, 1))
                    .collect();
                if (18..=36).contains(&i) && i != 27 {
                    cells.push((0, 1, -34, 5 + (r(2) % 9) as i64));
                }
                if i >= 39 {
                    cells.push((1, 2, 39, 3 + (r(3) % 6) as i64));
                }
                if (4..=9).contains(&i) {
                    cells.push((0, 0, -5, 4 + (r(4) % 3) as i64));
                }
                let day = from + chrono::Days::new(i / 3);
                let name = format!("{}_{:02}_{:02}_00", day.format("%Y_%m_%d"), 6 + (i % 3) * 6, r(9) % 60);
                PLot {
                    path: format!("/x/{name}"),
                    name: name.clone(),
                    no: format!("L26-{i:04}"),
                    v: Some(posmap::Lot { width: Some(1640.0), kinds: kinds.clone(), cells }),
                }
            })
            .collect();
        self.total = self.lots.len();
        self.rebuild(cx);
        let f = *self.hit.borrow();
        if f.rows > 20 {
            self.hover = Some(((20, Some((0, 24))), f.middle(20, 0, 24)));
        }
        cx.notify();
    }

    /// 撮影: L-2 で作業した順の 42 ロット（検査までの順路はばらばら）。L-2 で、上の面の OS 側 340 mm と、下の面の DS 側 180 mm に続く傷を
    /// 植える。向きの分からないロットと、検査幅の無いロットも混ぜる。→ 範囲にするロット（新しい順）と、履歴
    pub(in super::super) fn pretend_work(&mut self, inspected: &str, cx: &mut Context<Self>) -> Vec<LotRef> {
        let names = ["HOT", "L-1", "L-3", "L-2", "CAL", "ANF", "TLV", "LS3", "LS4"];
        let way = |r: &str, l: &str| (r.to_string(), l.to_string());
        let lines: BTreeMap<String, Line> = names
            .iter()
            .map(|n| {
                // 設備マスタ（program/config/masters）と同じ
                let (rewind, line) = match *n {
                    "L-3" => way("下", "→"),
                    "LS3" | "TLV" => way("上", "←"),
                    "LS4" => way("上", "→"),
                    "ANF" => way("-", "-"),
                    _ => way("下", "←"),
                };
                (
                    n.to_string(),
                    Line { eq: n.to_string(), unwind: "上".into(), sure: matches!(*n, "L-2" | "LS3"), rewind, line, anneal: *n == "ANF" },
                )
            })
            .collect();
        let k = |n: &str, c: &str, m: &str| posmap::Kind { name: n.into(), color: c.into(), mark: m.into() };
        let kinds = vec![k("汚れ", "#2577dd", "▲"), k("押込", "#c77800", "★"), k("キズ", "#2a9d4b", "■")];
        let from = chrono::NaiveDate::from_ymd_opt(2026, 10, 5).unwrap_or_default().and_hms_opt(6, 0, 0).unwrap_or_default();
        let (mut ops, mut lots) = (HashMap::new(), vec![]);
        for i in 0..42u64 {
            let r = |k: u64| (i * 7919 + k * 104_729 + 13) % 997;
            let (path, name) = {
                let t = from + chrono::Duration::hours(i as i64 * 7 + 90 + (r(1) % 60) as i64) + chrono::Duration::minutes(i as i64);
                let name = t.format("%Y_%m_%d_%H_%M_00").to_string();
                (format!("/x/{name}"), name)
            };
            let mid: &[&str] = [&["CAL"][..], &["ANF"], &["CAL", "TLV"], &["ANF", "TLV"], &["L-3", "CAL"]][(r(2) % 5) as usize];
            let mut eqs = vec!["HOT", ["L-1", "L-3"][(r(5) % 2) as usize], "L-2"];
            eqs.extend(mid);
            if matches!(i, 9 | 24 | 31) {
                eqs.push("PL7");
            }
            eqs.push(inspected);
            let start = from + chrono::Duration::hours(i as i64 * 7);
            let walk: Vec<super::super::work::Op> = eqs
                .iter()
                .enumerate()
                .map(|(j, e)| {
                    let t = (start + chrono::Duration::hours((j as i64 - 2) * 16)).and_utc().timestamp();
                    super::super::work::Op { eq: e.to_string(), start: t, end: Some(t + 3000), val: String::new() }
                })
                .collect();
            let all: Vec<(&str, Option<&Line>)> = eqs.iter().map(|e| (*e, lines.get(*e))).collect();
            let pose = dt_core::pose::between(&all, 2, eqs.len() - 1).unwrap_or_default();
            let width = 1200.0 + (r(7) % 4) as f64 * 100.0;
            let half = (width / 20.0) as i64;
            // L-2 での位置（面 0 が上）で植え、検査したときの位置へ直す（換算はどちらの向きも同じ式）
            let mut cells: Vec<(i64, usize, i64, i64)> = (0..12 + r(3) % 14)
                .map(|j| ((r(j) % 2) as i64, (r(j + 40) % 3) as usize, (r(j * 3 + 7) as i64 % (half * 2)) - half, 1))
                .collect();
            if (14..=33).contains(&i) && i != 20 {
                cells.push((0, 1, -34, 4 + (r(8) % 7) as i64));
            }
            if i >= 35 {
                cells.push((1, 2, 18, 3 + (r(9) % 5) as i64));
            }
            let v = posmap::Lot { width: (i != 16).then_some(width), kinds: kinds.clone(), cells }.at(pose);
            ops.insert(path.clone(), walk);
            lots.push(PLot { path, no: format!("L26-{i:04}"), name, v: Some(v) });
        }
        let groups: [(&str, &[&str]); 5] = [
            ("熱間圧延", &["HOT"]),
            ("冷間圧延", &["L-1", "L-2", "L-3"]),
            ("焼鈍", &["CAL", "ANF"]),
            ("矯正", &["TLV"]),
            ("スリット", &["LS3", "LS4"]),
        ];
        self.work.update(cx, |w, _| w.pretend(&groups, ops, lines, "L-2"));
        (self.total, self.eq, self.fake) = (lots.len(), inspected.into(), true);
        self.scope.clear();
        self.lots = lots;
        self.rebuild(cx);
        self.lots.iter().rev().map(|l| LotRef { name: l.name.clone(), path: l.path.clone() }).collect()
    }

    /// 撮影: 「設備のかけ方」の小窓を開く
    pub(in super::super) fn pretend_ways(&mut self, cx: &mut Context<Self>) {
        self.ways = true;
        cx.notify();
    }

    /// 撮影: 図の升目（続いた所の 1 つ目）に指を乗せる
    pub(in super::super) fn pretend_point(&mut self, cx: &mut Context<Self>) {
        let f = *self.hit.borrow();
        let s = self.sheets.len() - 1;
        let Some(x) = self.found.last() else { return };
        let s = self.sheets.iter().position(|t| t.marks.iter().any(|m| m.0 == Some(self.found.len() - 1))).unwrap_or(s);
        let (row, c) = (f.rows - 1 - x.s.to, self.sheets[s].grid.col(x.s.x0) as usize);
        self.hover = Some(((row, Some((s, c))), f.middle(row, s, c)));
        cx.notify();
    }
}
