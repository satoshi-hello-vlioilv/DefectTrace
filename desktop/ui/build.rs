//! 作る前の準備: アイコンと起動画面の絵を描き、Windows の exe にアイコンと版の情報を埋め込む。
//! アイコンの絵は作業用の道具 `xtask/src/icon.rs`、起動画面の絵は `xtask/src/splash.rs` の 1 箇所が描く（.ico をリポジトリへ置くと同じ絵が 2 箇所になるので、作るたびに書き出す）。
//! 窓の DPI の扱い（Per-Monitor V2）と部品の見た目の宣言（manifest）は GPUI が埋め込む（gpui の windows-manifest）。
use std::path::{Path, PathBuf};

/// 中身が違うときだけ書く（同じ物を書き直すと、作り直しが続く）
fn write_if_changed(p: &Path, body: &[u8]) {
    if std::fs::read(p).ok().as_deref() != Some(body) {
        std::fs::write(p, body).unwrap_or_else(|e| panic!("書けません（{}）: {e}", p.display()));
    }
}

fn main() {
    // exe が名乗る「作ったコミット」。CI が渡す（desktop.yml の DT_BUILD_COMMIT）。手元で作った exe は空
    println!("cargo:rerun-if-env-changed=DT_BUILD_COMMIT");
    println!("cargo:rustc-env=DT_BUILD_COMMIT={}", std::env::var("DT_BUILD_COMMIT").unwrap_or_default());
    println!("cargo:rerun-if-changed=../../program/app/brand.json");
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    // 窓の中で使う絵。include_bytes!(concat!(env!("OUT_DIR"), …)) で取り込む
    write_if_changed(&out.join("icon.ico"), &xtask::icon::ico());
    splash_art(&out);
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_resource(&out);
    }
}

/// 起動画面の絵（xtask/src/splash.rs）を書き出し、置き場の表 splash_art.rs を作る（ui/src/views/splash.rs が include! で取り込む）。
fn splash_art(out: &Path) {
    use xtask::splash;
    let mut parts = String::new();
    for p in splash::parts() {
        let file = format!("splash-{}.png", p.name);
        write_if_changed(&out.join(&file), &p.png);
        parts += &format!("    ({:?}, {:?}, include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{file}\"))),\n", p.name, p.at);
    }
    let splash::Rows { from, step, rows, across, up } = splash::rows();
    let rings: [Vec<[f32; 2]>; 10] = xtask::art::stain_rings();
    let code = format!(
        "/// 絵（名前・窓の中の置き場〈論理 px の x・y・幅・高さ〉・PNG）\n\
         const PARTS: &[(&str, [f32; 4], &[u8])] = &[\n{parts}];\n\
         /// 窓の大きさ（この大きさのときの置き場で書いてある）\n\
         const FRAME: [f32; 2] = {:?};\n\
         /// 板の上の点の置き場の表: 始まりの x・間・板の真ん中の置き場（奥行きで割る前の x・y と、奥行き）・幅と上の向きの増え方\n\
         const FROM: f32 = {from:?};\n\
         const STEP: f32 = {step:?};\n\
         const ROWS: [[f32; 3]; {}] = {rows:?};\n\
         const ACROSS: [f32; 3] = {across:?};\n\
         const UP: [f32; 3] = {up:?};\n\
         /// 板の先の x（起動したとき・いちばん手前）と、両脇のロールまでの x\n\
         const TRAVEL: [f32; 2] = {:?};\n\
         const APART: f32 = {:?};\n\
         /// 区切り（板の x・灯の x・y）\n\
         const GATES: [[f32; 3]; 3] = {:?};\n\
         /// 汚れの濃さが同じ所の輪（薄い方から。幅の向き・進む向き）\n\
         const RINGS: [&[[f32; 2]]; {}] = [{}];\n",
        splash::FRAME,
        rows.len(),
        splash::TRAVEL,
        splash::APART,
        splash::gates(),
        rings.len(),
        rings.iter().map(|r| format!("&{r:?}")).collect::<Vec<_>>().join(", "),
    );
    write_if_changed(&out.join("splash_art.rs"), code.as_bytes());
}

/// exe のアイコン（ID 1。GPUI の窓が題名の横・タスクバーに出すのもこの ID）と、プロパティの「詳細」に出る版の情報。
fn windows_resource(out: &Path) {
    let brand: serde_json::Value = serde_json::from_str(include_str!("../../program/app/brand.json")).expect("brand.json");
    let text = |k: &str| brand[k].as_str().unwrap_or_default().replace('"', "\"\"");
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap();
    let nums: Vec<u16> = ver.split('.').map(|n| n.parse().unwrap_or(0)).chain([0; 4]).take(4).collect();
    let comma = nums.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "icon.ico"
1 VERSIONINFO
FILEVERSION {comma}
PRODUCTVERSION {comma}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "041104B0"
    BEGIN
      VALUE "FileDescription", "{name} — {sub}"
      VALUE "ProductName", "{name}"
      VALUE "FileVersion", "{ver}"
      VALUE "ProductVersion", "{ver}"
      VALUE "OriginalFilename", "{exe}"
      VALUE "InternalName", "{exe}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0411, 1200
  END
END
"#,
        name = text("name"),
        sub = text("subtitle"),
        exe = text("exe"),
    );
    let rc_path = out.join("app.rc");
    write_if_changed(&rc_path, rc.as_bytes());
    embed_resource::compile(&rc_path, embed_resource::NONE).manifest_optional().expect("exe のアイコンと版の情報を埋め込めません");
}
