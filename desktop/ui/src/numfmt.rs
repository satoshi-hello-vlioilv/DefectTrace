//! 数の書式（Excel と同じ書式コード。版 4.14 の lotscope/num-format.js を移す: 画像情報・ロット情報の札の書式と、ロット表の列の書式が使う）。
//!
//! 今は仮の中身（書式を読まずにそのまま出す）。担当のエージェントが num-format.js と同じ答えにする（試験も num-format.js の答えから）。

/// 書式を当てた字と色（書式の [赤] などの色。無ければ空）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Formatted {
    pub text: String,
    pub color: String,
}

/// 書式コード code で v を書く（v が None なら空）。
pub fn format(v: Option<f64>, code: &str) -> Formatted {
    let _ = code;
    Formatted { text: v.map(|x| x.to_string()).unwrap_or_default(), color: String::new() }
}

/// 書式を当てた字だけ。
pub fn text(v: f64, code: &str) -> String {
    format(Some(v), code).text
}

/// 書式コードの誤り（利用者に見せる言葉。空なら使える）。
pub fn check(code: &str) -> Vec<String> {
    let _ = code;
    vec![]
}
