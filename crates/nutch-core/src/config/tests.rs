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
fn the_shadow_switch_clears_the_shadow_unless_a_token_says_otherwise() {
    let shadow = |yaml: &str| {
        let config = Config::parse(yaml).unwrap();
        config.tokens().unwrap().color.glass.shadow.opacity
    };
    assert_eq!(shadow("appearance: {}"), 0.35);
    assert_eq!(shadow("appearance: { shadow: false }"), 0.0);
    assert_eq!(
        shadow("appearance: { shadow: false, tokens: { color.glass.shadow.opacity: 0.2 } }"),
        0.2
    );
}

#[test]
fn the_oled_theme_is_solid_black_without_edges() {
    let config = Config::parse("appearance: { theme: oled }").unwrap();
    let glass = config.tokens().unwrap().color.glass;
    assert!(glass.opaque);
    assert_eq!(glass.fallback, crate::tokens::Rgb(0x000000));
    assert_eq!(glass.stroke_opacity, 0.0);
    assert_eq!(glass.highlight_opacity, 0.0);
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
    assert_eq!(shown_views(&views, &[], playing), views);
    assert_eq!(shown_views(&views, &[], quiet), [View::Home, View::System]);
    let session = Present {
        claude: true,
        ..Present::default()
    };
    assert_eq!(
        shown_views(&[View::Home], &[], session),
        [View::Home, View::Claude]
    );
    assert_eq!(
        shown_views(&[View::Home], &[View::Claude], session),
        [View::Home]
    );
    assert_eq!(
        shown_views(&[View::Claude, View::Home], &[], session),
        [View::Claude, View::Home]
    );
    assert_eq!(
        shown_views(&[View::Claude, View::Home], &[], quiet),
        [View::Home]
    );
    // Without a Home view there is no other calendar.
    assert_eq!(shown_views(&[View::Calendar], &[], quiet), [View::Calendar]);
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

#[test]
fn a_view_that_comes_on_its_own_can_be_hidden_and_shown_again() {
    let mut profile = Profile {
        views: vec![View::Home, View::Tray, View::Controls],
        ..Profile::default()
    };
    assert_eq!(
        profile.arranged_views(),
        [
            View::Call,
            View::Home,
            View::Tray,
            View::Controls,
            View::Timer,
            View::Phone,
            View::Shelf,
            View::Claude
        ]
    );
    profile.arrange_view(View::Claude, None);
    assert_eq!(profile.hidden_views, [View::Claude]);
    assert!(!profile.arranged_views().contains(&View::Claude));
    profile.arrange_view(View::Claude, Some(0));
    assert!(profile.hidden_views.is_empty());
    assert_eq!(profile.views[0], View::Claude);
    // Another view is only left out of the list.
    profile.arrange_view(View::Home, None);
    assert!(profile.hidden_views.is_empty() && !profile.views.contains(&View::Home));
}

#[test]
fn the_key_held_decides_where_a_drag_goes() {
    let drag = PhoneDrag::default();
    assert!(!drag.is_for_phone(false, false));
    assert!(drag.is_for_phone(true, false));
    assert!(!drag.is_for_phone(false, true));
    let swapped = PhoneDrag {
        shelf: DragKey::Shift,
        phone: DragKey::None,
    };
    assert!(swapped.is_for_phone(false, false));
    assert!(!swapped.is_for_phone(false, true));
    // Neither is what was asked for, and the shelf is the harmless one.
    assert!(!swapped.is_for_phone(true, false));
    let same = "widgets:\n  phone:\n    drag: { shelf: ctrl, phone: ctrl }\n";
    assert!(Config::parse(same).is_err());
}

#[test]
fn the_phone_view_comes_with_a_phone() {
    let views = [View::Home, View::Controls];
    let present = |phone| Present {
        phone,
        media: true,
        ..Present::default()
    };
    assert_eq!(shown_views(&views, &[], present(false)), views);
    let shown = shown_views(&views, &[], present(true));
    assert_eq!(shown, [View::Home, View::Controls, View::Phone]);
    let hidden = shown_views(&views, &[View::Phone], present(true));
    assert_eq!(hidden, views);
}

#[test]
fn the_timer_view_goes_with_its_switch() {
    let views = [View::Home, View::Controls];
    let present = |timer| Present {
        timer,
        phone: true,
        ..Present::default()
    };
    let shown = shown_views(&views, &[], present(true));
    let own = [View::Timer, View::Phone];
    assert_eq!(shown, [&views[..], &own[..]].concat());
    let off = shown_views(&[View::Timer, View::Home], &[], present(false));
    assert_eq!(off, [View::Home, View::Phone]);
    assert!(Config::parse("widgets: { timer: { focus: 0s } }").is_err());
    let five = "widgets: { timer: { presets: [1m, 2m, 3m, 4m, 5m] } }";
    assert!(Config::parse(five).is_err());
}

fn skipped(yaml: &str) -> (Config, Vec<String>) {
    let (config, skipped) = Config::parse_usable(yaml).unwrap();
    (config, skipped.into_iter().map(|s| s.key).collect())
}

#[test]
fn a_usable_file_is_read_whole() {
    assert_eq!(
        Config::parse_usable(EXAMPLE).unwrap(),
        (Config::parse(EXAMPLE).unwrap(), Vec::new())
    );
}

#[test]
fn a_bad_setting_does_not_take_the_others_with_it() {
    let (config, keys) = skipped(
        "monitors: { primary: mine, '*': nowhere }\n\
         profiles: { mine: { compact: { left: [clock] }, views: [home, nosuch, system] } }\n\
         appearance: { shape: notch, theme: vapor, offset_top: 99, spacing: 14 }\n\
         activities: { audio.volume: { enabled: false }, some.day: { enabled: true } }\n\
         widgets: { claude: { interval: 90s, oldkey: 1 }, future: { enabled: true } }\n\
         scripts: [ { id: mine, command: x }, { id: clock } ]\n\
         newer: 1\n",
    );
    assert_eq!(
        keys,
        [
            "profiles.mine.views.2",
            "monitors.*",
            "appearance.theme",
            "appearance.offset_top",
            "activities.some.day",
            "widgets.claude.oldkey",
            "widgets.future",
            "scripts.2",
            "newer",
        ]
    );
    assert_eq!(config.monitors["primary"], "mine");
    assert_eq!(config.monitors["*"], "lite");
    assert_eq!(config.profiles["mine"].views, [View::Home, View::System]);
    assert_eq!(config.appearance.shape, Shape::Notch);
    assert_eq!(config.appearance.theme, Theme::Glass);
    assert_eq!(config.appearance.offset_top, 5.0);
    assert_eq!(config.appearance.spacing, 14.0);
    assert_eq!(config.activities.audio_volume.enabled, Some(false));
    assert_eq!(config.widgets.claude.interval, Dur::secs(90));
    assert_eq!(config.scripts.len(), 1);
}

#[test]
fn a_list_with_nothing_usable_is_the_default_one() {
    let (config, keys) = skipped("widgets: { timer: { presets: [soon, later], focus: 30m } }");
    assert_eq!(keys.len(), 2);
    assert_eq!(config.widgets.timer.presets, Timer::default().presets);
    assert_eq!(config.widgets.timer.focus, Dur::secs(1800));
}

#[test]
fn text_that_is_no_config_is_an_error() {
    for yaml in ["appearance: [", "just words", "- a\n- b\n"] {
        assert!(Config::parse_usable(yaml).is_err(), "{yaml}");
    }
}
