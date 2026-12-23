//! What replacing the island's drawing leaves behind, as every change of a
//! setting does. One way per run, so that each starts from a fresh process:
//!
//! - `device`: only the drawing device, made and dropped;
//! - `island`: windows and islands on one device that stays;
//! - `both`: a new device and new islands, as the app does it;
//! - `closed`: the same, with the old ones closed and not only dropped.
//!
//! The windows are off the screen.

use std::time::{Duration, Instant};

use nutch_core::shape::{Target, Variant};
use nutch_core::text::TypeToken;
use nutch_core::tokens::Rgb;
use nutch_render::draw::{Accents, Panel};
use nutch_render::graphics::Graphics;
use nutch_render::island::Island;
use nutch_render::layer::Layer;
use nutch_render::text::{TextEngine, TextVisual};
use nutch_render::{anim, glass};
use windows::System::DispatcherQueueController;
use windows::UI::Composition::Compositor;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{BOOL, Interface, Result, w};

const ROUNDS: usize = 20;
/// As many as there are monitors on the machine this was written for.
const ISLANDS: usize = 2;
const TEXTS: usize = 60;
const WHITE: Rgb = Rgb(0x00FF_FFFF);

fn private_mib() -> f64 {
    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    // SAFETY: the structure is passed with its size.
    let _ = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(),
            size_of_val(&memory) as u32,
        )
    };
    memory.PrivateUsage as f64 / 1_048_576.0
}

fn report(what: &str) {
    let mut handles = 0;
    // SAFETY: a valid out pointer.
    let _ = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut handles) };
    println!(
        "{what:<14} {:>7.2} MiB private, {handles} handles",
        private_mib()
    );
}

fn pump(time: Duration) {
    let until = Instant::now() + time;
    let mut message = MSG::default();
    while Instant::now() < until {
        // SAFETY: a plain message loop on this thread.
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            // SAFETY: dispatches the message just retrieved.
            unsafe { DispatchMessageW(&message) };
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

struct Paint {
    noise: windows::UI::Composition::CompositionDrawingSurface,
    graphics: Graphics,
    text: TextEngine,
    accents: Accents,
}

impl Paint {
    fn new(compositor: &Compositor) -> Result<Self> {
        let graphics = Graphics::new(compositor)?;
        Ok(Self {
            noise: glass::noise_surface(&graphics)?,
            graphics,
            text: TextEngine::new()?,
            accents: Accents::new(compositor)?,
        })
    }

    fn close(&self) -> Result<()> {
        self.noise.Close()?;
        self.graphics.composition_device().Close()
    }
}

/// Field order is drop order.
struct Shown {
    _texts: Vec<TextVisual>,
    _panels: Vec<Panel>,
    _layers: Vec<Layer>,
    island: Island,
    target: DesktopWindowTarget,
    window: HWND,
}

impl Drop for Shown {
    fn drop(&mut self) {
        // SAFETY: our own window, destroyed once.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

impl Shown {
    fn new(compositor: &Compositor, paint: &Paint, round: usize) -> Result<Self> {
        let (width, height) = (900, 500);
        // SAFETY: the class is registered; every pointer outlives its call.
        let (window, target) = unsafe {
            let window = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("NutchRebuildMemory"),
                w!("Nutch"),
                WS_POPUP,
                -20000,
                -20000,
                width,
                height,
                None,
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?;
            let on = BOOL::from(true);
            DwmSetWindowAttribute(
                window,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                (&raw const on).cast(),
                size_of::<BOOL>() as u32,
            )?;
            let interop: ICompositorDesktopInterop = compositor.cast()?;
            (window, interop.CreateDesktopWindowTarget(window, true)?)
        };
        let acrylic = glass::acrylic(compositor, &paint.noise, 1.0)?;
        let size = Target {
            width: 300.0,
            height: 36.0,
            radius: 18.0,
        };
        let island = Island::new(
            compositor,
            width as f32,
            1.0,
            size,
            Variant::Pill,
            Some(&acrylic),
        )?;
        island.set_acrylic(true, false)?;
        target.SetRoot(island.visual())?;
        let mut layers = Vec::new();
        for _ in 0..4 {
            layers.push(Layer::new(compositor, island.content())?);
        }
        let (mut texts, mut panels) = (Vec::new(), Vec::new());
        for index in 0..TEXTS {
            let content = layers[index % 4].content().Children()?;
            let mut text = TextVisual::new(compositor)?;
            text.set(
                &paint.graphics,
                &paint.text,
                &format!("Text {index} of round {round}"),
                TypeToken::Body,
                WHITE,
                1.0,
                96,
            )?;
            content.InsertAtTop(text.visual())?;
            texts.push(text);
            let panel = Panel::new(compositor, 40.0, 20.0, 6.0, WHITE, 0.1)?;
            panel.fill_with(&paint.accents.soft)?;
            content.InsertAtBottom(&panel.visual)?;
            panels.push(panel);
        }
        layers[0].show((900.0, 500.0), (450.0, 18.0), 1.0)?;
        anim::ease(island.visual(), "Opacity", Some(0.0), 1.0, 0, 100)?;
        // SAFETY: our own window.
        let _ = unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
        Ok(Self {
            _texts: texts,
            _panels: panels,
            _layers: layers,
            island,
            target,
            window,
        })
    }

    fn close(&self) -> Result<()> {
        self.island.visual().Close()?;
        self.target.Close()
    }
}

fn islands(compositor: &Compositor, paint: &Paint, round: usize) -> Result<Vec<Shown>> {
    (0..ISLANDS)
        .map(|_| Shown::new(compositor, paint, round))
        .collect()
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: passes on what the system sent.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn queue() -> Result<DispatcherQueueController> {
    // SAFETY: the structures are initialized; the procedure is static.
    unsafe {
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: w!("NutchRebuildMemory"),
            ..Default::default()
        });
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })
    }
}

fn main() -> Result<()> {
    let way = std::env::args().nth(1).unwrap_or_else(|| "both".into());
    let _queue = queue()?;
    let compositor = Compositor::new()?;
    report(&format!("{way}: start"));
    let mut paint = Paint::new(&compositor)?;
    let mut shown = match way.as_str() {
        "device" => Vec::new(),
        _ => islands(&compositor, &paint, 0)?,
    };
    pump(Duration::from_secs(1));
    report("round 0");
    for round in 1..=ROUNDS {
        if way == "closed" {
            for island in &shown {
                island.close()?;
            }
            paint.close()?;
        }
        shown.clear();
        if way != "island" {
            paint = Paint::new(&compositor)?;
        }
        if way != "device" {
            shown = islands(&compositor, &paint, round)?;
        }
        pump(Duration::from_millis(700));
        if [1, 2, 5, 10, 15, 20].contains(&round) {
            report(&format!("round {round}"));
        }
    }
    pump(Duration::from_secs(10));
    report("10 s later");
    Ok(())
}
