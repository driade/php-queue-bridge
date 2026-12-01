extern crate self as laravel_php_queue;

#[doc(hidden)]
pub use inventory as __inventory;
#[doc(hidden)]
pub use laravel::queue::Job as __Job;
pub use laravel_php_queue_derive::{FromPhpJob, FromPhpValue};
pub use serde_json::Value as JsonValue;
pub use speedyspec_php_serialize::PhpValue;

use serde_json::{Map, Value, json};
use speedyspec_php_serialize::{PhpKey, unserialize};

#[doc(hidden)]
pub struct Mapping {
    pub class: &'static str,
    pub job: &'static str,
    pub fields: &'static [Field],
}

inventory::collect!(Mapping);

fn translate(payload: &Value, dispatched_at: i64) -> Result<String, String> {
    if payload["job"] != "Illuminate\\Queue\\CallQueuedHandler@call" {
        return Err("unsupported Laravel PHP handler".into());
    }
    let class = payload["data"]["commandName"]
        .as_str()
        .ok_or("missing commandName")?;
    let mut mappings = inventory::iter::<Mapping>
        .into_iter()
        .filter(|mapping| mapping.class == class);
    let mapping = mappings
        .next()
        .ok_or_else(|| format!("unmapped PHP job {class}"))?;
    if mappings.next().is_some() {
        return Err(format!("duplicate mapping for PHP job {class}"));
    }

    let command = payload["data"]["command"]
        .as_str()
        .ok_or("missing command")?;
    let object = unserialize(command.as_bytes()).map_err(|error| error.to_string())?;
    let PhpValue::Object {
        class: serialized_class,
        properties,
    } = &object
    else {
        return Err("expected a serialized PHP object".into());
    };
    if serialized_class != class {
        return Err("commandName differs from the serialized PHP class".into());
    }

    for (key, value) in properties {
        let PhpKey::Str(key) = key else { continue };
        let name = key.rsplit(|byte| *byte == 0).next();
        if mapping
            .fields
            .iter()
            .any(|field| name.is_some_and(|name| field.accepts(name)))
        {
            continue;
        }
        match (name, value) {
            (Some(b"chained"), PhpValue::Array(items)) if !items.is_empty() => {
                return Err("PHP job chains are unsupported".into());
            }
            (Some(b"batchId"), PhpValue::Str(id)) if !id.is_empty() => {
                return Err("PHP job batches are unsupported".into());
            }
            _ => {}
        }
    }

    let mut references = references::References::new(&object)?;
    let data = convert_fields(class, properties, mapping.fields, |value, convert| {
        let value = references.expand(value)?;
        convert(&value)
    })?;

    let id = payload["uuid"]
        .as_str()
        .ok_or("missing uuid")?
        .parse::<laravel::queue::JobId>()
        .map_err(|error| error.to_string())?;
    Ok(json!({
        "version": 1,
        "id": id,
        "job": mapping.job,
        "data": data,
        "dispatched_at": payload["createdAt"].as_i64().unwrap_or(dispatched_at),
    })
    .to_string())
}

fn property(value: &PhpValue) -> Result<Value, String> {
    match value {
        PhpValue::Null => Ok(Value::Null),
        PhpValue::Bool(value) => Ok(json!(value)),
        PhpValue::Int(value) => Ok(json!(value)),
        PhpValue::Float(value) if value.is_finite() => Ok(json!(value)),
        PhpValue::Str(value) => std::str::from_utf8(value)
            .map(|value| json!(value))
            .map_err(|error| error.to_string()),
        PhpValue::Array(items) => {
            if items
                .iter()
                .enumerate()
                .all(|(index, (key, _))| *key == PhpKey::Int(index as i64))
            {
                return items
                    .iter()
                    .map(|(_, value)| property(value))
                    .collect::<Result<Vec<_>, _>>()
                    .map(Value::Array);
            }
            items
                .iter()
                .map(|(key, value)| {
                    let key = match key {
                        PhpKey::Int(key) => key.to_string(),
                        PhpKey::Str(key) => {
                            String::from_utf8(key.clone()).map_err(|error| error.to_string())?
                        }
                    };
                    Ok((key, property(value)?))
                })
                .collect::<Result<Map<_, _>, _>>()
                .map(Value::Object)
        }
        _ => Err("unsupported serialized PHP value".into()),
    }
}

