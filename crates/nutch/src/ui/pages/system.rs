//! The System view: a row of four stat tiles, and a second row for the ones
//! that exist.

use chrono::Utc;
use nutch_core::claude::until;
use nutch_core::config::{Render, View};
use nutch_core::stats::{Level, gigabytes, level};
use nutch_core::traffic::short;
use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::Result;

use super::Page;
use super::tile::{Content, Line, Spark, Tile};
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
    /// The tiles of each row, as last laid out.
    rows: [Vec<Id>; 2],
    tiles: Vec<(Id, Tile)>,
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
                Some((down, up)) => (short(down), format!("\u{2191} {}", short(up))),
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
                let memory = gigabytes(gpu.sample.used, gpu.sample.total);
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

/// Every limit with its use and the time until it starts over.
fn claude(ctx: &Ctx) -> Content {
    let usage = ctx.store.claude.as_ref();
    let stale = usage.is_some_and(|usage| usage.stale);
    let now = Utc::now();
    let lines = usage
        .and_then(|usage| usage.record.as_ref())
        .map(|record| {
            record
                .limits()
                .map(|(name, limit)| {
                    let percent = format!("{:.0}%", limit.percent);
                    let value = match until(limit.resets_at.as_deref(), now) {
                        Some(left) => format!("{percent} \u{b7} {left}"),
                        None => percent,
                    };
                    Line {
                        label: name.to_owned(),
                        value,
                        level: level(limit.percent, &ctx.tokens.color.thresholds),
                        meter: None,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Content {
        icon: CLAUDE,
        caption: if stale {
            "stale".to_owned()
        } else {
            String::new()
        },
        alert: stale,
        lines,
        ..Content::default()
    }
}

impl System {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.max_height))?;
        let mut page = Self {
            root,
            rows: Default::default(),
            tiles: Vec::new(),
        };
        page.update(ctx)?;
        Ok(page)
    }

    fn lay_out(&mut self, ctx: &Ctx, rows: [Vec<Id>; 2]) -> Result<()> {
        self.root.Children()?.RemoveAll()?;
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
                place(
                    &tile.root,
                    padding + column as f32 * (width + gap),
                    padding + line as f32 * (tall + gap),
                )?;
                self.root.Children()?.InsertAtTop(&tile.root)?;
                self.tiles.push((id.clone(), tile));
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
        if self.rows[1].is_empty() {
            return t.size.expanded.min_height;
        }
        t.island.padding + 2.0 * SHORT + 3.0 * t.island.gap + t.indicator.dot
    }

    fn update(&mut self, ctx: &Ctx) -> Result<()> {
        let wanted = rows(ctx);
        if wanted != self.rows {
            self.lay_out(ctx, wanted)?;
        }
        for (id, tile) in &mut self.tiles {
            let content = content(ctx, id);
            tile.show(ctx, content)?;
        }
        Ok(())
    }

    fn tiles(&self) -> Vec<Visual> {
        self.tiles
            .iter()
            .filter_map(|(_, tile)| tile.visual().ok())
            .collect()
    }
}
