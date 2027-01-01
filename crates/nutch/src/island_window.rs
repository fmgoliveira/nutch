//! One monitor's island: its two windows, its state machine, its content and
//! the effects of its transitions.

use nutch_core::action::Action;
use nutch_core::activity::{Activity, DropTo, Kind, Payload};
use nutch_core::clock::Tick;
use nutch_core::config::{Config, Present, Profile, View, shown_views};
use nutch_core::geometry::{Rect, scale_for_dpi, window_rect};
use nutch_core::hit::{Button, HitShape, Morph, held_bottom, hit_shape};
use nutch_core::island::{Direction, Effect, Event, State, Visible, spring_for, step};
use nutch_core::privacy;
use nutch_core::shape::{Target, Variant};
use nutch_core::tokens::{self, Rgb, Spring};
use nutch_render::anim;
use nutch_render::glass;
use nutch_render::island::Island;
use nutch_render::layer::Layer;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{Compositor, ContainerVisual};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
use windows::core::{Interface, Result};
use windows_numerics::Vector2;

use crate::drop_target;
use crate::input::HitWindow;
use crate::monitors::Monitor;
use crate::ui::activity::ActivityView;
use crate::ui::compact::Compact;
use crate::ui::pager::Pager;
use crate::ui::strip::Strip;
use crate::ui::{Ctx, LayerKind, Shared, layer_for};
use crate::window::{self, Window};

/// Controller timer ids; the island's index is added.
pub const HOVER_TIMER: usize = 100;
pub const COLLAPSE_TIMER: usize = 200;
pub const REVEAL_TIMER: usize = 300;
pub const TIMER_SPAN: usize = 100;

/// What a press on the island would drag out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragSource {
    /// Every file, from the compact glyph.
    All,
    /// One file, from its tile.
    One(u64),
    /// The screenshot of the popup.
    Shot,
}

/// `docs/DESIGN.md#call-mode`: the red of the stroke while a call is muted.
const MUTED_STROKE: f32 = 0.6;

/// What every island is built with; applied again after a rebuild.
#[derive(Clone, Copy)]
pub struct Look {
    pub variant: Variant,
    pub acrylic: bool,
}

struct Content {
    compact_layer: Layer,
    activity_layer: Layer,
    expanded_layer: Layer,
    strip_layer: Layer,
    compact: Compact,
    strip: Strip,
    activity: ActivityView,
    pager: Pager,
}

impl Content {
    fn new(
        ctx: &Ctx,
        island: &Island,
        profile: &Profile,
        views: &[View],
        view: usize,
    ) -> Result<Self> {
        let body = island.body()?;
        let compact_layer = Layer::new(ctx.compositor, island.content())?;
        let activity_layer = Layer::new(ctx.compositor, island.content())?;
        let expanded_layer = Layer::new(ctx.compositor, island.content())?;
        let strip_layer = Layer::new(ctx.compositor, island.content())?;
        let strip = Strip::new(ctx, strip_layer.content(), &body)?;
        let compact = Compact::new(ctx, compact_layer.content(), &body, &profile.compact)?;
        let activity = ActivityView::new(ctx, activity_layer.content(), &body)?;
        let pager = Pager::new(ctx, expanded_layer.content(), &body, views, view)?;
        Ok(Self {
            compact_layer,
            activity_layer,
            expanded_layer,
            strip_layer,
            compact,
            strip,
            activity,
            pager,
        })
    }

    fn layers(&mut self) -> [(LayerKind, &mut Layer); 4] {
        [
            (LayerKind::Compact, &mut self.compact_layer),
            (LayerKind::Activity, &mut self.activity_layer),
            (LayerKind::Expanded, &mut self.expanded_layer),
            (LayerKind::Strip, &mut self.strip_layer),
        ]
    }
}

/// Field order is drop order: the composition target is released before its
/// window is destroyed.
pub struct IslandWindow {
    /// Dropping files; revoked before the window goes.
    _drops: Option<drop_target::Registration>,
    pub island: Island,
    /// Holds the island, so that all of it can cross-fade to another theme.
    frame: ContainerVisual,
    content: Option<Content>,
    _target: DesktopWindowTarget,
    // Owned by the hit window, so it is dropped first.
    _window: Window,
    pub hit: HitWindow,
    pub state: State,
    pub monitor: Rect,
    pub device: String,
    /// What this monitor's island is made of.
    profile: Profile,
    /// The views offered right now, which the music changes.
    views: Vec<View>,
    canvas: (f32, f32),
    pub scale: f32,
    pub dpi: u32,
    controller: HWND,
    index: usize,
    /// The shape at rest, which decides whether a window in front may keep
    /// the island under it.
    resting: HitShape,
    /// The album color washed over the glass.
    tint: Option<Rgb>,
    /// The stroke shows a muted call.
    muted: bool,
    /// Whether the island is open or shows a popup.
    busy: bool,
    /// While something is dragged, the hit region reaches this many pixels
    /// around the island.
    zone: Option<i32>,
    /// After the open island shrank under the pointer, the bottom edge its
    /// hit region keeps, in window pixels, so that the pointer is not left
    /// outside and the island does not close. It lets go once the pointer
    /// leaves that region, or the island grows or closes.
    held_bottom: Option<i32>,
    /// Where the pointer was, in window pixels, when the edge was first held.
    held_at: (i32, i32),
    /// The height of the current view, in device-independent pixels.
    expanded_height: f32,
    /// The height the current activity needs.
    activity_height: f32,
    /// The height that what the privacy dots mean needs.
    explain_height: f32,
    /// From where to where the dots are, in window pixels, while the pointer is
    /// on them.
    dots: Option<(f32, f32)>,
    /// Watches the top edge while the island is hidden or stashed.
    edge: Option<Window>,
    /// The top edge brought the island back; the gap above it counts as it.
    from_edge: bool,
    /// The window that hides the island on this monitor.
    pub fullscreen: Option<isize>,
}

