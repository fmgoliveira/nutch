//! The window: a list of pages on the left, the page on the right.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32};
use nutch_core::config::file::Watcher;

use crate::activities;
use crate::document::Document;
use crate::layout;
use crate::pages;
use crate::phone;
use crate::system::{self, Monitor, Sampler, Usage};
use crate::theme;
use crate::widgets;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Appearance,
    Behavior,
    Layout,
    Widgets,
    Phone,
    Activities,
    Monitors,
    About,
}

/// Page, name, icon and the line under the title.
const PAGES: [(Page, &str, char, &str); 8] = [
    (
        Page::Appearance,
        "Appearance",
        '\u{E790}',
        "How the island looks and moves",
    ),
    (
        Page::Behavior,
        "Behavior",
        '\u{E713}',
        "How it opens and gets out of the way",
    ),
    (
        Page::Layout,
        "Layout",
        '\u{E80A}',
        "Where widgets sit and which views open",
    ),
    (
        Page::Widgets,
        "Widgets",
        '\u{E71D}',
        "Each widget's own settings",
    ),
    (
        Page::Phone,
        "Phone",
        '\u{E8EA}',
        "What a linked phone shares with this PC",
    ),
    (
        Page::Activities,
        "Activities",
        '\u{EA8F}',
        "What pops up out of the island",
    ),
    (
        Page::Monitors,
        "Monitors",
        '\u{E7F4}',
        "Which profile each screen uses",
    ),
    (
        Page::About,
        "About",
        '\u{E946}',
        "What Nutch is costing you",
    ),
];

/// Width of the page list, and the widest the page content gets.
const SIDEBAR: f32 = 196.0;
const CONTENT: f32 = 760.0;

/// How often the About page reads the island process.
const SAMPLE_EVERY: Duration = Duration::from_secs(1);

pub struct Settings {
    document: Document,
    page: Page,
    capturing: Option<&'static str>,
    autostart: bool,
    monitors: Vec<Monitor>,
    sampler: Sampler,
    usage: Option<Usage>,
    sampled: Option<Instant>,
    /// Set when the file changes on disk.
    changed: Receiver<()>,
    _watcher: Option<Watcher>,
    /// The warning about comments was dismissed.
    warned: bool,
    layout: layout::State,
    widgets: widgets::State,
    phone: phone::State,
}

/// One entry of the page list: a pill with an accent mark when selected.
fn entry(ui: &mut egui::Ui, selected: bool, icon: char, name: &str) -> egui::Response {
    let p = theme::palette();
    let size = egui::vec2(ui.available_width(), 38.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let painter = ui.painter();
    if selected || response.hovered() {
        let fill = if selected { p.tile_hover } else { p.tile };
        painter.rect_filled(rect, theme::PILL, fill);
    }
    if selected {
        // The stretched dot of the island's indicator.
        let mark = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 18.0, rect.center().y),
            egui::vec2(16.0, 6.0),
        );
        painter.rect_filled(mark, 3.0, p.active);
    }
    painter.text(
        egui::pos2(rect.left() + 22.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        icon,
        theme::icon(15.0),
        if selected { p.ink } else { p.dim },
    );
    painter.text(
        egui::pos2(rect.left() + 42.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        egui::FontId::proportional(14.0),
        p.ink,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The title of a page inside another: the name of that one leads back to it.
fn trail(ui: &mut egui::Ui, parent: &str, name: &str) -> bool {
    let p = theme::palette();
    let mut back = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let heading = |text: &str| egui::RichText::new(text).heading();
        let link = egui::Label::new(heading(parent).color(p.dim)).sense(egui::Sense::click());
        back = ui
            .add(link)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked();
        let arrow = egui::RichText::new('\u{E76C}').font(theme::icon(12.0));
        ui.label(arrow.color(p.dim));
        ui.label(heading(name));
    });
    back || ui.input(|input| input.pointer.button_clicked(egui::PointerButton::Extra1))
}

/// A strip across the page for something that needs attention.
fn banner(ui: &mut egui::Ui, color: Color32, text: &str, action: &str) -> bool {
    let mut clicked = false;
    egui::Frame::new()
        .fill(color.gamma_multiply(0.14))
        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.5)))
        .corner_radius(theme::card_radius())
        .inner_margin(egui::Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(text);
                clicked = ui.button(action).clicked();
            });
        });
    ui.add_space(6.0);
    clicked
}

