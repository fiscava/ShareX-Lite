//! Direct typed field access for [`UploadersConfig`] by property path.
//!
//! Destination settings pages describe their editors with property paths (`&[Step]`). Reading and writing through
//! typed accessors keeps every field read and edit O(1) directly against `UploadersConfig`.

use crate::destination_pages::Step;
use serde_json::{Map, Value};
use sharex_uploaders::UploadersConfig;
use sharex_uploaders::config::{AmazonS3Settings, AmazonS3StorageClass, ImgFishSettings};

trait FieldAccess {
    fn get_value(&self) -> Value;

    fn get_bool(&self) -> bool {
        false
    }

    fn get_text(&self) -> String {
        String::new()
    }

    fn get_number(&self) -> f64 {
        0.0
    }

    fn set_value(&mut self, value: Value) -> Result<(), String>;
}

impl FieldAccess for bool {
    fn get_value(&self) -> Value {
        Value::Bool(*self)
    }

    fn get_bool(&self) -> bool {
        *self
    }

    fn set_value(&mut self, value: Value) -> Result<(), String> {
        match value {
            Value::Bool(b) => {
                *self = b;
                Ok(())
            }
            _ => Err("invalid type: expected a boolean".into()),
        }
    }
}

impl FieldAccess for String {
    fn get_value(&self) -> Value {
        Value::String(self.clone())
    }

    fn get_text(&self) -> String {
        self.clone()
    }

    fn set_value(&mut self, value: Value) -> Result<(), String> {
        match value {
            Value::String(s) => {
                *self = s;
                Ok(())
            }
            _ => Err("invalid type: expected a string".into()),
        }
    }
}

impl FieldAccess for Option<String> {
    fn get_value(&self) -> Value {
        match self {
            Some(s) => Value::String(s.clone()),
            None => Value::Null,
        }
    }

    fn get_text(&self) -> String {
        self.clone().unwrap_or_default()
    }

    fn set_value(&mut self, value: Value) -> Result<(), String> {
        match value {
            Value::String(s) => {
                *self = Some(s);
                Ok(())
            }
            Value::Null => {
                *self = None;
                Ok(())
            }
            _ => Err("invalid type: expected a string or null".into()),
        }
    }
}

impl FieldAccess for i32 {
    fn get_value(&self) -> Value {
        Value::from(*self)
    }

    fn get_number(&self) -> f64 {
        *self as f64
    }

    fn set_value(&mut self, value: Value) -> Result<(), String> {
        let Some(n) = value.as_i64().and_then(|v| i32::try_from(v).ok()) else {
            return Err("invalid type: expected an integer".into());
        };
        *self = n;
        Ok(())
    }
}

fn set_null_default_string(slot: &mut String, value: Value) -> Result<(), String> {
    match value {
        Value::String(s) => {
            *slot = s;
            Ok(())
        }
        Value::Null => {
            slot.clear();
            Ok(())
        }
        _ => Err("invalid type: expected a string or null".into()),
    }
}

impl FieldAccess for AmazonS3StorageClass {
    fn get_value(&self) -> Value {
        Value::String(self.name().into())
    }

    fn get_text(&self) -> String {
        self.name().into()
    }

    fn set_value(&mut self, value: Value) -> Result<(), String> {
        *self = match value {
            Value::String(s) => Self::from_name(&s).unwrap_or_default(),
            Value::Number(n) => n.as_u64().and_then(|i| Self::ALL.get(i as usize).copied()).unwrap_or_default(),
            _ => Self::default(),
        };
        Ok(())
    }
}

/// Resolved reference to a leaf setting: either a typed Rust field or an entry in `other`.
enum LeafRef<'a> {
    Typed(&'a dyn FieldAccess),
    Json(&'a Value),
}

impl LeafRef<'_> {
    fn get_value(&self) -> Value {
        match self {
            LeafRef::Typed(f) => f.get_value(),
            LeafRef::Json(v) => (*v).clone(),
        }
    }

    fn get_bool(&self) -> bool {
        match self {
            LeafRef::Typed(f) => f.get_bool(),
            LeafRef::Json(v) => v.as_bool().unwrap_or(false),
        }
    }

    fn get_text(&self) -> String {
        match self {
            LeafRef::Typed(f) => f.get_text(),
            LeafRef::Json(v) => v.as_str().unwrap_or("").to_string(),
        }
    }

    fn get_number(&self) -> f64 {
        match self {
            LeafRef::Typed(f) => f.get_number(),
            LeafRef::Json(v) => v.as_f64().unwrap_or(0.0),
        }
    }
}

pub(crate) fn at_value<'a>(value: &'a Value, path: &[Step]) -> Option<&'a Value> {
    path.iter().try_fold(value, |v, step| match step {
        Step::Key(key) => v.get(*key),
        Step::Index(index) => v.get(*index),
    })
}

fn set_in_map(map: &mut Map<String, Value>, key: &str, rest: &[Step], value: Value, full_path: &[Step]) -> Result<(), String> {
    let Some((last, parents)) = rest.split_last() else {
        map.insert(key.to_string(), value);
        return Ok(());
    };
    let mut target = map.get_mut(key).ok_or_else(|| format!("no setting at {full_path:?}"))?;
    for step in parents {
        target = match step {
            Step::Key(k) => target.get_mut(*k),
            Step::Index(i) => target.get_mut(*i),
        }
        .ok_or_else(|| format!("no setting at {full_path:?}"))?;
    }
    match (last, target) {
        (Step::Key(k), Value::Object(obj)) => {
            obj.insert((*k).to_string(), value);
            Ok(())
        }
        (Step::Index(i), Value::Array(items)) if *i < items.len() => {
            items[*i] = value;
            Ok(())
        }
        _ => Err(format!("no setting at {full_path:?}")),
    }
}

