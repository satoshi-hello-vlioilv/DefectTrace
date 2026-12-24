//! 紙面（Doc）→ PDF。
//!
//! クレート（どれも typst が PDF を書くのに使い、保守されている。C の部品が無く、Windows・Linux とも cargo だけで作れる）:
//! - pdf-writer: PDF の物（ページ・字・画像・目次）を型で書く
//! - subsetter: 字のファイルから、紙面に出る字だけを残す（日本語の字は 1 つで数 MB〜数十 MB。全部を埋めると PDF が重い）
//! - ttf-parser: 字の番号（cmap）と幅を引く
//!
//! 決めたこと:
//! - 字は CID の字（Type0・Identity-H）で埋める。subsetter が字の番号を詰め直すので、詰め直した番号をそのまま CID にする。
//!   ToUnicode を付ける（PDF の字を選んで写せる・探せる）。太字は、字の線を少し太らせて描く（日本語の字のファイルは太字を別に持たないことが多い）。
//! - 字の幅が組んだ枠より広いとき（紙面は見積もりの幅で組む: layout.rs）は、横に縮めて枠に入れる（字を切らない・はみ出さない）。
//! - 画像は元の画素のまま埋める（8 ビットの灰色は灰色のまま、色は RGB。FlateDecode）。同じ画像は 1 度だけ。読めない画像は × の枠。

use super::font::FontFile;
use super::{rgb, Align, Doc, ImgRef, Item, ASCENT};
use crate::thumb::Raster;
use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, TextRenderingMode, UnicodeCmap};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use std::collections::{BTreeMap, HashMap};
use std::io::Write;

/// mm → pt
fn pt(mm: f32) -> f32 {
    mm * 72.0 / 25.4
}

fn deflate(b: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
    let _ = e.write_all(b);
    e.finish().unwrap_or_default()
}

/// 埋める字（字 → 詰め直した番号 CID、CID の幅〈1000 で 1 字〉）。
struct Glyphs {
    cid: HashMap<char, u16>,
    widths: BTreeMap<u16, f32>,
    subset: Vec<u8>,
    cff: bool,
}

fn glyphs(doc: &Doc, font: &FontFile) -> Result<Glyphs, String> {
    let face = ttf_parser::Face::parse(&font.data, font.index).map_err(|e| format!("字のファイルを読めません: {e}"))?;
    let upem = face.units_per_em() as f32;
    let mut remap = subsetter::GlyphRemapper::new();
    let (mut cid, mut widths) = (HashMap::new(), BTreeMap::new());
    for c in doc.texts().flat_map(str::chars) {
        if cid.contains_key(&c) {
            continue;
        }
        let g = face.glyph_index(c).unwrap_or(ttf_parser::GlyphId(0));
        let n = remap.remap(g.0);
        cid.insert(c, n);
        widths.insert(n, face.glyph_hor_advance(g).unwrap_or(0) as f32 * 1000.0 / upem);
    }
    let subset = subsetter::subset(&font.data, font.index, &remap).map_err(|e| format!("字の一部を作れません: {e}"))?;
    Ok(Glyphs { cid, widths, subset, cff: face.tables().cff.is_some() })
}

/// 字の名前の頭に付ける 6 字（部分の字の印。使った字から作る: 同じ紙面からは同じ PDF）。
fn subset_tag(g: &Glyphs) -> String {
    let mut h: u32 = 2166136261;
    for (c, n) in g.cid.iter().map(|(c, n)| (*c as u32, *n as u32)).collect::<BTreeMap<_, _>>() {
        h = (h ^ c ^ (n << 16)).wrapping_mul(16777619);
    }
    (0..6).map(|i| (b'A' + ((h >> (i * 5)) % 26) as u8) as char).collect()
}

