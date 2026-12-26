//! One test per row of the state machine table, plus the rules around them.

use super::*;
use Event::*;

/// The defaults, with the wheel as turned: away from the user is next.
fn plain() -> Config {
    Config::parse("behavior: { scroll: { invert: false } }").unwrap()
}

fn run(state: State, events: &[Event]) -> (State, Vec<Effect>) {
    let config = plain();
    events
        .iter()
        .fold((state, Vec::new()), |(state, mut all), &event| {
            let (state, effects) = step(state, event, &config);
            all.extend(effects);
            (state, all)
        })
}

fn after(events: &[Event]) -> State {
    run(State::new(3), events).0
}

fn expanded() -> State {
    after(&[PointerEnter, HoverElapsed])
}

/// The rows of `docs/ARCHITECTURE.md` for `DropTarget`.
#[test]
fn a_file_drag_prompts_from_compact_peek_and_stashed() {
    let config = Config::default();
    let from = |events: &[Event]| {
        let mut state = State::new(2);
        for &event in events {
            state = step(state, event, &config).0;
        }
        state
    };
    for events in [&[][..], &[Event::PointerEnter], &[Event::StashHotkey]] {
        let before = from(events);
        let (over, _) = step(before, Event::FileDrag(true), &config);
        assert_eq!(over.visible(), Visible::DropTarget, "{events:?}");
        // The pointer of the drag neither ghosts nor opens it.
        let (still, _) = step(over, Event::PointerEnter, &config);
        let (still, _) = step(still, Event::Drag(true), &config);
        let (still, _) = step(still, Event::HoverElapsed, &config);
        assert_eq!(still.visible(), Visible::DropTarget);
        assert!(!still.ghost());
        let (left, _) = step(still, Event::FileDrag(false), &config);
        let was = match before.visible() {
            Visible::Peek => Visible::Compact,
            other => other,
        };
        assert_eq!(left.visible(), was, "{events:?}");
    }
}

#[test]
fn a_file_drag_leaves_an_open_island_open_and_a_hidden_one_hidden() {
    let config = Config::default();
    let open = step(State::new(2), Event::Click, &config).0;
    let (over, _) = step(open, Event::FileDrag(true), &config);
    assert_eq!(over.visible(), Visible::Expanded(0));
    let hidden = step(State::new(2), Event::Fullscreen(true), &config).0;
    let (over, _) = step(hidden, Event::FileDrag(true), &config);
    assert_eq!(over.visible(), Visible::Hidden);
}

#[test]
fn compact_pointer_enter_peeks_and_starts_the_hover_delay() {
    let (state, effects) = run(State::new(3), &[PointerEnter]);
    assert_eq!(state.visible(), Visible::Peek);
    assert!(effects.contains(&Effect::StartHoverTimer));
    assert!(effects.contains(&Effect::Show {
        from: Visible::Compact,
        to: Visible::Peek
    }));
}

#[test]
fn peek_timer_expands_to_the_last_view() {
    assert_eq!(expanded().visible(), Visible::Expanded(0));
    let state = run(
        expanded(),
        &[
            Wheel {
                delta: 120,
                now_ms: 0,
            },
            Escape,
            Click,
        ],
    )
    .0;
    assert_eq!(state.visible(), Visible::Expanded(1));
}

#[test]
fn peek_pointer_leave_returns_to_compact() {
    let (state, effects) = run(State::new(3), &[PointerEnter, PointerLeave]);
    assert_eq!(state.visible(), Visible::Compact);
    assert!(effects.contains(&Effect::CancelHoverTimer));
}

#[test]
fn click_and_open_hotkey_expand() {
    for event in [Click, OpenHotkey] {
        assert_eq!(after(&[event]).visible(), Visible::Expanded(0));
        assert_eq!(
            after(&[PointerEnter, event]).visible(),
            Visible::Expanded(0)
        );
    }
}