trait ObjectAccess {
    fn get_typed(&self, key: &str) -> Option<&dyn FieldAccess>;
    fn set_typed(&mut self, key: &str, value: Value) -> Option<Result<(), String>>;

    fn resolve(&self, rest: &[Step]) -> Option<LeafRef<'_>> {
        let (Step::Key(key), tail) = rest.split_first()? else {
            return None;
        };
        let field = self.get_typed(key)?;
        tail.is_empty().then_some(LeafRef::Typed(field))
    }

    fn write(&mut self, rest: &[Step], value: Value, full_path: &[Step]) -> Result<(), String> {
        let Some((Step::Key(key), tail)) = rest.split_first() else {
            return Err(format!("no setting at {full_path:?}"));
        };
        if self.get_typed(key).is_some() {
            if !tail.is_empty() {
                return Err(format!("no setting at {full_path:?}"));
            }
            return self.set_typed(key, value).unwrap_or_else(|| Err(format!("no setting at {full_path:?}")));
        }
        Err(format!("no setting at {full_path:?}"))
    }
}

macro_rules! set_field_expr {
    ($self:ident, $field:ident, $value:ident) => {
        FieldAccess::set_value(&mut $self.$field, $value)
    };
    ($self:ident, $field:ident, $value:ident, null_default) => {
        set_null_default_string(&mut $self.$field, $value)
    };
}

macro_rules! impl_object_access {
    ($ty:ty { $($name:literal => $field:ident $(($mode:ident))?,)* }) => {
        impl ObjectAccess for $ty {
            fn get_typed(&self, key: &str) -> Option<&dyn FieldAccess> {
                match key {
                    $($name => Some(&self.$field),)*
                    _ => None,
                }
            }

            fn set_typed(&mut self, key: &str, value: Value) -> Option<Result<(), String>> {
                match key {
                    $($name => Some(set_field_expr!(self, $field, value $(, $mode)?)),)*
                    _ => None,
                }
            }
        }
    };
}

impl_object_access!(AmazonS3Settings {
    "AccessKeyID" => access_key_id,
    "SecretAccessKey" => secret_access_key,
    "Endpoint" => endpoint,
    "Region" => region,
    "UsePathStyle" => use_path_style,
    "Bucket" => bucket,
    "ObjectPrefix" => object_prefix,
    "UseCustomCNAME" => use_custom_cname,
    "CustomDomain" => custom_domain,
    "StorageClass" => storage_class,
    "SetPublicACL" => set_public_acl,
    "SignedPayload" => signed_payload,
    "UseMultipartUpload" => use_multipart_upload,
    "MultipartConcurrency" => multipart_concurrency,
    "RemoveExtensionImage" => remove_extension_image,
    "RemoveExtensionVideo" => remove_extension_video,
    "RemoveExtensionText" => remove_extension_text,
});

impl_object_access!(ImgFishSettings {
    "APIKey" => api_key (null_default),
    "FileIDLength" => file_id_length,
});

#[cfg(test)]
pub(crate) const TOP_LEVEL_NAMES: &[&str] = &[
    "ApplicationVersion",
    "AmazonS3Settings",
    "ImgFishSettings",
];

fn resolve<'a>(config: &'a UploadersConfig, path: &[Step]) -> Option<LeafRef<'a>> {
    let (Step::Key(key), rest) = path.split_first()? else {
        return None;
    };
    match *key {
        "ApplicationVersion" => rest.is_empty().then_some(LeafRef::Typed(&config.application_version)),
        "AmazonS3Settings" => config.amazon_s3_settings.resolve(rest),
        "ImgFishSettings" => config.img_fish_settings.resolve(rest),
        _ => at_value(config.other.get(*key)?, rest).map(LeafRef::Json),
    }
}

/// Writes `value` directly into the typed field at `path` (or into `other` for unknown keys).
/// Rejects wrong types or invalid paths without mutating `config`.
pub(crate) fn set(config: &mut UploadersConfig, path: &[Step], value: Value) -> Result<(), String> {
    let Some((Step::Key(key), rest)) = path.split_first() else {
        return Err(if path.is_empty() { "empty path".into() } else { format!("no setting at {path:?}") });
    };
    match *key {
        "ApplicationVersion" => {
            if !rest.is_empty() {
                return Err(format!("no setting at {path:?}"));
            }
            FieldAccess::set_value(&mut config.application_version, value)
        }
        "AmazonS3Settings" => config.amazon_s3_settings.write(rest, value, path),
        "ImgFishSettings" => config.img_fish_settings.write(rest, value, path),
        _ => set_in_map(&mut config.other, key, rest, value, path),
    }
}

pub(crate) fn get(config: &UploadersConfig, path: &[Step]) -> Value {
    resolve(config, path).map(|leaf| leaf.get_value()).unwrap_or(Value::Null)
}

pub(crate) fn get_bool(config: &UploadersConfig, path: &[Step]) -> bool {
    resolve(config, path).is_some_and(|leaf| leaf.get_bool())
}

pub(crate) fn get_text(config: &UploadersConfig, path: &[Step]) -> String {
    resolve(config, path).map(|leaf| leaf.get_text()).unwrap_or_default()
}

pub(crate) fn get_number(config: &UploadersConfig, path: &[Step]) -> f64 {
    resolve(config, path).map(|leaf| leaf.get_number()).unwrap_or(0.0)
}

#[cfg(test)]
#[path = "destination_fields_tests.rs"]
mod tests;
