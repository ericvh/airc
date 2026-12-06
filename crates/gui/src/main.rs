//! Native launcher for the airc daemon client.

use airc_daemon::state::Paths;
use airc_gui::Chat;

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

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([650.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native(
        "airc",
        options,
        Box::new(move |cc| {
            Ok(Box::new(Native(Chat::connect(
                &cc.egui_ctx,
                Paths::resolve(explicit),
            ))))
        }),
    )
}

fn usage<T>() -> T {
    eprintln!("Usage: airc-gui [--state-dir DIR]");
    std::process::exit(2)
}

struct Native(Chat);

impl eframe::App for Native {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.0.show(ctx);
    }
}
