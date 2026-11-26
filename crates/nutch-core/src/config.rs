//! The one part of the config file read so far: the `appearance.tokens`
//! overrides of the activity size. The full schema, validation and hot reload
//! are the config loader task (T08), which replaces this.

use serde_yaml_ng::Value;

use crate::shape::Target;
use crate::tokens::size;

const WIDTH_KEY: &str = "size.activity.width";
const HEIGHT_KEY: &str = "size.activity.height_single";

/// The size the island grows to for a one-line activity, with the overrides in
/// `yaml` applied. Values are kept between the compact size and the largest
/// size the island window can hold for an activity.
pub fn activity_size(yaml: &str) -> Result<Target, String> {
    let root: Value = serde_yaml_ng::from_str(yaml).map_err(|err| err.to_string())?;
    let overrides = root
        .get("appearance")
        .and_then(|appearance| appearance.get("tokens"));
    let read = |key: &str, default: f32| match overrides.and_then(|tokens| tokens.get(key)) {
        None => Ok(default),
        Some(value) => value
            .as_f64()
            .map(|number| number as f32)
            .filter(|number| number.is_finite())
            .ok_or_else(|| format!("appearance.tokens: {key} must be a number")),
    };
    let width = read(WIDTH_KEY, size::ACTIVITY_WIDTH)?;
    let height = read(HEIGHT_KEY, size::ACTIVITY_HEIGHT_SINGLE)?;
    Ok(Target::new(
        width.clamp(Target::COMPACT.width, size::ACTIVITY_MAX_WIDTH),
        height.clamp(size::COMPACT_HEIGHT, size::EXPANDED_MAX_HEIGHT),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_without_overrides() {
        for yaml in ["{}", "appearance: { tokens: {} }", ""] {
            assert_eq!(activity_size(yaml), Ok(Target::new(400.0, 44.0)), "{yaml}");
        }
    }

    #[test]
    fn the_example_config_keeps_the_defaults() {
        let example = include_str!("../../../docs/examples/config.yaml");
        assert_eq!(activity_size(example), Ok(Target::new(400.0, 44.0)));
    }

    #[test]
    fn applies_and_limits_overrides() {
        let yaml =
            "appearance:\n  tokens: { size.activity.width: 420, size.activity.height_single: 56 }";
        assert_eq!(activity_size(yaml), Ok(Target::new(420.0, 56.0)));
        let yaml =
            "appearance: { tokens: { size.activity.width: 9000, size.activity.height_single: 1 } }";
        assert_eq!(activity_size(yaml), Ok(Target::new(440.0, 36.0)));
    }

    #[test]
    fn rejects_values_that_are_not_numbers() {
        let yaml = "appearance: { tokens: { size.activity.width: wide } }";
        assert!(activity_size(yaml).unwrap_err().contains(WIDTH_KEY));
        assert!(activity_size("appearance: [").is_err());
    }
}
