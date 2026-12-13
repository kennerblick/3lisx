//! Compares answers of the API with its description.

use serde_json::Value;

const DOCUMENT: &str = include_str!("../../../admin/src/openapi.json");

/// Fails unless the document describes this answer, or the path or method is unknown.
pub fn assert_described(method: &str, path: &str, status: u16, body: &str) {
    let document: Value = serde_json::from_str(DOCUMENT).unwrap();
    let path = path.split('?').next().unwrap();
    let paths = document["paths"].as_object().unwrap();
    let operations = paths.iter().find(|(known, _)| fits(known, path));
    let operation = operations.and_then(|(_, o)| o.get(method.to_lowercase()));
    let Some(operation) = operation else {
        assert!(matches!(status, 404 | 405), "{method} {path}: {status}");
        return;
    };
    let answer = &operation["responses"][status.to_string()];
    let answer = resolve(&document, answer);
    assert!(answer.is_object(), "{method} {path}: {status}");
    let Some(contents) = answer["content"].as_object() else {
        assert_eq!(body, "");
        return;
    };
    let (kind, content) = contents.iter().next().unwrap();
    if kind.ends_with("json") {
        let body = serde_json::from_str(body).unwrap();
        compare(&document, &content["schema"], &body);
    }
}

fn fits(known: &str, path: &str) -> bool {
    let (known, path) = (known.split('/'), path.split('/'));
    known.clone().count() == path.clone().count()
        && known.zip(path).all(|(a, b)| a == b || a.starts_with('{'))
}

fn resolve<'a>(document: &'a Value, value: &'a Value) -> &'a Value {
    match value["$ref"].as_str() {
        Some(reference) => document.pointer(&reference[1..]).unwrap(),
        None => value,
    }
}

fn compare(document: &Value, schema: &Value, value: &Value) {
    let schema = resolve(document, schema);
    let fits = match schema["type"].as_str().unwrap() {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "integer" => value.is_i64(),
        "boolean" => value.is_boolean(),
        _ => false,
    };
    assert!(fits, "{value} is not {schema}");
    for item in value.as_array().into_iter().flatten() {
        compare(document, &schema["items"], item);
    }
    let Some(properties) = schema["properties"].as_object() else {
        return;
    };
    for name in schema["required"].as_array().unwrap() {
        assert!(
            value.get(name.as_str().unwrap()).is_some(),
            "{name}: {value}"
        );
    }
    for (name, content) in value.as_object().unwrap() {
        assert!(properties.contains_key(name), "{name} is not described");
        compare(document, &properties[name], content);
    }
}
