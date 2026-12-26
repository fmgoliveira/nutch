//! The System view: a row of four stat tiles, and a second row for the ones
//! that exist. A click grows a tile into its details; another click puts it
//! back.

use chrono::Utc;
use nutch_core::action::Action;
use nutch_core::claude::{forecast, until};
use nutch_core::config::{Render, View};
use nutch_core::gpu::Fan;
use nutch_core::hit::Button;
use nutch_core::network::Link;
use nutch_core::stats::{History, Level, bytes, gigabytes, level};
use nutch_core::traffic::short;
use nutch_render::anim;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::Result;

use super::Page;
use super::detail::{Chart, Detail, Gauge, Grown, Rect};
use super::tile::{Content, Line, Spark, Tile};
use crate::ui::touch::Spot;
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#expanded-views`: four equal tiles in the first row.
const COLUMNS: usize = 4;
/// The height of a tile when there are two rows.
const SHORT: f32 = 140.0;
/// The speed at the top of the network sparkline when little is moving, so
/// that idle chatter does not fill it.
const QUIET: f32 = 128.0 * 1024.0;

const CPU: char = '\u{EEA1}';
const RAM: char = '\u{EEA0}';
const GPU: char = '\u{F211}';
const NETWORK: char = '\u{E8CB}';
const DISK: char = '\u{EDA2}';
const CLAUDE: char = '\u{E99A}';
/// A script tile without an icon of its own.
const SCRIPT: char = '\u{E756}';
/// A figure not read yet.
const UNKNOWN: &str = "\u{2013}";

/// What a tile stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Id {
    Cpu,
    Ram,
    /// The adapter at this place in the list: 0 is the Intel one (D21).
    Gpu(usize),
    Network,
    Disk,
    Claude,
    Script(String),
}

pub struct System {
    root: ContainerVisual,
    /// Holds the tiles, which fade while one is grown.
    grid: ContainerVisual,
    /// The tiles of each row, as last laid out.
    rows: [Vec<Id>; 2],
    tiles: Vec<(Id, Tile, Rect)>,
    /// The tile that was clicked, and its details once drawn.
    open: Option<(Id, Rect)>,
    grown: Option<Grown>,
    /// The tile the grown one came out of, to go back into.
    from: Rect,
    /// A grown tile on its way out, removed before the next one.
    leaving: Option<Grown>,
    /// The height the open details need, in device-independent pixels.
    grown_height: f32,
}