impl IslandWindow {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        compositor: &Compositor,
        monitor: &Monitor,
        index: usize,
        controller: &Window,
        look: Look,
        config: &Config,
        shared: Option<&Shared>,
        view: usize,
    ) -> Result<Self> {
        let scale = scale_for_dpi(monitor.dpi);
        let rect = window_rect(monitor.rect, scale);
        let hit = HitWindow::new(Window::hit(rect, controller)?)?;
        let window = Window::island(rect, controller, hit.window())?;

        let interop: ICompositorDesktopInterop = compositor.cast()?;
        // SAFETY: the window is alive for as long as the target is (see the
        // field order above).
        let target = unsafe { interop.CreateDesktopWindowTarget(window.hwnd(), true)? };

        let acrylic = shared.and_then(|shared| {
            window
                .enable_host_backdrop()
                .and_then(|()| glass::acrylic(compositor, &shared.paint.noise, scale))
                .inspect_err(|err| log::warn!("acrylic unavailable, using solid: {err}"))
                .ok()
        });

        let island = Island::new(
            compositor,
            rect.width as f32,
            scale,
            compact_target(config),
            look.variant,
            acrylic.as_ref(),
        )?;
        island.set_acrylic(look.acrylic, false)?;
        let frame = compositor.CreateContainerVisual()?;
        frame.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        frame.Children()?.InsertAtTop(island.visual())?;
        target.SetRoot(&frame)?;

        let profile = config.profile_for(&monitor.device, monitor.primary);
        let present = shared.map(|shared| present(shared)).unwrap_or_default();
        let views = shown_views(&profile.views, &profile.hidden_views, present);
        let content = shared.and_then(|shared| {
            let ctx = Ctx::new(shared, scale, monitor.dpi, &monitor.device);
            Content::new(&ctx, &island, &profile, &views, view)
                .inspect_err(|err| log::error!("no content: {err}"))
                .ok()
        });

        let drops = drop_target::register(hit.window().hwnd(), index)
            .inspect_err(|err| log::warn!("files cannot be dropped: {err}"))
            .ok();
        let mut created = Self {
            _drops: drops,
            // Set below, once the compact shape is known.
            resting: hit_shape(island.target_layout().0, island.target_layout().1, 0.0),
            zone: None,
            held_bottom: None,
            held_at: (0, 0),
            island,
            frame,
            content,
            _target: target,
            _window: window,
            hit,
            state: State::new(views.len()),
            monitor: monitor.rect,
            device: monitor.device.clone(),
            profile,
            views,
            canvas: (rect.width as f32, rect.height as f32),
            scale,
            dpi: monitor.dpi,
            controller: controller.hwnd(),
            index,
            tint: None,
            muted: false,
            busy: false,
            expanded_height: tokens::get().size.expanded.min_height,
            activity_height: tokens::get().size.activity.height_single,
            explain_height: tokens::get().size.activity.height_single,
            dots: None,
            edge: None,
            from_edge: false,
            fullscreen: None,
        };
        if let Some(shared) = shared {
            created.refresh(shared, None);
        }
        created.state.set_view(view);
        if let Some(content) = &mut created.content {
            content.compact_layer.show_now()?;
        }
        created.island.set_target(
            created.target_for(Visible::Compact, config),
            tokens::get().motion.spring.morph,
        )?;
        created.resting = created.hit_shape();
        created.update_hit_shape()?;
        created.hit.window().show();
        created._window.show();
        Ok(created)
    }

    /// Fades everything this window shows from one opacity to another.
    pub fn cross_fade(&self, from: f32, to: f32) -> Result<()> {
        let duration = tokens::get().motion.duration.base;
        anim::ease(&self.frame, "Opacity", Some(from), to, 0, duration)
    }

    fn hit_shape(&self) -> HitShape {
        let (layout, variant) = self.island.target_layout();
        hit_shape(layout, variant, self.canvas.0)
    }

    /// The island's shape with the bottom edge it may be holding after a
    /// shrink (see `held_bottom`).
    fn region(&self) -> HitShape {
        let mut shape = self.hit_shape();
        if let Some(bottom) = self.held_bottom
            && matches!(self.state.visible(), Visible::Expanded(_))
        {
            shape.bottom = shape.bottom.max(bottom);
        }
        shape
    }

    /// Moves the hit region to the island's target shape. Called when a morph
    /// starts, so the region leads the animation.
    pub fn update_hit_shape(&self) -> Result<()> {
        // The strip lets the mouse through; the top edge is watched instead.
        if self.state.visible() == Visible::Strip {
            self.hit.clear_shape();
            return Ok(());
        }
        let mut shape = self.region();
        if let Some(reach) = self.zone
            && self.state.visible() != Visible::Hidden
        {
            shape.left -= reach;
            shape.right += reach;
            shape.bottom += reach;
            shape.top = (shape.top - reach).max(0);
            shape.radius += reach;
        }
        if self.from_edge {
            // The pointer is at the screen edge, above a floating island.
            shape.top = 0;
            shape.round_top = false;
        }
        self.hit.set_shape(shape)
    }

    /// Grows the hit region into the catch zone of `radius`, or takes it
    /// back to the island.
    pub fn set_zone(&mut self, radius: Option<f32>) {
        let reach = radius.map(|radius| (radius * self.scale).round() as i32);
        if reach == self.zone {
            return;
        }
        self.zone = reach;
        let away = matches!(self.state.visible(), Visible::Hidden | Visible::Stashed);
        if reach.is_none() && away {
            self.hit.clear_shape();
        } else if let Err(err) = self.update_hit_shape() {
            log::warn!("catch zone: {err}");
        }
    }

    /// Draws the drop prompt.
    pub fn prompt(&mut self, shared: &Shared, files: usize, over: bool, to: DropTo) {
        let ctx = Ctx::new(shared, self.scale, self.dpi, &self.device);
        let activity = Activity {
            kind: Kind::ShelfAdded,
            priority: 0,
            duration_ms: 0,
            payload: Payload::Drop { files, over, to },
        };
        if let Some(content) = &mut self.content
            && let Err(err) = content.activity.update(&ctx, &activity)
        {
            log::warn!("drop prompt: {err}");
        }
    }

    /// What pressing where the pointer is, and moving, would drag out.
    pub fn drag_source(&mut self) -> Option<DragSource> {
        let (x, y) = self.hit.pointer();
        let shape = self.hit_shape();
        let (x, y) = self.local(x, y);
        let content = self.content.as_mut()?;
        match self.state.visible() {
            Visible::Compact | Visible::Peek => content
                .compact
                .drags(x, (shape.right - shape.left) as f32)
                .then_some(DragSource::All),
            Visible::Expanded(_) => content.pager.drags(x, y).map(DragSource::One),
            Visible::Activity(Kind::Screenshot) => Some(DragSource::Shot),
            _ => None,
        }
    }

    /// Brings the island and its edge watcher back in front; see
    /// [`Window::raise`]. An island that shows nothing is left until it comes
    /// back, so it never sits over a fullscreen app for no reason.
    pub fn raise(&self) {
        let front = window::topmost_foreground();
        // Gives way only where the window in front would be covered.
        let lift = |window: &Window, area: Option<Rect>| {
            let covers = front.zip(area).is_some_and(|(f, a)| f.intersects(&a));
            if !covers || !window.is_topmost() {
                window.raise();
            }
        };
        if !matches!(self.state.visible(), Visible::Hidden | Visible::Stashed) {
            // Judged by the shape at rest, so that what opens over a window
            // that leaves the top free, such as a scratchpad, comes to the
            // front of it. The hit window is larger than what shows.
            let shape = if self.state.visible() == Visible::Compact {
                self.hit_shape()
            } else {
                self.resting
            };
            let area = self.hit.window().rect().map(|at| Rect {
                x: at.x + shape.left,
                y: at.y + shape.top,
                width: shape.right - shape.left,
                height: shape.bottom - shape.top,
            });
            // The hit window owns the island window, which comes along.
            lift(self.hit.window(), area);
        }
        if let Some(edge) = &self.edge {
            lift(edge, edge.rect());
        }
    }

    /// The window handle of the top edge watcher, if it is up.
    pub fn edge_window(&self) -> Option<HWND> {
        self.edge.as_ref().map(Window::hwnd)
    }

    /// The pointer moved on the edge watcher.
    pub fn reveal(&mut self, config: &Config) -> Vec<Effect> {
        // A stashed island or a strip waits for the push to last, and for the
        // leave that ends it.
        if self.state.stashed() || self.state.visible() == Visible::Strip {
            if let Some(edge) = &self.edge {
                edge.track_leave();
            }
            return self.handle(Event::EdgeReveal, config);
        }
        self.from_edge = true;
        let mut effects = self.handle(Event::EdgeReveal, config);
        self.hit.assume_inside();
        effects.extend(self.handle(Event::PointerEnter, config));
        effects
    }

    /// Puts the edge watcher up or takes it down. It is as wide as the island
    /// that would come back.
    fn watch_edge(&mut self, config: &Config) -> Result<()> {
        let wanted = config.behavior.edge_reveal
            && matches!(
                self.state.visible(),
                Visible::Hidden | Visible::Stashed | Visible::Strip
            );
        if !wanted {
            self.edge = None;
            return Ok(());
        }
        if self.edge.is_some() {
            return Ok(());
        }
        let target = self.target_for(Visible::Peek, config);
        let width = (target.width * self.scale).round() as i32;
        let rect = Rect {
            x: self.monitor.x + (self.monitor.width - width) / 2,
            y: self.monitor.y,
            width,
            height: 1,
        };
        let edge = Window::edge(rect)?;
        edge.show();
        self.edge = Some(edge);
        Ok(())
    }

    /// Runs the state machine and returns what is left for the application.
    pub fn handle(&mut self, event: Event, config: &Config) -> Vec<Effect> {
        // Out of the region it held after shrinking: the island is its own
        // size again, and closes as usual.
        if event == Event::PointerLeave
            && self.held_bottom.take().is_some()
            && let Err(err) = self.update_hit_shape()
        {
            log::warn!("hit region: {err}");
        }
        let (state, effects) = step(self.state, event, config);
        self.state = state;
        let mut rest = Vec::new();
        for effect in effects {
            match effect {
                Effect::StartHoverTimer => {
                    self.timer(HOVER_TIMER, Some(config.behavior.hover_delay.as_millis()));
                }
                Effect::CancelHoverTimer => self.timer(HOVER_TIMER, None),
                Effect::StartCollapseTimer => {
                    self.timer(
                        COLLAPSE_TIMER,
                        Some(config.behavior.collapse_delay.as_millis()),
                    );
                }
                Effect::CancelCollapseTimer => self.timer(COLLAPSE_TIMER, None),
                Effect::Page(_) => rest.push(effect),
                Effect::StartRevealTimer => {
                    self.timer(REVEAL_TIMER, Some(config.behavior.reveal_delay.as_millis()));
                }
                Effect::CancelRevealTimer => self.timer(REVEAL_TIMER, None),
                Effect::Press(on) => {
                    let duration = config.behavior.reveal_delay.as_millis();
                    let stashed = self.state.stashed();
                    if let Err(err) = self.island.press(on, duration.max(1), stashed) {
                        log::error!("press failed: {err}");
                    }
                }
                Effect::Ghost(on) => {
                    if let Err(err) = self.set_ghost(on) {
                        log::error!("ghost failed: {err}");
                    }
                }
                Effect::Show { from, to } => {
                    log::debug!("island {}: {from:?} -> {to:?}", self.index);
                    // Pulled out of the stash by the top edge: the pointer is
                    // taken to be on it, up to the screen edge.
                    // The same goes for a strip pushed open.
                    let pushed = event == Event::RevealElapsed;
                    let from_strip = pushed && from == Visible::Strip;
                    let pulled =
                        pushed && from == Visible::Stashed && to == Visible::Peek || from_strip;
                    self.from_edge |= pulled;
                    if from_strip && let Err(err) = self.island.end_push() {
                        log::error!("push failed: {err}");
                    }
                    if let Err(err) = self.show(from, to, config) {
                        log::error!("transition failed: {err}");
                    }
                    if pulled {
                        self.hit.assume_inside();
                    }
                    rest.push(effect);
                }
                other => rest.push(other),
            }
        }
        rest
    }

    /// Fades out and lets the mouse through, or comes back.
    fn set_ghost(&mut self, on: bool) -> Result<()> {
        log::debug!("island {}: ghost {on}", self.index);
        let opacity = if on {
            tokens::get().color.ghost_opacity
        } else {
            1.0
        };
        self.island.fade(opacity)?;
        self.hit.set_click_through(on);
        if !on {
            self.hit.forget_hover();
            if self.state.pointer_over() {
                self.hit.assume_inside();
            }
        }
        Ok(())
    }

    fn timer(&self, base: usize, delay_ms: Option<u64>) {
        let id = base + self.index;
        // SAFETY: timers on our own window.
        unsafe {
            match delay_ms {
                Some(delay) => {
                    let delay = delay.clamp(1, u32::MAX.into()) as u32;
                    if SetTimer(Some(self.controller), id, delay, None) == 0 {
                        log::warn!("SetTimer failed");
                    }
                }
                // Fails when the timer is not set, which is fine.
                None => {
                    let _ = KillTimer(Some(self.controller), id);
                }
            }
        }
    }

    /// Morphs to the shape of `to` and cross-fades to its layer.
    fn show(&mut self, from: Visible, to: Visible, config: &Config) -> Result<()> {
        let shown = !matches!(to, Visible::Hidden | Visible::Stashed);
        if !matches!(to, Visible::Peek | Visible::Expanded(_)) {
            self.from_edge = false;
        }
        self.watch_edge(config)?;
        if to == Visible::Strip {
            self.hit.forget_hover();
        }
        // A stashed island slides away; one hidden by a fullscreen app is gone
        // at once.
        if to != Visible::Stashed {
            self.island.set_shown(shown)?;
        }
        if to == Visible::Stashed || from == Visible::Stashed {
            self.island.set_stashed(to == Visible::Stashed)?;
        }
        if shown && matches!(from, Visible::Hidden | Visible::Stashed) {
            // Something may have covered it while it was away.
            self.raise();
        }
        if shown {
            let keep = config.behavior.keep_open_on_shrink;
            self.morph(self.target_for(to, config), spring_for(from, to), keep)?;
            if to == Visible::Compact {
                self.resting = self.hit_shape();
            } else if to != Visible::Strip {
                // A window raised since the last change of the one in front
                // would cover what now opens.
                self.raise();
            }
        } else if self.zone.is_some() {
            self.update_hit_shape()?;
        } else {
            self.hit.clear_shape();
        }
        let wanted = layer_for(to);
        let canvas = self.canvas;
        let scale = self.scale;
        let (layout, _) = self.island.target_layout();
        let center = (
            layout.width / 2.0,
            (layout.top.max(0.0) + layout.height) / 2.0,
        );
        // The layer cross-fades as a whole; the tiles stagger inside it.
        if let (Some(content), Visible::Expanded(_)) = (&mut self.content, to) {
            content.pager.enter()?;
        }
        if let Some(content) = &mut self.content {
            if wanted != LayerKind::Activity {
                content.activity.light.leave();
            }
            if wanted != LayerKind::Compact {
                content.compact.unlight();
            }
            for (kind, layer) in content.layers() {
                if kind != wanted {
                    layer.hide()?;
                } else if matches!(from, Visible::Hidden | Visible::Stashed) {
                    layer.show_now()?;
                } else {
                    layer.show(canvas, center, scale)?;
                }
            }
        }
        Ok(())
    }

    /// `keep` is `behavior.keep_open_on_shrink`.
    fn morph(&mut self, target: Target, spring: Spring, keep: bool) -> Result<()> {
        // The island's own shape, not the edge it may be holding.
        let previous = self.hit_shape();
        self.island.set_target(target, spring)?;
        // An open island that gets shorter under the pointer, as when the
        // wheel moves to a smaller view or a notification goes, keeps its old
        // bottom edge for the pointer, which would otherwise be outside it
        // and close it (see `held_bottom`).
        let held = held_bottom(Morph {
            previous: previous.bottom,
            new: self.hit_shape().bottom,
            held: self.held_bottom,
            pointer_over: self.state.pointer_over(),
            open: matches!(self.state.visible(), Visible::Expanded(_)),
            enabled: keep,
        });
        if held.is_some() && self.held_bottom.is_none() {
            self.held_at = self.hit.pointer();
        }
        self.held_bottom = held;
        self.update_hit_shape()
    }

    /// The pointer moved or a button went down. In the empty strip below an
    /// island holding its old bottom edge, that lets the edge go, so later
    /// clicks and scrolls there reach the window underneath; the island then
    /// closes as usual unless the pointer comes back to it. The edge is only
    /// meant for a pointer that is still (or scrolling). True when a button
    /// press was spent this way and should go no further. A move where the
    /// pointer already was doesn't count: Windows sends one when a window
    /// changes under a still pointer.
    pub fn touch_held_strip(&mut self, press: bool) -> bool {
        if self.held_bottom.is_none() {
            return false;
        }
        let (x, y) = self.hit.pointer();
        let in_strip = y >= self.hit_shape().bottom;
        if !in_strip || (!press && (x, y) == self.held_at) {
            return false;
        }
        self.held_bottom = None;
        if let Err(err) = self.update_hit_shape() {
            log::warn!("hit region: {err}");
        }
        press
    }

    fn target_for(&self, visible: Visible, config: &Config) -> Target {
        let t = tokens::get();
        let width = self
            .content
            .as_ref()
            .map_or(t.size.compact.min_width, |c| c.compact.island_width());
        let compact = Target::new(width, compact_target(config).height);
        match visible {
            Visible::Hidden | Visible::Stashed | Visible::Compact => compact,
            Visible::Strip => Target::new(t.size.strip.width, t.size.strip.height),
            Visible::Peek => Target::new(
                compact.width + 2.0 * t.size.peek_grow,
                compact.height + t.size.peek_grow,
            ),
            Visible::Activity(_) => Target::new(t.size.activity.width, self.activity_height),
            // Never narrower than what the pointer was on, or it would be off
            // the island at once.
            Visible::Explain => Target::new(
                t.size
                    .activity
                    .width
                    .max(compact.width + 2.0 * t.size.peek_grow),
                self.explain_height,
            ),
            Visible::DropTarget => {
                Target::new(t.size.activity.max_width, t.size.activity.height_double)
            }
            Visible::Expanded(_) => Target::new(t.size.expanded.width, self.expanded_height),
        }
    }

    /// Redraws widgets whose data changed, and resizes the island if they need
    /// a different width.
    pub fn refresh(&mut self, shared: &Shared, activity: Option<&Activity>) {
        // Pages never come or go under an open island.
        if !self.expanded()
            && let Err(err) = self.offer_views(shared)
        {
            log::warn!("views: {err}");
        }
        let ctx = Ctx::new(shared, self.scale, self.dpi, &self.device);
        // While something plays, the glass takes the album's color.
        let tint = ctx
            .store
            .media
            .as_ref()
            .filter(|media| media.playing && ctx.config.appearance.media_tint)
            .and_then(|media| media.tint);
        if tint != self.tint {
            self.tint = tint;
            let wash = tint.map(|color| (color, ctx.tokens.color.media_tint_opacity));
            if let Err(err) = self.island.set_tint(wash) {
                log::warn!("album tint: {err}");
            }
        }
        // A muted call turns the stroke red.
        let muted = ctx.store.call.as_ref().is_some_and(|call| call.muted);
        if muted != self.muted {
            self.muted = muted;
            let red = muted.then_some((ctx.tokens.color.state.crit, MUTED_STROKE));
            if let Err(err) = self.island.set_stroke(red) {
                log::warn!("muted stroke: {err}");
            }
        }
        let Some(content) = &mut self.content else {
            return;
        };
        let mut grown = false;
        // The drop prompt has the popup layer while it shows.
        let prompting = self.state.visible() == Visible::DropTarget;
        let explaining = self.state.over_dots();
        if explaining {
            let rows = privacy::dots(&ctx.store.privacy, ctx.store.call.as_ref());
            let meaning = Activity {
                kind: Kind::PrivacyStarted,
                priority: 0,
                duration_ms: 0,
                payload: Payload::Uses(rows),
            };
            if let Err(err) = content.activity.update(&ctx, &meaning) {
                log::warn!("privacy dots: {err}");
            }
            let height = ActivityView::height(&ctx, &meaning);
            grown = height != self.explain_height;
            self.explain_height = height;
        } else if let Some(activity) = activity.filter(|_| !prompting) {
            if let Err(err) = content.activity.update(&ctx, activity) {
                log::warn!("activity: {err}");
            }
            let height = ActivityView::height(&ctx, activity);
            grown = height != self.activity_height;
            self.activity_height = height;
        }
        if let Err(err) = content.strip.update(&ctx) {
            log::warn!("strip: {err}");
        }
        let mut resize = content
            .compact
            .update(&ctx)
            .inspect_err(|err| log::warn!("compact: {err}"))
            .unwrap_or(false);
        let open = matches!(self.state.visible(), Visible::Expanded(_));
        if !open {
            content.pager.rest();
        }
        content.pager.set_open(open);
        // Back to compact: what the drawing of the larger view kept can go.
        let busy = matches!(
            self.state.visible(),
            Visible::Expanded(_) | Visible::Activity(_)
        );
        if std::mem::replace(&mut self.busy, busy) && !busy {
            ctx.graphics.release_caches();
        }
        if let Err(err) = content.pager.update(&ctx) {
            log::warn!("pages: {err}");
        }
        let height = content.pager.height(&ctx);
        let taller = height != self.expanded_height;
        self.expanded_height = height;
        let visible = self.state.visible();
        resize &= matches!(visible, Visible::Compact | Visible::Peek);
        if resize
            || taller && matches!(visible, Visible::Expanded(_))
            || grown && matches!(visible, Visible::Activity(_) | Visible::Explain)
        {
            let target = self.target_for(visible, shared.config);
            let keep = shared.config.behavior.keep_open_on_shrink;
            if let Err(err) = self.morph(target, ctx.tokens.motion.spring.morph, keep) {
                log::error!("resize failed: {err}");
            }
        }
    }

    /// The accent changed: pages draw their accent text again.
    pub fn restyle(&mut self) {
        if let Some(content) = &mut self.content {
            content.pager.restyle();
        }
    }

    /// Rebuilds the pages if the music changed which views there are, keeping
    /// the view that was open last.
    fn offer_views(&mut self, shared: &Shared) -> Result<()> {
        let wanted = shown_views(
            &self.profile.views,
            &self.profile.hidden_views,
            present(shared),
        );
        if wanted == self.views {
            return Ok(());
        }
        let current = self.views.get(self.state.view()).copied();
        // A call that began is what the island opens on next.
        let began = |views: &[View]| views.contains(&View::Call);
        let current = if began(&wanted) && !began(&self.views) {
            Some(View::Call)
        } else {
            current
        };
        let index = wanted
            .iter()
            .position(|&view| Some(view) == current)
            .unwrap_or(0);
        self.state.set_views(wanted.len());
        self.state.set_view(index);
        self.views = wanted;
        let ctx = Ctx::new(shared, self.scale, self.dpi, &self.device);
        let body = self.island.body()?;
        if let Some(content) = &mut self.content {
            content.pager.remove()?;
            let layer = content.expanded_layer.content();
            content.pager = Pager::new(&ctx, layer, &body, &self.views, index)?;
        }
        Ok(())
    }

    /// How often this island's content changes with the time alone.
    pub fn tick(&self, shared: &Shared) -> Option<Tick> {
        let ctx = Ctx::new(shared, self.scale, self.dpi, &self.device);
        let compact = self.content.as_ref()?.compact.tick(&ctx);
        // The open Claude view counts minutes, the Call view seconds.
        let timer = self
            .shows_timer(ctx.config)
            .then(|| ctx.store.timer.tick(crate::app::timer_now()))
            .flatten();
        compact
            .max(timer)
            .max(self.showing(View::Claude).then_some(Tick::Minute))
            .max(self.showing(View::Call).then_some(Tick::Second))
    }

    /// Slides the pager to the view the state machine moved to.
    pub fn page(&mut self, shared: &Shared, direction: Direction) {
        let ctx = Ctx::new(shared, self.scale, self.dpi, &self.device);
        let Some(content) = &mut self.content else {
            return;
        };
        if let Err(err) = content.pager.go(&ctx, direction, self.state.view()) {
            log::warn!("page change: {err}");
        }
        self.expanded_height = content.pager.height(&ctx);
        let target = self.target_for(self.state.visible(), shared.config);
        let keep = shared.config.behavior.keep_open_on_shrink;
        if let Err(err) = self.morph(target, ctx.tokens.motion.spring.morph, keep) {
            log::error!("resize failed: {err}");
        }
    }

    /// Whether the open view is taking typed text.
    pub fn typing(&self) -> bool {
        self.expanded() && self.content.as_ref().is_some_and(|c| c.pager.typing())
    }

    pub fn key(&mut self, shared: &Shared, key: char) -> Option<Action> {
        let ctx = Ctx::new(shared, self.scale, self.dpi, &self.device);
        self.content.as_mut()?.pager.key(&ctx, key)
    }

    /// Makes `view` the one the island opens on. False if this monitor's
    /// profile does not have it.
    pub fn select(&mut self, shared: &Shared, view: View) -> bool {
        let Some(index) = self.views.iter().position(|&v| v == view) else {
            return false;
        };
        self.state.set_view(index);
        let ctx = Ctx::new(shared, self.scale, self.dpi, &self.device);
        if let Some(content) = &mut self.content {
            if let Err(err) = content.pager.jump(&ctx, index) {
                log::warn!("view: {err}");
            }
            self.expanded_height = content.pager.height(&ctx);
        }
        true
    }

    /// Whether the pointer rests on the privacy dots, or, once they are
    /// explained, where they were.
    pub fn over_dots(&mut self) -> bool {
        let (x, _) = self.hit.pointer();
        match self.state.visible() {
            Visible::Explain => {}
            Visible::Compact | Visible::Peek => {
                let shape = self.hit_shape();
                let width = (shape.right - shape.left) as f32;
                self.dots = self.content.as_mut().and_then(|content| {
                    let (left, right) =
                        content.compact.explained((x - shape.left) as f32, width)?;
                    let edge = shape.left as f32;
                    Some((edge + left, edge + right))
                });
            }
            _ => self.dots = None,
        }
        self.dots
            .is_some_and(|(left, right)| (left..=right).contains(&(x as f32)))
    }

    /// Whether the pointer rests on a compact control.
    /// Whether a popup that takes clicks shows.
    pub fn interactive_popup(&self) -> bool {
        matches!(self.state.visible(), Visible::Activity(kind) if kind.is_interactive())
    }

    pub fn over_control(&mut self) -> bool {
        if self.state.visible() == Visible::Explain {
            return true;
        }
        if !matches!(self.state.visible(), Visible::Compact | Visible::Peek) {
            return false;
        }
        let shape = self.hit_shape();
        let (x, _) = self.hit.pointer();
        self.content.as_mut().is_some_and(|content| {
            content
                .compact
                .holds_open((x - shape.left) as f32, (shape.right - shape.left) as f32)
        })
    }

    /// A point of the window as the pages count it: from the island's corner.
    fn local(&self, x: i32, y: i32) -> (f32, f32) {
        let shape = self.hit_shape();
        ((x - shape.left) as f32, (y - shape.top) as f32)
    }

    /// The left button went down. Returns what a view wants done if it takes
    /// the press to drag with.
    pub fn press(&mut self, shared: &Shared) -> Option<Action> {
        self.glide(shared);
        if !self.expanded() {
            // Only light: what is not a view acts on the button's release.
            let layer = layer_for(self.state.visible());
            let content = self.content.as_mut()?;
            match layer {
                LayerKind::Activity => content.activity.light.press(),
                LayerKind::Compact => content.compact.light.press(),
                _ => {}
            }
            return None;
        }
        let (x, y) = self.hit.pointer();
        let (x, y) = self.local(x, y);
        let ctx = Ctx::new(shared, self.scale, self.dpi, &self.device);
        let content = self.content.as_mut()?;
        content.pager.press(&ctx, x, y)
    }

    pub fn drag(&mut self, shared: &Shared) -> Option<Action> {
        let (x, y) = self.hit.pointer();
        let (x, _) = self.local(x, y);
        let ctx = Ctx::new(shared, self.scale, self.dpi, &self.device);
        self.content.as_mut()?.pager.drag(&ctx, x)
    }

    pub fn release(&mut self) {
        if let Some(content) = &mut self.content {
            content.pager.release();
            content.activity.release();
            content.compact.light.release();
        }
    }

    /// Tells the view where the pointer is, or that it left.
    pub fn hover(&mut self, over: bool) {
        let (x, y) = self.hit.pointer();
        let at = (over && self.expanded()).then(|| self.local(x, y));
        if let Some(content) = &mut self.content {
            content.pager.hover(at);
            if !over {
                content.activity.light.leave();
                content.compact.unlight();
            }
        }
    }

    /// The pointer moved over the island, whose controls may answer it.
    pub fn glide(&mut self, shared: &Shared) {
        let layer = layer_for(self.state.visible());
        // The strip's popups take no click.
        if layer == LayerKind::Activity && self.state.strip_rests() {
            return;
        }
        let (x, y) = self.hit.pointer();
        let (x, y) = self.local(x, y);
        let shape = self.hit_shape();
        let ctx = Ctx::new(shared, self.scale, self.dpi, &self.device);
        let Some(content) = &mut self.content else {
            return;
        };
        match layer {
            LayerKind::Expanded => content.pager.glide(&ctx, x, y),
            LayerKind::Activity => content.activity.glide(&ctx, x, y),
            LayerKind::Compact => {
                let size = (shape.right - shape.left, shape.bottom - shape.top);
                let size = (size.0 as f32, size.1 as f32);
                content.compact.glide(&ctx, (x, y), size);
            }
            _ => {}
        }
    }

    /// The wheel over content that takes it for itself.
    pub fn wheel(&mut self, shared: &Shared, delta: i32) -> Option<Action> {
        if !self.expanded() {
            return None;
        }
        let shape = self.hit_shape();
        let (x, y) = self.hit.pointer();
        let ctx = Ctx::new(shared, self.scale, self.dpi, &self.device);
        self.content.as_mut()?.pager.wheel(
            &ctx,
            (x - shape.left) as f32,
            (y - shape.top) as f32,
            delta,
        )
    }

    /// A button released at window position `(x, y)`. Returns what content
    /// wants done, or `None` when no content took it.
    pub fn click(&mut self, shared: &Shared, button: Button, x: i32, y: i32) -> Option<Action> {
        let visible = self.state.visible();
        let shape = self.hit_shape();
        let ctx = Ctx::new(shared, self.scale, self.dpi, &self.device);
        let popup = self.interactive_popup();
        let content = self.content.as_mut()?;
        if button == Button::Left {
            content.activity.release();
            content.compact.light.release();
        }
        if visible == Visible::Explain {
            return content.compact.click_explained(&ctx, button);
        }
        if popup {
            return Some(match button {
                Button::Left => Action::UsePopup,
                Button::Right | Button::Middle => Action::ClosePopup,
            });
        }
        match layer_for(visible) {
            LayerKind::Compact => content.compact.click(
                &ctx,
                button,
                (x - shape.left) as f32,
                (shape.right - shape.left) as f32,
            ),
            LayerKind::Expanded => content.pager.click(
                &ctx,
                button,
                (x - shape.left) as f32,
                (y - shape.top) as f32,
            ),
            _ => None,
        }
    }

    /// Whether `(x, y)`, in screen pixels, is on the island as it is now.
    pub fn contains(&self, x: i32, y: i32) -> bool {
        let shape = self.region();
        let window = window_rect(self.monitor, self.scale);
        let (x, y) = (x - window.x, y - window.y);
        x >= shape.left && x < shape.right && y >= shape.top && y < shape.bottom
    }

    /// Whether `view` is the one on screen.
    pub fn showing(&self, view: View) -> bool {
        match self.state.visible() {
            Visible::Expanded(index) => self.views.get(index) == Some(&view),
            _ => false,
        }
    }

    /// Whether the island is on screen with this widget in a compact slot.
    pub fn shows_widget(&self, config: &Config, name: &str) -> bool {
        let slots = &self.profile.compact;
        !matches!(
            self.state.visible(),
            Visible::Hidden | Visible::Stashed | Visible::Strip
        ) && !config.widgets.hidden.iter().any(|hidden| hidden == name)
            && [&slots.left, &slots.center, &slots.right]
                .into_iter()
                .any(|slot| slot.iter().any(|widget| widget == name))
    }

    /// Whether the time left of a timer is on screen: in the chip or in its
    /// view.
    pub fn shows_timer(&self, config: &Config) -> bool {
        let chip = matches!(self.state.visible(), Visible::Compact | Visible::Peek)
            && !config.widgets.hidden.iter().any(|hidden| hidden == "timer");
        config.widgets.timer.enabled && (chip || self.showing(View::Timer))
    }

    pub fn expanded(&self) -> bool {
        matches!(self.state.visible(), Visible::Expanded(_))
    }
}

/// What there is to show, which decides the views offered.
fn present(shared: &Shared) -> Present {
    Present {
        media: shared.store.media.is_some(),
        claude: !shared.store.sessions.is_empty(),
        call: shared.store.call.is_some(),
        shelf: !shared.store.shelf.is_empty(),
        phone: shared.store.phone.is_present(),
        timer: shared.config.widgets.timer.enabled,
    }
}

pub fn compact_target(_config: &Config) -> Target {
    let size = &tokens::get().size.compact;
    Target::new(size.min_width, size.height)
}
