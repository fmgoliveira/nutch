//! The tray and island menu (D30, `docs/DESIGN.md#menu`): a window of the
//! island's glass, made when it opens and destroyed when it closes. It takes
//! the keyboard, so it closes as soon as something else gets it.

use nutch_core::geometry::{Rect, scale_for_dpi};
use nutch_core::menu::{self, Anchor, Key, Outcome, Selection};
use nutch_core::shape::{Target, Variant};
use nutch_core::text::TypeToken;
use nutch_core::tokens;
use nutch_render::anim;
use nutch_render::draw::Panel;
use nutch_render::glass;
use nutch_render::island::Island;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{Compositor, ContainerVisual, Visual};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_RETURN, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, MSG, SetForegroundWindow, WM_CHAR, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP, WM_SYSCHAR,
};
use windows::core::{Interface, Result};
use windows_numerics::{Vector2, Vector3};

use crate::monitors;
use crate::sharp;
use crate::ui::parts::glyph;
use crate::ui::touch::{Light, Spot};
use crate::ui::{Ctx, Shared, container, place};
use crate::window::Window;

/// `docs/DESIGN.md#menu`.
const PADDING: f32 = 8.0;
const ROW: f32 = 32.0;
const SEPARATOR: f32 = 8.0;
const GAP: f32 = 12.0;
/// Inside a row, before the icon and after the label.
const INSET: f32 = 8.0;
const CHECK: char = '\u{E73E}';
/// `WM_MOUSELEAVE`, which lives in a feature module of its own.
const WM_MOUSELEAVE: u32 = 0x02A3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Settings,
    TogglePause,
    Reload,
    OpenConfigFolder,
    OpenLogs,
    ClearShelf,
    Quit,
    /// For a window of the Apps view, by its handle.
    CloseWindow(isize),
    MinimizeWindow(isize),
}

/// Which menu to show.
#[derive(Clone, Copy, Debug)]
pub enum Menu {
    /// From the notification area; `paused` checks its item. `shelf` is
    /// whether it holds files to clear.
    Tray { paused: bool, shelf: bool },
    /// From a right-click on the island.
    Island { shelf: bool },
    /// From a right-click on a window of the Apps view.
    Window { handle: isize },
}

struct Item {
    command: Command,
    icon: char,
    label: &'static str,
    key: char,
    checked: bool,
    /// A gap before it.
    separated: bool,
}

fn item(command: Command, icon: char, label: &'static str, key: char) -> Item {
    Item {
        command,
        icon,
        label,
        key,
        checked: false,
        separated: false,
    }
}

fn items(menu: Menu) -> Vec<Item> {
    let settings = item(Command::Settings, '\u{E713}', "Settings", 's');
    let clear = item(Command::ClearShelf, '\u{E74D}', "Clear shelf", 'h');
    let (shelf, mut list) = match menu {
        Menu::Window { handle } => {
            return vec![
                item(Command::MinimizeWindow(handle), '\u{E921}', "Minimize", 'm'),
                item(Command::CloseWindow(handle), '\u{E8BB}', "Close", 'c'),
            ];
        }
        Menu::Island { shelf } => (shelf, vec![settings]),
        Menu::Tray { paused, shelf } => (
            shelf,
            vec![
                settings,
                Item {
                    checked: paused,
                    ..item(Command::TogglePause, '\u{E769}', "Pause", 'p')
                },
                item(Command::Reload, '\u{E72C}', "Reload config", 'r'),
                item(
                    Command::OpenConfigFolder,
                    '\u{E8B7}',
                    "Open config folder",
                    'c',
                ),
                item(Command::OpenLogs, '\u{E7C3}', "Open logs", 'l'),
                Item {
                    separated: true,
                    ..item(Command::Quit, '\u{E7E8}', "Quit", 'q')
                },
            ],
        ),
    };
    if shelf {
        // Before Quit, which stays last.
        let at = list
            .iter()
            .position(|item| item.command == Command::Quit)
            .unwrap_or(list.len());
        list.insert(at, clear);
    }
    list
}

/// What a message did to the menu.
pub enum Answer {
    Stay,
    Close,
    Choose(Command),
}

