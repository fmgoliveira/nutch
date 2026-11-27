//! The Call view (`docs/DESIGN.md#call-mode`): the timer over a round mute
//! tile on the left; on the right the output and the input device with their
//! volume sliders, each opening the devices to choose from in place.

use std::time::Instant;

use nutch_core::action::Action;
use nutch_core::call::timer;
use nutch_core::controls::{value_at, wheeled};
use nutch_core::hit::Button;
use nutch_core::store::{Device, Level};
use nutch_core::text::TypeToken;
use nutch_render::draw::{Panel, v2};
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::Page;
use crate::hud;
use crate::ui::parts::{Bar, art, glyph};
use crate::ui::{Ctx, container, place};

/// The width of the left column and the diameter of the mute tile.
const LEFT: f32 = 180.0;
const MUTE: f32 = 96.0;
/// A device's line, its slider under it, and a line of the open list.
const DEVICE: f32 = 36.0;
const SLIDER: f32 = 28.0;
const CHOICE: f32 = 32.0;
const TRACK: f32 = 6.0;
const APP_ICON: f32 = 16.0;
const CHEVRON: char = '\u{E76C}';
const BACK: char = '\u{E76B}';
const SPEAKER: char = '\u{E995}';
const SOUND_SETTINGS: &str = "ms-settings:sound";
/// Devices past these do not fit the view.
const MOST: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    Output,
    Input,
}

#[derive(Clone, PartialEq)]
struct Shown {
    app: String,
    muted: bool,
    time: String,
    output: String,
    input: String,
    volume: Option<u8>,
    mic: Option<u8>,
    /// The open list: its flow, devices and the one in use.
    list: Option<(Flow, Vec<Device>, Option<String>)>,
}

