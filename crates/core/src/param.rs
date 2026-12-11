//! Set the selection-music loudness in a title's `param.json`.

use std::path::Path;

use serde_json::{Map, Value};

use crate::{Error, Result};

/// Write `pubtools.loudnessSnd0`, keeping a `.bak` copy of the original.
pub fn set_loudness(path: &Path, lufs: f64) -> Result<()> {
    let original = std::fs::read_to_string(path)?;
    let updated = with_loudness(&original, lufs)?;
    std::fs::copy(path, path.with_extension("json.bak"))?;
    std::fs::write(path, updated)?;
    Ok(())
}

fn with_loudness(json: &str, lufs: f64) -> Result<String> {
    let invalid = |why: &str| Error::Invalid(format!("param.json {why}"));
    let mut root: Value = serde_json::from_str(json.trim_start_matches('\u{feff}'))
        .map_err(|e| invalid(&format!("is not valid JSON: {e}")))?;
    let pubtools = root
        .as_object_mut()
        .ok_or_else(|| invalid("is not a JSON object"))?
        .entry("pubtools")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| invalid("has a `pubtools` that is not an object"))?;
    pubtools.insert("loudnessSnd0".into(), Value::String(format!("{lufs:.2}")));
    serde_json::to_string_pretty(&root).map_err(|e| invalid(&e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loudness_is_added_without_reordering_other_keys() {
        let out = with_loudness(r#"{"titleId":"PPSA00001","applicationCategoryType":0}"#, -28.0).unwrap();
        assert!(out.find("titleId").unwrap() < out.find("applicationCategoryType").unwrap());
        assert!(out.contains(r#""loudnessSnd0": "-28.00""#));
    }

    #[test]
    fn non_object_is_rejected() {
        assert!(with_loudness("[1]", -28.0).is_err());
    }
}
