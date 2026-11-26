use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

fn load_dictionaries() -> (serde_json::Value, serde_json::Value, String, String) {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // repo root is two levels up from crates/voicegg-core
    let root = manifest_dir.parent().unwrap().parent().unwrap();
    let en_path = root.join("app/src/lib/i18n/en.json");
    let ar_path = root.join("app/src/lib/i18n/ar.json");

    assert!(en_path.exists(), "en.json missing at {:?}", en_path);
    assert!(ar_path.exists(), "ar.json missing at {:?}", ar_path);

    let en_str = fs::read_to_string(&en_path).expect("Failed to read en.json");
    let ar_str = fs::read_to_string(&ar_path).expect("Failed to read ar.json");

    let en_json: serde_json::Value =
        serde_json::from_str(&en_str).expect("en.json is not valid JSON");
    let ar_json: serde_json::Value =
        serde_json::from_str(&ar_str).expect("ar.json is not valid JSON");

    (en_json, ar_json, en_str, ar_str)
}

fn collect_leaves(
    val: &serde_json::Value,
    prefix: &str,
    acc: &mut BTreeMap<String, String>,
    non_string_leaves: &mut Vec<String>,
) {
    match val {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                let full_key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                collect_leaves(v, &full_key, acc, non_string_leaves);
            }
        }
        serde_json::Value::String(s) => {
            acc.insert(prefix.to_string(), s.clone());
        }
        _ => {
            non_string_leaves.push(prefix.to_string());
        }
    }
}

fn extract_placeholders(s: &str) -> BTreeSet<String> {
    let mut placeholders = BTreeSet::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            let mut token = String::new();
            let mut closed = false;
            for inner in chars.by_ref() {
                if inner == '}' {
                    closed = true;
                    break;
                }
                token.push(inner);
            }
            if closed && !token.is_empty() {
                placeholders.insert(token);
            }
        }
    }
    placeholders
}

#[test]
fn test_i18n_recursive_key_parity_and_non_empty_values() {
    let (en_json, ar_json, _, _) = load_dictionaries();

    let mut en_leaves = BTreeMap::new();
    let mut ar_leaves = BTreeMap::new();
    let mut en_bad_types = Vec::new();
    let mut ar_bad_types = Vec::new();

    collect_leaves(&en_json, "", &mut en_leaves, &mut en_bad_types);
    collect_leaves(&ar_json, "", &mut ar_leaves, &mut ar_bad_types);

    assert!(
        en_bad_types.is_empty(),
        "en.json contains non-string leaf values at: {:?}",
        en_bad_types
    );
    assert!(
        ar_bad_types.is_empty(),
        "ar.json contains non-string leaf values at: {:?}",
        ar_bad_types
    );

    let missing_in_ar: Vec<&String> = en_leaves
        .keys()
        .filter(|k| !ar_leaves.contains_key(*k))
        .collect();
    let extra_in_ar: Vec<&String> = ar_leaves
        .keys()
        .filter(|k| !en_leaves.contains_key(*k))
        .collect();

    assert!(
        missing_in_ar.is_empty(),
        "ar.json is missing keys found in en.json: {:?}",
        missing_in_ar
    );
    assert!(
        extra_in_ar.is_empty(),
        "ar.json has extra keys not found in en.json: {:?}",
        extra_in_ar
    );

    let empty_en: Vec<&String> = en_leaves
        .iter()
        .filter(|(_, v)| v.trim().is_empty())
        .map(|(k, _)| k)
        .collect();
    let empty_ar: Vec<&String> = ar_leaves
        .iter()
        .filter(|(_, v)| v.trim().is_empty())
        .map(|(k, _)| k)
        .collect();

    assert!(
        empty_en.is_empty(),
        "en.json contains empty string values at: {:?}",
        empty_en
    );
    assert!(
        empty_ar.is_empty(),
        "ar.json contains empty string values at: {:?}",
        empty_ar
    );
}

#[test]
fn test_i18n_interpolation_placeholder_parity() {
    let (en_json, ar_json, _, _) = load_dictionaries();

    let mut en_leaves = BTreeMap::new();
    let mut ar_leaves = BTreeMap::new();
    let mut ignored = Vec::new();

    collect_leaves(&en_json, "", &mut en_leaves, &mut ignored);
    collect_leaves(&ar_json, "", &mut ar_leaves, &mut ignored);

    let mut mismatches = Vec::new();
    for (key, en_val) in &en_leaves {
        if let Some(ar_val) = ar_leaves.get(key) {
            let en_ph = extract_placeholders(en_val);
            let ar_ph = extract_placeholders(ar_val);
            if en_ph != ar_ph {
                mismatches.push(format!("{key}: en={en_ph:?} vs ar={ar_ph:?}"));
            }
        }
    }

    assert!(
        mismatches.is_empty(),
        "Interpolation placeholder mismatches between en.json and ar.json:\n{}",
        mismatches.join("\n")
    );
}

#[test]
fn test_i18n_no_banned_mt_arabic_or_trademarks() {
    let (en_json, ar_json, en_str, ar_str) = load_dictionaries();

    let en_lower = en_str.to_lowercase();
    let ar_lower = ar_str.to_lowercase();

    for trademark in ["steelseries", "clearcast"] {
        assert!(
            !en_lower.contains(trademark),
            "en.json contains forbidden third-party trademark: {trademark}"
        );
        assert!(
            !ar_lower.contains(trademark),
            "ar.json contains forbidden third-party trademark: {trademark}"
        );
    }

    let banned_arabic_mt = [
        "التخلفية",
        "الركبة الناعمة",
        "عزل خلفي عصبي",
        "كسب الدخل",
        "حجم العازل",
        "٪",
    ];
    for phrase in banned_arabic_mt {
        assert!(
            !ar_str.contains(phrase),
            "ar.json contains banned awkward MT string or inconsistent percent sign: {phrase}"
        );
    }

    assert_eq!(
        en_json["settings"]["version_value"], "2.0.0",
        "en.json version_value must be unified to 2.0.0"
    );
    assert_eq!(
        ar_json["settings"]["version_value"], "2.0.0",
        "ar.json version_value must be unified to 2.0.0"
    );
    assert!(
        !en_json["mixer"]["mic_bus_desc"]
            .as_str()
            .unwrap_or_default()
            .contains('`'),
        "en.json mixer.mic_bus_desc must not contain markdown backticks"
    );
    assert!(
        !ar_json["mixer"]["mic_bus_desc"]
            .as_str()
            .unwrap_or_default()
            .contains('`'),
        "ar.json mixer.mic_bus_desc must not contain markdown backticks"
    );
}