struct Row {
    command: Command,
    back: Panel,
    /// Top and bottom in window pixels.
    span: (f32, f32),
    /// Left, top, width and height on the glass, and the corner radius.
    rect: (f32, f32, f32, f32),
    radius: f32,
    /// What swells while it is pressed.
    faces: Vec<Visual>,
}

/// Field order is drop order: the composition target goes before its window.
pub struct Popup {
    _island: Island,
    _frame: ContainerVisual,
    _target: DesktopWindowTarget,
    window: Window,
    rows: Vec<Row>,
    light: Light,
    /// The top of the glass in window pixels.
    above: f32,
    selection: Selection,
    /// The glass in screen pixels.
    area: Rect,
    /// The glass's left and right edges in window pixels.
    sides: (f32, f32),
    /// Who had the keyboard before.
    previous: HWND,
}

/// The pointer in screen pixels.
fn pointer() -> (i32, i32) {
    let mut point = POINT::default();
    // SAFETY: a valid out pointer. A failure leaves the origin.
    let _ = unsafe { GetCursorPos(&mut point) };
    (point.x, point.y)
}

impl Popup {
    /// Opens `menu` at the pointer.
    pub fn new(
        menu: Menu,
        compositor: &Compositor,
        controller: &Window,
        shared: &Shared,
        acrylic: bool,
    ) -> Result<Self> {
        let at = pointer();
        let all = monitors::enumerate();
        let monitor = all
            .iter()
            .find(|m| {
                let r = m.rect;
                (r.x..r.x + r.width).contains(&at.0) && (r.y..r.y + r.height).contains(&at.1)
            })
            .or_else(|| all.first())
            .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
        let scale = scale_for_dpi(monitor.dpi);
        let ctx = Ctx::new(shared, scale, monitor.dpi, &monitor.device);
        let list = items(menu);

        let icon_side = ctx.px(tokens::get().icon.size_media_controls);
        let mut drawn = Vec::with_capacity(list.len());
        let mut widest = 0.0f32;
        for item in &list {
            let icon = glyph(&ctx, item.icon, TypeToken::IconMediaControls, ctx.primary())?;
            let label = ctx.label(item.label, TypeToken::Body, ctx.primary(), None)?;
            let check = match item.checked {
                true => Some(glyph(
                    &ctx,
                    CHECK,
                    TypeToken::IconMediaControls,
                    ctx.primary(),
                )?),
                false => None,
            };
            widest = widest.max(label.size().0);
            drawn.push((icon, label, check));
        }
        let (padding, inset, gap) = (ctx.px(PADDING), ctx.px(INSET), ctx.px(GAP));
        // A checked item carries its mark after the label.
        let mark = match list.iter().any(|item| item.checked) {
            true => gap + icon_side,
            false => 0.0,
        };
        let width = 2.0 * (padding + inset) + icon_side + gap + widest + mark;
        let separators = list.iter().filter(|item| item.separated).count() as f32;
        let height =
            2.0 * padding + list.len() as f32 * ctx.px(ROW) + separators * ctx.px(SEPARATOR);

        let (area, corner) = menu::place(
            match menu {
                Menu::Tray { .. } => Anchor::Above,
                Menu::Island { .. } | Menu::Window { .. } => Anchor::At,
            },
            at,
            (width as i32, height as i32),
            monitor.rect,
        );

        // The window leaves room around the glass for its shadow.
        let t = &ctx.tokens;
        let shadow = &t.color.glass.shadow;
        let around = ((shadow.blur + shadow.offset_y) * scale).ceil() as i32;
        let above = (t.island.offset_top_floating * scale).round() as i32;
        let window_rect = Rect {
            x: area.x - around,
            y: area.y - above,
            width: area.width + 2 * around,
            height: area.height + above + around,
        };
        let window = Window::menu(window_rect, controller)?;
        let interop: ICompositorDesktopInterop = compositor.cast()?;
        // SAFETY: the window lives as long as the target (see the field order).
        let target = unsafe { interop.CreateDesktopWindowTarget(window.hwnd(), true)? };
        let brush = window
            .enable_host_backdrop()
            .and_then(|()| {
                let picture = sharp::behind(compositor, &[window.hwnd()], window_rect);
                glass::acrylic(compositor, &shared.paint.noise, scale, picture)
            })
            .inspect_err(|err| log::warn!("acrylic unavailable, using solid: {err}"))
            .ok();
        let island = Island::new(
            compositor,
            window_rect.width as f32,
            scale,
            Target {
                width: area.width as f32 / scale,
                height: area.height as f32 / scale,
                radius: t.radius.island_max - t.island.padding,
            },
            Variant::Pill,
            brush,
        )?;
        island.set_acrylic(acrylic, false)?;
        let frame = compositor.CreateContainerVisual()?;
        frame.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        frame.Children()?.InsertAtTop(island.visual())?;
        target.SetRoot(&frame)?;

        // The island centers its body, which can end half a pixel off the
        // width asked for.
        let (layout, _) = island.target_layout();
        let left = ((window_rect.width as f32 - layout.width) / 2.0).round();

        let content = container(compositor, layout.width, layout.height)?;
        island.content().Children()?.InsertAtTop(&content)?;
        let radius = ctx.px(t.radius.island_max - t.island.padding - PADDING);
        let mut rows = Vec::with_capacity(list.len());
        let mut y = padding;
        for (item, (icon, label, check)) in list.iter().zip(drawn) {
            if item.separated {
                y += ctx.px(SEPARATOR);
            }
            let tall = ctx.px(ROW);
            let wide = layout.width - 2.0 * padding;
            let back = Panel::surface(compositor, wide, tall, radius, t.color.tile.color, 0.0)?;
            place(&back.visual, padding, y)?;
            let children = content.Children()?;
            children.InsertAtTop(&back.visual)?;
            let middle = |size: f32| y + (tall - size) / 2.0;
            let x = padding + inset;
            place(icon.visual(), x, middle(icon.size().1))?;
            place(label.visual(), x + icon_side + gap, middle(label.size().1))?;
            children.InsertAtTop(icon.visual())?;
            children.InsertAtTop(label.visual())?;
            let mut faces = vec![
                back.visual.cast()?,
                icon.visual().cast()?,
                label.visual().cast()?,
            ];
            if let Some(check) = check {
                let x = layout.width - padding - inset - check.size().0;
                place(check.visual(), x, middle(check.size().1))?;
                children.InsertAtTop(check.visual())?;
                faces.push(check.visual().cast()?);
            }
            rows.push(Row {
                command: item.command,
                back,
                span: (above as f32 + y, above as f32 + y + tall),
                rect: (padding, y, wide, tall),
                radius,
                faces,
            });
            y += tall;
        }

        let light = Light::new(&ctx, &content)?;

        // It grows from the corner nearest the pointer.
        let spring = t.motion.spring.pop;
        let fade = t.motion.duration.fast;
        anim::ease(&frame, "Opacity", Some(0.0), 1.0, 0, fade)?;
        if !t.motion.reduced {
            frame.SetCenterPoint(Vector3 {
                X: left + if corner.right { layout.width } else { 0.0 },
                Y: above as f32 + if corner.bottom { layout.height } else { 0.0 },
                Z: 0.0,
            })?;
            for axis in ["Scale.X", "Scale.Y"] {
                anim::snap(&frame, axis, t.motion.content.in_scale_from, 0)?;
                anim::spring(&frame, axis, 1.0, spring)?;
            }
        }

        // SAFETY: no preconditions.
        let previous = unsafe { GetForegroundWindow() };
        window.show();
        // SAFETY: our own window. The click that asked for the menu lets this
        // process take the foreground.
        unsafe {
            if !SetForegroundWindow(window.hwnd()).as_bool() {
                log::debug!("the menu was not given the foreground");
            }
            let _ = SetFocus(Some(window.hwnd()));
        }
        Ok(Self {
            _island: island,
            _frame: frame,
            _target: target,
            window,
            rows,
            light,
            above: above as f32,
            selection: Selection::new(list.iter().map(|item| item.key).collect()),
            area,
            sides: (left, left + layout.width),
            previous,
        })
    }