#[test]
fn leaving_expanded_collapses_only_after_the_delay() {
    let (state, effects) = run(expanded(), &[PointerLeave]);
    assert_eq!(state.visible(), Visible::Expanded(0));
    assert!(effects.contains(&Effect::StartCollapseTimer));
    assert_eq!(run(state, &[CollapseElapsed]).0.visible(), Visible::Compact);
}

#[test]
fn coming_back_before_the_delay_keeps_it_open() {
    let (state, effects) = run(expanded(), &[PointerLeave, PointerEnter, CollapseElapsed]);
    assert_eq!(state.visible(), Visible::Expanded(0));
    assert!(effects.contains(&Effect::CancelCollapseTimer));
}

#[test]
fn escape_and_click_outside_collapse() {
    for event in [Escape, ClickOutside] {
        assert_eq!(run(expanded(), &[event]).0.visible(), Visible::Compact);
    }
}

#[test]
fn wheel_pages_and_wraps_with_a_throttle() {
    let (state, effects) = run(
        expanded(),
        &[Wheel {
            delta: -120,
            now_ms: 0,
        }],
    );
    assert_eq!(state.visible(), Visible::Expanded(2));
    assert_eq!(effects, [Effect::Page(Direction::Previous)]);
    // Within 380 ms nothing moves.
    let (state, effects) = run(
        state,
        &[Wheel {
            delta: 120,
            now_ms: 379,
        }],
    );
    assert_eq!(state.visible(), Visible::Expanded(2));
    assert_eq!(effects, []);
    let state = run(
        state,
        &[Wheel {
            delta: 120,
            now_ms: 380,
        }],
    )
    .0;
    assert_eq!(state.visible(), Visible::Expanded(0));
}

#[test]
fn a_swipe_moves_one_view_however_long_it_glides() {
    let swipe = |delta, now_ms| Swipe { delta, now_ms };
    let (state, effects) = run(
        expanded(),
        &[
            swipe(50, 1000),
            swipe(80, 1016),
            swipe(200, 1032),
            swipe(90, 1100),
        ],
    );
    assert_eq!(effects, [Effect::Page(Direction::Next)]);
    // After a pause the next swipe counts, the other way too.
    let (state, effects) = run(state, &[swipe(-130, 1400)]);
    assert_eq!(effects, [Effect::Page(Direction::Previous)]);
    assert_eq!(state.visible(), Visible::Expanded(0));
}

#[test]
fn a_closed_island_moves_one_workspace_per_scroll_or_swipe() {
    let switches = |effects: &[Effect]| {
        effects
            .iter()
            .filter(|e| matches!(e, Effect::Workspace(_)))
            .count()
    };
    let long_swipe: Vec<_> = (0..20)
        .map(|i| Swipe {
            delta: 90,
            now_ms: 1000 + i * 16,
        })
        .collect();
    let (_, effects) = run(State::new(3), &long_swipe);
    assert_eq!(switches(&effects), 1);
    assert!(effects.contains(&Effect::Workspace(Direction::Next)));
    let long_scroll: Vec<_> = (0..20)
        .map(|i| Wheel {
            delta: 120,
            now_ms: 1000 + i * 16,
        })
        .collect();
    assert_eq!(switches(&run(State::new(3), &long_scroll).1), 1);
}

#[test]
fn compact_wheel_switches_workspaces_once_per_notch() {
    let wheel = |delta| Wheel { delta, now_ms: 0 };
    let (state, effects) = run(State::new(3), &[wheel(120)]);
    assert_eq!(state.visible(), Visible::Compact);
    assert_eq!(effects, [Effect::Workspace(Direction::Next)]);
    let effects = run(State::new(3), &[wheel(-40), wheel(-40), wheel(-40)]).1;
    assert_eq!(effects, [Effect::Workspace(Direction::Previous)]);
    // Turning around starts a new notch.
    assert_eq!(run(State::new(3), &[wheel(80), wheel(-80)]).1, []);
}

#[test]
fn the_wheel_is_inverted_by_default() {
    let wheel = Wheel {
        delta: 120,
        now_ms: 0,
    };
    let config = Config::default();
    assert_eq!(
        step(State::new(3), wheel, &config).1,
        [Effect::Workspace(Direction::Previous)]
    );
    assert_eq!(
        step(expanded(), wheel, &config).0.visible(),
        Visible::Expanded(2)
    );
}

