use std::sync::LazyLock;

use rustc_hash::FxHashMap;
use serde_json::{Value, json};

static OLD_CATALOG: LazyLock<Box<[Value]>> = LazyLock::new(|| {
    serde_json::from_str::<Vec<Value>>(include_str!("old_catalog.json"))
        .unwrap_or_default()
        .into_boxed_slice()
});

static OLD_BY_NAME: LazyLock<FxHashMap<&'static str, &'static Value>> = LazyLock::new(|| {
    OLD_CATALOG
        .iter()
        .filter_map(|m| Some((m["name"].as_str()?, m)))
        .collect()
});

static SETTING_ROWS: LazyLock<Box<[Value]>> = LazyLock::new(|| {
    serde_json::from_str::<Vec<Value>>(include_str!("setting_schemas.json"))
        .unwrap_or_default()
        .into_boxed_slice()
});

static SETTING_BY_KEY: LazyLock<FxHashMap<&'static str, &'static Value>> = LazyLock::new(|| {
    SETTING_ROWS
        .iter()
        .filter_map(|row| Some((row["key"].as_str()?, row)))
        .collect()
});

pub fn catalog() -> &'static [Value] {
    &OLD_CATALOG
}

pub fn entry(name: &str) -> Option<&'static Value> {
    OLD_BY_NAME.get(name).copied()
}

pub fn params(name: &str) -> Value {
    entry(name).map_or_else(
        || json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        |m| m["params"].clone(),
    )
}

pub fn setting_row(key: &str) -> Option<&'static Value> {
    SETTING_BY_KEY.get(key).copied()
}

pub fn setting_keys() -> impl Iterator<Item = &'static str> {
    SETTING_ROWS.iter().filter_map(|row| row["key"].as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_catalog_fixture_loads() {
        assert!(catalog().len() >= 190);
        assert!(setting_keys().count() >= 130);
        assert!(entry("splits.create").is_some());
    }

    #[test]
    fn every_table_method_matches_the_old_catalog() {
        for method in crate::control_ops::table::methods() {
            let Some(old) = entry(method.name) else {
                continue;
            };
            assert_eq!(
                old["description"], method.description,
                "{} description",
                method.name
            );
            assert_eq!(old["mutates"], method.mutates, "{} mutates", method.name);
            assert_eq!(old["result"], method.result, "{} result", method.name);
            assert_eq!(old["params"], (method.params)(), "{} params", method.name);
            assert_eq!(old["area"], method.area(), "{} area", method.name);
        }
    }
}