/// What a tile shows when grown; `None` for one with nothing more to say.
fn detail(ctx: &Ctx, id: &Id) -> Option<Detail> {
    let stats = &ctx.store.stats;
    let length = ctx.config.widgets.stats.history as usize;
    let chart = |label: &str, history: &History, top: f32| Chart {
        label: label.to_owned(),
        spark: Spark {
            history: history.clone(),
            length,
            top,
        },
    };
    let percent = |history: &History| {
        history
            .last()
            .map_or_else(|| UNKNOWN.to_owned(), |value| format!("{value:.0}%"))
    };
    let unknown = || UNKNOWN.to_owned();
    match id {
        Id::Cpu => {
            let processor = stats.processor.unwrap_or_default();
            let clock = if processor.base_mhz == 0 {
                unknown()
            } else {
                format!("{} MHz", processor.base_mhz)
            };
            Some(Detail {
                icon: CPU,
                title: "Processor".to_owned(),
                charts: vec![chart("Utilization", &stats.cpu, 100.0)],
                figures: vec![
                    ("Usage", percent(&stats.cpu)),
                    (
                        "Cores (physical / logical)",
                        format!("{} / {}", processor.cores, processor.threads),
                    ),
                    ("Base frequency", clock),
                ],
                ..Detail::default()
            })
        }
        Id::Ram => {
            let memory = stats.memory?;
            Some(Detail {
                icon: RAM,
                title: "Memory".to_owned(),
                charts: vec![chart("Utilization", &stats.ram, 100.0)],
                figures: vec![
                    ("In use", bytes(memory.used)),
                    ("All memory", bytes(memory.total)),
                    ("Utilization", percent(&stats.ram)),
                    ("Available", bytes(memory.total.saturating_sub(memory.used))),
                    ("Cached", bytes(memory.cached)),
                    ("Swap used", bytes(memory.swap_used)),
                ],
                ..Detail::default()
            })
        }
        Id::Gpu(index) => {
            let gpu = stats.gpus.get(*index)?;
            let sample = &gpu.sample;
            let share = |used: u64, total: Option<u64>| match total {
                Some(total) if total > 0 => format!("{} / {}", bytes(used), bytes(total)),
                _ => bytes(used),
            };
            let mut charts = vec![chart("Utilization", &gpu.history, 100.0)];
            let mut figures = vec![
                ("Usage", percent(&gpu.history)),
                ("Memory", share(sample.used, sample.total)),
                (
                    "Shared memory",
                    share(sample.shared, Some(sample.shared_total)),
                ),
            ];
            // Only what the vendor reports.
            if let Some(degrees) = sample.temperature {
                charts.push(chart("Temperature", &gpu.temperature, 100.0));
                figures.push(("Temperature", format!("{degrees}\u{b0}C")));
            }
            if let Some(watts) = sample.power {
                figures.push(("Power draw", format!("{watts:.1} W")));
            }
            match sample.fan {
                Some(Fan::Percent(fan)) => figures.push(("Fan speed", format!("{fan}%"))),
                Some(Fan::Rpm(rpm)) => figures.push(("Fan speed", format!("{rpm} RPM"))),
                None => {}
            }
            Some(Detail {
                icon: GPU,
                title: sample.name.clone(),
                charts,
                figures,
                ..Detail::default()
            })
        }
        Id::Network => {
            let traffic = stats.traffic?;
            let speed = |value: u64| format!("{}/s", bytes(value));
            let top = |history: &History| history.max().max(QUIET);
            let network = ctx.store.network.as_ref();
            let connection = match network.map(|n| (n.link, &n.ssid)) {
                Some((Link::Wifi, ssid)) => ssid.clone(),
                Some((Link::Ethernet, _)) => "Ethernet".to_owned(),
                Some((Link::Offline, _)) => "Offline".to_owned(),
                None => unknown(),
            };
            let address = network
                .map(|n| n.ip.clone())
                .filter(|ip| !ip.is_empty())
                .unwrap_or_else(unknown);
            Some(Detail {
                icon: NETWORK,
                title: "Network".to_owned(),
                charts: vec![
                    chart("Download", &stats.download, top(&stats.download)),
                    chart("Upload", &stats.upload, top(&stats.upload)),
                ],
                figures: vec![
                    ("Download", speed(traffic.down)),
                    ("Upload", speed(traffic.up)),
                    ("Connection", connection),
                    ("Received since start", bytes(traffic.received)),
                    ("Sent since start", bytes(traffic.sent)),
                    ("Address", address),
                ],
                ..Detail::default()
            })
        }
        Id::Disk => Some(Detail {
            icon: DISK,
            title: "Disks".to_owned(),
            gauges: stats
                .volumes
                .iter()
                .map(|volume| {
                    let fraction = (volume.used as f64 / volume.total.max(1) as f64) as f32;
                    Gauge {
                        label: format!("{}:", volume.letter),
                        figure: format!("{:.0}%", fraction * 100.0),
                        caption: format!(
                            "{} free of {}",
                            bytes(volume.total.saturating_sub(volume.used)),
                            bytes(volume.total)
                        ),
                        level: level(fraction * 100.0, &ctx.tokens.color.thresholds),
                        fraction,
                    }
                })
                .collect(),
            ..Detail::default()
        }),
        Id::Claude => {
            let usage = ctx.store.claude.as_ref()?;
            let record = usage.record.as_ref()?;
            let now = Utc::now();
            let gauges = record
                .limits()
                .map(|(name, limit)| Gauge {
                    label: match name {
                        "5 h" => "5-hour limit".to_owned(),
                        "7 d" => "Weekly limit".to_owned(),
                        model => format!("{model}, weekly"),
                    },
                    figure: format!("{:.0}%", limit.percent),
                    caption: until(limit.resets_at.as_deref(), now)
                        .map(|left| format!("Resets in {left}"))
                        .unwrap_or_default(),
                    level: level(limit.percent, &ctx.tokens.color.thresholds),
                    fraction: limit.percent / 100.0,
                })
                .collect();
            Some(Detail {
                icon: CLAUDE,
                title: if usage.stale {
                    "Claude usage (stale)".to_owned()
                } else {
                    "Claude usage".to_owned()
                },
                gauges,
                ..Detail::default()
            })
        }
        Id::Script(_) => None,
    }
}