/// A rectangle of the page.
#[derive(Clone, Copy)]
struct Area {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

impl Area {
    fn holds(&self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.left + self.width && y >= self.top && y < self.top + self.height
    }
}

pub struct Call {
    root: ContainerVisual,
    shown: Option<Shown>,
    mute: Option<Area>,
    /// The device lines, which open the lists.
    devices: Vec<(Flow, Area)>,
    /// Each slider's flow, the area that takes the pointer, and its track.
    sliders: Vec<(Flow, Area, Bar, f32, u8)>,
    /// The open list's devices by id; `None` is the line that goes back.
    choices: Vec<(Option<String>, Area, Panel)>,
    list: Option<Flow>,
    held: Option<(Flow, u8)>,
    open: bool,
}

fn name_of(list: &[Device], id: Option<&String>) -> String {
    id.and_then(|id| list.iter().find(|device| device.id == *id))
        .map_or_else(|| "None".to_owned(), |device| device.name.clone())
}

fn action(flow: Flow, value: u8) -> Action {
    match flow {
        Flow::Output => Action::Volume(value),
        Flow::Input => Action::MicVolume(value),
    }
}

impl Call {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.max_height))?;
        let mut page = Self {
            root,
            shown: None,
            mute: None,
            devices: Vec::new(),
            sliders: Vec::new(),
            choices: Vec::new(),
            list: None,
            held: None,
            open: false,
        };
        page.update(ctx)?;
        Ok(page)
    }

    fn wanted(&self, ctx: &Ctx) -> Option<Shown> {
        let call = ctx.store.call.as_ref()?;
        let devices = &ctx.store.devices;
        let percent = |level: Option<Level>| level.map(|level| level.percent);
        Some(Shown {
            app: call.app.clone(),
            muted: call.muted,
            time: timer(Instant::now().saturating_duration_since(call.started)),
            output: name_of(&devices.outputs, devices.output.as_ref()),
            input: name_of(&devices.inputs, devices.input.as_ref()),
            volume: percent(ctx.store.audio.output),
            mic: percent(ctx.store.audio.input),
            list: self.list.map(|flow| match flow {
                Flow::Output => (flow, devices.outputs.clone(), devices.output.clone()),
                Flow::Input => (flow, devices.inputs.clone(), devices.input.clone()),
            }),
        })
    }

    fn wipe(&mut self) -> Result<()> {
        self.shown = None;
        self.mute = None;
        self.devices.clear();
        self.sliders.clear();
        self.choices.clear();
        self.root.Children()?.RemoveAll()
    }

    fn left_column(&mut self, ctx: &Ctx, shown: &Shown) -> Result<()> {
        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        let width = ctx.px(LEFT);
        let children = self.root.Children()?;
        let time = ctx.label(&shown.time, TypeToken::DisplayLg, ctx.primary(), None)?;
        place(
            time.visual(),
            padding + (width - time.size().0) / 2.0,
            padding,
        )?;
        children.InsertAtTop(time.visual())?;

        let side = ctx.px(MUTE);
        let area = Area {
            left: padding + ((width - side) / 2.0).round(),
            top: padding + time.size().1 + ctx.px(t.island.gap),
            width: side,
            height: side,
        };
        let (color, opacity) = match shown.muted {
            true => (t.color.state.crit, 1.0),
            false => (t.color.tile.color, t.color.tile.opacity),
        };
        let back = Panel::new(ctx.compositor, side, side, side / 2.0, color, opacity)?;
        place(&back.visual, area.left, area.top)?;
        children.InsertAtTop(&back.visual)?;
        let microphone = hud::microphone(Level {
            percent: 100,
            muted: shown.muted,
        });
        // On the red of a muted tile the glass reads better than the ink.
        let ink = match shown.muted {
            true => (t.color.glass.tint, 1.0),
            false => ctx.primary(),
        };
        let picture = glyph(ctx, microphone, TypeToken::IconLarge, ink)?;
        place(
            picture.visual(),
            area.left + (side - picture.size().0) / 2.0,
            area.top + (side - picture.size().1) / 2.0,
        )?;
        children.InsertAtTop(picture.visual())?;
        self.mute = Some(area);

        // The app, at the bottom of the column.
        let icon = ctx.px(APP_ICON);
        let gap = ctx.px(t.space[1]);
        let pixels = ctx.store.call_icon.as_deref();
        let picture = pixels
            .map(|pixels| art(ctx, Some(pixels), icon, 0.0))
            .transpose()?;
        let beside = if picture.is_some() { icon + gap } else { 0.0 };
        let name = ctx.label(
            &shown.app,
            TypeToken::Caption,
            ctx.secondary(),
            Some((width - beside) / ctx.scale),
        )?;
        let y = area.top + side + ctx.px(t.island.gap);
        let x = padding + ((width - beside - name.size().0) / 2.0).round();
        if let Some(picture) = picture {
            place(&picture, x, y + (name.size().1 - icon) / 2.0)?;
            children.InsertAtTop(&picture)?;
        }
        place(name.visual(), x + beside, y)?;
        children.InsertAtTop(name.visual())
    }

    /// One line with an icon, a name and, where it leads on, a glyph.
    fn line(
        &self,
        ctx: &Ctx,
        area: Area,
        icon: Option<char>,
        words: &str,
        end: Option<char>,
    ) -> Result<()> {
        let t = &ctx.tokens;
        let children = self.root.Children()?;
        let inset = ctx.px(t.space[1]);
        let side = ctx.px(t.icon.size_media_controls);
        let middle = |size: f32| area.top + (area.height - size) / 2.0;
        if let Some(icon) = icon {
            let picture = glyph(ctx, icon, TypeToken::IconMediaControls, ctx.secondary())?;
            place(
                picture.visual(),
                area.left + inset,
                middle(picture.size().1),
            )?;
            children.InsertAtTop(picture.visual())?;
        }
        let x = area.left + inset + side + ctx.px(t.island.gap);
        let room = area.left + area.width - x - inset - side - inset;
        let name = ctx.label(
            words,
            TypeToken::Body,
            ctx.primary(),
            Some(room / ctx.scale),
        )?;
        place(name.visual(), x, middle(name.size().1))?;
        children.InsertAtTop(name.visual())?;
        if let Some(end) = end {
            let picture = glyph(ctx, end, TypeToken::Icon, ctx.secondary())?;
            place(
                picture.visual(),
                area.left + area.width - inset - picture.size().0,
                middle(picture.size().1),
            )?;
            children.InsertAtTop(picture.visual())?;
        }
        Ok(())
    }

    fn build(&mut self, ctx: &Ctx, shown: &Shown) -> Result<()> {
        self.mute = None;
        self.devices.clear();
        self.sliders.clear();
        self.choices.clear();
        self.root.Children()?.RemoveAll()?;
        self.left_column(ctx, shown)?;

        let t = &ctx.tokens;
        let padding = ctx.px(t.island.padding);
        let left = padding + ctx.px(LEFT) + ctx.px(t.island.gap);
        let width = ctx.px(t.size.expanded.width) - left - padding;
        let mut y = padding;
        if let Some((_, devices, current)) = &shown.list {
            let tall = ctx.px(CHOICE);
            let radius = ctx.px(t.radius.control);
            let lines = std::iter::once((None, "Back".to_owned())).chain(
                devices
                    .iter()
                    .take(MOST)
                    .map(|device| (Some(device.id.clone()), device.name.clone())),
            );
            for (id, name) in lines {
                let area = Area {
                    left,
                    top: y,
                    width,
                    height: tall,
                };
                let used = id.is_some() && id == *current;
                let tile = &t.color.tile;
                let back = Panel::new(ctx.compositor, width, tall, radius, tile.color, 0.0)?;
                if used {
                    back.fill_with(&ctx.accents.soft)?;
                }
                place(&back.visual, left, y)?;
                self.root.Children()?.InsertAtTop(&back.visual)?;
                let icon = id.is_none().then_some(BACK);
                self.line(ctx, area, icon, &name, None)?;
                self.choices.push((id, area, back));
                y += tall;
            }
            return Ok(());
        }
        let rows = [
            (Flow::Output, SPEAKER, &shown.output, shown.volume),
            (
                Flow::Input,
                hud::microphone(Level {
                    percent: 100,
                    muted: false,
                }),
                &shown.input,
                shown.mic,
            ),
        ];
        for (flow, icon, name, value) in rows {
            let tile = &t.color.tile;
            let (device, slider) = (ctx.px(DEVICE), ctx.px(SLIDER));
            let card = Panel::new(
                ctx.compositor,
                width,
                device + slider,
                ctx.px(t.radius.island_max - t.island.padding),
                tile.color,
                tile.opacity,
            )?;
            place(&card.visual, left, y)?;
            self.root.Children()?.InsertAtTop(&card.visual)?;
            let area = Area {
                left,
                top: y,
                width,
                height: device,
            };
            self.line(ctx, area, Some(icon), name, Some(CHEVRON))?;
            self.devices.push((flow, area));
            y += device;
            if let Some(value) = value {
                let inset = ctx.px(t.space[2]);
                let length = width - 2.0 * inset;
                let bar = Bar::new(ctx, length, ctx.px(TRACK))?;
                let held = self.held.filter(|(held, _)| *held == flow);
                let value = held.map_or(value, |(_, value)| value);
                bar.set(f32::from(value) / 100.0)?;
                let top = y + ((slider - ctx.px(TRACK)) / 2.0).round();
                place(&bar.root, left + inset, top)?;
                self.root.Children()?.InsertAtTop(&bar.root)?;
                let area = Area {
                    left,
                    top: y,
                    width,
                    height: slider,
                };
                self.sliders.push((flow, area, bar, left + inset, value));
            }
            y += slider + ctx.px(t.island.gap);
        }
        Ok(())
    }

    /// Moves a slider to `value` and says so.
    fn slide(&mut self, flow: Flow, value: u8) -> Option<Action> {
        let (.., bar, _, now) = self.sliders.iter_mut().find(|(other, ..)| *other == flow)?;
        *now = value;
        if let Err(err) = bar.set(f32::from(value) / 100.0) {
            log::warn!("call view: {err}");
        }
        Some(action(flow, value))
    }

    fn redraw(&mut self, ctx: &Ctx) {
        if let Err(err) = self.update(ctx) {
            log::warn!("call view: {err}");
        }
    }
}