#[test]
fn scroll_settings_can_turn_the_wheel_off() {
    let config = Config::parse("behavior: { scroll: { compact: none, expanded: none } }").unwrap();
    let wheel = Wheel {
        delta: 120,
        now_ms: 0,
    };
    assert_eq!(step(State::new(3), wheel, &config).1, []);
    assert_eq!(step(expanded(), wheel, &config).1, []);
}

#[test]
fn open_on_click_does_not_start_the_hover_delay() {
    let config = Config::parse("behavior: { open_on: click }").unwrap();
    let (state, effects) = step(State::new(3), PointerEnter, &config);
    assert_eq!(state.visible(), Visible::Peek);
    assert!(!effects.contains(&Effect::StartHoverTimer));
}

#[test]
fn an_activity_shows_in_compact_and_ends() {
    let state = after(&[Activity(Some(Kind::Volume))]);
    assert_eq!(state.visible(), Visible::Activity(Kind::Volume));
    // A higher priority one replaces it; the scheduler decides what resumes.
    let state = run(state, &[Activity(Some(Kind::PowerLow))]).0;
    assert_eq!(state.visible(), Visible::Activity(Kind::PowerLow));
    assert_eq!(run(state, &[Activity(None)]).0.visible(), Visible::Compact);
}

#[test]
fn an_activity_does_not_disturb_expanded_or_peek() {
    let state = run(expanded(), &[Activity(Some(Kind::Volume))]).0;
    assert_eq!(state.visible(), Visible::Expanded(0));
    // It shows after collapsing if it is still running.
    assert_eq!(
        run(state, &[Escape]).0.visible(),
        Visible::Activity(Kind::Volume)
    );
    let state = after(&[PointerEnter, Activity(Some(Kind::Volume))]);
    assert_eq!(state.visible(), Visible::Peek);
}

#[test]
fn hovering_a_control_does_not_open() {
    let (state, effects) = run(State::new(3), &[PointerEnter, OverControl(true)]);
    assert!(effects.contains(&Effect::CancelHoverTimer));
    let state = run(state, &[HoverElapsed]).0;
    assert_eq!(state.visible(), Visible::Peek);
    // Moving off it starts the delay again.
    let (state, effects) = run(state, &[OverControl(false)]);
    assert_eq!(effects, [Effect::StartHoverTimer]);
    assert_eq!(
        run(state, &[HoverElapsed]).0.visible(),
        Visible::Expanded(0)
    );
}

#[test]
fn scrolling_or_clicking_a_control_keeps_it_closed_until_the_pointer_leaves() {
    for used in [
        Wheel {
            delta: 120,
            now_ms: 0,
        },
        ControlUsed,
    ] {
        let state = after(&[PointerEnter, used]);
        let (state, effects) = run(
            state,
            &[OverControl(true), OverControl(false), HoverElapsed],
        );
        assert_eq!(state.visible(), Visible::Peek, "{used:?}");
        assert!(!effects.contains(&Effect::StartHoverTimer));
        // A click on an empty part still opens.
        assert_eq!(run(state, &[Click]).0.visible(), Visible::Expanded(0));
        // The next visit hovers open as usual.
        let state = run(state, &[PointerLeave, PointerEnter, HoverElapsed]).0;
        assert_eq!(state.visible(), Visible::Expanded(0));
    }
}

#[test]
fn modifier_over_the_island_ghosts_until_released_and_gone() {
    let (state, effects) = run(State::new(3), &[PointerEnter, GhostModifier(true)]);
    assert!(state.ghost());
    assert!(effects.contains(&Effect::Ghost(true)));
    assert!(effects.contains(&Effect::CancelHoverTimer));
    // Released, but still over it.
    let state = run(state, &[GhostModifier(false)]).0;
    assert!(state.ghost());
    let (state, effects) = run(state, &[PointerLeave]);
    assert!(!state.ghost());
    assert!(effects.contains(&Effect::Ghost(false)));
    assert_eq!(state.visible(), Visible::Compact);
}

