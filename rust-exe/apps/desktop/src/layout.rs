use lopdf::{
    Document, Object,
    content::{Content, Operation},
    dictionary,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;
use windows::{
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Graphics::Imaging::BitmapDecoder,
    Media::Ocr::OcrEngine,
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Scanner {
    doc: PdfDocument,
    ocr: OcrEngine,
}
impl Scanner {
    fn open(path: &Path) -> Result<Self> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(&std::fs::read(path)?)?;
        writer.StoreAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        Ok(Self {
            doc: PdfDocument::LoadFromStreamAsync(&stream)?.join()?,
            ocr: OcrEngine::TryCreateFromUserProfileLanguages()
                .map_err(|_| "请先安装 Windows OCR 识别语言包")?,
        })
    }
    fn scan(&self, n: u32) -> Result<Vec<Value>> {
        let page = self.doc.GetPage(n)?;
        let size = page.Size()?;
        let scale = (OcrEngine::MaxImageDimension()?.min(3000) as f32
            / size.Width.max(size.Height))
        .min(3.);
        let opts = PdfPageRenderOptions::new()?;
        opts.SetDestinationWidth((size.Width * scale).max(1.) as u32)?;
        opts.SetDestinationHeight((size.Height * scale).max(1.) as u32)?;
        let stream = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&stream, &opts)?
            .join()?;
        page.Close()?;
        stream.Seek(0)?;
        let bmp = BitmapDecoder::CreateAsync(&stream)?
            .join()?
            .GetSoftwareBitmapAsync()?
            .join()?;
        let (w, h) = (bmp.PixelWidth()? as f32, bmp.PixelHeight()? as f32);
        let result = self.ocr.RecognizeAsync(&bmp)?.join()?;
        let mut blocks = Vec::new();
        for line in result.Lines()? {
            let mut words = Vec::new();
            let mut rect = [0f32; 4];
            let mut flush = |words: &mut Vec<String>, r: [f32; 4]| {
                if words.is_empty() {
                    return;
                }
                let text = super::extensions::join_cjk(&words.join(" "));
                words.clear();
                if !text.trim().is_empty() {
                    blocks.push(
                        json!({"text":text,"label":format!("第 {} 页 · OCR {}",n+1,blocks.len()+1),
                        "meta":{"page":n,"rect":[r[0]/w,r[1]/h,r[2]/w,r[3]/h]}}),
                    );
                }
            };
            for word in line.Words()? {
                let b = word.BoundingRect()?;
                // A wide gap inside an OCR line usually separates table cells or columns.
                if !words.is_empty() && b.X - rect[2] > b.Height * 1.4 {
                    flush(&mut words, rect);
                }
                if words.is_empty() {
                    rect = [b.X, b.Y, b.X + b.Width, b.Y + b.Height]
                }
                rect = [
                    rect[0].min(b.X),
                    rect[1].min(b.Y),
                    rect[2].max(b.X + b.Width),
                    rect[3].max(b.Y + b.Height),
                ];
                words.push(word.Text()?.to_string());
            }
            flush(&mut words, rect);
        }
        Ok(blocks)
    }
}