mod driver;
pub use driver::PhpRedis;

#[doc(hidden)]
pub struct Field {
    pub php: &'static str,
    pub aliases: &'static [&'static str],
    pub rust: &'static str,
    pub convert: fn(&PhpValue) -> Result<Value, String>,
}

impl Field {
    fn accepts(&self, name: &[u8]) -> bool {
        name == self.php.as_bytes() || self.aliases.iter().any(|alias| name == alias.as_bytes())
    }
}

pub trait FromPhpValue {
    fn convert(value: &PhpValue) -> Result<Value, String>;
}

fn convert_fields<'a>(
    class: &str,
    properties: &'a [(PhpKey, PhpValue)],
    schema: &[Field],
    mut convert: impl FnMut(
        &'a PhpValue,
        fn(&PhpValue) -> Result<Value, String>,
    ) -> Result<Value, String>,
) -> Result<Value, String> {
    let mut data = Map::new();
    for field in schema {
        let mut seen = std::collections::HashSet::new();
        let mut converted = None;
        for (key, value) in properties {
            let PhpKey::Str(key) = key else { continue };
            let name = key.rsplit(|byte| *byte == 0).next().unwrap_or_default();
            if !field.accepts(name) {
                continue;
            }
            if !seen.insert(name) {
                return Err(format!("{class}.{}: ambiguous property", field.php));
            }
            let value = convert(value, field.convert)
                .map_err(|error| format!("{class}.{}: {error}", field.php))?;
            if converted
                .as_ref()
                .is_some_and(|previous| previous != &value)
            {
                return Err(format!(
                    "{class}.{}: conflicting PHP property aliases",
                    field.php
                ));
            }
            converted = Some(value);
        }
        if let Some(value) = converted {
            data.insert(field.rust.into(), value);
        }
    }
    Ok(Value::Object(data))
}

#[doc(hidden)]
pub fn __object(value: &PhpValue, expected: &str, schema: &[Field]) -> Result<Value, String> {
    match value {
        PhpValue::Object { class, properties } if class == expected => {
            convert_fields(class, properties, schema, |value, convert| convert(value))
        }
        _ => Err(format!("expected PHP object {expected}")),
    }
}

impl FromPhpValue for Value {
    fn convert(value: &PhpValue) -> Result<Value, String> {
        property(value)
    }
}

macro_rules! scalars {
    ($($type:ty),* $(,)?) => {$(
        impl FromPhpValue for $type {
            fn convert(value: &PhpValue) -> Result<Value, String> {
                let value = property(value)?;
                match serde_json::from_value::<Self>(value.clone()) {
                    Ok(_) => Ok(value),
                    Err(error) => Err(format!("expected {}: {error}", stringify!($type))),
                }
            }
        }
    )*};
}
scalars!(
    bool, String, i8, i16, i32, i64, isize, u8, u16, u32, u64, usize, f32, f64
);

impl<T: FromPhpValue> FromPhpValue for Option<T> {
    fn convert(value: &PhpValue) -> Result<Value, String> {
        match value {
            PhpValue::Null => Ok(Value::Null),
            other => T::convert(other),
        }
    }
}