/// The tiles to show, by row.
fn rows(ctx: &Ctx) -> [Vec<Id>; 2] {
    let mut second = Vec::new();
    if ctx.store.stats.gpus.len() > 1 {
        second.push(Id::Gpu(1));
    }
    if !ctx.config.widgets.stats.disk_volumes.is_empty() {
        second.push(Id::Disk);
    }
    if ctx.store.claude.is_some() {
        second.push(Id::Claude);
    }
    for script in &ctx.config.scripts {
        if script.view == Some(View::System) {
            second.push(Id::Script(script.id.clone()));
        }
    }
    [vec![Id::Cpu, Id::Ram, Id::Gpu(0), Id::Network], second]
}

/// A percentage with its sparkline.
fn percent(ctx: &Ctx, icon: char, history: &nutch_core::stats::History) -> Content {
    let thresholds = &ctx.tokens.color.thresholds;
    let value = history.last().map_or_else(
        || (UNKNOWN.to_owned(), Level::Normal),
        |value| (format!("{value:.0}%"), level(value, thresholds)),
    );
    Content {
        icon,
        value: Some(value),
        spark: Some(Spark {
            history: history.clone(),
            length: ctx.config.widgets.stats.history as usize,
            top: 100.0,
        }),
        ..Content::default()
    }
}

fn content(ctx: &Ctx, id: &Id) -> Content {
    let stats = &ctx.store.stats;
    match id {
        Id::Cpu => percent(ctx, CPU, &stats.cpu),
        Id::Ram => percent(ctx, RAM, &stats.ram),
        Id::Network => {
            let (down, up) = match stats.traffic {
                Some(traffic) => (
                    short(traffic.down),
                    format!("\u{2191} {}", short(traffic.up)),
                ),
                None => (UNKNOWN.to_owned(), String::new()),
            };
            Content {
                icon: NETWORK,
                caption: up,
                value: Some((down, Level::Normal)),
                spark: Some(Spark {
                    history: stats.download.clone(),
                    length: ctx.config.widgets.stats.history as usize,
                    top: stats.download.max().max(QUIET),
                }),
                ..Content::default()
            }
        }
        Id::Claude => claude(ctx),
        Id::Script(id) => script(ctx, id),
        Id::Disk => Content {
            icon: DISK,
            lines: stats
                .volumes
                .iter()
                .map(|volume| {
                    let fraction = (volume.used as f64 / volume.total.max(1) as f64) as f32;
                    Line {
                        label: volume.letter.clone(),
                        note: String::new(),
                        value: gigabytes(volume.used, Some(volume.total)),
                        level: level(fraction * 100.0, &ctx.tokens.color.thresholds),
                        meter: Some(fraction),
                    }
                })
                .collect(),
            ..Content::default()
        },
        Id::Gpu(index) => match stats.gpus.get(*index) {
            Some(gpu) => {
                // An integrated adapter's few dedicated megabytes say nothing.
                let total = gpu.sample.total.filter(|&total| total >= 1 << 30);
                let memory = gigabytes(gpu.sample.used, total);
                let caption = match gpu.sample.temperature {
                    Some(degrees) => format!("{degrees}\u{b0} \u{b7} {memory}"),
                    None => memory,
                };
                Content {
                    caption,
                    ..percent(ctx, GPU, &gpu.history)
                }
            }
            None => percent(ctx, GPU, &Default::default()),
        },
    }
}