impl Page for Call {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn height(&self, ctx: &Ctx) -> f32 {
        ctx.tokens.size.expanded.min_height
    }

    fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    fn update(&mut self, ctx: &Ctx) -> Result<()> {
        // Drawn only while looked at, so the timer costs nothing otherwise.
        let Some(shown) = self.wanted(ctx).filter(|_| self.open) else {
            if self.shown.is_some() {
                self.wipe()?;
            }
            return Ok(());
        };
        if self.shown.as_ref() != Some(&shown) {
            self.root.SetSize(v2(
                ctx.px(ctx.tokens.size.expanded.width),
                ctx.px(ctx.tokens.size.expanded.max_height),
            ))?;
            self.build(ctx, &shown)?;
            self.shown = Some(shown);
        }
        Ok(())
    }

    fn rest(&mut self) {
        self.list = None;
        self.held = None;
    }

    fn tiles(&self) -> Vec<Visual> {
        self.root.cast().into_iter().collect()
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        if button != Button::Left {
            return None;
        }
        if self.mute.is_some_and(|area| area.holds(x, y)) {
            return Some(Action::ToggleCallMute);
        }
        let choice = self
            .choices
            .iter()
            .find(|(_, area, _)| area.holds(x, y))
            .map(|(id, ..)| id.clone());
        if let Some(id) = choice {
            self.list = None;
            self.redraw(ctx);
            return Some(id.map_or(Action::Handled, Action::AudioDevice));
        }
        let flow = self
            .devices
            .iter()
            .find(|(_, area)| area.holds(x, y))
            .map(|(flow, _)| *flow)?;
        // Without the interface that switches, Windows' own settings do.
        if !ctx.store.devices.switchable {
            return Some(Action::Open(SOUND_SETTINGS.to_owned()));
        }
        self.list = Some(flow);
        self.redraw(ctx);
        Some(Action::Handled)
    }

