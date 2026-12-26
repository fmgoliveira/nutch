//! Reading what can be used of a config file with mistakes in it, such as one
//! an older or a newer Nutch wrote.

use serde_yaml_ng::{Mapping, Value};

use super::{Config, ConfigError};

/// A setting that was left out, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    /// Its dotted key; an entry of a list ends in its place, from 1.
    pub key: String,
    pub reason: String,
}

impl Config {
    /// Like [`Config::parse`], but a setting that cannot be used is left out,
    /// which gives it its default, and the rest is kept. An error is text that
    /// is not a YAML mapping at all.
    pub fn parse_usable(yaml: &str) -> Result<(Config, Vec<Skipped>), ConfigError> {
        let error = match Config::parse(yaml) {
            Ok(config) => return Ok((config, Vec::new())),
            Err(error) => error,
        };
        let Ok(Value::Mapping(mut wanted)) = serde_yaml_ng::from_str(yaml) else {
            return Err(error);
        };
        let mut kept = Kept {
            root: Value::Mapping(Mapping::new()),
            skipped: Vec::new(),
        };
        // The monitors name profiles, so those come first.
        if let Some(profiles) = wanted.shift_remove("profiles") {
            kept.add(&mut Vec::new(), "profiles".into(), profiles);
        }
        for (key, value) in wanted {
            kept.add(&mut Vec::new(), key, value);
        }
        Ok((parse(&kept.root)?, kept.skipped))
    }
}

/// Through text, so that values are read as they are from the file.
fn parse(root: &Value) -> Result<Config, ConfigError> {
    let text = serde_yaml_ng::to_string(root).map_err(|err| ConfigError::new(err.to_string()))?;
    Config::parse(&text)
}

/// A file being put together from the settings that work.
struct Kept {
    /// Always a usable config.
    root: Value,
    skipped: Vec<Skipped>,
}

impl Kept {
    /// Adds `value` under `key` in the mapping at `path`, or what works of it.
    fn add(&mut self, path: &mut Vec<Value>, key: Value, value: Value) {
        let Err(error) = self.set(path, &key, value.clone()) else {
            return;
        };
        match value {
            Value::Mapping(entries) if self.set(path, &key, Mapping::new().into()).is_ok() => {
                path.push(key);
                for (key, value) in entries {
                    self.add(path, key, value);
                }
                path.pop();
            }
            Value::Sequence(entries) if self.set(path, &key, Value::Sequence(vec![])).is_ok() => {
                let mut good = Vec::new();
                for (index, entry) in entries.into_iter().enumerate() {
                    good.push(entry);
                    if let Err(error) = self.set(path, &key, good.clone().into()) {
                        good.pop();
                        let name = format!("{}.{}", dotted(path, &key), index + 1);
                        self.skip(name, error);
                    }
                }
                if good.is_empty() {
                    self.mapping(path).shift_remove(&key);
                }
            }
            _ => self.skip(dotted(path, &key), error),
        }
    }

    fn skip(&mut self, key: String, error: ConfigError) {
        self.skipped.push(Skipped {
            key,
            reason: error.message,
        });
    }

    /// Sets the key if the config still works with it, else changes nothing.
    fn set(&mut self, path: &[Value], key: &Value, value: Value) -> Result<(), ConfigError> {
        let before = self.mapping(path).insert(key.clone(), value);
        let result = parse(&self.root).map(drop);
        if result.is_err() {
            let mapping = self.mapping(path);
            match before {
                Some(before) => drop(mapping.insert(key.clone(), before)),
                None => drop(mapping.shift_remove(key)),
            }
        }
        result
    }

    /// The mapping at `path`, which `add` has put there.
    fn mapping(&mut self, path: &[Value]) -> &mut Mapping {
        let mut node = &mut self.root;
        for key in path {
            node = &mut node[key];
        }
        node.as_mapping_mut().expect("a mapping was put here")
    }
}

fn dotted(path: &[Value], key: &Value) -> String {
    let name = |key: &Value| match key {
        Value::String(text) => text.clone(),
        other => serde_yaml_ng::to_string(other)
            .unwrap_or_default()
            .trim_end()
            .to_owned(),
    };
    let names: Vec<String> = path.iter().chain([key]).map(name).collect();
    names.join(".")
}

/// The settings left out, in a few words.
pub fn summary(skipped: &[Skipped]) -> String {
    match skipped {
        [one] => format!("{} was ignored", one.key),
        many => format!("{} settings were ignored", many.len()),
    }
}
