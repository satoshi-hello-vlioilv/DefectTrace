//! ロット表・品質異常の表の、撮影の場面と、撮影の道具が取っ手を探す口（examples/shoot.rs）。

use super::*;
use crate::views::Scene;

fn table(cx: &mut App) -> Entity<LotTable> {
    crate::views::views(cx).lot_table
}

/// ロット表の窓に替え、開いているロットの日を範囲にする（木がまだ範囲を渡していなくても撮れるように）。
fn to_table(cx: &mut App) {
    model(cx).update(cx, |m, cx| m.set_mode(Mode::Table, cx));
    let lot = model(cx).read(cx).lot.clone();
    if let Some(l) = lot {
        table(cx).update(cx, |t, cx| t.set_scope(Some(scope_of_lot(&l)), cx));
    }
}

fn quality_view(cx: &mut App) -> Entity<LotTable> {
    crate::views::views(cx).quality
}

/// 品質異常の表の i 列目の幅の取っ手（画面の上の位置）と、いま描いている幅。
/// 撮影の道具の `--probe drag` が、取っ手を押して引いて離す操作を本物の出来事で流して確かめるのに使う。
pub fn grip_probe(cx: &mut App, i: usize) -> Option<(Point<Pixels>, f32)> {
    let t = quality_view(cx);
    let t = t.read(cx);
    let v = t.view.as_ref()?;
    let w = *v.widths.get(i)?;
    let f = t.look.freeze.min(v.cols.len());
    let right: f32 = v.widths[..=i].iter().sum::<f32>() - if i < f { 0. } else { t.hs.x() };
    let o = t.head_at.get();
    Some((point(o.x + px(right - 4.), o.y + px(t.look.head_h() / 2.)), w))
}

/// ロット表の進み具合（測る道具 examples/tablebench.rs が見る）。
#[derive(Clone, Copy, Debug, Default)]
pub struct Progressed {
    /// 並んだ行
    pub rows: usize,
    /// 出している列の値がそろった行と、初めの 1 画面（40 行）の値がそろったか
    pub full: usize,
    pub top: bool,
    /// 設備の履歴が届いたロットと、全部聞き終えたか
    pub known: usize,
    pub work_done: bool,
}

/// ロット表の窓に替える（何も選んでいなければ、木が先頭の設備の全部を範囲にする）。
pub fn open_table(cx: &mut App) {
    model(cx).update(cx, |m, cx| m.set_mode(Mode::Table, cx));
}

/// ロット表の範囲を path（木の節）にする。
pub fn open_scope(cx: &mut App, path: &str, eq: &str) {
    let s = Scope { path: path.into(), eq: eq.into(), crumbs: vec![(path.into(), eq.into())] };
    table(cx).update(cx, |t, cx| t.set_scope(Some(s), cx));
}

pub fn progressed(cx: &mut App) -> Progressed {
    table(cx).update(cx, |t, cx| {
        let rows = t.view.as_ref().map_or(0, |v| v.rows.len());
        let cols = if t.cols.is_empty() { vec![] } else { t.needed_cols() };
        let full = if cols.is_empty() { 0 } else { t.lots.len() - t.lacking(&cols).len() };
        let top = !cols.is_empty() && rows > 0 && !t.lots.iter().take(BATCH).any(|l| t.lacks(&l.path, &cols));
        let w = t.work.as_ref().map(|w| w.read(cx));
        let known = w.map_or(0, |w| t.lots.iter().filter(|l| !w.ops(&l.path).is_empty()).count());
        Progressed { rows, full, top, known, work_done: w.is_none_or(|w| w.idle()) }
    })
}

/// 品質異常の窓に替え、読み終えた頃に f を呼ぶ（条件・小窓を出した場面）。
fn on_quality(cx: &mut App, f: fn(&mut LotTable, &mut Context<LotTable>)) {
    model(cx).update(cx, |m, cx| m.set_mode(Mode::Quality, cx));
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(900)).await;
        cx.update(|cx| quality_view(cx).update(cx, f));
    })
    .detach();
}