    pub fn hwnd(&self) -> HWND {
        self.window.hwnd()
    }

    /// Whether `(x, y)`, in screen pixels, is on the menu.
    pub fn contains(&self, x: i32, y: i32) -> bool {
        let a = self.area;
        (a.x..a.x + a.width).contains(&x) && (a.y..a.y + a.height).contains(&y)
    }

    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        (x >= self.sides.0 && x < self.sides.1)
            .then(|| {
                self.rows
                    .iter()
                    .position(|row| y >= row.span.0 && y < row.span.1)
            })
            .flatten()
    }

    /// The row under the pointer answers it as glass does.
    fn glide(&mut self, x: f32, y: f32) {
        if !self.light.on() {
            return;
        }
        let spot = self.row_at(x, y).map(|index| {
            let row = &self.rows[index];
            let spot = Spot::new(row.rect, row.radius);
            row.faces
                .iter()
                .fold(spot, |spot, face| spot.with(face, (0.0, 0.0)))
        });
        self.light.point(spot, x - self.sides.0, y - self.above);
    }

    fn highlight(&self) {
        let tile = tokens::get().color.tile.clone();
        for (index, row) in self.rows.iter().enumerate() {
            let on = self.selection.selected() == Some(index);
            let opacity = if on { tile.hover_opacity } else { 0.0 };
            if let Err(err) = row.back.set_color(tile.color, opacity) {
                log::warn!("menu: {err}");
            }
        }
    }

    fn answer(&self, outcome: Outcome) -> Answer {
        match outcome {
            Outcome::Move => {
                self.highlight();
                Answer::Stay
            }
            Outcome::Choose(index) => self
                .rows
                .get(index)
                .map_or(Answer::Stay, |row| Answer::Choose(row.command)),
            Outcome::Close => Answer::Close,
            Outcome::None => Answer::Stay,
        }
    }

    /// Esc as a hotkey takes it, when an open island holds that.
    pub fn escape(&mut self) -> Answer {
        let outcome = self.selection.key(Key::Escape);
        self.answer(outcome)
    }

    /// A queued message for the menu's window.
    pub fn message(&mut self, message: &MSG) -> Answer {
        let packed = message.lParam.0;
        let (x, y) = (
            f32::from(packed as u16 as i16),
            f32::from((packed >> 16) as u16 as i16),
        );
        let outcome = match message.message {
            WM_MOUSEMOVE => {
                self.window.track_leave();
                self.glide(x, y);
                let row = self.row_at(x, y);
                self.selection.point(row)
            }
            WM_MOUSELEAVE => {
                self.light.leave();
                self.selection.point(None)
            }
            WM_LBUTTONDOWN => {
                self.glide(x, y);
                self.light.press();
                Outcome::None
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                self.light.release();
                match self.row_at(x, y) {
                    Some(index) => Outcome::Choose(index),
                    // The shadow's margin counts as outside.
                    None if x < self.sides.0 || x >= self.sides.1 => Outcome::Close,
                    None => Outcome::None,
                }
            }
            WM_KEYDOWN => {
                let key = message.wParam.0 as u16;
                let key = if key == VK_UP.0 {
                    Key::Up
                } else if key == VK_DOWN.0 {
                    Key::Down
                } else if key == VK_HOME.0 {
                    Key::Home
                } else if key == VK_END.0 {
                    Key::End
                } else if key == VK_RETURN.0 || key == VK_SPACE.0 {
                    Key::Enter
                } else if key == VK_ESCAPE.0 {
                    Key::Escape
                } else {
                    return Answer::Stay;
                };
                // The keys take the highlight elsewhere.
                self.light.leave();
                self.selection.key(key)
            }
            WM_CHAR | WM_SYSCHAR => match char::from_u32(message.wParam.0 as u32) {
                Some(typed) => self.selection.key(Key::Char(typed)),
                None => Outcome::None,
            },
            _ => Outcome::None,
        };
        self.answer(outcome)
    }

    /// Closes it and, if it still had the keyboard, hands that back.
    pub fn close(self) {
        // SAFETY: fails harmlessly if the window has gone since.
        unsafe {
            if GetForegroundWindow() == self.window.hwnd() {
                let _ = SetForegroundWindow(self.previous);
            }
        }
    }
}
