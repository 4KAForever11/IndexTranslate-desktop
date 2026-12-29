use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, codecs::jpeg::JpegEncoder};
use serde_json::{Value, json};
use std::path::PathBuf;

fn jpeg_bytes(img: &DynamicImage, max: u32) -> Result<Vec<u8>, String> {
    let scaled;
    let img = if img.width().max(img.height()) > max {
        scaled = img.thumbnail(max, max);
        &scaled
    } else {
        img
    };
    let rgb;
    let pixels = if let Some(pixels) = img.as_rgb8() {
        pixels
    } else {
        rgb = img.to_rgb8();
        &rgb
    };
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, 90)
        .encode_image(pixels)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn jpeg(img: &DynamicImage, max: u32) -> Result<String, String> {
    Ok(format!(
        "data:image/jpeg;base64,{}",
        STANDARD.encode(jpeg_bytes(img, max)?)
    ))
}

pub fn history_preview(url: &str) -> Option<Vec<u8>> {
    let bytes = STANDARD.decode(url.split_once(',')?.1).ok()?;
    let img = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .ok()?;
    let (w, h) = img.into_dimensions().ok()?;
    match w.max(h) {
        0..=240 => None,
        241..=1024 => Some(bytes),
        _ => jpeg_bytes(&decode(bytes).ok()?, 1024).ok(),
    }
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
pub fn from_dynamic(img: &DynamicImage, label: &str) -> Result<Value, String> {
    Ok(json!({
        "label": label,
        "file": label,
        "image": jpeg(img, 1920)?,
        "meta": { "thumb": jpeg(img, 240)? }
    }))
}

pub fn from_url(url: &str) -> Result<Value, String> {
    use std::io::Read;
    let trimmed = url.trim();
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| "无效的图片链接")?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("仅支持 http/https 图片链接".into());
    }
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    client
        .get(parsed)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("图片下载失败: {}", e.without_url()))?
        .take(16 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("远程图片超过 16 MiB".into());
    }
    let img = decode(bytes)?;
    from_dynamic(&img, "url-image")
}

fn limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits
}

pub fn decode(bytes: Vec<u8>) -> Result<DynamicImage, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    reader.limits(limits());
    reader.decode().map_err(|e| format!("无法解码图片: {e}"))
}

pub fn read(mut paths: Vec<PathBuf>) -> Result<Vec<Value>, String> {
    paths.sort_by_cached_key(|p| natural(&p.file_name().unwrap_or_default().to_string_lossy()));
    let mut items = Vec::new();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut reader = image::ImageReader::open(&path).map_err(|e| e.to_string())?;
        reader.limits(limits());
        let img = reader.decode().map_err(|e| format!("{name} · {e}"))?;
        items.push(from_dynamic(&img, &name)?);
    }
    Ok(items)
}
pub fn preview(url: &str) -> slint::Image {
    pixels(url).map(slint::Image::from_rgb8).unwrap_or_default()
}

pub fn pixels(url: &str) -> Option<slint::SharedPixelBuffer<slint::Rgb8Pixel>> {
    let img = decode(STANDARD.decode(url.split_once(',')?.1).ok()?)
        .ok()?
        .into_rgb8();
    Some(slint::SharedPixelBuffer::clone_from_slice(
        img.as_raw(),
        img.width(),
        img.height(),
    ))
}
#[test]
fn screenshot_preview_keeps_detail_without_enlarging_thumbnails() {
    for (width, expected) in [(240, 0), (370, 370), (1600, 1024)] {
        let item = from_dynamic(&DynamicImage::new_rgb8(width, 136), "screenshot").unwrap();
        let url = item["image"].as_str().unwrap();
        assert_eq!(pixels(url).unwrap().width(), width);
        assert_eq!(
            pixels(item["meta"]["thumb"].as_str().unwrap())
                .unwrap()
                .width(),
            240
        );
        let saved = history_preview(url);
        assert_eq!(
            saved.map(|data| decode(data).unwrap().width()).unwrap_or(0),
            expected
        );
    }
}

#[test]
fn clipboard_formats_and_size_bounds() {
    use image::{DynamicImage, ImageFormat};
    for format in [ImageFormat::Bmp, ImageFormat::Png] {
        let mut data = std::io::Cursor::new(Vec::new());
        DynamicImage::new_rgb8(320, 120)
            .write_to(&mut data, format)
            .unwrap();
        let img = decode(data.into_inner()).unwrap();
        let item = from_dynamic(&img, "clipboard").unwrap();
        assert!(
            item["image"].as_str().unwrap().len() > item["meta"]["thumb"].as_str().unwrap().len()
        );
    }
    assert!(decode(vec![0; 20]).is_err());
    assert!(decode(include_bytes!("../../../../assets/icon.png").to_vec()).is_ok());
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