#[test]
fn pointer_leaving_with_the_modifier_held_stays_ghost() {
    let state = after(&[PointerEnter, GhostModifier(true), PointerLeave]);
    assert!(state.ghost());
    assert!(!run(state, &[GhostModifier(false)]).0.ghost());
}

#[test]
fn modifier_alone_does_nothing() {
    assert!(!after(&[GhostModifier(true)]).ghost());
}

#[test]
fn a_drag_ghosts_until_it_ends() {
    let state = after(&[Drag(true)]);
    assert!(state.ghost());
    // Clicks and wheel do nothing meanwhile.
    assert_eq!(run(state, &[Click]).0.visible(), Visible::Compact);
    assert!(!run(state, &[Drag(false)]).0.ghost());
}

#[test]
fn ghost_returns_to_what_showed_before() {
    let state = run(expanded(), &[Drag(true), PointerLeave]).0;
    assert!(state.ghost());
    let (state, effects) = run(state, &[Drag(false)]);
    assert_eq!(state.visible(), Visible::Expanded(0));
    assert!(effects.contains(&Effect::StartCollapseTimer));
}

#[test]
fn the_stash_hotkey_toggles() {
    let state = after(&[StashHotkey]);
    assert_eq!(state.visible(), Visible::Stashed);
    assert_eq!(run(state, &[StashHotkey]).0.visible(), Visible::Compact);
    let state = run(expanded(), &[StashHotkey]).0;
    assert_eq!(state.visible(), Visible::Stashed);
}

#[test]
fn a_push_against_the_edge_brings_a_stashed_island_out() {
    let (state, effects) = run(after(&[StashHotkey]), &[EdgeReveal]);
    assert_eq!(state.visible(), Visible::Stashed);
    assert!(effects.contains(&Effect::StartRevealTimer));
    assert!(effects.contains(&Effect::Press(true)));
    // Further movement along the edge does not restart it.
    assert_eq!(run(state, &[EdgeReveal]).1, []);
    let state = run(state, &[RevealElapsed]).0;
    assert_eq!(state.visible(), Visible::Peek);
    // It does not open by itself; a click opens it.
    assert_eq!(run(state, &[HoverElapsed]).0.visible(), Visible::Peek);
    assert_eq!(run(state, &[Click]).0.visible(), Visible::Expanded(0));
}

#[test]
fn letting_go_early_leaves_it_stashed() {
    let state = after(&[StashHotkey, EdgeReveal]);
    let (state, effects) = run(state, &[EdgeRelease]);
    assert!(effects.contains(&Effect::CancelRevealTimer));
    assert!(effects.contains(&Effect::Press(false)));
    assert_eq!(run(state, &[RevealElapsed]).0.visible(), Visible::Stashed);
}

#[test]
fn the_pulled_out_island_hides_again_after_the_pointer_leaves() {
    let state = after(&[StashHotkey, EdgeReveal, RevealElapsed]);
    let (state, effects) = run(state, &[PointerLeave]);
    assert_eq!(state.visible(), Visible::Peek);
    assert!(effects.contains(&Effect::StartCollapseTimer));
    // Coming back in time keeps it.
    let (back, effects) = run(state, &[PointerEnter, CollapseElapsed]);
    assert!(effects.contains(&Effect::CancelCollapseTimer));
    assert_eq!(back.visible(), Visible::Peek);
    assert_eq!(run(state, &[CollapseElapsed]).0.visible(), Visible::Stashed);
    // The stash hotkey brings it back for good.
    let kept = run(state, &[StashHotkey]).0;
    assert_eq!(kept.visible(), Visible::Compact);
}

#[test]
fn a_pulled_out_island_that_was_opened_goes_back_to_the_stash() {
    let state = after(&[StashHotkey, EdgeReveal, RevealElapsed, Click]);
    let state = run(state, &[PointerLeave, CollapseElapsed]).0;
    assert_eq!(state.visible(), Visible::Stashed);
}