impl Settings {
    pub fn new(context: &eframe::CreationContext, path: PathBuf) -> Self {
        theme::apply(&context.egui_ctx);
        system::apply_backdrop(context);
        if let Err(err) = nutch_core::config::file::prepare(&path) {
            log::warn!("cannot prepare {}: {err}", path.display());
        }
        let document = Document::open(path);
        let (tx, changed) = mpsc::channel();
        let repaint = context.egui_ctx.clone();
        let watcher = Watcher::new(document.path.clone(), document.config.clone(), move |_| {
            // The receiver only goes away on shutdown.
            let _ = tx.send(());
            repaint.request_repaint();
        })
        .ok();
        // The island opens on a given page; debug builds can also be told by
        // the environment, to look at one.
        let wanted = std::env::args()
            .skip_while(|arg| arg != "--page")
            .nth(1)
            .or_else(|| {
                cfg!(debug_assertions)
                    .then(|| std::env::var("NUTCH_SETTINGS_PAGE").ok())
                    .flatten()
            });
        // A page inside another is named after it: `Widgets/Clock`.
        let wanted = wanted.unwrap_or_default();
        let (wanted, sub) = wanted.split_once('/').unwrap_or((&wanted, ""));
        let page = PAGES
            .into_iter()
            .find(|(_, name, ..)| *name == wanted)
            .map_or(Page::Appearance, |(page, ..)| page);
        let widgets = widgets::State::at(widgets::Sub::named(sub));
        Self {
            document,
            page,
            capturing: None,
            autostart: system::autostart(),
            monitors: system::monitors(),
            sampler: Sampler::default(),
            usage: None,
            sampled: None,
            changed,
            _watcher: watcher,
            warned: false,
            layout: Default::default(),
            widgets,
            phone: Default::default(),
        }
    }

    fn sample(&mut self, ctx: &egui::Context) {
        if self.page != Page::About {
            self.sampled = None;
            return;
        }
        if self.sampled.is_none_or(|at| at.elapsed() >= SAMPLE_EVERY) {
            self.usage = self.sampler.sample();
            self.sampled = Some(Instant::now());
        }
        ctx.request_repaint_after(SAMPLE_EVERY);
    }
}

