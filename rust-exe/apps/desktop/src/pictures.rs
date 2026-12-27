use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, codecs::jpeg::JpegEncoder};
use serde_json::{Value, json};
use std::path::PathBuf;

fn jpeg(img: &DynamicImage, max: u32) -> Result<String, String> {
    let scaled = if img.width().max(img.height()) > max {
        img.thumbnail(max, max)
    } else {
        img.clone()
    };
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, 90)
        .encode_image(&scaled.to_rgb8())
        .map_err(|e| e.to_string())?;
    Ok(format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes)))
}
fn natural(name: &str) -> String {
    let mut key = String::new();
    let mut digits = String::new();
    for c in name.chars().chain(['\0']) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            key.push_str(&format!("{digits:0>32}"));
            digits.clear()
        }
        key.extend(c.to_lowercase());
    }
    key
}
pub fn read(mut paths: Vec<PathBuf>) -> Result<Vec<Value>, String> {
    paths.sort_by_cached_key(|p| natural(&p.file_name().unwrap_or_default().to_string_lossy()));
    let mut items = Vec::new();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut reader = image::ImageReader::open(&path).map_err(|e| e.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(128 * 1024 * 1024);
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        reader.limits(limits);
        let img = reader.decode().map_err(|e| format!("{name} · {e}"))?;
        items.push(json!({"label":name,"file":name,"image":jpeg(&img,1920)?,"meta":{"thumb":jpeg(&img,240)?}}));
    }
    Ok(items)
}
pub fn preview(url: &str) -> slint::Image {
    let Some((_, b64)) = url.split_once(',') else {
        return Default::default();
    };
    let Ok(data) = STANDARD.decode(b64) else {
        return Default::default();
    };
    let Ok(img) = image::load_from_memory(&data) else {
        return Default::default();
    };
    slint::Image::from_rgb8(slint::SharedPixelBuffer::clone_from_slice(
        img.to_rgb8().as_raw(),
        img.width(),
        img.height(),
    ))
}
#[test]
fn import_order_and_thumbnail() {
    let tmp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut paths = Vec::new();
    for name in ["10.png", "2.png"] {
        let path = tmp.path().join(name);
        std::fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../../assets/icon.png"),
            &path,
        )
        .unwrap();
        paths.push(path)
    }
    let items = read(paths).unwrap();
    assert_eq!(items[0]["label"], "2.png");
    assert!(
        preview(items[0]["meta"]["thumb"].as_str().unwrap())
            .size()
            .width
            > 0
    );
}
