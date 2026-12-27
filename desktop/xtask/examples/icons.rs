//! 絵を描いて見る: アイコン（icon.ico・icon-512.png）と、起動画面の部品（<番号>-<名前>.png と置き場）。
//!
//!     cd desktop && cargo run -p xtask --example icons -- <出力フォルダ>
fn main() -> std::io::Result<()> {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("出力フォルダ"));
    std::fs::create_dir_all(&out)?;
    std::fs::write(out.join("icon.ico"), xtask::icon::ico())?;
    std::fs::write(out.join("icon-512.png"), xtask::icon::png(512))?;
    let t = std::time::Instant::now();
    let parts = xtask::splash::parts();
    eprintln!(
        "起動画面 {} 枚 {} KB {:.1} 秒",
        parts.len(),
        parts.iter().map(|p| p.png.len()).sum::<usize>() / 1024,
        t.elapsed().as_secs_f32()
    );
    for (i, p) in parts.iter().enumerate() {
        println!("{i:03}-{} {:?}", p.name, p.at);
        std::fs::write(out.join(format!("{i:03}-{}.png", p.name)), &p.png)?;
    }
    Ok(())
}
