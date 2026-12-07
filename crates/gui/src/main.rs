//! Native launcher for the airc daemon client.

use airc_daemon::state::Paths;
use airc_gui::Chat;
use airc_gui::settings::{Settings, Window};

fn main() -> eframe::Result {
    let mut args = std::env::args_os().skip(1);
    let explicit = match args.next().as_deref().and_then(|arg| arg.to_str()) {
        Some("--state-dir") => args.next().map(std::path::PathBuf::from).or_else(usage),
        Some("-h" | "--help") => {
            println!("Usage: airc-gui [--state-dir DIR]");
            return Ok(());
        }
        None if std::env::args_os().count() == 1 => None,
        _ => usage(),
    };
    if args.next().is_some() {
        usage::<()>();
    }

    let paths = Paths::resolve(explicit).unwrap_or_else(|error| fail(&error));
    let settings = Settings::load(&paths).unwrap_or_else(|error| fail(&error));
    if let Some(version) = Settings::newer(&paths) {
        eprintln!(
            "airc-gui: {} is version {version}, written by a newer build; using the defaults and \
             leaving the file unchanged",
            paths.gui_settings().display()
        );
    }
    let viewport = egui::ViewportBuilder::default()
        .with_title("AiRC")
        .with_inner_size(settings.window.size())
        .with_min_inner_size(Window::MIN.size())
        .with_icon(icon());
    // The window controls sit in the toolbar, which also moves the window.
    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_title_shown(false)
        .with_titlebar_shown(false);
    let options = eframe::NativeOptions {
        viewport,
        // Metal on macOS; OpenGL, which needs no Vulkan or Direct3D 12,
        // elsewhere.
        #[cfg(target_os = "macos")]
        renderer: eframe::Renderer::Wgpu,
        #[cfg(not(target_os = "macos"))]
        renderer: eframe::Renderer::Glow,
        #[cfg(target_os = "macos")]
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            surface: eframe::egui_wgpu::SurfaceConfig::LOW_LATENCY,
            ..Default::default()
        },
        ..Default::default()
    };
    eframe::run_native(
        "airc",
        options,
        Box::new(move |cc| {
            Ok(Box::new(Native {
                chat: Chat::connect(&cc.egui_ctx, paths.clone()),
                paths,
                window: settings.window,
                saved: settings,
                frames: std::env::var_os("AIRC_GUI_FRAMES").map(|_| FrameCount {
                    since: std::time::Instant::now(),
                    frames: 0,
                    causes: Default::default(),
                }),
                last_frame: None,
            }))
        }),
    )
}

/// The icon of the window and, on macOS, of the Dock. Without it eframe
/// shows its own, even in the bundle.
fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon/airc-512.png"))
        .expect("the bundled icon is a valid PNG")
}

fn fail<T>(error: &dyn std::fmt::Display) -> T {
    eprintln!("airc-gui: {error}");
    std::process::exit(1)
}

fn usage<T>() -> T {
    eprintln!("Usage: airc-gui [--state-dir DIR]");
    std::process::exit(2)
}

struct Native {
    chat: Chat,
    paths: Paths,
    /// The settings as `gui.yaml` holds them.
    saved: Settings,
    /// Size of the window when it last was neither maximized nor full
    /// screen.
    window: Window,
    /// Frames drawn since the last report, with `AIRC_GUI_FRAMES` set.
    frames: Option<FrameCount>,
    /// When the last frame began.
    last_frame: Option<std::time::Instant>,
}

/// Shortest time between the starts of two frames: at most 120 a second,
/// whatever the display's refresh rate.
const FRAME_INTERVAL: std::time::Duration = std::time::Duration::from_nanos(1_000_000_000 / 120);

/// How long a frame must wait to begin `FRAME_INTERVAL` after the last.
fn frame_wait(since_last: Option<std::time::Duration>) -> std::time::Duration {
    since_last.map_or(std::time::Duration::ZERO, |elapsed| {
        FRAME_INTERVAL.saturating_sub(elapsed)
    })
}

/// Counts drawn frames and what asked for them, and reports both on
/// stderr every ten seconds.
struct FrameCount {
    since: std::time::Instant,
    frames: u64,
    causes: std::collections::BTreeMap<String, u64>,
}

impl FrameCount {
    const PERIOD: std::time::Duration = std::time::Duration::from_secs(10);

    fn tick(&mut self, ctx: &egui::Context) {
        self.frames += 1;
        if std::env::var("AIRC_GUI_FRAMES").as_deref() == Ok("verbose") {
            eprintln!(
                "frame {:.3} {:?}",
                self.since.elapsed().as_secs_f64(),
                ctx.repaint_causes()
                    .iter()
                    .map(|cause| format!("{}:{}", cause.file, cause.line))
                    .collect::<Vec<_>>()
            );
        }
        for cause in ctx.repaint_causes() {
            *self
                .causes
                .entry(format!("{}:{} {}", cause.file, cause.line, cause.reason))
                .or_default() += 1;
        }
        let elapsed = self.since.elapsed();
        if elapsed >= Self::PERIOD {
            eprintln!(
                "airc-gui: {} frames in {:.1} s",
                self.frames,
                elapsed.as_secs_f64()
            );
            let mut causes: Vec<_> = std::mem::take(&mut self.causes).into_iter().collect();
            causes.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
            for (cause, count) in causes.iter().take(6) {
                eprintln!("airc-gui:   {count:>5} {cause}");
            }
            self.frames = 0;
            self.since = std::time::Instant::now();
        }
    }
}

impl Native {
    /// Writes the window size to `gui.yaml` when it changed.
    fn save(&mut self) {
        if Settings::newer(&self.paths).is_some() {
            return;
        }
        // The profile window may have changed the preferences since start.
        let current = Settings::load(&self.paths).unwrap_or_else(|_| self.saved.clone());
        let settings = Settings {
            window: self.window,
            ..current.clone()
        };
        if settings != current
            && let Err(error) = settings.save(&self.paths)
        {
            eprintln!("airc-gui: {error}");
        }
    }
}

impl eframe::App for Native {
    /// Runs before each frame and, while the window is hidden, in place of
    /// it.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let visible = ctx.input(|input| {
            let viewport = input.viewport();
            viewport.minimized != Some(true) && viewport.occluded != Some(true)
        });
        self.chat.set_visible(visible);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let wait = frame_wait(self.last_frame.map(|last| last.elapsed()));
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        self.last_frame = Some(std::time::Instant::now());
        let size = ui.input(|input| {
            let viewport = input.viewport();
            let filled = viewport.maximized == Some(true) || viewport.fullscreen == Some(true);
            viewport
                .inner_rect
                .filter(|_| !filled)
                .map(|rect| rect.size())
        });
        if let Some(size) = size {
            self.window = Window::of([size.x, size.y]);
        }
        self.chat.show(ui);
        if let Some(frames) = &mut self.frames {
            frames.tick(ui.ctx());
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save();
    }

    #[cfg(target_os = "macos")]
    fn on_exit(&mut self) {
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn icon_is_square() {
        let icon = icon();
        assert_eq!((icon.width, icon.height), (512, 512));
    }

    #[test]
    fn frames_begin_at_most_120_times_a_second() {
        assert_eq!(frame_wait(None), Duration::ZERO);
        assert_eq!(frame_wait(Some(Duration::from_millis(20))), Duration::ZERO);
        assert_eq!(
            frame_wait(Some(Duration::from_millis(2))),
            FRAME_INTERVAL - Duration::from_millis(2)
        );
        assert!(FRAME_INTERVAL >= Duration::from_micros(8_333));
    }
}
