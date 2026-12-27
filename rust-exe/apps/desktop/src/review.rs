use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Serialize, Deserialize)]
struct Row {
    id: String,
    index: usize,
    label: String,
    result: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    text: String,
}
fn protect(s: &mut String) {
    if s.trim_start().starts_with(['=', '+', '-', '@']) || s.starts_with(['\'', '\t', '\r', '\n']) {
        s.insert(0, '\'');
    }
}
fn encode(data: &Value, csv: bool) -> Result<Vec<u8>> {
    let mut rows = Vec::new();
    for v in data["items"].as_array().ok_or("缺少分段")? {
        let mut row: Row = serde_json::from_value(
            json!({"id":data["id"],"index":v["index"],"label":v["label"],"result":v["result"],"status":v["status"],"text":v["text"]}),
        )?;
        if csv {
            for s in [&mut row.label, &mut row.result, &mut row.text] {
                protect(s)
            }
        }
        rows.push(row);
    }
    if !csv {
        return Ok(serde_json::to_vec_pretty(&rows)?);
    }
    let mut writer = csv::Writer::from_writer(vec![0xef, 0xbb, 0xbf]);
    for row in rows {
        writer.serialize(row)?
    }
    Ok(writer.into_inner()?)
}
fn decode(data: &Value, bytes: &[u8], csv: bool) -> Result<Vec<Value>> {
    let rows: Vec<Row> = if csv {
        csv::Reader::from_reader(bytes)
            .deserialize()
            .collect::<std::result::Result<_, _>>()?
    } else {
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))?
    };
    let mut used = HashSet::new();
    let mut changes = Vec::new();
    for mut row in rows {
        let v = &data["items"][row.index];
        if csv {
            for text in [&mut row.label, &mut row.result, &mut row.text] {
                if let Some(raw) = text.strip_prefix('\'') {
                    let mut escaped = raw.to_owned();
                    protect(&mut escaped);
                    if *text == escaped {
                        *text = raw.to_string()
                    }
                }
            }
        }
        if row.id != data["id"]
            || !used.insert(row.index)
            || row.label != v["label"]
            || (!row.text.is_empty() && row.text != v["text"])
        {
            return Err("校对任务、序号、原文或文件名不匹配".into());
        }
        if !row.result.trim().is_empty() && row.result != v["result"] {
            changes.push(json!({"index":row.index,"label":row.label,"result":row.result}))
        }
    }
    Ok(changes)
}
pub fn process(data: Value, op: &str) -> Result<Vec<Value>> {
    if op != "review" {
        let csv = op == "csv";
        super::services::save_bytes(op, &encode(&data, csv)?)?;
        return Ok(vec![]);
    }
    let Some(path) = rfd::FileDialog::new()
        .add_filter("Review", &["csv", "json"])
        .pick_file()
    else {
        return Ok(vec![]);
    };
    if path.metadata()?.len() > 64 * 1024 * 1024 {
        return Err("校对文件超过 64 MiB".into());
    }
    let rows = decode(
        &data,
        &std::fs::read(&path)?,
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("csv")),
    )?;
    if rows.is_empty() {
        return Err("没有变更 / No changes".into());
    }
    let confirm = rfd::MessageDialog::new()
        .set_title("IndexTranslate")
        .set_description(format!(
            "确认回填 {} 条译文？ / Apply {} changes?",
            rows.len(),
            rows.len()
        ))
        .set_buttons(rfd::MessageButtons::YesNo)
        .show();
    Ok(if confirm == rfd::MessageDialogResult::Yes {
        rows
    } else {
        vec![]
    })
}
#[test]
fn review_round_trip() -> Result<()> {
    let data = json!({"id":"job","items":[{"index":0,"text":"=A1","result":"=1+2","label":"a,\n中文","status":"done"}]});
    for csv in [false, true] {
        let raw = encode(&data, csv)?;
        assert!(decode(&data, &raw, csv)?.is_empty());
        let mut newer = data.clone();
        newer["items"][0]["result"] = "new".into();
        assert_eq!(
            decode(&data, &encode(&newer, csv)?, csv)?[0]["result"],
            "new"
        );
        newer["id"] = "other".into();
        assert!(decode(&data, &encode(&newer, csv)?, csv).is_err());
    }
    Ok(())
}
