//! 起動画面（仮。担当 F の物に差し替える。口の形だけ合わせてある）。
use gpui::{div, prelude::*, Context, Window};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub struct SplashStep {
    pub id: &'static str,
    pub title: &'static str,
    pub detail: String,
    pub state: &'static str,
}

pub struct SplashState {
    pub name: String,
    pub subtitle: String,
    pub version: String,
    pub steps: Vec<SplashStep>,
    pub fail: Option<(String, String)>,
    pub started: Instant,
}

impl SplashState {
    pub fn new(name: &str, subtitle: &str) -> Self {
        let st = |id, title, detail: &str, state| SplashStep { id, title, detail: detail.into(), state };
        SplashState {
            name: name.into(),
            subtitle: subtitle.into(),
            version: String::new(),
            steps: vec![
                st("program", "アプリの中身を探す", "exe と並ぶ program フォルダ", "now"),
                st("update", "新しい版を確かめる", "配る置き場（設定の update_source）", "wait"),
                st("open", "画面を開く", "", "wait"),
            ],
            fail: None,
            started: Instant::now(),
        }
    }
    pub fn step(&mut self, id: &str, state: &'static str, detail: &str) {
        let Some(k) = self.steps.iter().position(|s| s.id == id) else { return };
        self.steps[k].state = state;
        if !detail.is_empty() {
            self.steps[k].detail = detail.into();
        }
        if state == "ok" {
            if let Some(n) = self.steps.get_mut(k + 1).filter(|n| n.state == "wait") {
                n.state = "now";
            }
        }
    }
    pub fn fail(&mut self, title: &str, detail: &str) {
        for s in &mut self.steps {
            if s.state == "now" {
                s.state = "bad";
            }
        }
        self.fail = Some((title.into(), detail.into()));
    }
    pub fn set_version(&mut self, v: &str) {
        self.version = v.into();
    }
}

pub type SplashShared = Arc<Mutex<SplashState>>;

pub struct Splash {
    state: SplashShared,
}

impl Splash {
    pub fn new(state: SplashShared, _icon_png: Vec<u8>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Splash { state }
    }
}

impl Render for Splash {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.lock().unwrap();
        div().size_full().child(s.name.clone())
    }
}