#[test]
fn fullscreen_hides_and_the_edge_reveals_until_the_pointer_leaves() {
    let state = run(expanded(), &[Fullscreen(true)]).0;
    assert_eq!(state.visible(), Visible::Hidden);
    let state = run(state, &[PointerLeave, EdgeReveal]).0;
    assert_eq!(state.visible(), Visible::Peek);
    let state = run(state, &[PointerEnter]).0;
    assert_eq!(run(state, &[PointerLeave]).0.visible(), Visible::Hidden);
    // Expanding from the reveal, then collapsing, hides again.
    let state = run(state, &[HoverElapsed]).0;
    assert_eq!(state.visible(), Visible::Expanded(0));
    assert_eq!(run(state, &[Escape]).0.visible(), Visible::Hidden);
    assert_eq!(
        run(state, &[Fullscreen(false)]).0.visible(),
        Visible::Expanded(0)
    );
}

#[test]
fn edge_reveal_can_be_turned_off() {
    let config = Config::parse("behavior: { edge_reveal: false }").unwrap();
    let state = after(&[StashHotkey]);
    assert_eq!(
        step(state, EdgeReveal, &config).0.visible(),
        Visible::Stashed
    );
}

#[test]
fn springs_follow_the_motion_map() {
    let springs = tokens::get().motion.spring.clone();
    use Visible::*;
    assert_eq!(spring_for(Compact, Peek), springs.pop);
    assert_eq!(spring_for(Peek, Expanded(0)), springs.expand);
    assert_eq!(spring_for(Expanded(0), Compact), springs.collapse);
    assert_eq!(spring_for(Compact, Activity(Kind::Volume)), springs.pop);
    assert_eq!(spring_for(Compact, Activity(Kind::PowerLow)), springs.morph);
    assert_eq!(spring_for(Compact, Stashed), springs.morph);
}

#[test]
fn a_popup_comes_out_of_the_stash_and_goes_back() {
    let state = after(&[StashHotkey]);
    let (shown, _) = run(state, &[Activity(Some(Kind::Volume))]);
    assert_eq!(shown.visible(), Visible::Activity(Kind::Volume));
    // Hovering it opens nothing.
    let (hovered, effects) = run(shown, &[PointerEnter]);
    assert!(!effects.contains(&Effect::StartHoverTimer));
    assert_eq!(hovered.visible(), Visible::Activity(Kind::Volume));
    assert_eq!(
        run(hovered, &[PointerLeave, Activity(None)]).0.visible(),
        Visible::Stashed
    );
    // The hotkeys still work on it: open brings the island back open, and the
    // stash key brings it back as it is, popup and all.
    assert_eq!(run(shown, &[OpenHotkey]).0.visible(), Visible::Expanded(0));
    assert_eq!(
        run(shown, &[StashHotkey]).0.visible(),
        Visible::Activity(Kind::Volume)
    );
}

#[test]
fn stashing_puts_away_the_popup_that_is_up() {
    let state = after(&[Activity(Some(Kind::PowerLow)), StashHotkey]);
    assert_eq!(state.visible(), Visible::Stashed);
}

#[test]
fn a_fullscreen_app_still_hides_popups() {
    let state = after(&[StashHotkey, Fullscreen(true), Activity(Some(Kind::Volume))]);
    assert_eq!(state.visible(), Visible::Hidden);
}

fn strip() -> State {
    after(&[Strip(true)])
}

#[test]
fn a_strip_takes_no_hover_click_or_scroll() {
    assert_eq!(strip().visible(), Visible::Strip);
    let wheel = Wheel {
        delta: 120,
        now_ms: 0,
    };
    for event in [PointerEnter, Click, wheel, HoverElapsed] {
        let (state, effects) = run(strip(), &[event]);
        assert_eq!(state.visible(), Visible::Strip, "{event:?}");
        assert!(effects.is_empty(), "{event:?}: {effects:?}");
    }
    assert_eq!(run(strip(), &[Strip(false)]).0.visible(), Visible::Compact);
}

