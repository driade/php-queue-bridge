//! Converters for values whose PHP representation has no direct JSON equivalent.

use serde_json::{Value, json};

use crate::{__object, Field, FromPhpValue, PhpValue};

/// Preserve the serialized local date, microseconds and timezone as separate fields.
pub fn datetime(value: &PhpValue) -> Result<Value, String> {
    let PhpValue::Object { class, .. } = value else {
        return Err("expected a PHP date object".into());
    };
    if !matches!(
        class.as_str(),
        "DateTime"
            | "DateTimeImmutable"
            | r"Carbon\Carbon"
            | r"Carbon\CarbonImmutable"
            | r"Illuminate\Support\Carbon"
    ) {
        return Err(format!("unsupported PHP date class {class}"));
    }

    let date = __object(
        value,
        class,
        &[
            Field {
                php: "date",
                aliases: &[],
                rust: "date",
                convert: String::convert,
            },
            Field {
                php: "timezone_type",
                aliases: &[],
                rust: "timezone_type",
                convert: u8::convert,
            },
            Field {
                php: "timezone",
                aliases: &[],
                rust: "timezone",
                convert: String::convert,
            },
        ],
    )?;
    if date["date"].is_string()
        && date["timezone"].is_string()
        && matches!(date["timezone_type"].as_u64(), Some(1..=3))
    {
        Ok(date)
    } else {
        Err("invalid serialized PHP date fields".into())
    }
}

/// Return the PHP enum case. PHP serializes the case name even for backed enums.
pub fn enum_case<'a>(value: &'a PhpValue, expected: &str) -> Result<&'a str, String> {
    match value {
        PhpValue::Enum { class, case } if class == expected => Ok(case),
        _ => Err(format!("expected PHP enum {expected}")),
    }
}

/// Preserve non-finite floats with explicitly tagged string values.
pub fn float_or_special(value: &PhpValue) -> Result<Value, String> {
    match value {
        PhpValue::Float(value) if value.is_nan() => Ok(json!("NAN")),
        PhpValue::Float(value) if *value == f64::INFINITY => Ok(json!("INF")),
        PhpValue::Float(value) if *value == f64::NEG_INFINITY => Ok(json!("-INF")),
        other => f64::convert(other),
    }
}

/// Decode a base64 string transported as text by Laravel PHP.
pub fn decode_base64(value: &str) -> Result<Vec<u8>, String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    STANDARD.decode(value).map_err(|error| error.to_string())
}

/// Extract attributes from a full Eloquent object serialized inside a DTO or array.
/// This is the snapshot in the payload, with PHP's stored attribute values.
pub fn eloquent_attributes(value: &PhpValue, expected: &str) -> Result<Value, String> {
    let attributes = __object(
        value,
        expected,
        &[Field {
            php: "attributes",
            aliases: &[],
            rust: "attributes",
            convert: std::collections::BTreeMap::<String, Value>::convert,
        }],
    )?;
    attributes
        .get("attributes")
        .cloned()
        .ok_or_else(|| format!("serialized Eloquent object {expected} has no attributes"))
}