pub fn extract(path: &Path, layout: bool) -> Result<String> {
    if layout {
        let scanner = Scanner::open(path)?;
        let mut rows = Vec::new();
        for n in 0..scanner.doc.PageCount()? {
            rows.extend(scanner.scan(n)?);
            if rows.len() > 50000 {
                return Err("版式分块超过 50000，请拆分 PDF".into());
            }
        }
        if rows.is_empty() {
            return Err("Windows OCR 未识别出文字，请检查语言包".into());
        }
        return Ok(serde_json::to_string(&rows)?);
    }
    let doc = Document::load(path)?;
    let mut scanner = None;
    let mut pages = Vec::new();
    for n in doc.get_pages().keys() {
        let mut text = doc.extract_text(&[*n]).unwrap_or_default();
        if !text.chars().any(char::is_alphabetic) {
            if scanner.is_none() {
                scanner = Some(Scanner::open(path)?);
            }
            let rows = scanner.as_ref().unwrap().scan(n - 1)?;
            if !rows.is_empty() {
                text = rows
                    .iter()
                    .filter_map(|r| r["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
            }
        }
        pages.push(text);
    }
    Ok(pages.join("\x0c"))
}

pub fn source(path: &Path) -> Result<String> {
    Ok(json!({"layout":1,"path":path,"sha256":format!("{:x}",Sha256::digest(std::fs::read(path)?))}).to_string())
}

fn inherited(doc: &Document, mut id: lopdf::ObjectId, key: &[u8]) -> Option<Object> {
    for _ in 0..64 {
        let page = doc.get_object(id).ok()?.as_dict().ok()?;
        if let Ok(v) = page.get(key) {
            return doc.dereference(v).ok().map(|(_, v)| v.clone());
        }
        id = page.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

fn fit(text: &str, w: f32, h: f32) -> Option<(f32, Vec<String>)> {
    let mut size = (h * 0.86).min(24.);
    while size >= 6. {
        let cols = (w / size).floor() as usize;
        let lines = (h / (size * 1.15)).floor() as usize;
        if cols > 0 && text.encode_utf16().count() <= cols.saturating_mul(lines) {
            let mut out = Vec::new();
            let mut line = String::new();
            let mut used = 0;
            for ch in text.chars() {
                if used + ch.len_utf16() > cols {
                    out.push(std::mem::take(&mut line));
                    used = 0;
                }
                used += ch.len_utf16();
                line.push(ch);
            }
            out.push(line);
            if out.len() <= lines && used <= cols {
                return Some((size, out));
            }
        }
        size -= 0.5;
    }
    None
}

#[test]
fn wrapping() {
    let text = "Hello 中文 test";
    let (_, lines) = fit(text, 60., 24.).unwrap();
    assert!(lines.len() > 1);
    assert_eq!(lines.concat(), text);
    assert!(fit(&text.repeat(50), 60., 24.).is_none());
}

pub fn render(info: &Value, rows: &[Value], dual: bool) -> Result<Vec<u8>> {
    let path = Path::new(info["path"].as_str().ok_or("缺少 PDF 路径")?);
    if std::fs::metadata(path)?.len() > 32 * 1024 * 1024 {
        return Err("源文件超出限制".into());
    }
    let data = std::fs::read(path)?;
    if info["sha256"] != format!("{:x}", Sha256::digest(&data)) {
        return Err("源 PDF 已变更，请重新导入".into());
    }
    let mut doc = Document::load_mem(&data)?;
    drop(data);
    let pages = doc.get_pages();
    let parent = doc.new_object_id();
    let font = super::pdf::add_font(&mut doc);
    let mut kids = Vec::new();
    let mut notes = Vec::new();
    for (num, id) in pages {
        let mut page = doc.get_object(id)?.as_dict()?.clone();
        for key in ["MediaBox", "CropBox", "Resources", "Rotate"] {
            if let Some(v) = inherited(&doc, id, key.as_bytes()) {
                page.set(key, v);
            }
        }
        let bounds = page
            .get(b"CropBox")
            .or_else(|_| page.get(b"MediaBox"))?
            .as_array()?;
        if bounds.len() != 4 {
            return Err("PDF 页面尺寸无效".into());
        }
        let (x, y) = (bounds[0].as_float()?, bounds[1].as_float()?);
        let (w, h) = (bounds[2].as_float()? - x, bounds[3].as_float()? - y);
        let angle = page
            .get(b"Rotate")
            .and_then(Object::as_i64)
            .unwrap_or(0)
            .rem_euclid(360);
        let (width, height, transform) = match angle {
            90 => (h, w, [0., 1., -1., 0., x + w, y]),
            180 => (w, h, [-1., 0., 0., -1., x + w, y + h]),
            270 => (h, w, [0., -1., 1., 0., x, y + h]),
            _ => (w, h, [1., 0., 0., 1., x, y]),
        };
        page.set("Parent", parent);
        if dual {
            doc.objects.insert(id, page.clone().into());
            kids.push(Object::Reference(id));
        }
        let mut resources = page
            .get(b"Resources")
            .and_then(Object::as_dict)
            .cloned()
            .unwrap_or_default();
        let mut fonts = resources
            .get(b"Font")
            .and_then(|f| doc.dereference(f))
            .and_then(|(_, f)| f.as_dict())
            .cloned()
            .unwrap_or_default();
        fonts.set("IndexTranslation", font);
        resources.set("Font", fonts);
        page.set("Resources", resources);
        let mut ops = vec![
            Operation::new("Q", vec![]),
            Operation::new("q", vec![]),
            Operation::new("cm", transform.into_iter().map(Object::Real).collect()),
        ];
        for row in rows.iter().filter(|r| r["meta"]["page"] == num - 1) {
            let text = super::value(&row["result"]).replace(['\n', '\r'], " ");
            if text.trim().is_empty() {
                continue;
            }
            let r: [f32; 4] = serde_json::from_value(row["meta"]["rect"].clone())?;
            let left = r[0] * width;
            let bottom = (1. - r[3]) * height;
            let bw = (r[2] - r[0]) * width;
            let bh = (r[3] - r[1]) * height;
            if bw <= 0. || bh <= 0. {
                continue;
            }
            let (size,lines)=fit(&text,bw,bh).unwrap_or_else(||{
                let label=format!("[{}]",notes.len()+1);
                notes.push(json!({"result":format!("第 {num} 页 {label}  {}\n{text}",super::value(&row["text"]))}));
                ((bh*0.86).min(bw/label.len() as f32),vec![label])
            });
            ops.extend([
                Operation::new("g", vec![1.into()]),
                Operation::new("re", vec![left.into(), bottom.into(), bw.into(), bh.into()]),
                Operation::new("f", vec![]),
                Operation::new("g", vec![0.into()]),
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["IndexTranslation".into(), size.into()]),
                Operation::new("Td", vec![left.into(), (bottom + bh - size * 0.95).into()]),
            ]);
            for line in lines {
                ops.push(Operation::new(
                    "Tj",
                    vec![Object::String(
                        line.encode_utf16().flat_map(u16::to_be_bytes).collect(),
                        lopdf::StringFormat::Hexadecimal,
                    )],
                ));
                ops.push(Operation::new("Td", vec![0.into(), (-size * 1.15).into()]));
            }
            ops.push(Operation::new("ET", vec![]));
        }
        ops.push(Operation::new("Q", vec![]));
        let mut streams = vec![Object::Reference(
            doc.add_object(lopdf::Stream::new(dictionary! {}, b"q\n".to_vec())),
        )];
        streams.extend(doc.get_page_contents(id).into_iter().map(Object::Reference));
        streams.push(
            doc.add_object(lopdf::Stream::new(
                dictionary! {},
                Content { operations: ops }.encode()?,
            ))
            .into(),
        );
        page.set("Contents", streams);
        let translated = if dual {
            doc.add_object(page)
        } else {
            doc.objects.insert(id, page.into());
            id
        };
        kids.push(Object::Reference(translated));
    }
    super::pdf::append(&mut doc, parent, font, &notes, false, &mut kids)?;
    doc.objects.insert(
        parent,
        dictionary! {"Type"=>"Pages","Count"=>kids.len() as i64,"Kids"=>kids}.into(),
    );
    doc.catalog_mut()?.set("Pages", parent);
    doc.prune_objects();
    let mut output = Vec::new();
    doc.save_to(&mut output)?;
    Ok(output)
}

#[test]
#[ignore = "needs Windows OCR and fixture"]
fn mixed_pdf() -> Result<()> {
    let path = std::path::PathBuf::from(std::env::var_os("INDEX_PDF_FIXTURE").unwrap());
    let text = extract(&path, false)?;
    assert!(text.split('\x0c').nth(1).is_some_and(|p| p.len() > 15));
    let mut rows: Vec<Value> = serde_json::from_str(&extract(&path, true)?)?;
    for i in 0..2 {
        assert!(rows.iter().filter(|r| r["meta"]["page"] == i).count() >= 5);
    }
    for row in &mut rows {
        row["result"] = "年度报告".into();
    }
    let info = serde_json::from_str(&source(&path)?)?;
    for dual in [false, true] {
        let data = render(&info, &rows, dual)?;
        let doc = Document::load_mem(&data)?;
        assert!(doc.get_pages().len() >= if dual { 4 } else { 2 });
        std::fs::write(path.with_extension(format!("{dual}.pdf")), data)?;
    }
    rows[0]["result"] = "超长译文".repeat(120).into();
    let data = render(&info, &rows, false)?;
    let doc = Document::load_mem(&data)?;
    assert!(doc.get_pages().len() > 2);
    assert!(doc.extract_text(&[3])?.contains("超长译文"));
    println!("{} OCR blocks", rows.len());
    Ok(())
}