#[test]
fn a_push_or_the_hotkey_opens_a_strip_and_closing_returns_to_it() {
    let (state, effects) = run(strip(), &[EdgeReveal]);
    assert!(effects.contains(&Effect::Press(true)));
    let state = run(state, &[RevealElapsed]).0;
    assert_eq!(state.visible(), Visible::Expanded(0));
    let state = run(state, &[PointerLeave, CollapseElapsed]).0;
    assert_eq!(state.visible(), Visible::Strip);
    let state = run(strip(), &[OpenHotkey]).0;
    assert_eq!(state.visible(), Visible::Expanded(0));
    assert_eq!(run(state, &[Escape]).0.visible(), Visible::Strip);
}

#[test]
fn a_popup_comes_out_of_a_strip_and_goes_back() {
    let state = run(strip(), &[Activity(Some(Kind::Volume))]).0;
    assert_eq!(state.visible(), Visible::Activity(Kind::Volume));
    let state = run(state, &[PointerEnter, Click]).0;
    assert_eq!(state.visible(), Visible::Activity(Kind::Volume));
    let state = run(state, &[Activity(None)]).0;
    assert_eq!(state.visible(), Visible::Strip);
    assert!(!state.pointer_over());
}

#[test]
fn a_stashed_strip_stays_stashed() {
    let state = run(strip(), &[StashHotkey]).0;
    assert_eq!(state.visible(), Visible::Stashed);
    assert_eq!(run(state, &[StashHotkey]).0.visible(), Visible::Strip);
}

#[test]
fn resting_on_the_privacy_dots_explains_them_instead_of_opening() {
    let on = [PointerEnter, OverDots(true), OverControl(true)];
    let (state, effects) = run(State::new(3), &on);
    assert_eq!(state.visible(), Visible::Peek);
    assert_eq!(effects.last(), Some(&Effect::StartHoverTimer));
    let told = run(state, &[HoverElapsed]).0;
    assert_eq!(told.visible(), Visible::Explain);
    // Onto the rest of the island: it opens as usual from there.
    let (off, effects) = run(told, &[OverDots(false), OverControl(false)]);
    assert_eq!(off.visible(), Visible::Peek);
    assert_eq!(effects.last(), Some(&Effect::StartHoverTimer));
    assert_eq!(run(off, &[HoverElapsed]).0.visible(), Visible::Expanded(0));
    // Off the island, and coming back does not find it still explained.
    let gone = run(told, &[PointerLeave]).0;
    assert_eq!(gone.visible(), Visible::Compact);
    assert_eq!(run(gone, &[PointerEnter]).0.visible(), Visible::Peek);
}

#[test]
fn a_click_on_the_privacy_dots_explains_them_at_once() {
    let on = [PointerEnter, OverDots(true), OverControl(true)];
    let told = after(&[&on[..], &[ControlUsed, Explain]].concat());
    assert_eq!(told.visible(), Visible::Explain);
    assert_eq!(after(&[PointerEnter, Explain]).visible(), Visible::Peek);
    // The ghost modifier shows the island as it is.
    let ghost = run(told, &[GhostModifier(true)]).0;
    assert_eq!(ghost.visible(), Visible::Peek);
}

#[test]
fn a_popup_to_use_stays_under_the_pointer_and_does_not_open() {
    let code = Kind::LoginCode;
    let (on, effects) = run(State::new(3), &[Activity(Some(code)), PointerEnter]);
    assert_eq!(on.visible(), Visible::Activity(code));
    assert!(!effects.contains(&Effect::StartHoverTimer));
    let on = run(on, &[HoverElapsed, OverControl(true)]).0;
    assert_eq!(on.visible(), Visible::Activity(code));
    // Gone under the pointer: the island is there, and only a click opens it.
    let bare = run(on, &[Activity(None), HoverElapsed]).0;
    assert_eq!(bare.visible(), Visible::Peek);
    assert_eq!(run(bare, &[Click]).0.visible(), Visible::Expanded(0));
    // The others give way as before.
    let plain = after(&[Activity(Some(Kind::Volume)), PointerEnter]);
    assert_eq!(plain.visible(), Visible::Peek);
}
