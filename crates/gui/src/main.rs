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
        .with_inner_size(settings.window.size())
        .with_min_inner_size(Window::MIN.size());
    // The window controls sit in the toolbar, which also moves the window.
    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_title_shown(false)
        .with_titlebar_shown(false);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "airc",
        options,
        Box::new(move |cc| {
            Ok(Box::new(Native {
                chat: Chat::connect(&cc.egui_ctx, paths.clone()),
                paths,
                saved: settings,
                window: settings.window,
            }))
        }),
    )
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
}

impl eframe::App for Native {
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
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        if Settings::newer(&self.paths).is_some() {
            return;
        }
        // The profile window may have changed the preferences since start.
        let current = Settings::load(&self.paths).unwrap_or(self.saved);
        let settings = Settings {
            window: self.window,
            ..current
        };
        if settings != current
            && let Err(error) = settings.save(&self.paths)
        {
            eprintln!("airc-gui: {error}");
        }
    }
}
