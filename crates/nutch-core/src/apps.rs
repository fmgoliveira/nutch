//! The Apps view: which windows count as open apps, as the taskbar would list
//! them, and how they are grouped into rows on each island.

use std::collections::HashMap;
use std::sync::Arc;

use crate::config::AppsView;
use crate::store::{Pixels, WorkspaceMonitor};

/// One open app window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenWindow {
    pub handle: isize,
    pub title: String,
    /// The device name of the monitor it is on, such as `\\.\DISPLAY1`.
    pub device: String,
    pub minimized: bool,
    pub icon: Option<Arc<Pixels>>,
}

/// The open windows, oldest first, and the one in front.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Apps {
    pub windows: Vec<OpenWindow>,
    pub active: Option<isize>,
}

/// What a window looks like to the filter. Gathered by the provider; deciding
/// is kept here so that it can be tested.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// A top-level window (its own root).
    pub top_level: bool,
    pub visible: bool,
    pub title: String,
    pub has_owner: bool,
    pub app_window: bool,
    pub tool_window: bool,
    pub no_activate: bool,
    /// The shell's `ITaskList_Deleted` property is set.
    pub deleted: bool,
    pub cloaked: bool,
    /// On no virtual desktop: a packaged app Windows preloaded and keeps
    /// hidden.
    pub on_no_desktop: bool,
    pub class: String,
    /// The executable's file name, such as `explorer.exe`.
    pub process: String,
}

/// Explorer's own surfaces: Start, search and the like.
const SHELL_CLASSES: [&str; 5] = [
    "ImmersiveBackgroundWindow",
    "SearchPane",
    "NativeHWNDHost",
    "Shell_CharmWindow",
    "ImmersiveLauncher",
];

/// Whether a window is one the taskbar would show. The rule YASB's taskbar
/// widget follows: top-level, titled and visible; no owner unless it asks to
/// be an app window; not a tool window or one that never takes the focus; not
/// removed from the taskbar. Cloaked windows stay, since komorebi cloaks the
/// windows of the workspaces it does not show, except packaged apps on no
/// virtual desktop, which Windows preloads and keeps hidden.
pub fn is_app(facts: &Facts) -> bool {
    let explorer = facts.process.eq_ignore_ascii_case("explorer.exe");
    let shell = explorer && SHELL_CLASSES.contains(&facts.class.as_str());
    let ghost = facts.cloaked
        && facts.on_no_desktop
        && facts
            .process
            .eq_ignore_ascii_case("ApplicationFrameHost.exe");
    facts.top_level
        && facts.visible
        && !facts.title.trim().is_empty()
        && (!facts.has_owner || facts.app_window)
        && (!facts.no_activate || facts.app_window)
        && !facts.tool_window
        && !facts.deleted
        && !shell
        && !ghost
}

/// Makes an icon premultiplied if it is not. The shell hands some icons over
/// with plain alpha, and drawn as premultiplied their transparent pixels,
/// often white, show as a pale square. Premultiplied pixels never have a
/// color above their alpha, so those are left as they are.
pub fn premultiplied(mut pixels: Pixels) -> Pixels {
    let (quads, _) = pixels.data.as_chunks_mut::<4>();
    let plain = quads
        .iter()
        .any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]);
    if plain {
        for pixel in quads {
            let alpha = u16::from(pixel[3]);
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
            }
        }
    }
    pixels
}

/// What a row is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Label {
    /// One of this monitor's workspaces, by name.
    Workspace(String),
    /// This monitor's windows, without workspaces.
    ThisMonitor,
    /// Another monitor, by its Windows display number when it has one.
    Monitor(Option<u32>),
    /// The windows the window manager does not tile.
    NotTiled,
}

impl Label {
    pub fn text(&self) -> String {
        match self {
            Label::Workspace(name) => format!("Workspace {name}"),
            Label::ThisMonitor => "This monitor".to_owned(),
            Label::Monitor(Some(number)) => format!("Monitor {number}"),
            Label::Monitor(None) => "Monitor".to_owned(),
            Label::NotTiled => "Not tiled".to_owned(),
        }
    }
}

/// One row of the view: a label and the handles of its windows, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub label: Label,
    pub windows: Vec<isize>,
}

/// The number Windows gives a display, read from its device name:
/// `\\.\DISPLAY2` is 2.
pub fn display_number(device: &str) -> Option<u32> {
    let digits = device.trim_end_matches(|c: char| c.is_ascii_digit());
    device[digits.len()..].parse().ok()
}