/// PDF を書く。load: 画像を読む（Doc.images の 1 つ → 画素）。
pub fn write(doc: &Doc, font: &FontFile, load: &dyn Fn(&ImgRef) -> Option<Raster>) -> Result<Vec<u8>, String> {
    let gl = glyphs(doc, font)?;
    let face = ttf_parser::Face::parse(&font.data, font.index).map_err(|e| e.to_string())?;
    let upem = face.units_per_em() as f32;
    let k = |v: i16| v as f32 * 1000.0 / upem;
    let mut next = 1;
    let mut id = || {
        next += 1;
        Ref::new(next - 1)
    };
    let (catalog, tree, info) = (id(), id(), id());
    let (type0, cidf, desc, file, tounicode) = (id(), id(), id(), id(), id());
    let mut pdf = Pdf::new();
    let (pw, ph) = (pt(doc.paper.w), pt(doc.paper.h));

    // 画像（使われる物だけ。同じ番号は 1 度）
    let mut used: Vec<usize> =
        doc.pages.iter().flat_map(|p| &p.items).filter_map(|it| if let Item::Image { src, .. } = it { Some(*src) } else { None }).collect();
    used.sort_unstable();
    used.dedup();
    let mut xobj: HashMap<usize, Ref> = HashMap::new();
    for src in used {
        let Some(r) = doc.images.get(src).and_then(load) else { continue };
        let rid = id();
        let data = deflate(&r.px);
        let mut x = pdf.image_xobject(rid, &data);
        x.filter(Filter::FlateDecode);
        x.width(r.w as i32).height(r.h as i32).bits_per_component(8);
        if r.ch == 3 {
            x.color_space().device_rgb();
        } else {
            x.color_space().device_gray();
        }
        x.finish();
        xobj.insert(src, rid);
    }

    // ページ
    let base = format!("{}+{}", subset_tag(&gl), font.family.replace(' ', ""));
    let mut page_ids = vec![];
    for page in &doc.pages {
        let (pid, cid) = (id(), id());
        page_ids.push(pid);
        let mut c = Content::new();
        for it in &page.items {
            draw(&mut c, it, &gl, ph, &xobj);
        }
        let data = deflate(&c.finish());
        pdf.stream(cid, &data).filter(Filter::FlateDecode);
        let mut p = pdf.page(pid);
        p.media_box(Rect::new(0.0, 0.0, pw, ph)).parent(tree).contents(cid);
        let mut res = p.resources();
        res.fonts().pair(Name(b"F1"), type0);
        let mut xs = res.x_objects();
        for (src, r) in &xobj {
            xs.pair(Name(format!("Im{src}").as_bytes()), *r);
        }
    }
    pdf.pages(tree).kids(page_ids.iter().copied()).count(page_ids.len() as i32);
    pdf.catalog(catalog).pages(tree);
    pdf.document_info(info).title(TextStr(&doc.title)).creator(TextStr(&crate::brand::brand().name)).producer(TextStr("dt_core::report"));

    // 字（Type0 → CID の字 → 字の説明 → 字の中身）
    let sys = SystemInfo { registry: Str(b"Adobe"), ordering: Str(b"Identity"), supplement: 0 };
    pdf.type0_font(type0)
        .base_font(Name(base.as_bytes()))
        .encoding_predefined(Name(b"Identity-H"))
        .descendant_font(cidf)
        .to_unicode(tounicode);
    let mut cf = pdf.cid_font(cidf);
    cf.subtype(if gl.cff { CidFontType::Type0 } else { CidFontType::Type2 })
        .base_font(Name(base.as_bytes()))
        .system_info(sys)
        .font_descriptor(desc)
        .default_width(1000.0);
    if !gl.cff {
        cf.cid_to_gid_map_predefined(Name(b"Identity"));
    }
    let mut w = cf.widths();
    for (n, wd) in &gl.widths {
        w.consecutive(*n, [*wd]);
    }
    w.finish();
    cf.finish();
    let bb = face.global_bounding_box();
    let mut fd = pdf.font_descriptor(desc);
    fd.name(Name(base.as_bytes()))
        .flags(FontFlags::SYMBOLIC)
        .bbox(Rect::new(k(bb.x_min), k(bb.y_min), k(bb.x_max), k(bb.y_max)))
        .italic_angle(0.0)
        .ascent(k(face.ascender()))
        .descent(k(face.descender()))
        .cap_height(k(face.capital_height().unwrap_or(face.ascender())))
        .stem_v(80.0);
    if gl.cff {
        fd.font_file3(file);
    } else {
        fd.font_file2(file);
    }
    fd.finish();
    let sub = deflate(&gl.subset);
    let mut s = pdf.stream(file, &sub);
    s.filter(Filter::FlateDecode);
    if gl.cff {
        s.pair(Name(b"Subtype"), Name(b"OpenType"));
    }
    s.finish();
    let mut cmap = UnicodeCmap::new(Name(b"Custom"), sys);
    for (ch, n) in gl.cid.iter().collect::<BTreeMap<_, _>>() {
        cmap.pair(*n, *ch);
    }
    let cm = cmap.finish();
    pdf.cmap(tounicode, &cm);
    Ok(pdf.finish())
}