/// 作り物の 150 ロットを範囲にし、見方 look で、履歴が届いた頃に f を呼ぶ（設備の履歴の場面）。
fn on_history(cx: &mut App, look: LookAs, f: fn(&mut LotTable, &mut Context<LotTable>)) {
    // 前に選んだ設備（使い続けた PC の様子）
    set_pref(cx, "workRecent", ["CM3", "CAL", "DC2"]);
    to_table(cx);
    cx.spawn(async move |cx| {
        let wait = |ms| cx.background_executor().timer(std::time::Duration::from_millis(ms));
        wait(1500).await;
        cx.update(|cx| {
            table(cx).update(cx, |t, cx| {
                t.pretend(cx);
                t.look_as = look;
                cx.notify();
            })
        });
        wait(1200).await;
        cx.update(|cx| {
            let t = table(cx);
            if look == LookAs::Trend {
                if let Some(tr) = t.read(cx).trend.clone() {
                    tr.update(cx, |t, cx| t.pretend(cx));
                }
            }
            t.update(cx, f)
        });
    })
    .detach();
}

/// 作業実績の窓に替え、読み終えた頃に f を呼ぶ。
fn on_work(cx: &mut App, f: fn(&mut LotTable, &mut Context<LotTable>)) {
    model(cx).update(cx, |m, cx| m.set_mode(Mode::Work, cx));
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(1200)).await;
        cx.update(|cx| crate::views::views(cx).work.update(cx, f));
    })
    .detach();
}

fn demo_trend(t: &mut LotTable, by: dt_core::trend::By, split: dt_core::trend::Split, cx: &mut Context<LotTable>) {
    if let Some(v) = &t.trend {
        v.update(cx, |v, cx| v.demo(by, split, dt_core::trend::Metric::PerLot, cx));
    }
}

/// 撮影の場面（examples/shoot.rs が撮る）。
/// 幅位置の推移を、作り物の履歴で出す（turn: 位置を、選んだ設備にかけたときの向きに直す）
fn on_pos_work(cx: &mut App, turn: bool, then: fn(&mut super::posview::PosView, &mut gpui::Context<super::posview::PosView>)) {
    to_table(cx);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
        cx.update(|cx| {
            table(cx).update(cx, |t, cx| {
                t.look_as = LookAs::Pos;
                let Some(p) = t.pos.clone() else { return };
                t.lots = p.update(cx, |p, cx| {
                    p.set_turn(turn, cx);
                    p.pretend_work("LS3", cx)
                });
                t.work_changed(cx);
                cx.notify();
            })
        });
        // 割り付けが決まってから
        cx.background_executor().timer(std::time::Duration::from_millis(900)).await;
        cx.update(|cx| {
            let p = table(cx).read(cx).pos.clone();
            p.map(|p| p.update(cx, then))
        });
    })
    .detach();
}

