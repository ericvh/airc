//! Native launcher for the airc daemon client.

use airc_gui::Chat;
use airc_gui::settings::{Settings, Window};
use airc_state::Paths;
use airc_state::settings::SettingsFile;

#[cfg(target_os = "macos")]
mod native_menu;

const USAGE: &str = "Usage: airc-gui [--state-dir DIR | --version]";

fn main() -> eframe::Result {
    let mut args = std::env::args_os().skip(1);
    let explicit = match args.next().as_deref().and_then(|arg| arg.to_str()) {
        Some("--state-dir") => args.next().map(std::path::PathBuf::from).or_else(usage),
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("AiRC {}", airc_proto::BUILD_VERSION);
            return Ok(());
        }
        None if std::env::args_os().count() == 1 => None,
        _ => usage(),
    };
    if args.next().is_some() {
        usage::<()>();
    }

    let paths = Paths::resolve(explicit).unwrap_or_else(|error| fail(&error));
    let settings = Settings::open(&paths).unwrap_or_else(|error| fail(&error));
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
        #[cfg(target_os = "macos")]
        event_loop_builder: Some(Box::new(|builder| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_default_menu(false);
        })),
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
                chat: Chat::connect_with_settings(&cc.egui_ctx, paths.clone(), &settings),
                paths,
                #[cfg(target_os = "macos")]
                menus: native_menu::Menus::install(&cc.egui_ctx)?,
                window: settings.window,
                frames: std::env::var_os("AIRC_GUI_FRAMES").map(|_| FrameCount {
                    since: std::time::Instant::now(),
                    frames: 0,
                    causes: Default::default(),
                }),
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
    eprintln!("{USAGE}");
    std::process::exit(2)
}

struct Native {
    chat: Chat,
    paths: Paths,
    #[cfg(target_os = "macos")]
    menus: native_menu::Menus,
    /// Size of the window when it last was neither maximized nor full
    /// screen.
    window: Window,
    /// Frames drawn since the last report, with `AIRC_GUI_FRAMES` set.
    frames: Option<FrameCount>,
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
        if let Err(error) = Settings::update(&self.paths, |settings| settings.window = self.window)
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
        self.chat.logic();
    }

    #[cfg(target_os = "macos")]
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        self.menus.dispatch(&mut self.chat, input);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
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
        #[cfg(target_os = "macos")]
        self.menus.sync(&self.chat);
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

    #[test]
    fn icon_is_square() {
        let icon = icon();
        assert_eq!((icon.width, icon.height), (512, 512));
    }
}