/// A script's tile: its text or percentage, with the tooltip as the caption.
fn script(ctx: &Ctx, id: &str) -> Content {
    let output = ctx.store.scripts.get(id);
    let render = ctx
        .config
        .scripts
        .iter()
        .find(|script| script.id == id)
        .map_or(Render::Text, |script| script.render);
    let value = output.and_then(|output| output.value);
    let percent = value.map(|value| format!("{value:.0}%"));
    let text = output.and_then(|output| output.text.clone());
    let shown = match render {
        Render::Text => text.or(percent),
        Render::Ring => percent.or(text),
        Render::Icon => None,
    };
    let alarm = match (render, value) {
        (Render::Ring, Some(value)) => level(value, &ctx.tokens.color.thresholds),
        _ => Level::Normal,
    };
    Content {
        icon: output.and_then(|output| output.icon).unwrap_or(SCRIPT),
        caption: output
            .and_then(|output| output.tooltip.clone())
            .unwrap_or_default(),
        value: if render == Render::Icon {
            None
        } else {
            Some((shown.unwrap_or_else(|| UNKNOWN.to_owned()), alarm))
        },
        ..Content::default()
    }
}

/// Every limit with its use and the time until it starts over, or until it runs
/// out where that comes first.
fn claude(ctx: &Ctx) -> Content {
    let usage = ctx.store.claude.as_ref();
    let stale = usage.is_some_and(|usage| usage.stale);
    let now = Utc::now();
    let forecasts = ctx.config.widgets.claude.forecast;
    let lines = usage
        .and_then(|usage| usage.record.as_ref())
        .map(|record| {
            record
                .limits()
                .map(|(name, limit)| Line {
                    label: name.to_owned(),
                    note: forecasts
                        .then(|| forecast(limit, name, stale, now))
                        .flatten()
                        .or_else(|| until(limit.resets_at.as_deref(), now))
                        .unwrap_or_default(),
                    value: format!("{:.0}%", limit.percent),
                    level: level(limit.percent, &ctx.tokens.color.thresholds),
                    meter: Some(limit.percent / 100.0),
                })
                .collect()
        })
        .unwrap_or_default();
    Content {
        icon: CLAUDE,
        caption: if stale { "stale" } else { "Claude" }.to_owned(),
        alert: stale,
        lines,
        ..Content::default()
    }
}

impl System {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.max_height))?;
        let grid = container(ctx.compositor, ctx.px(size.width), ctx.px(size.max_height))?;
        root.Children()?.InsertAtTop(&grid)?;
        let mut page = Self {
            root,
            grid,
            rows: Default::default(),
            tiles: Vec::new(),
            open: None,
            grown: None,
            from: (0.0, 0.0, 0.0, 0.0),
            leaving: None,
            grown_height: 0.0,
        };
        page.update(ctx)?;
        Ok(page)
    }

    /// Draws, redraws or puts away the grown tile.
    fn grow(&mut self, ctx: &Ctx) -> Result<()> {
        let wanted = self
            .open
            .as_ref()
            .and_then(|(id, from)| Some((detail(ctx, id)?, *from)));
        let Some((detail, from)) = wanted else {
            // Clicked away, or what it showed is gone.
            self.open = None;
            if let Some(mut grown) = self.grown.take() {
                grown.leave(ctx, self.from)?;
                self.leaving = Some(grown);
                anim::ease(
                    &self.grid,
                    "Opacity",
                    None,
                    1.0,
                    ctx.tokens.motion.content.out_ms,
                    ctx.tokens.motion.content.in_ms,
                )?;
            }
            return Ok(());
        };
        self.grown_height = detail.height(ctx);
        if let Some(grown) = &mut self.grown {
            return grown.show(ctx, &detail);
        }
        if let Some(old) = self.leaving.take() {
            self.root.Children()?.Remove(&old.root)?;
        }
        let padding = ctx.px(ctx.tokens.island.padding);
        let width = ctx.px(ctx.tokens.size.expanded.width) - 2.0 * padding;
        self.from = from;
        let grown = Grown::new(ctx, from, (padding, padding), width, &detail)?;
        self.root.Children()?.InsertAtTop(&grown.root)?;
        anim::ease(
            &self.grid,
            "Opacity",
            None,
            0.0,
            0,
            ctx.tokens.motion.content.out_ms,
        )?;
        self.grown = Some(grown);
        Ok(())
    }

    fn lay_out(&mut self, ctx: &Ctx, rows: [Vec<Id>; 2]) -> Result<()> {
        self.grid.Children()?.RemoveAll()?;
        self.tiles.clear();
        let t = &ctx.tokens;
        let (padding, gap) = (ctx.px(t.island.padding), ctx.px(t.island.gap));
        let inner = ctx.px(t.size.expanded.width) - 2.0 * padding;
        let tall = if rows[1].is_empty() {
            // The indicator takes a gap, its dots and a gap at the bottom.
            ctx.px(t.size.expanded.min_height) - padding - 2.0 * gap - ctx.px(t.indicator.dot)
        } else {
            ctx.px(SHORT)
        };
        for (line, ids) in rows.iter().enumerate() {
            // The first row keeps its quarters; the second shares the width.
            let columns = if line == 0 { COLUMNS } else { ids.len() };
            if columns == 0 {
                continue;
            }
            let width = ((inner - (columns - 1) as f32 * gap) / columns as f32).floor();
            for (column, id) in ids.iter().enumerate() {
                let tile = Tile::new(ctx, width, tall)?;
                let x = padding + column as f32 * (width + gap);
                let y = padding + line as f32 * (tall + gap);
                place(&tile.root, x, y)?;
                self.grid.Children()?.InsertAtTop(&tile.root)?;
                self.tiles.push((id.clone(), tile, (x, y, width, tall)));
            }
        }
        self.rows = rows;
        Ok(())
    }
}