pub fn scenes() -> Vec<Scene> {
    vec![
        Scene {
            name: "trend",
            run: |_, cx| {
                to_table(cx);
                table(cx).update(cx, |t, cx| {
                    t.look_as = LookAs::Trend;
                    cx.notify();
                })
            },
            settle_ms: 3500,
        },
        Scene {
            name: "trend-day",
            // 作り物の 3 か月分（ロットの多いときの見え方。1 本に指を乗せる）
            run: |_, cx| {
                to_table(cx);
                table(cx).update(cx, |t, cx| {
                    t.look_as = LookAs::Trend;
                    cx.notify();
                });
                cx.spawn(async |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(2500)).await;
                    cx.update(|cx| {
                        let t = table(cx).read(cx).trend.clone();
                        t.map(|t| t.update(cx, |t, cx| t.pretend(cx)))
                    });
                })
                .detach();
            },
            settle_ms: 4000,
        },
        // フィルタの件数の列を 2 つ出し、選びの小窓を開いた所
        Scene {
            name: "filter-cols",
            run: |_, cx| {
                for (id, name, field, op, v) in
                    [("s1", "面積 2mm² 以上", "area_mm", ">=", "2"), ("s2", "OS 側 500mm まで", "x_mm", "<=", "600")]
                {
                    let f = json!({"id": id, "name": name, "all": true, "conds": [{"field": field, "op": op, "v": v}]});
                    api(cx).send(cx, "POST", "/api/filters", json!({"scope": "mine", "filter": f})).detach();
                }
                to_table(cx);
                cx.spawn(async |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                    cx.update(|cx| {
                        table(cx).update(cx, |t, cx| {
                            for c in t.filter_cols().into_iter().take(2) {
                                t.toggle_filter_col(&c, cx);
                            }
                            t.fcols_open = true;
                            cx.notify();
                        })
                    });
                })
                .detach();
            },
            settle_ms: 3500,
        },
        Scene {
            name: "pos",
            run: |_, cx| {
                to_table(cx);
                table(cx).update(cx, |t, cx| {
                    t.look_as = LookAs::Pos;
                    cx.notify();
                })
            },
            settle_ms: 3500,
        },
        Scene {
            name: "pos-many",
            // 作り物の 48 ロット（続いた筋が 3 本。1 つに指を乗せる）
            run: |_, cx| {
                to_table(cx);
                table(cx).update(cx, |t, cx| {
                    t.look_as = LookAs::Pos;
                    cx.notify();
                });
                cx.spawn(async |cx| {
                    for ms in [2500, 200] {
                        // 2 度目は、1 度目で決まった割り付けの上に指を乗せる
                        cx.background_executor().timer(std::time::Duration::from_millis(ms)).await;
                        cx.update(|cx| {
                            let t = table(cx).read(cx).pos.clone();
                            t.map(|t| t.update(cx, |t, cx| t.pretend(cx)))
                        });
                    }
                })
                .detach();
            },
            settle_ms: 4000,
        },
        // 設備 L-2 で作業した順に並べ、位置を L-2 にかけたときの向きに直した所・検査したときのままの所
        Scene { name: "pos-work", run: |_, cx| on_pos_work(cx, true, |_, _| {}), settle_ms: 3200 },
        Scene { name: "pos-work-raw", run: |_, cx| on_pos_work(cx, false, |_, _| {}), settle_ms: 3200 },
        // 設備のかけ方（巻出しの向きを直す小窓）・升目に指を乗せた所
        Scene { name: "pos-ways", run: |_, cx| on_pos_work(cx, true, |p, cx| p.pretend_ways(cx)), settle_ms: 3400 },
        Scene { name: "pos-point", run: |_, cx| on_pos_work(cx, true, |p, cx| p.pretend_point(cx)), settle_ms: 3400 },
        // 作業実績（設備ごとの実績）: 開いた所・設備を選ぶ所・別の設備に替えた所
        Scene { name: "work", run: |_, cx| on_work(cx, |_, _| {}), settle_ms: 2200 },
        Scene { name: "work-pick", run: |_, cx| on_work(cx, |t, cx| t.mach_demo_open(cx)), settle_ms: 2200 },
        Scene {
            name: "work-cm3",
            run: |_, cx| {
                on_work(cx, |t, cx| {
                    let id = t.mach_nodes(cx).iter().flat_map(|n| n.items.clone()).find(|i| i.label == "CM3").map(|i| i.id);
                    t.mach_pick(&id.unwrap_or_default(), cx);
                })
            },
            settle_ms: 2600,
        },
        // 設備の履歴（ロット表の見方で共通の「通った設備」）
        Scene { name: "hist-flow", run: |_, cx| on_history(cx, LookAs::Flow, |_, _| {}), settle_ms: 4200 },
        Scene { name: "hist-flow-on", run: |_, cx| on_history(cx, LookAs::Flow, |t, cx| t.mach_pick("CM3", cx)), settle_ms: 4200 },
        Scene {
            name: "hist-table",
            run: |_, cx| {
                on_history(cx, LookAs::Table, |t, cx| {
                    for e in ["CM3", "CAL"] {
                        t.mach_pick(e, cx);
                    }
                })
            },
            settle_ms: 4200,
        },
        Scene {
            name: "hist-pick-on",
            run: |_, cx| {
                on_history(cx, LookAs::Table, |t, cx| {
                    t.mach_pick("CM3", cx);
                    t.mach_demo_open(cx);
                })
            },
            settle_ms: 4200,
        },
        Scene {
            name: "hist-pick-find",
            run: |_, cx| {
                on_history(cx, LookAs::Table, |t, cx| {
                    t.mach.find = "an".into();
                    t.mach_demo_open(cx);
                })
            },
            settle_ms: 4200,
        },
        Scene {
            // ロットNo は合うのに材質の書き方が違うロットが 3 つある
            name: "hist-apart",
            run: |_, cx| {
                on_history(cx, LookAs::Table, |t, cx| {
                    let nos: Vec<_> =
                        t.lots.iter().take(3).filter_map(|l| Some((l.path.clone(), t.lot_nos.get(&l.path)?.clone()))).collect();
                    let other = nos.into_iter().map(|(p, mut k)| {
                        k.marks[1] = "5182".into();
                        (p, k)
                    });
                    if let Some(w) = t.work.clone() {
                        w.update(cx, |w, cx| w.ask(other.collect::<Vec<_>>(), cx));
                    }
                })
            },
            settle_ms: 4200,
        },
        Scene { name: "hist-pick", run: |_, cx| on_history(cx, LookAs::Table, |t, cx| t.mach_demo_open(cx)), settle_ms: 4200 },
        Scene {
            name: "hist-trend-machine",
            run: |_, cx| on_history(cx, LookAs::Trend, |t, cx| demo_trend(t, dt_core::trend::By::Machine, dt_core::trend::Split::Kind, cx)),
            settle_ms: 4200,
        },
        Scene {
            name: "hist-trend-own",
            run: |_, cx| on_history(cx, LookAs::Trend, |t, cx| demo_trend(t, dt_core::trend::By::Week, dt_core::trend::Split::Own, cx)),
            settle_ms: 4200,
        },
        Scene {
            name: "hist-trend-on",
            run: |_, cx| {
                on_history(cx, LookAs::Trend, |t, cx| {
                    t.mach_pick("CM3", cx);
                    demo_trend(t, dt_core::trend::By::Day, dt_core::trend::Split::Kind, cx);
                })
            },
            settle_ms: 4400,
        },
        Scene { name: "quality", run: |_, cx| on_quality(cx, |_, _| {}), settle_ms: 1800 },
        Scene { name: "quality-look", run: |_, cx| on_quality(cx, |t, cx| t.toggle_look(cx)), settle_ms: 2000 },
        Scene {
            name: "quality-tight",
            // 最も詰める（余白 1・記号なしで切る）＋ いちばん詰める行間
            run: |_, cx| {
                on_quality(cx, |t, cx| t.put_look(Look { pad: 1., overflow: Overflow::Clip, freeze: 1, gap: 1 }, cx));
            },
            settle_ms: 2000,
        },
        Scene {
            name: "quality-tight-look",
            run: |_, cx| {
                on_quality(cx, |t, cx| {
                    t.put_look(Look { pad: 4., overflow: Overflow::Ellipsis, freeze: 2, gap: 2 }, cx);
                    t.toggle_look(cx);
                });
            },
            settle_ms: 2200,
        },
        Scene {
            name: "quality-drag",
            // 3 列目（品種）の幅の取っ手を掴んで右へ 60px 引いている途中
            run: |_, cx| {
                on_quality(cx, |t, cx| {
                    let Some((c, w)) = t.view.as_ref().and_then(|v| Some((v.cols.get(2)?.clone(), *v.widths.get(2)?))) else { return };
                    t.start_resize(&c, 0., w, cx);
                    t.move_resize(60., cx);
                });
            },
            settle_ms: 2000,
        },
        Scene {
            name: "quality-headmenu",
            run: |_, cx| {
                on_quality(cx, |t, cx| {
                    let Some(c) = t.view.as_ref().and_then(|v| v.cols.get(2).cloned()) else { return };
                    t.menu = Some(HeadMenu { col: c, at: point(px(190.), px(230.)) });
                    cx.notify();
                });
            },
            settle_ms: 2000,
        },
        Scene { name: "quality-group", run: |_, cx| on_quality(cx, |t, cx| t.group_demo(true, false, false, false, cx)), settle_ms: 2600 },
        Scene {
            name: "quality-group-merge",
            run: |_, cx| on_quality(cx, |t, cx| t.group_demo(false, true, false, false, cx)),
            settle_ms: 2600,
        },
        Scene {
            name: "quality-group-both",
            run: |_, cx| on_quality(cx, |t, cx| t.group_demo(true, true, false, false, cx)),
            settle_ms: 2600,
        },
        Scene {
            name: "quality-group-shut",
            run: |_, cx| on_quality(cx, |t, cx| t.group_demo(true, false, true, false, cx)),
            settle_ms: 2600,
        },
        Scene {
            name: "quality-group-look",
            run: |_, cx| on_quality(cx, |t, cx| t.group_demo(true, false, false, true, cx)),
            settle_ms: 2600,
        },
        Scene {
            name: "quality-group-menu",
            // 見出しの右クリック（この列でまとめる）
            run: |_, cx| {
                on_quality(cx, |t, cx| {
                    let Some(c) = t.view.as_ref().and_then(|v| v.cols.get(1).cloned()) else { return };
                    t.menu = Some(HeadMenu { col: c, at: point(px(140.), px(230.)) });
                    cx.notify();
                });
            },
            settle_ms: 2000,
        },
        Scene {
            name: "quality-conv",
            // 変換表が当たった表と、見出しの右クリック（変換表を開く）
            run: |_, cx| {
                crate::views::settings::demo_convs(cx);
                on_quality(cx, |t, cx| {
                    t.menu = Some(HeadMenu { col: "処置".into(), at: point(px(640.), px(230.)) });
                    cx.notify();
                });
            },
            settle_ms: 2600,
        },
        Scene {
            name: "lot-group",
            // ロット表を 2 列目の値でまとめた（見出し行）
            run: |_, cx| {
                to_table(cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    cx.update(|cx| {
                        table(cx).update(cx, |t, cx| {
                            let c = t.shown_cols().get(1).cloned().unwrap_or_default();
                            t.group_by(&c, true, cx);
                        })
                    });
                })
                .detach();
            },
            settle_ms: 2500,
        },
        Scene { name: "quality-filtered", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("filtered", cx)), settle_ms: 2400 },
        Scene { name: "quality-cond", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("cond", cx)), settle_ms: 2400 },
        Scene { name: "quality-build", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("build", cx)), settle_ms: 2000 },
        Scene { name: "quality-adhoc", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("adhoc", cx)), settle_ms: 2200 },
        Scene { name: "quality-values", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("values", cx)), settle_ms: 2200 },
        Scene { name: "quality-wild", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("wild", cx)), settle_ms: 2200 },
        Scene { name: "quality-preset", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("preset", cx)), settle_ms: 2200 },
        Scene { name: "quality-modal", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("modal", cx)), settle_ms: 2200 },
        Scene { name: "quality-empty", run: |_, cx| on_quality(cx, |t, cx| t.q_demo("empty", cx)), settle_ms: 2200 },
        Scene { name: "lot-table", run: |_, cx| to_table(cx), settle_ms: 1500 },
        Scene {
            name: "lot-table-full",
            // すべての列を出し、2 列目で並べ替えた（横に送れる幅・並べ替えの印）
            run: |_, cx| {
                to_table(cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    cx.update(|cx| {
                        table(cx).update(cx, |t, cx| {
                            t.st.patch(&t.tgt, &["hidden"], |l| l.hidden.clear());
                            let c = t.shown_cols().get(1).cloned().unwrap_or_default();
                            t.sort = (c, -1);
                            t.rerender(cx);
                        })
                    });
                })
                .detach();
            },
            settle_ms: 2500,
        },
        Scene {
            name: "list-cfg",
            run: |_, cx| {
                to_table(cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    cx.update(|cx| table(cx).update(cx, |t, cx| t.open_cols(cx)));
                })
                .detach();
            },
            settle_ms: 2200,
        },
        Scene {
            name: "lot-table-menu",
            run: |_, cx| {
                to_table(cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    cx.update(|cx| {
                        table(cx).update(cx, |t, cx| {
                            let c = t.shown_cols().get(2).cloned().unwrap_or_default();
                            t.menu = Some(HeadMenu { col: c, at: point(px(700.), px(150.)) });
                            cx.notify();
                        })
                    });
                })
                .detach();
            },
            settle_ms: 1800,
        },
        Scene {
            name: "list-fx",
            // 作った列の作り方の窓（式を書く・部品から作る）
            run: |_, cx| {
                to_table(cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    cx.update(|cx| {
                        table(cx).update(cx, |t, cx| {
                            t.open_panel(cx);
                            t.add_calc("板厚×幅", "round([板厚] * [板幅], 1)", None, None, cx);
                            t.open_formula("板厚×幅", cx);
                        })
                    });
                })
                .detach();
            },
            settle_ms: 2200,
        },
        Scene {
            name: "list-fx-saved",
            // 作った列の作り方の窓（≡ 保存したルール）
            run: |_, cx| {
                to_table(cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    cx.update(|cx| {
                        table(cx).update(cx, |t, cx| {
                            t.open_panel(cx);
                            t.demo_saved_rules(cx);
                        })
                    });
                })
                .detach();
            },
            settle_ms: 2200,
        },
        Scene {
            name: "list-rule",
            // 読み替えルールの窓（組み立てる）
            run: |_, cx| {
                to_table(cx);
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(700)).await;
                    cx.update(|cx| {
                        table(cx).update(cx, |t, cx| {
                            t.open_panel(cx);
                            t.demo_rule(cx);
                        })
                    });
                })
                .detach();
            },
            settle_ms: 2200,
        },
    ]
}
