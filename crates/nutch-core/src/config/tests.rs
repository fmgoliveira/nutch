use super::*;

#[test]
fn an_empty_config_is_the_defaults() {
    for yaml in ["{}", "", "# only a comment\n"] {
        assert_eq!(Config::parse(yaml), Ok(Config::default()), "{yaml:?}");
    }
}

#[test]
fn the_example_file_parses() {
    let config = Config::parse(EXAMPLE).unwrap();
    assert_eq!(config.behavior.app_rules.len(), 1);
    // Apart from the example app rule it states the defaults.
    let mut expected = Config::default();
    expected.behavior.app_rules = config.behavior.app_rules.clone();
    expected.activities = config.activities.clone();
    assert_eq!(config, expected);
}

#[test]
fn an_unknown_key_names_its_place() {
    let err = Config::parse("appearance:\n  shape: pill\n  colour: red\n").unwrap_err();
    assert_eq!(err.line, 3, "{err}");
    assert!(err.column > 0);
    assert!(err.message.contains("colour"));
}

#[test]
fn rejects_values_out_of_range() {
    for yaml in [
        "appearance: { offset_top: 33 }",
        "appearance: { offset_top: -1 }",
        "widgets: { clock: { format: '%Q' } }",
        "appearance: { motion_scale: 3 }",
        "appearance: { tint_amount: 0.7 }",
        "appearance: { spacing: 40 }",
        "appearance: { accent: blue }",
        "behavior: { open_hotkey: A }",
        "behavior: { hover_delay: 3 }",
        "monitors: { primary: huge }",
        "appearance: { tokens: { size.activity.widht: 1 } }",
        "activities: { audio.volum: { enabled: false } }",
    ] {
        assert!(Config::parse(yaml).is_err(), "{yaml}");
    }
}

#[test]
fn built_in_profiles_stay_beside_custom_ones() {
    let config = Config::parse(
        "profiles: { mine: { compact: { center: [clock] }, views: [home] } }\n\
         monitors: { primary: mine }",
    )
    .unwrap();
    assert!(config.profiles.contains_key("full"));
    assert_eq!(config.monitors["*"], "lite");
}

#[test]
fn resolves_a_profile_per_monitor() {
    let config = Config::default();
    assert_eq!(
        config.profile_for(r"\.\DISPLAY1", true),
        config.profiles["full"]
    );
    assert_eq!(
        config.profile_for(r"\.\DISPLAY2", false),
        config.profiles["lite"]
    );
    let config = Config::parse(r"monitors: { '\.\display2': full }").unwrap();
    assert_eq!(
        config.profile_for(r"\.\DISPLAY2", false),
        config.profiles["full"]
    );
}

#[test]
fn applies_appearance_to_the_tokens() {
    let config = Config::parse(
        "appearance: { offset_top: 6, motion_scale: 2, accent: '#102030', \
         tokens: { size.activity.width: 430 } }",
    )
    .unwrap();
    let tokens = config.tokens().unwrap();
    assert_eq!(tokens.island.offset_top_floating, 6.0);
    assert_eq!(tokens.size.activity.width, 430.0);
    assert_eq!(tokens.color.accent, "#102030");
    assert_eq!(tokens.motion.duration.base, 440);
}

#[test]
fn writing_and_reading_gives_the_same_config() {
    let config = Config::parse(EXAMPLE).unwrap();
    let written = serde_yaml_ng::to_string(&config).unwrap();
    assert_eq!(Config::parse(&written).unwrap(), config);
}

#[test]
fn the_schema_accepts_the_example_file() {
    let schema: serde_json::Value = serde_json::from_str(&Config::schema()).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    let example: serde_json::Value = serde_yaml_ng::from_str(EXAMPLE).unwrap();
    let errors: Vec<String> = validator
        .iter_errors(&example)
        .map(|err| format!("{err} at {}", err.instance_path()))
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(!validator.is_valid(&serde_json::json!({ "appearence": {} })));
}

#[test]
fn the_calendar_view_leaves_while_nothing_plays() {
    let views = [View::Home, View::Calendar, View::System];
    let playing = Present {
        media: true,
        ..Present::default()
    };
    let quiet = Present::default();
    assert_eq!(shown_views(&views, playing), views);
    assert_eq!(shown_views(&views, quiet), [View::Home, View::System]);
    let session = Present {
        claude: true,
        ..Present::default()
    };
    assert_eq!(
        shown_views(&[View::Home], session),
        [View::Home, View::Claude]
    );
    assert_eq!(
        shown_views(&[View::Claude, View::Home], session),
        [View::Claude, View::Home]
    );
    assert_eq!(
        shown_views(&[View::Claude, View::Home], quiet),
        [View::Home]
    );
    // Without a Home view there is no other calendar.
    assert_eq!(shown_views(&[View::Calendar], quiet), [View::Calendar]);
}

#[test]
fn scripts_join_their_slot_once() {
    let config = Config::parse(
        "scripts:\n  - { id: build, slot: right }\n  - { id: seen, slot: left, command: x }\n\
         profiles: { full: { compact: { center: [seen] } } }",
    )
    .unwrap();
    let profile = config.profile_for("x", true);
    assert_eq!(profile.compact.center, ["seen"]);
    assert_eq!(profile.compact.right, ["build"]);
    assert!(profile.compact.left.is_empty());
}

#[test]
fn bad_scripts_are_refused() {
    for yaml in [
        "scripts: [ { id: 'a b' } ]",
        "scripts: [ { id: clock } ]",
        "scripts: [ { id: a }, { id: a } ]",
        "scripts: [ { id: a, command: ' ' } ]",
        "scripts: [ { id: a, view: home } ]",
        "scripts: [ { id: a, colour: red } ]",
    ] {
        assert!(Config::parse(yaml).is_err(), "{yaml}");
    }
}

#[test]
fn what_the_settings_app_writes_reads_back() {
    let config = Config::parse(
        "scripts: [ { id: a, command: x, mode: stream, slot: left, view: system }, { id: b } ]\n\
         activities: { script: { priority: 7 } }\n\
         widgets: { weather: { location: { lat: 1.5, lon: -2.0, name: Here } } }",
    )
    .unwrap();
    let text = serde_yaml_ng::to_string(&config).unwrap();
    assert_eq!(Config::parse(&text).unwrap(), config);
}

#[test]
fn reduced_motion_follows_windows_unless_set() {
    let with = |setting| {
        let mut config = Config::default();
        config.appearance.reduced_motion = setting;
        config
    };
    assert!(!with(ReducedMotion::Auto).reduces_motion(true));
    assert!(with(ReducedMotion::Auto).reduces_motion(false));
    assert!(with(ReducedMotion::On).reduces_motion(true));
    assert!(!with(ReducedMotion::Off).reduces_motion(false));
}
