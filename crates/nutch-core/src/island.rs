//! The island state machine of `docs/ARCHITECTURE.md`, one per monitor. Pure:
//! [`step`] takes a state and an event and says what changed and what to do.

use crate::activity::Kind;
use crate::config::{CompactScroll, Config, ExpandedScroll, OpenOn};
use crate::tokens::{self, Spring};

/// One notch of a classic wheel.
const WHEEL_DELTA: i32 = 120;
/// A pause this long ends a scroll or swipe, momentum included.
const SWIPE_GAP_MS: u64 = 200;

/// What the island looks like right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visible {
    /// An app is fullscreen on this monitor.
    Hidden,
    Stashed,
    /// A thin line, while an app with a `strip` rule is in front. Only a push
    /// against the top edge or the open hotkey opens it.
    Strip,
    Compact,
    Peek,
    /// The pointer rests on the privacy dots: what they mean.
    Explain,
    /// A file drag is in the catch zone: the drop prompt.
    DropTarget,
    Activity(Kind),
    /// The index of the view that shows.
    Expanded(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Base {
    Compact,
    Peek,
    Expanded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    Modifier,
    Drag,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    base: Base,
    /// The view shown last, which is opened again next time.
    view: usize,
    views: usize,
    activity: Option<Kind>,
    pointer_over: bool,
    /// The pointer is on a compact control, which hovering must leave usable.
    over_control: bool,
    /// The pointer is on the privacy dots.
    over_dots: bool,
    /// What they mean shows.
    explain: bool,
    /// The compact island was scrolled or clicked, so this visit does not open
    /// it by hovering.
    used: bool,
    stashed: bool,
    fullscreen: bool,
    /// An app with a `strip` rule is in front.
    strip: bool,
    /// Shown by the top edge although it is stashed or a fullscreen app hides
    /// it.
    revealed: bool,
    /// The pointer is pushing against the top edge of a stashed island.
    pressing: bool,
    modifier: bool,
    drag: bool,
    /// Files are being dragged in the catch zone.
    file_drag: bool,
    ghost: Option<Cause>,
    last_page_ms: Option<u64>,
    /// Travel of the scroll or swipe in progress, when it was last felt and
    /// whether it already moved something.
    swipe: i32,
    swipe_ms: u64,
    swiped: bool,
}

impl State {
    pub fn new(views: usize) -> Self {
        State {
            base: Base::Compact,
            view: 0,
            views,
            activity: None,
            pointer_over: false,
            over_control: false,
            over_dots: false,
            explain: false,
            used: false,
            stashed: false,
            fullscreen: false,
            strip: false,
            revealed: false,
            pressing: false,
            modifier: false,
            drag: false,
            file_drag: false,
            ghost: None,
            last_page_ms: None,
            swipe: 0,
            swipe_ms: 0,
            swiped: false,
        }
    }

    pub fn visible(&self) -> Visible {
        if self.fullscreen && !self.revealed {
            Visible::Hidden
        } else if self.file_drag && self.base != Base::Expanded {
            Visible::DropTarget
        } else if self.stashed && !self.revealed {
            // A popup comes out of the stash and takes the island back in
            // when it ends.
            self.activity.map_or(Visible::Stashed, Visible::Activity)
        } else {
            match (self.base, self.activity) {
                (Base::Expanded, _) => Visible::Expanded(self.view),
                (Base::Peek, _) if self.explain => Visible::Explain,
                (Base::Peek, _) => Visible::Peek,
                (Base::Compact, Some(kind)) => Visible::Activity(kind),
                (Base::Compact, None) if self.strip && !self.revealed => Visible::Strip,
                (Base::Compact, None) => Visible::Compact,
            }
        }
    }

    pub fn ghost(&self) -> bool {
        self.ghost.is_some()
    }

    pub fn stashed(&self) -> bool {
        self.stashed
    }

    /// Whether the island rests as the strip, or shows a popup from it: it
    /// takes no hover, click or scroll then.
    pub fn strip_rests(&self) -> bool {
        self.strip && !self.stashed && !self.revealed && self.base == Base::Compact
    }

    pub fn pointer_over(&self) -> bool {
        self.pointer_over
    }

    pub fn over_dots(&self) -> bool {
        self.over_dots
    }

    pub fn view(&self) -> usize {
        self.view
    }

    /// Opens this view next, as when it was open last.
    pub fn set_view(&mut self, view: usize) {
        self.view = view.min(self.views.saturating_sub(1));
    }

    /// Sets the number of views, keeping the current one in range.
    pub fn set_views(&mut self, views: usize) {
        self.views = views;
        self.view = self.view.min(views.saturating_sub(1));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    PointerEnter,
    PointerLeave,
    /// The pointer moved onto a compact control, or off it.
    OverControl(bool),
    /// It moved onto the privacy dots, or off them. Comes before
    /// `OverControl`.
    OverDots(bool),
    /// The dots were clicked: explain them at once.
    Explain,
    /// A compact control took a click.
    ControlUsed,
    HoverElapsed,
    CollapseElapsed,
    Click,
    OpenHotkey,
    Escape,
    ClickOutside,
    Wheel {
        delta: i32,
        now_ms: u64,
    },
    Swipe {
        delta: i32,
        now_ms: u64,
    },
    /// The activity the scheduler wants shown.
    Activity(Option<Kind>),
    /// The ghost modifier went down or up.
    GhostModifier(bool),
    /// Something is being dragged over the island, or no longer is.
    Drag(bool),
    StashHotkey,
    /// The pointer reached the top edge of this monitor.
    EdgeReveal,
    /// It left the edge again.
    EdgeRelease,
    /// It pushed against the edge for long enough.
    RevealElapsed,
    /// Files dragged into the catch zone, or out of it; also sent after a
    /// drop.
    FileDrag(bool),
    /// A fullscreen app on this monitor wants the island hidden, or stopped.
    Fullscreen(bool),
    /// An app with a `strip` rule came to the front on this monitor, or left.
    Strip(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Next,
    Previous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// What shows changed.
    Show {
        from: Visible,
        to: Visible,
    },
    StartHoverTimer,
    CancelHoverTimer,
    StartCollapseTimer,
    CancelCollapseTimer,
    StartRevealTimer,
    CancelRevealTimer,
    /// Show, or take back, the island giving way to the push.
    Press(bool),
    /// Switch the window manager's workspace.
    Workspace(Direction),
    /// Slide to the neighboring view.
    Page(Direction),
    /// Fade out and let the mouse through, or come back.
    Ghost(bool),
}

pub fn step(state: State, event: Event, config: &Config) -> (State, Vec<Effect>) {
    let mut next = state;
    let mut effects = Vec::new();
    match event {
        Event::FileDrag(on) => {
            let refused = next.fullscreen && !next.revealed || next.strip_rests();
            if on && !refused {
                next.file_drag = true;
                // The prompt is not a hover: it must not open.
                if next.base == Base::Peek {
                    next.base = Base::Compact;
                    next.revealed = false;
                }
                next.drag = false;
                if next.pressing {
                    next.pressing = false;
                    effects.push(Effect::CancelRevealTimer);
                    effects.push(Effect::Press(false));
                }
                effects.push(Effect::CancelHoverTimer);
            } else if !on && next.file_drag {
                next.file_drag = false;
                next.drag = false;
                if next.base != Base::Expanded {
                    next.pointer_over = false;
                }
            }
        }
        // The drag is not the pointer resting there.
        Event::PointerEnter if next.file_drag && next.base != Base::Expanded => {}
        Event::PointerEnter => {
            next.pointer_over = true;
            // On a popup of a stashed island: it is only there to be read.
            if next.ghost.is_some() || next.stashed && !next.revealed || next.strip_rests() {
                return (next, effects);
            }
            match next.base {
                // It is there to be used, and does not open the island.
                Base::Compact if next.activity.is_some_and(Kind::is_interactive) => {}
                Base::Compact => {
                    next.base = Base::Peek;
                    if config.behavior.open_on == OpenOn::Hover {
                        effects.push(Effect::StartHoverTimer);
                    }
                }
                Base::Expanded => effects.push(Effect::CancelCollapseTimer),
                Base::Peek if out_of_stash(&next) => {
                    effects.push(Effect::CancelCollapseTimer);
                }
                Base::Peek => {}
            }
        }
        Event::PointerLeave => {
            next.pointer_over = false;
            next.over_control = false;
            next.over_dots = false;
            next.used = false;
            match next.base {
                // Pulled out of the stash: it goes back after the close delay,
                // not the moment the pointer slips off.
                Base::Peek if out_of_stash(&next) => {
                    effects.push(Effect::CancelHoverTimer);
                    effects.push(Effect::StartCollapseTimer);
                }
                Base::Peek => {
                    next.base = Base::Compact;
                    next.revealed = false;
                    effects.push(Effect::CancelHoverTimer);
                }
                Base::Expanded => effects.push(Effect::StartCollapseTimer),
                Base::Compact => next.revealed = false,
            }
        }
        Event::OverControl(over) => {
            if over != next.over_control {
                next.over_control = over;
                if next.base == Base::Peek && next.ghost.is_none() {
                    if over {
                        // The dots wait for the same delay.
                        if !next.over_dots {
                            effects.push(Effect::CancelHoverTimer);
                        }
                    } else if !next.used && config.behavior.open_on == OpenOn::Hover {
                        // The full delay again, from where it is now.
                        effects.push(Effect::StartHoverTimer);
                    }
                }
            }
        }
        Event::OverDots(over) => {
            if over != next.over_dots {
                next.over_dots = over;
                if next.base == Base::Peek && next.ghost.is_none() {
                    effects.push(match over {
                        true => Effect::StartHoverTimer,
                        false => Effect::CancelHoverTimer,
                    });
                }
            }
        }
        Event::Explain => next.explain = next.over_dots,
        Event::ControlUsed => used(&mut next, &mut effects),
        Event::HoverElapsed if next.over_dots => next.explain = true,
        Event::HoverElapsed => {
            if next.base == Base::Peek
                && next.views > 0
                && next.ghost.is_none()
                && !next.over_control
                && !next.used
            {
                next.base = Base::Expanded;
            }
        }
        Event::CollapseElapsed => {
            let open = next.base == Base::Expanded || out_of_stash(&next);
            if open && !next.pointer_over {
                collapse(&mut next);
            }
        }
        Event::Click | Event::OpenHotkey => {
            // A popup of a stashed island counts as hidden still.
            let hidden = (next.stashed || next.fullscreen) && !next.revealed;
            // The hotkey also brings back a hidden island; a click cannot
            // reach one. A click does not open the strip or its popups.
            let refused = event == Event::Click && next.strip_rests();
            if !refused && next.ghost.is_none() && next.base != Base::Expanded && next.views > 0 {
                if hidden {
                    next.stashed = false;
                    next.revealed = next.fullscreen;
                }
                next.base = Base::Expanded;
                effects.push(Effect::CancelHoverTimer);
            }
        }
        Event::Escape | Event::ClickOutside => {
            if next.base == Base::Expanded {
                collapse(&mut next);
                effects.push(Effect::CancelCollapseTimer);
            }
        }
        Event::Wheel { .. } | Event::Swipe { .. } if next.strip_rests() => {}
        Event::Wheel { delta, now_ms } => {
            if next.base != Base::Expanded {
                used(&mut next, &mut effects);
            }
            wheel(&mut next, delta, now_ms, config, &mut effects);
        }
        Event::Swipe { delta, now_ms } => {
            if next.base != Base::Expanded {
                used(&mut next, &mut effects);
            }
            swipe(&mut next, delta, now_ms, config, &mut effects);
        }
        Event::Activity(kind) => {
            let popup = next.activity.is_some_and(Kind::is_interactive);
            next.activity = kind;
            // The pointer is left on the island itself, which only a click
            // opens this time.
            let rests = next.pointer_over && next.base == Base::Compact;
            let shown = !next.stashed && next.ghost.is_none() && !next.strip_rests();
            if popup && kind.is_none() && rests && shown {
                next.base = Base::Peek;
                next.used = true;
            }
            // The popup takes the place of the bulge being pushed out.
            if kind.is_some() && next.pressing {
                next.pressing = false;
                effects.push(Effect::CancelRevealTimer);
                effects.push(Effect::Press(false));
            }
        }
        Event::GhostModifier(down) => next.modifier = down,
        Event::Drag(on) => next.drag = on && !next.file_drag,
        Event::StashHotkey => {
            next.stashed = !next.stashed;
            // Stashing puts away the popup that is up as well.
            if next.stashed {
                next.activity = None;
            }
            if next.pressing {
                next.pressing = false;
                effects.push(Effect::CancelRevealTimer);
            }
            effects.push(Effect::CancelHoverTimer);
            effects.push(Effect::CancelCollapseTimer);
            collapse(&mut next);
        }
        Event::EdgeReveal => {
            let away = matches!(
                next.visible(),
                Visible::Hidden | Visible::Stashed | Visible::Strip
            );
            if !config.behavior.edge_reveal || !away {
                // Nothing to bring back.
            } else if next.stashed || next.visible() == Visible::Strip {
                // A stashed island or a strip gives way only to a push that
                // lasts.
                if !next.pressing {
                    next.pressing = true;
                    effects.push(Effect::StartRevealTimer);
                    effects.push(Effect::Press(true));
                }
            } else {
                next.revealed = next.fullscreen;
                next.base = Base::Peek;
                if config.behavior.open_on == OpenOn::Hover {
                    effects.push(Effect::StartHoverTimer);
                }
            }
        }
        Event::EdgeRelease => {
            if next.pressing {
                next.pressing = false;
                effects.push(Effect::CancelRevealTimer);
                effects.push(Effect::Press(false));
            }
        }
        Event::RevealElapsed => {
            if next.pressing {
                next.pressing = false;
                next.pointer_over = true;
                if next.strip && !next.stashed && next.views > 0 {
                    // The push is what opens a strip.
                    next.base = Base::Expanded;
                } else {
                    next.revealed = true;
                    next.base = Base::Peek;
                    // It is there to be used: only a click opens it this time.
                    next.used = true;
                }
            }
        }
        Event::Strip(on) => {
            if on != next.strip {
                next.strip = on;
                if on && next.base == Base::Peek && !next.revealed {
                    next.base = Base::Compact;
                    effects.push(Effect::CancelHoverTimer);
                }
                if !on && next.pressing && !next.stashed {
                    next.pressing = false;
                    effects.push(Effect::CancelRevealTimer);
                    effects.push(Effect::Press(false));
                }
            }
        }
        Event::Fullscreen(on) => {
            if on != next.fullscreen {
                next.fullscreen = on;
                next.revealed = false;
                if on {
                    collapse(&mut next);
                    effects.push(Effect::CancelHoverTimer);
                    effects.push(Effect::CancelCollapseTimer);
                }
            }
        }
    }
    update_ghost(&mut next, &mut effects);
    next.explain &= next.over_dots && next.base == Base::Peek && next.ghost.is_none();
    // The strip takes no mouse, so nothing would ever say that it left.
    if next.visible() == Visible::Strip {
        next.pointer_over = false;
    }
    let (from, to) = (state.visible(), next.visible());
    // A change of view is the pager's job, not a change of shape.
    let paging = matches!((from, to), (Visible::Expanded(_), Visible::Expanded(_)));
    if from != to && !paging {
        effects.push(Effect::Show { from, to });
    }
    (next, effects)
}

/// Whether the island was pulled out of the stash and rests there.
fn out_of_stash(state: &State) -> bool {
    state.base == Base::Peek && state.stashed && state.revealed
}

/// The compact island is being worked with, so it must not open under the
/// pointer.
fn used(state: &mut State, effects: &mut Vec<Effect>) {
    if state.base == Base::Peek {
        state.used = true;
        effects.push(Effect::CancelHoverTimer);
    }
}

fn collapse(state: &mut State) {
    state.base = Base::Compact;
    state.revealed = false;
}

/// Ghost starts when the modifier is held over the island, or something is
/// dragged over it. The first ends once the modifier is released and the pointer
/// has left; the second when the drag is over. What showed before comes back.
fn update_ghost(state: &mut State, effects: &mut Vec<Effect>) {
    let shown = !matches!(
        state.visible(),
        Visible::Hidden | Visible::Stashed | Visible::Strip
    );
    let cause = match state.ghost {
        _ if !shown => None,
        _ if state.drag => Some(Cause::Drag),
        Some(Cause::Modifier) if state.modifier || state.pointer_over => Some(Cause::Modifier),
        None if state.modifier && state.pointer_over => Some(Cause::Modifier),
        _ => None,
    };
    let was = state.ghost.is_some();
    state.ghost = cause;
    if was == cause.is_some() {
        return;
    }
    effects.push(Effect::Ghost(cause.is_some()));
    if cause.is_some() {
        effects.push(Effect::CancelHoverTimer);
        effects.push(Effect::CancelCollapseTimer);
    } else if !state.pointer_over {
        match state.base {
            Base::Peek => state.base = Base::Compact,
            Base::Expanded => effects.push(Effect::StartCollapseTimer),
            Base::Compact => {}
        }
    }
}

fn wheel(state: &mut State, delta: i32, now_ms: u64, config: &Config, effects: &mut Vec<Effect>) {
    if state.ghost.is_some() || delta == 0 {
        return;
    }
    let direction = if (delta > 0) != config.behavior.scroll.invert {
        Direction::Next
    } else {
        Direction::Previous
    };
    if state.base == Base::Expanded {
        let throttle = tokens::get().motion.wheel_throttle_ms;
        let ready = state
            .last_page_ms
            .is_none_or(|last| now_ms.saturating_sub(last) >= throttle);
        if config.behavior.scroll.expanded == ExpandedScroll::Pages && state.views > 1 && ready {
            state.last_page_ms = Some(now_ms);
            turn(state, direction);
            effects.push(Effect::Page(direction));
        }
    } else if config.behavior.scroll.compact == CompactScroll::Workspaces {
        // The inverted wheel is applied before the travel is added up.
        let delta = match direction {
            Direction::Next => delta.abs(),
            Direction::Previous => -delta.abs(),
        };
        if let Some(direction) = gesture(state, delta, now_ms) {
            effects.push(Effect::Workspace(direction));
        }
    }
}

/// One step per gesture, however far it goes: a scroll or swipe counts once
/// its travel is worth a notch, and then nothing until it pauses or turns back.
fn gesture(state: &mut State, delta: i32, now_ms: u64) -> Option<Direction> {
    if now_ms.saturating_sub(state.swipe_ms) > SWIPE_GAP_MS
        || state.swipe.signum() == -delta.signum()
    {
        state.swipe = 0;
        state.swiped = false;
    }
    state.swipe_ms = now_ms;
    if state.swiped {
        return None;
    }
    state.swipe += delta;
    if state.swipe.abs() < WHEEL_DELTA {
        return None;
    }
    state.swiped = true;
    Some(if state.swipe > 0 {
        Direction::Next
    } else {
        Direction::Previous
    })
}

/// A sideways swipe: a view while expanded, a workspace while closed. The
/// direction is the touchpad's own, so `scroll.invert` does not apply.
fn swipe(state: &mut State, delta: i32, now_ms: u64, config: &Config, effects: &mut Vec<Effect>) {
    if state.ghost.is_some() || delta == 0 {
        return;
    }
    let expanded = state.base == Base::Expanded;
    let enabled = if expanded {
        state.views > 1 && config.behavior.scroll.expanded == ExpandedScroll::Pages
    } else {
        config.behavior.scroll.compact == CompactScroll::Workspaces
    };
    if !enabled {
        return;
    }
    let Some(direction) = gesture(state, delta, now_ms) else {
        return;
    };
    if expanded {
        turn(state, direction);
        effects.push(Effect::Page(direction));
    } else {
        effects.push(Effect::Workspace(direction));
    }
}

/// Moves to the neighboring view; the ends wrap around.
fn turn(state: &mut State, direction: Direction) {
    state.view = match direction {
        Direction::Next => (state.view + 1) % state.views,
        Direction::Previous => (state.view + state.views - 1) % state.views,
    };
}

/// The spring of a change of shape, from the motion map of `docs/DESIGN.md`.
pub fn spring_for(from: Visible, to: Visible) -> Spring {
    let springs = tokens::get().motion.spring.clone();
    use Visible::*;
    match (from, to) {
        (_, Peek) | (Peek, Compact) => springs.pop,
        (_, Expanded(_)) => springs.expand,
        (Expanded(_), _) => springs.collapse,
        (_, Activity(kind)) if is_hud(kind) => springs.pop,
        _ => springs.morph,
    }
}

/// The volume, microphone and brightness activities.
pub fn is_hud(kind: Kind) -> bool {
    matches!(kind, Kind::Volume | Kind::MicMute | Kind::Brightness)
}

#[cfg(test)]
mod tests;