    fn press(&mut self, _ctx: &Ctx, x: f32, y: f32) -> Option<Action> {
        let (flow, value) = self
            .sliders
            .iter()
            .find(|(_, area, ..)| area.holds(x, y))
            .map(|(flow, area, _, left, _)| {
                let length = area.width - 2.0 * (left - area.left);
                (*flow, value_at(x, *left, length))
            })?;
        self.held = Some((flow, value));
        self.slide(flow, value)
    }

    fn drag(&mut self, _ctx: &Ctx, x: f32) -> Option<Action> {
        let (flow, before) = self.held?;
        let value = self.sliders.iter().find(|(other, ..)| *other == flow).map(
            |(_, area, _, left, _)| value_at(x, *left, area.width - 2.0 * (left - area.left)),
        )?;
        if value == before {
            return None;
        }
        self.held = Some((flow, value));
        self.slide(flow, value)
    }

    fn release(&mut self) {
        self.held = None;
    }

    fn wheel(&mut self, _ctx: &Ctx, x: f32, y: f32, delta: i32) -> Option<Action> {
        let (flow, value) = self
            .sliders
            .iter()
            .find(|(_, area, ..)| area.holds(x, y))
            .map(|(flow, .., value)| (*flow, wheeled(*value, delta)))?;
        self.slide(flow, value)
    }

    fn hover(&mut self, at: Option<(f32, f32)>) {
        let tile = &nutch_core::tokens::get().color.tile;
        let current = self.shown.as_ref().and_then(|shown| shown.list.as_ref());
        let current = current.and_then(|(_, _, current)| current.clone());
        for (id, area, back) in &self.choices {
            // The one in use keeps its accent.
            if id.is_some() && *id == current {
                continue;
            }
            let over = at.is_some_and(|(x, y)| area.holds(x, y));
            let opacity = if over { tile.hover_opacity } else { 0.0 };
            if let Err(err) = back.set_color(tile.color, opacity) {
                log::warn!("call view: {err}");
            }
        }
    }
}
