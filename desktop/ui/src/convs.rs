//! 変換表の、画面の側の窓口。表そのものは中身の `dt_core::conversions::current()`（画面も同じ処理の中にいる）で、
//! ここは「聞きに行く・直す・替わったら全部の画面を描き直す」だけを受け持つ。

use crate::api::{api, Res};
use dt_core::conversions::current;
use gpui::prelude::*;
use gpui::{App, Context, Entity, Global, Task};
use serde_json::{json, Value};
use std::time::Duration;

/// ほかの人が直した表を取り込む間隔
const EVERY: Duration = Duration::from_secs(120);

pub struct Convs {
    /// 共有を読めなかった理由（空なら読めている）
    pub problem: String,
    /// 一度でも聞けたか
    pub asked: bool,
    /// 全員で共有しているか（していなければこの PC だけ）
    pub shared: bool,
    ver: u64,
    _poll: Task<()>,
}

struct Handle(Entity<Convs>);
impl Global for Handle {}

pub fn convs(cx: &App) -> Entity<Convs> {
    cx.global::<Handle>().0.clone()
}

pub fn install(cx: &mut App) {
    let e = cx.new(|cx| {
        let poll = cx.spawn(async move |this, cx| loop {
            if this.update(cx, |me: &mut Convs, cx| me.call("GET", "", "", json!({}), cx, |_, _, _| {})).is_err() {
                return;
            }
            cx.background_executor().timer(EVERY).await;
        });
        Convs { problem: String::new(), asked: false, shared: false, ver: current().ver, _poll: poll }
    });
    cx.set_global(Handle(e));
}

impl Convs {
    /// `/api/conversions<path>` へ尋ねる・直す。答えの表に替わっていれば、全部の画面を描き直してから done を呼ぶ。
    pub fn call(
        &mut self,
        method: &'static str,
        path: &str,
        query: &str,
        body: Value,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Res<Value>, &mut Context<Self>) + 'static,
    ) {
        let (a, path, query) = (api(cx), format!("/api/conversions{path}"), query.to_string());
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { a.call_json(method, &path, &query, (method == "POST").then_some(&body)) }).await;
            let _ = this.update(cx, |me, cx| {
                if let Some(v) = r.as_ref().ok().filter(|v| v["tables"].is_array()) {
                    me.problem = v["problem"].as_str().unwrap_or("").into();
                    me.shared = v["shared"].is_string();
                    me.asked = true;
                    let ver = current().ver;
                    if std::mem::replace(&mut me.ver, ver) != ver {
                        cx.refresh_windows();
                    }
                    cx.notify();
                }
                done(me, r, cx);
            });
        })
        .detach();
    }
}
