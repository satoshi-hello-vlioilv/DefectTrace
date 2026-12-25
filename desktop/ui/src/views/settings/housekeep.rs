//! この PC の頁の「作業場所の片付け」の札（中身は dt_core::housekeep・/api/housekeep）。
//!
//! 一目で分かる順に: ① いまの量と上限の棒（色と字の両方で。余裕・上限に近い・超えている）② 何を・いつ自動で消すか（1 行）
//! ③ 最後に片付けた時と空けた量 ④ 上限を選ぶ（1・2・5・10 GB）・今すぐ片付ける。消すのは縮小画像の写しだけで、元の画像は消えない。

use super::*;

/// 上限の選び（MB）
const LIMITS: [(u64, &str); 4] = [(1024, "1 GB"), (2048, "2 GB"), (5120, "5 GB"), (10240, "10 GB")];

/// 量の字（MB 未満は KB、1 GB 以上は GB。ちょうどの GB は小数を付けない: 上限の選びと同じ「2 GB」）
pub(super) fn size_text(b: u64) -> String {
    let mb = b as f64 / 1048576.0;
    if mb >= 1024.0 && (mb / 1024.0).fract() == 0.0 {
        format!("{:.0} GB", mb / 1024.0)
    } else if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else if mb >= 1.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{:.0} KB", b as f64 / 1024.0)
    }
}

/// 片付けの札の高さ（量・片付け方・上限の段まで）
const HK_H: f32 = 224.;

impl SettingsWindow {
    /// 片付けの様子を読む
    pub(super) fn load_hk(&mut self, cx: &mut Context<Self>) {
        if self.hk_demo {
            return;
        }
        let t = api(cx).get(cx, "/api/housekeep", String::new());
        cx.spawn(async move |this, cx| {
            let v = t.await.ok();
            let _ = this.update(cx, |me, cx| {
                me.hk = v;
                cx.notify();
            });
        })
        .detach();
    }