impl<T: FromPhpValue> FromPhpValue for Vec<T> {
    fn convert(value: &PhpValue) -> Result<Value, String> {
        let PhpValue::Array(items) = value else {
            return Err("expected PHP list".into());
        };
        items
            .iter()
            .enumerate()
            .map(|(index, (key, value))| {
                if *key != PhpKey::Int(index as i64) {
                    return Err(format!("expected sequential index {index}"));
                }
                T::convert(value).map_err(|error| format!("[{index}]: {error}"))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array)
    }
}

fn map<T: FromPhpValue>(value: &PhpValue) -> Result<Value, String> {
    let PhpValue::Array(items) = value else {
        return Err("expected PHP array for a Rust map".into());
    };
    let mut output = Map::new();
    for (key, value) in items {
        let key = match key {
            PhpKey::Int(key) => key.to_string(),
            PhpKey::Str(key) => std::str::from_utf8(key)
                .map_err(|err| err.to_string())?
                .to_owned(),
        };
        let value = T::convert(value).map_err(|error| format!("[{key:?}]: {error}"))?;
        if output.insert(key, value).is_some() {
            return Err("duplicate map key after conversion".into());
        }
    }
    Ok(Value::Object(output))
}

impl<K, T: FromPhpValue> FromPhpValue for std::collections::BTreeMap<K, T> {
    fn convert(value: &PhpValue) -> Result<Value, String> {
        map::<T>(value)
    }
}
impl<K, T: FromPhpValue> FromPhpValue for std::collections::HashMap<K, T> {
    fn convert(value: &PhpValue) -> Result<Value, String> {
        map::<T>(value)
    }
}

#[doc(hidden)]
pub fn __model_key(
    value: &PhpValue,
    model: &str,
    aliases: &[&str],
    connection: Option<&str>,
    rust_connection: Option<&str>,
    collection: bool,
    load: bool,
) -> Result<Value, String> {
    if matches!(value, PhpValue::Null) {
        return Ok(Value::Null);
    }
    let PhpValue::Object { class, properties } = value else {
        return Err("expected Eloquent ModelIdentifier".into());
    };
    if class != r"Illuminate\Contracts\Database\ModelIdentifier" {
        return Err("expected Eloquent ModelIdentifier".into());
    }
    let field = |name: &[u8]| {
        properties.iter().find_map(|(key, value)| {
            (matches!(key, PhpKey::Str(key) if key == name)).then_some(value)
        })
    };
    if connection != rust_connection {
        return Err(format!(
            "PHP connection mapping {connection:?} differs from Rust model connection {rust_connection:?}"
        ));
    }
    if collection
        && matches!(field(b"class"), Some(PhpValue::Null))
        && matches!(field(b"connection"), Some(PhpValue::Null))
        && matches!(field(b"id"), Some(PhpValue::Array(items)) if items.is_empty())
        && matches!(field(b"relations"), Some(PhpValue::Array(items)) if items.is_empty())
    {
        return Ok(json!([]));
    }
    if !matches!(
        field(b"class"),
        Some(PhpValue::Str(class))
            if class == model.as_bytes() || aliases.iter().any(|alias| class == alias.as_bytes())
    ) {
        return Err(format!("expected Eloquent model {model}"));
    }
    match (connection, field(b"connection")) {
        (None, Some(PhpValue::Null)) => {}
        (Some(expected), Some(PhpValue::Str(actual))) if expected.as_bytes() == actual => {}
        _ => return Err(format!("expected Eloquent connection {connection:?}")),
    }
    let relations = match field(b"relations") {
        Some(relations) => Vec::<String>::convert(relations)?,
        None => return Err("missing Eloquent relations".into()),
    };
    let key = match field(b"id") {
        Some(value @ (PhpValue::Int(_) | PhpValue::Str(_))) if !collection => property(value),
        Some(value @ PhpValue::Array(_)) if collection => Vec::<Value>::convert(value),
        _ => Err("expected Eloquent model key or collection of keys".into()),
    }?;
    if relations
        .as_array()
        .is_some_and(|relations| !relations.is_empty())
    {
        if !load {
            return Err("Eloquent relations require a load callback".into());
        }
        Ok(json!({ "__php_model_key": key, "relations": relations }))
    } else {
        Ok(key)
    }
}

#[doc(hidden)]
pub fn __take_relations(stored: &mut Value, field: &str) -> laravel::Result<Vec<String>> {
    let Some(value) = stored.get_mut(field) else {
        return Ok(Vec::new());
    };
    let Some(key) = value.get_mut("__php_model_key").map(Value::take) else {
        return Ok(Vec::new());
    };
    let relations = std::mem::replace(value, key)["relations"].take();
    serde_json::from_value(relations).map_err(|error| laravel::Error::new(500u16, error))
}

pub mod converters;

mod references;
