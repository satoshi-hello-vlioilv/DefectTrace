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

/// 品質異常の窓に替え、読み終えた頃に f を呼ぶ（条件・小窓を出した場面）。
fn on_quality(cx: &mut App, f: fn(&mut LotTable, &mut Context<LotTable>)) {
    model(cx).update(cx, |m, cx| m.set_mode(Mode::Quality, cx));
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(900)).await;
        cx.update(|cx| quality_view(cx).update(cx, f));
    })
    .detach();
}

/// 撮影の場面（examples/shoot.rs が撮る）。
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