impl Page for System {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn height(&self, ctx: &Ctx) -> f32 {
        let t = &ctx.tokens;
        // The indicator takes a gap, its dots and a gap below the content.
        let around = t.island.padding + 2.0 * t.island.gap + t.indicator.dot;
        if self.grown.is_some() {
            return around + self.grown_height;
        }
        if self.rows[1].is_empty() {
            return t.size.expanded.min_height;
        }
        around + 2.0 * SHORT + t.island.gap
    }

    fn update(&mut self, ctx: &Ctx) -> Result<()> {
        let wanted = rows(ctx);
        if wanted != self.rows {
            self.lay_out(ctx, wanted)?;
        }
        for (id, tile, _) in &mut self.tiles {
            let content = content(ctx, id);
            tile.show(ctx, content)?;
        }
        self.grow(ctx)
    }

    fn touch(&self, ctx: &Ctx, x: f32, y: f32) -> Option<Spot> {
        if self.open.is_some() {
            // A click anywhere puts the grown tile back.
            let root = &self.grown.as_ref()?.root;
            let t = &ctx.tokens;
            let (padding, size) = (ctx.px(t.island.padding), root.Size().ok()?);
            let radius = ctx.px(t.radius.island_max - t.island.padding);
            let rect = (padding, padding, size.X, size.Y);
            return Some(Spot::new(rect, radius).with(root, (0.0, 0.0)));
        }
        let (id, tile, rect) = self
            .tiles
            .iter()
            .find(|(_, _, (left, top, width, height))| {
                x >= *left && x < left + width && y >= *top && y < top + height
            })?;
        // Script tiles have nothing more to show.
        detail(ctx, id)?;
        let t = &ctx.tokens;
        let radius = ctx.px(t.radius.island_max - t.island.padding);
        Some(Spot::new(*rect, radius).with(&tile.root, (0.0, 0.0)))
    }

    fn click(&mut self, ctx: &Ctx, button: Button, x: f32, y: f32) -> Option<Action> {
        if button != Button::Left {
            return None;
        }
        if self.open.take().is_some() {
            return Some(Action::Redraw);
        }
        let (id, _, rect) = self
            .tiles
            .iter()
            .find(|(_, _, (left, top, width, height))| {
                x >= *left && x < left + width && y >= *top && y < top + height
            })?;
        detail(ctx, id)?;
        self.open = Some((id.clone(), *rect));
        Some(Action::Redraw)
    }

    fn rest(&mut self) {
        self.open = None;
        // Gone at once: nobody sees it leave.
        for grown in [self.grown.take(), self.leaving.take()]
            .into_iter()
            .flatten()
        {
            if let Err(err) = self
                .root
                .Children()
                .and_then(|children| children.Remove(&grown.root))
            {
                log::warn!("detail: {err}");
            }
            if let Err(err) =
                anim::stop(&self.grid, "Opacity").and_then(|()| self.grid.SetOpacity(1.0))
            {
                log::warn!("detail: {err}");
            }
        }
    }

    fn tiles(&self) -> Vec<Visual> {
        self.tiles
            .iter()
            .filter_map(|(_, tile, _)| tile.visual().ok())
            .collect()
    }
}