impl Settings {
    fn page_contents(&mut self, ui: &mut egui::Ui) {
        // Clear of the scroll bar.
        ui.set_max_width(CONTENT.min(ui.available_width() - 16.0));
        let p = theme::palette();
        let (_, name, _, about) = PAGES
            .into_iter()
            .find(|(page, ..)| *page == self.page)
            .unwrap_or(PAGES[0]);
        ui.add_space(20.0);
        let sub = self
            .widgets
            .open
            .filter(|_| self.page == Page::Widgets)
            .map(widgets::Sub::title);
        match sub {
            Some((title, about)) => {
                if trail(ui, name, title) {
                    self.widgets.open = None;
                }
                ui.label(egui::RichText::new(about).color(p.dim));
            }
            None => {
                ui.heading(name);
                ui.label(egui::RichText::new(about).color(p.dim));
            }
        }
        ui.add_space(14.0);

        let warn = ui.visuals().warn_fg_color;
        let error = ui.visuals().error_fg_color;
        if let Some(text) = self.document.error.clone()
            && banner(ui, error, &text, "Reload the file")
        {
            self.document.reload();
        }
        // Shown in full while they are few.
        let skipped: Vec<&str> = self
            .document
            .skipped
            .iter()
            .map(|s| s.key.as_str())
            .collect();
        if !skipped.is_empty() {
            let more = skipped.len().saturating_sub(5);
            let mut names = skipped[..skipped.len() - more].join(", ");
            if more > 0 {
                names += &format!(" and {more} more");
            }
            let text = format!(
                "This version cannot use some of your config: {names}. \
                 Remove them to make changes here; a copy is kept as config.yaml.bak."
            );
            if banner(ui, warn, &text, "Remove them") {
                self.document.drop_skipped();
            }
        }
        // Nothing can be changed until the file is right and the warning read.
        let comments = self.document.has_comments && !self.warned && !self.document.locked();
        let locked = self.document.locked() || comments;
        if comments
            && banner(
                ui,
                warn,
                "Your config has comments. Saving from here drops them.",
                "Understood",
            )
        {
            self.warned = true;
        }
        if locked && self.page != Page::About {
            ui.disable();
        }
        if self.page != Page::Phone {
            self.phone = Default::default();
        }
        let config = &mut self.document.config;
        match self.page {
            Page::Appearance => pages::appearance(ui, config),
            Page::Behavior => {
                pages::behavior(ui, config, &mut self.capturing, &mut self.autostart);
            }
            Page::Layout => layout::page(ui, config, &mut self.layout),
            Page::Widgets => widgets::page(ui, config, &mut self.widgets),
            Page::Phone => phone::page(ui, config, &mut self.phone),
            Page::Activities => activities::page(ui, config),
            Page::Monitors => pages::monitors(ui, config, &self.monitors),
            Page::About => {
                if pages::about(ui, self.usage) {
                    self.page = Page::Widgets;
                    self.widgets.open = Some(widgets::Sub::Updates);
                    self.widgets.to_top = true;
                }
            }
        }
        ui.add_space(24.0);
    }
}

impl eframe::App for Settings {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // An outside edit replaces what is shown. Our own writes come back as
        // the same config.
        if self.changed.try_iter().count() > 0 {
            self.document.reload();
        }
        self.sample(&ctx);

        // One sheet of glass: the tint over the blur, and the hairline.
        let p = theme::palette();
        let sheet = ui.max_rect();
        ui.painter().rect_filled(sheet, 0.0, p.glass);
        ui.painter().hline(
            sheet.x_range(),
            sheet.top() + 0.5,
            egui::Stroke::new(1.0, p.stroke),
        );
        egui::Panel::left("pages")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(SIDEBAR)
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 16)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.label(egui::RichText::new("Nutch").font(theme::semibold(18.0)));
                });
                ui.add_space(12.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                for (page, name, icon, _) in PAGES {
                    if entry(ui, self.page == page, icon, name).clicked() {
                        self.page = page;
                        // From a page inside it, back to the list.
                        self.widgets.open = None;
                    }
                }
            });
        let frame = egui::Frame::new().inner_margin(egui::Margin::symmetric(28, 0));
        egui::CentralPanel::default_margins()
            .frame(frame)
            .show(ui, |ui| {
                // Each page keeps its own place.
                egui::ScrollArea::vertical()
                    .id_salt((self.page as usize, self.widgets.open))
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.page_contents(ui));
            });

        // A rule without a program, a script without an id or a token without
        // a key is still being typed.
        let config = &self.document.config;
        let incomplete = config
            .behavior
            .app_rules
            .iter()
            .any(|rule| rule.exe.is_empty())
            || config.scripts.iter().any(|script| script.id.is_empty())
            || config.appearance.tokens.contains_key("");
        if !incomplete && let Some(wait) = self.document.save_when_settled(Instant::now()) {
            ctx.request_repaint_after(wait);
        }
        if ctx.input(|input| input.viewport().close_requested()) {
            self.document.save();
        }
    }
}