/// 置く物 1 つを描く。
fn draw(c: &mut Content, it: &Item, gl: &Glyphs, ph: f32, xobj: &HashMap<usize, Ref>) {
    let f = |v: u8| v as f32 / 255.0;
    let y = |mm: f32| ph - pt(mm);
    match it {
        Item::Text { x, y: ty, w, size, text, bold, align, color } => {
            let (r, g, b) = rgb(color);
            let s = pt(*size);
            let enc: Vec<u8> = text.chars().flat_map(|ch| gl.cid.get(&ch).copied().unwrap_or(0).to_be_bytes()).collect();
            let adv: f32 = text.chars().map(|ch| gl.cid.get(&ch).and_then(|n| gl.widths.get(n)).copied().unwrap_or(1000.0)).sum();
            let tw = adv / 1000.0 * s;
            // 枠に入らない（見積もりより実際の字が広い）ときは横に縮める
            let (hs, tw) = if tw > pt(*w) && tw > 0.0 { (pt(*w) / tw, pt(*w)) } else { (1.0, tw) };
            let x0 = match align {
                Align::Left => pt(*x),
                Align::Center => pt(*x) + (pt(*w) - tw) / 2.0,
                Align::Right => pt(*x) + pt(*w) - tw,
            };
            c.begin_text();
            c.set_font(Name(b"F1"), s);
            c.set_fill_rgb(f(r), f(g), f(b));
            if *bold {
                c.set_text_rendering_mode(TextRenderingMode::FillStroke);
                c.set_stroke_rgb(f(r), f(g), f(b));
                c.set_line_width(s * 0.035);
            }
            c.set_text_matrix([hs, 0.0, 0.0, 1.0, x0, y(ty + size * ASCENT)]);
            c.show(Str(&enc));
            c.end_text();
            if *bold {
                c.set_text_rendering_mode(TextRenderingMode::Fill);
            }
        }
        Item::Line { x1, y1, x2, y2, width, color } => {
            let (r, g, b) = rgb(color);
            c.set_stroke_rgb(f(r), f(g), f(b));
            c.set_line_width(pt(*width));
            c.move_to(pt(*x1), y(*y1));
            c.line_to(pt(*x2), y(*y2));
            c.stroke();
        }
        Item::Rect { x, y: ry, w, h, width, color, fill } => {
            if let Some(fl) = fill {
                let (r, g, b) = rgb(fl);
                c.set_fill_rgb(f(r), f(g), f(b));
                c.rect(pt(*x), y(ry + h), pt(*w), pt(*h));
                c.fill_nonzero();
            }
            if *width > 0.0 {
                let (r, g, b) = rgb(color);
                c.set_stroke_rgb(f(r), f(g), f(b));
                c.set_line_width(pt(*width));
                c.rect(pt(*x), y(ry + h), pt(*w), pt(*h));
                c.stroke();
            }
        }
        Item::Polys { polys, color } => {
            let (r, g, b) = rgb(color);
            c.set_fill_rgb(f(r), f(g), f(b));
            for p in polys {
                for (i, v) in p.iter().enumerate() {
                    if i == 0 {
                        c.move_to(pt(v[0]), y(v[1]));
                    } else {
                        c.line_to(pt(v[0]), y(v[1]));
                    }
                }
                c.close_path();
            }
            // 重なりも塗る（偶奇だと、重なった所が抜ける）
            c.fill_nonzero();
        }
        Item::Image { x, y: iy, w, h, src } => match xobj.get(src) {
            Some(_) => {
                c.save_state();
                c.transform([pt(*w), 0.0, 0.0, pt(*h), pt(*x), y(iy + h)]);
                c.x_object(Name(format!("Im{src}").as_bytes()));
                c.restore_state();
            }
            // 読めない画像: × の枠
            None => {
                c.set_stroke_rgb(0.6, 0.6, 0.6);
                c.set_line_width(0.5);
                c.rect(pt(*x), y(iy + h), pt(*w), pt(*h));
                c.move_to(pt(*x), y(*iy));
                c.line_to(pt(x + w), y(iy + h));
                c.move_to(pt(x + w), y(*iy));
                c.line_to(pt(*x), y(iy + h));
                c.stroke();
            }
        },
    }
}