/// The rows of the island on `device`. `workspaces` are komorebi's, when it
/// runs: they decide which windows are tiled, on which monitor and workspace.
///
/// Every window shows on every island. This monitor's tiled windows are split
/// by workspace (or in one "This monitor" row), each other monitor has one row
/// in display order, and untiled windows have one row of their own. With that
/// row off, an untiled window on this monitor joins the workspace it is shown
/// over (the displayed one), or the "This monitor" row.
pub fn rows(
    apps: &Apps,
    device: &str,
    workspaces: Option<&[WorkspaceMonitor]>,
    options: &AppsView,
) -> Vec<Row> {
    // Where komorebi tiles each window: monitor and workspace.
    let mut tiled: HashMap<isize, (&str, &str)> = HashMap::new();
    for monitor in workspaces.unwrap_or_default() {
        for workspace in &monitor.workspaces {
            for &handle in &workspace.windows {
                tiled.insert(handle, (&monitor.device, &workspace.name));
            }
        }
    }
    let komorebi = workspaces.is_some();
    let windows = apps
        .windows
        .iter()
        .filter(|window| options.show_minimized || !window.minimized);
    let mut here: Vec<(&OpenWindow, Option<&str>)> = Vec::new();
    let mut elsewhere: Vec<(&str, isize)> = Vec::new();
    let mut untiled: Vec<isize> = Vec::new();
    for window in windows {
        match tiled.get(&window.handle) {
            Some((on, workspace)) if on.eq_ignore_ascii_case(device) => {
                here.push((window, Some(workspace)));
            }
            Some((on, _)) => elsewhere.push((on, window.handle)),
            None if komorebi && options.untiled_row => {
                if options.other_monitors || window.device.eq_ignore_ascii_case(device) {
                    untiled.push(window.handle);
                }
            }
            None if window.device.eq_ignore_ascii_case(device) => here.push((window, None)),
            None => elsewhere.push((&window.device, window.handle)),
        }
    }
    let mut rows = Vec::new();
    let this = workspaces
        .unwrap_or_default()
        .iter()
        .find(|monitor| monitor.device.eq_ignore_ascii_case(device));
    match this.filter(|_| options.group_by_workspace) {
        Some(monitor) => {
            let shown = monitor
                .workspaces
                .iter()
                .find(|w| w.displayed)
                .map(|w| w.name.as_str());
            for workspace in &monitor.workspaces {
                let windows: Vec<isize> = here
                    .iter()
                    .filter(|(_, on)| {
                        on.map_or(Some(workspace.name.as_str()) == shown, |on| {
                            on == workspace.name
                        })
                    })
                    .map(|(window, _)| window.handle)
                    .collect();
                if !windows.is_empty() {
                    rows.push(Row {
                        label: Label::Workspace(workspace.name.clone()),
                        windows,
                    });
                }
            }
        }
        None => {
            let windows: Vec<isize> = here.iter().map(|(window, _)| window.handle).collect();
            if !windows.is_empty() {
                rows.push(Row {
                    label: Label::ThisMonitor,
                    windows,
                });
            }
        }
    }
    if options.other_monitors {
        let mut monitors: Vec<&str> = Vec::new();
        for (on, _) in &elsewhere {
            if !monitors.iter().any(|m| m.eq_ignore_ascii_case(on)) {
                monitors.push(on);
            }
        }
        monitors.sort_by_key(|m| {
            (
                display_number(m).unwrap_or(u32::MAX),
                m.to_ascii_uppercase(),
            )
        });
        for monitor in monitors {
            rows.push(Row {
                label: Label::Monitor(display_number(monitor)),
                windows: elsewhere
                    .iter()
                    .filter(|(on, _)| on.eq_ignore_ascii_case(monitor))
                    .map(|(_, handle)| *handle)
                    .collect(),
            });
        }
    }
    if !untiled.is_empty() {
        rows.push(Row {
            label: Label::NotTiled,
            windows: untiled,
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Workspace;

    fn app() -> Facts {
        Facts {
            top_level: true,
            visible: true,
            title: "Document - Editor".into(),
            class: "EditorWindow".into(),
            process: "editor.exe".into(),
            ..Facts::default()
        }
    }

    #[test]
    fn a_plain_app_window_counts() {
        assert!(is_app(&app()));
    }

    #[test]
    fn windows_the_taskbar_leaves_out() {
        let cases = [
            Facts {
                top_level: false,
                ..app()
            },
            Facts {
                visible: false,
                ..app()
            },
            Facts {
                title: "  ".into(),
                ..app()
            },
            Facts {
                has_owner: true,
                ..app()
            },
            Facts {
                no_activate: true,
                ..app()
            },
            Facts {
                tool_window: true,
                ..app()
            },
            Facts {
                deleted: true,
                ..app()
            },
            Facts {
                class: "SearchPane".into(),
                process: "explorer.exe".into(),
                ..app()
            },
        ];
        for facts in cases {
            assert!(!is_app(&facts), "{facts:?}");
        }
    }

    #[test]
    fn an_app_window_flag_overrides_an_owner_or_no_activate() {
        assert!(is_app(&Facts {
            has_owner: true,
            app_window: true,
            ..app()
        }));
        assert!(is_app(&Facts {
            no_activate: true,
            app_window: true,
            ..app()
        }));
        // But not a tool window.
        assert!(!is_app(&Facts {
            app_window: true,
            tool_window: true,
            ..app()
        }));
    }

    #[test]
    fn shell_classes_are_left_out_only_for_explorer() {
        assert!(is_app(&Facts {
            class: "SearchPane".into(),
            ..app()
        }));
    }

    #[test]
    fn cloaked_windows_stay_but_preloaded_packaged_apps_do_not() {
        // Komorebi's hidden workspaces, or another virtual desktop.
        assert!(is_app(&Facts {
            cloaked: true,
            ..app()
        }));
        let frame = Facts {
            process: "ApplicationFrameHost.exe".into(),
            class: "ApplicationFrameWindow".into(),
            cloaked: true,
            ..app()
        };
        assert!(is_app(&frame));
        assert!(!is_app(&Facts {
            on_no_desktop: true,
            ..frame
        }));
    }

    fn pixels(data: &[[u8; 4]]) -> Pixels {
        Pixels {
            width: data.len() as u32,
            height: 1,
            data: data.concat(),
        }
    }

    #[test]
    fn plain_alpha_icons_are_premultiplied() {
        // A transparent white pixel and a half-transparent one.
        let icon = premultiplied(pixels(&[[255, 255, 255, 0], [200, 100, 50, 128]]));
        assert_eq!(icon.data, [0, 0, 0, 0, 100, 50, 25, 128]);
    }

    #[test]
    fn premultiplied_icons_are_left_alone() {
        let data = [[0, 0, 0, 0], [100, 50, 25, 128], [255, 10, 20, 255]];
        assert_eq!(premultiplied(pixels(&data)), pixels(&data));
    }

    #[test]
    fn display_numbers() {
        assert_eq!(display_number(r"\\.\DISPLAY1"), Some(1));
        assert_eq!(display_number(r"\\.\DISPLAY12"), Some(12));
        assert_eq!(display_number("DISPLAY3"), Some(3));
        assert_eq!(display_number(r"\\.\DISPLAY"), None);
        assert_eq!(display_number(""), None);
    }

    #[test]
    fn labels() {
        assert_eq!(Label::Workspace("2".into()).text(), "Workspace 2");
        assert_eq!(Label::Monitor(Some(2)).text(), "Monitor 2");
        assert_eq!(Label::Monitor(None).text(), "Monitor");
        assert_eq!(Label::ThisMonitor.text(), "This monitor");
        assert_eq!(Label::NotTiled.text(), "Not tiled");
    }

    const ONE: &str = r"\\.\DISPLAY1";
    const TWO: &str = r"\\.\DISPLAY2";
    const THREE: &str = r"\\.\DISPLAY3";

    fn window(handle: isize, device: &str) -> OpenWindow {
        OpenWindow {
            handle,
            title: format!("Window {handle}"),
            device: device.into(),
            minimized: false,
            icon: None,
        }
    }

    fn workspace(name: &str, displayed: bool, windows: &[isize]) -> Workspace {
        Workspace {
            name: name.into(),
            displayed,
            focused: false,
            empty: windows.is_empty(),
            windows: windows.to_vec(),
        }
    }

    /// Monitor 1 with workspaces 1 (shown, windows 1 and 2), 2 (empty) and 3
    /// (window 3); monitor 2 with workspaces 1 (window 4) and 4 (window 5,
    /// minimized). Windows 6 (on monitor 1) and 7 (on monitor 2) are untiled.
    fn setup() -> (Apps, Vec<WorkspaceMonitor>) {
        let mut windows: Vec<OpenWindow> = [(1, ONE), (2, ONE), (3, ONE), (4, TWO), (5, TWO)]
            .into_iter()
            .map(|(handle, device)| window(handle, device))
            .collect();
        windows[4].minimized = true;
        windows.push(window(6, ONE));
        windows.push(window(7, TWO));
        let monitors = vec![
            WorkspaceMonitor {
                device: ONE.into(),
                workspaces: vec![
                    workspace("1", true, &[1, 2]),
                    workspace("2", false, &[]),
                    workspace("3", false, &[3]),
                ],
            },
            WorkspaceMonitor {
                device: TWO.into(),
                workspaces: vec![workspace("1", false, &[4]), workspace("4", true, &[5])],
            },
        ];
        (
            Apps {
                windows,
                active: Some(6),
            },
            monitors,
        )
    }

    fn options() -> AppsView {
        AppsView::default()
    }

    fn row(label: Label, windows: &[isize]) -> Row {
        Row {
            label,
            windows: windows.to_vec(),
        }
    }

    #[test]
    fn this_monitor_by_workspace_the_others_by_monitor_then_untiled() {
        let (apps, monitors) = setup();
        assert_eq!(
            rows(&apps, ONE, Some(&monitors), &options()),
            [
                row(Label::Workspace("1".into()), &[1, 2]),
                row(Label::Workspace("3".into()), &[3]),
                row(Label::Monitor(Some(2)), &[4, 5]),
                row(Label::NotTiled, &[6, 7]),
            ]
        );
        // The other island lists the same windows from its side.
        assert_eq!(
            rows(&apps, TWO, Some(&monitors), &options()),
            [
                row(Label::Workspace("1".into()), &[4]),
                row(Label::Workspace("4".into()), &[5]),
                row(Label::Monitor(Some(1)), &[1, 2, 3]),
                row(Label::NotTiled, &[6, 7]),
            ]
        );
    }

    #[test]
    fn without_grouping_this_monitor_is_one_row() {
        let (apps, monitors) = setup();
        let options = AppsView {
            group_by_workspace: false,
            ..options()
        };
        assert_eq!(
            rows(&apps, ONE, Some(&monitors), &options),
            [
                row(Label::ThisMonitor, &[1, 2, 3]),
                row(Label::Monitor(Some(2)), &[4, 5]),
                row(Label::NotTiled, &[6, 7]),
            ]
        );
    }

    #[test]
    fn without_other_monitors_only_this_ones_windows() {
        let (apps, monitors) = setup();
        let options = AppsView {
            other_monitors: false,
            ..options()
        };
        assert_eq!(
            rows(&apps, ONE, Some(&monitors), &options),
            [
                row(Label::Workspace("1".into()), &[1, 2]),
                row(Label::Workspace("3".into()), &[3]),
                row(Label::NotTiled, &[6]),
            ]
        );
    }

    #[test]
    fn without_the_untiled_row_they_sit_with_their_monitor() {
        let (apps, monitors) = setup();
        let options = AppsView {
            untiled_row: false,
            ..options()
        };
        // Window 6 joins the workspace shown on monitor 1, window 7 the row
        // of monitor 2.
        assert_eq!(
            rows(&apps, ONE, Some(&monitors), &options),
            [
                row(Label::Workspace("1".into()), &[1, 2, 6]),
                row(Label::Workspace("3".into()), &[3]),
                row(Label::Monitor(Some(2)), &[4, 5, 7]),
            ]
        );
    }

    #[test]
    fn minimized_windows_can_be_left_out() {
        let (apps, monitors) = setup();
        let options = AppsView {
            show_minimized: false,
            ..options()
        };
        let rows = rows(&apps, TWO, Some(&monitors), &options);
        assert!(!rows.iter().any(|row| row.windows.contains(&5)));
        assert!(!rows.contains(&row(Label::Workspace("4".into()), &[])));
    }

    #[test]
    fn without_komorebi_one_row_per_monitor_in_display_order() {
        let (apps, _) = setup();
        let mut apps = apps;
        apps.windows.push(window(8, THREE));
        apps.windows.insert(0, window(9, THREE));
        assert_eq!(
            rows(&apps, TWO, None, &options()),
            [
                row(Label::ThisMonitor, &[4, 5, 7]),
                row(Label::Monitor(Some(1)), &[1, 2, 3, 6]),
                row(Label::Monitor(Some(3)), &[9, 8]),
            ]
        );
    }

    #[test]
    fn nothing_open_means_no_rows() {
        let (_, monitors) = setup();
        assert!(rows(&Apps::default(), ONE, Some(&monitors), &options()).is_empty());
    }
}
