use lopdf::{
    Document, Object, Stream,
    content::{Content, Operation},
    dictionary,
};
use serde_json::Value;

// Reflow source and translation on A4 sheets. Keep the text selectable.
pub fn render(rows: &[Value], dual: bool) -> lopdf::Result<Vec<u8>> {
    let mut doc = Document::with_version("1.5");
    let pages = doc.new_object_id();
    let font = add_font(&mut doc);
    let mut kids = Vec::new();
    append(&mut doc, pages, font, rows, dual, &mut kids)?;
    doc.objects.insert(
        pages,
        dictionary! {"Type"=>"Pages","Kids"=>kids.clone(),"Count"=>kids.len() as i64,"MediaBox"=>vec![0.into(),0.into(),595.into(),842.into()]}.into(),
    );
    let catalog = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    doc.trailer.set("Root", catalog);
    let mut data = Vec::new();
    doc.save_to(&mut data)?;
    Ok(data)
}

pub fn append(
    doc: &mut Document,
    pages: lopdf::ObjectId,
    font: lopdf::ObjectId,
    rows: &[Value],
    dual: bool,
    kids: &mut Vec<Object>,
) -> lopdf::Result<()> {
    let mut lines = vec![];
    for row in rows {
        let src = super::value(&row["text"]);
        let dst = super::value(&row["result"]);
        for (text, shade) in [(src, if dst.is_empty() { 0. } else { 0.42 }), (dst, 0.)] {
            if text.is_empty() || (!dual && shade > 0.) {
                continue;
            }
            for line in text.lines() {
                let chars = line.chars().collect::<Vec<_>>();
                for chunk in chars.chunks(43) {
                    lines.push((chunk.iter().collect::<String>(), shade));
                }
            }
        }
        lines.push((String::new(), 0.));
    }

    for sheet in lines.chunks(42) {
        let mut ops = vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 11.into()]),
            Operation::new("Td", vec![48.into(), 790.into()]),
        ];
        for (line, shade) in sheet {
            let bytes = line
                .encode_utf16()
                .flat_map(u16::to_be_bytes)
                .collect::<Vec<_>>();
            ops.push(Operation::new("g", vec![Object::Real(*shade)]));
            ops.push(Operation::new(
                "Tj",
                vec![Object::String(bytes, lopdf::StringFormat::Hexadecimal)],
            ));
            ops.push(Operation::new("Td", vec![0.into(), (-18).into()]));
        }
        ops.push(Operation::new("ET", vec![]));
        let stream = doc.add_object(Stream::new(
            dictionary! {},
            Content { operations: ops }.encode()?,
        ));
        let page = doc.add_object(dictionary! {"Type"=>"Page","Parent"=>pages,"MediaBox"=>vec![0.into(),0.into(),595.into(),842.into()],"Contents"=>stream,"Resources"=>dictionary!{"Font"=>dictionary!{"F1"=>font}}});
        kids.push(Object::Reference(page));
    }
    Ok(())
}

#[test]
fn bilingual_roundtrip() {
    for dual in [true, false] {
        let rows = vec![serde_json::json!({"text":"Hello Windows","result":"中文测试"}); 50];
        let bytes = render(&rows, dual).unwrap();
        if let Some(dir) = std::env::var_os("INDEX_TRANSLATE_FIXTURES") {
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("translated-{dual}.pdf")),
                &bytes,
            )
            .unwrap();
        }
        let doc = Document::load_mem(&bytes).unwrap();
        assert!(doc.get_pages().len() > 1);
        let text = doc.extract_text(&[1]).unwrap();
        assert!(text.contains("中文测试"), "{text:?}");
        assert_eq!(text.contains("Hello Windows"), dual);
    }
}

pub fn add_font(doc: &mut Document) -> lopdf::ObjectId {
    let descriptor = doc.add_object(dictionary! {
        "Type"=>"FontDescriptor","FontName"=>"STSong-Light","Flags"=>4,
        "FontBBox"=>vec![(-200).into(),(-200).into(),1200.into(),1200.into()],
        "ItalicAngle"=>0,"Ascent"=>1000,"Descent"=>-200,"StemV"=>80,"CapHeight"=>700
    });
    let cid=doc.add_object(dictionary!{
 "Type"=>"Font","Subtype"=>"CIDFontType0","BaseFont"=>"STSong-Light",
 "FontDescriptor"=>descriptor,"CIDSystemInfo"=>dictionary!{"Registry"=>Object::string_literal("Adobe"),"Ordering"=>Object::string_literal("GB1"),"Supplement"=>5}
 });
    doc.add_object(
        dictionary! {"Type"=>"Font","Subtype"=>"Type0","BaseFont"=>"STSong-Light",
        "Encoding"=>"UniGB-UTF16-H","DescendantFonts"=>vec![cid.into()]},
    )
}