    /// 片付ける（上限を変えるときは body に maxMb）。答えの様子を入れ、空けた量を下の状態に出す
    fn run_hk(&mut self, path: &'static str, body: Value, cx: &mut Context<Self>) {
        self.hk_busy = true;
        cx.notify();
        let t = api(cx).send(cx, "POST", path, body);
        cx.spawn(async move |this, cx| {
            let r = t.await;
            let _ = this.update(cx, |me, cx| {
                me.hk_busy = false;
                match r {
                    Ok(v) => {
                        let freed = v["report"]["freed"].as_u64().unwrap_or(0);
                        let n = v["report"]["removed"].as_u64().unwrap_or(0);
                        Self::say(
                            if n > 0 {
                                format!("片付けました: {n} ロット・{} を空けました", size_text(freed))
                            } else {
                                "片付けました: 上限と日数の内なので、消す物はありませんでした".into()
                            },
                            false,
                            cx,
                        );
                        me.hk = Some(v["status"].clone());
                    }
                    Err(e) => Self::say(e, true, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 撮影の場面: 上限 2 GB に近い（琥珀）・前の片付けで 4 ロットを消した様子
    pub(super) fn demo_hk(&mut self) {
        let now = chrono::Utc::now().timestamp();
        self.hk_demo = true;
        self.hk = Some(json!({"bytes": 1_793_000_000u64, "lots": 14, "reused": 3, "maxMb": 2048, "maxDays": 30, "maxLots": 30,
            "last": {"at": now - 1500, "removed": 4, "freed": 612_000_000u64, "before": 2_405_000_000u64, "after": 1_793_000_000u64}}));
    }

    pub(super) fn hk_card(&self, cx: &mut Context<Self>) -> AnyElement {
        // 量が届いて中身が出ても、下の札を押し下げない高さ
        let c = card().min_h(u(HK_H)).child(sec("作業場所の片付け").child(sub("縮小画像の写し。元の画像は消えません")));
        let Some(h) = &self.hk else {
            return c.child(sub("量を数えています…")).into_any_element();
        };
        let bytes = h["bytes"].as_u64().unwrap_or(0);
        let max_mb = h["maxMb"].as_u64().unwrap_or(2048);
        let limit = max_mb << 20;
        let ratio = if limit > 0 { bytes as f64 / limit as f64 } else { 0. };
        // 余裕（緑）・上限の 8 割を超えた（琥珀。次の片付けで下げる）・超えている（赤）。字でも言う
        let (bar, ink, word) = if ratio > 1.0 {
            (pal::NG, pal::NG, "上限を超えています（次の片付けで古い物から消します）")
        } else if ratio > 0.8 {
            (pal::AMBER, pal::AMBER_INK, "上限に近づいています")
        } else {
            (pal::OK, pal::OK_INK, "余裕があります")
        };
        let lots = h["lots"].as_u64().unwrap_or(0);
        let reused = h["reused"].as_u64().unwrap_or(0);
        let days = h["maxDays"].as_u64().unwrap_or(30);
        let meter = div()
            .flex()
            .flex_col()
            .gap(u(4.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(u(6.))
                    .child(div().text_size(u(20.)).font_weight(FontWeight::BOLD).child(size_text(bytes)))
                    .child(sub(format!("／ 上限 {}", size_text(limit))))
                    .child(div().flex_1())
                    .child(div().text_size(u(12.5)).text_color(rgb(ink)).font_weight(FontWeight::BOLD).child(word)),
            )
            .child(
                div()
                    .h(u(8.))
                    .w_full()
                    .rounded(u(4.))
                    .bg(rgb(pal::SURFACE_4))
                    .border_1()
                    .border_color(rgb(pal::LINE2))
                    .overflow_hidden()
                    .child(div().h_full().w(gpui::relative(ratio.min(1.0) as f32)).bg(rgb(bar))),
            )
            .child(sub(format!("ロット {lots} 個（2 度以上開いた物 {reused} 個）")));
        let last = match &h["last"] {
            Value::Object(r) => {
                let at = r.get("at").and_then(Value::as_i64).unwrap_or(0);
                let now = chrono::Utc::now().timestamp();
                let n = r.get("removed").and_then(Value::as_u64).unwrap_or(0);
                let freed = r.get("freed").and_then(Value::as_u64).unwrap_or(0);
                format!(
                    "最後に片付けた: {}（{}）",
                    ago(Some(now - at)),
                    if n > 0 {
                        format!("{n} ロット・{} を空けました", size_text(freed))
                    } else {
                        "消す物はありませんでした".into()
                    }
                )
            }
            _ => "最後に片付けた: まだ（窓を開いて 1 分後に始めます）".into(),
        };
        // 設定ファイルで選び以外の上限にしているときは、それも選ばれた形で並べる（どれも選ばれていない見え方にしない）
        let custom = (!LIMITS.iter().any(|&(mb, _)| mb == max_mb)).then(|| filter_btn("hk-limit-x", size_text(limit), true));
        let seg = filter_seg()
            .children(LIMITS.iter().enumerate().map(|(i, &(mb, label))| {
                filter_btn(("hk-limit", i), label, mb == max_mb).when(mb != max_mb, |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| this.run_hk("/api/housekeep/limit", json!({"maxMb": mb}), cx)))
                })
            }))
            .children(custom);
        let max_lots = h["maxLots"].as_u64().unwrap_or(0);
        let rule = format!(
            "{days} 日使わない物と、上限{}を超えた分を自動で消します ⓘ",
            if max_lots > 0 { format!("・{max_lots} ロット") } else { String::new() }
        );
        let busy = self.hk_busy;
        c.child(meter)
            .child(
                div().id("hk-rule").child(sub(rule)).tooltip(tip(
                    "1 時間ごとと、ロットを開いたときに、使ったのが古い順に片付けます。上限を超えたら、上限の 8 割まで下げます。\n\
                     2 度以上開いたロットは後に回し、いま開いているロットは消しません。上限を上げると、開き直したときに作り直す回数が減ります。",
                )),
            )
            .child(sub(last))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(u(10.))
                    .mt(u(4.))
                    .child(div().text_color(rgb(pal::SUB)).child("上限"))
                    .child(seg)
                    .child(div().flex_1())
                    .child(
                        op_btn("hk-now", if busy { "片付けています…" } else { "今すぐ片付ける" }, false, 128.)
                            .when(!busy, |b| b.on_click(cx.listener(|this, _, _, cx| this.run_hk("/api/housekeep", json!({}), cx)))),
                    ),
            )
            .into_any_element()
    }
}
