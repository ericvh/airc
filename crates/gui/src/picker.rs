//! Native file and folder choosers that do not block the event loop.
//!
//! A blocking chooser runs a nested event loop inside the frame that opens it.
//! On macOS winit then receives events while it still handles the frame's own
//! event, and aborts the process. A [`Pending`] chooser opens as a sheet on the
//! window and returns at once; a thread waits for the choice, sends it, and
//! asks for a repaint, and the frame that follows reads it with
//! [`Pending::poll`].

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use egui::Context;

/// A chooser that is open.
pub(crate) struct Pending(Receiver<Option<PathBuf>>);

impl Pending {
    /// Opens a chooser for one image file. `None` when this build has no
    /// native choosers.
    pub fn image(ctx: &Context) -> Option<Self> {
        native::image(ctx)
    }

    /// Opens a chooser for one file.
    pub fn file(ctx: &Context) -> Option<Self> {
        Self::file_named(ctx, "Attach file")
    }

    /// Chooses where to save an original attachment.
    pub fn save(ctx: &Context) -> Option<Self> {
        Self::save_named(ctx, "Save original attachment")
    }

    /// Chooses a file with a title describing the requested input.
    pub fn file_named(ctx: &Context, title: &str) -> Option<Self> {
        #[cfg(test)]
        if let Some(pending) = Self::preselected(ctx) {
            return Some(pending);
        }
        native::file(ctx, title)
    }

    /// Chooses a destination for a file exported by the desktop.
    pub fn save_named(ctx: &Context, title: &str) -> Option<Self> {
        #[cfg(test)]
        if let Some(pending) = Self::preselected(ctx) {
            return Some(pending);
        }
        native::save(ctx, title)
    }

    /// Opens a chooser for one folder. `None` when this build has no native
    /// choosers.
    pub fn folder(ctx: &Context) -> Option<Self> {
        native::folder(ctx)
    }

    /// `None` while the chooser is open. Once it closes, the chosen path, or
    /// `Some(None)` when it was cancelled.
    pub fn poll(&self) -> Option<Option<PathBuf>> {
        match self.0.try_recv() {
            Ok(choice) => Some(choice),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(None),
        }
    }

    #[cfg(test)]
    pub(crate) fn choose_next(ctx: &Context, path: PathBuf) {
        ctx.data_mut(|data| data.insert_temp(egui::Id::unique("next-file-choice"), path));
    }

    #[cfg(test)]
    fn preselected(ctx: &Context) -> Option<Self> {
        ctx.data_mut(|data| {
            let id = egui::Id::unique("next-file-choice");
            let path = data.get_temp::<PathBuf>(id)?;
            data.remove::<PathBuf>(id);
            Some(Self::chosen(path))
        })
    }

    #[cfg(test)]
    pub(crate) fn chosen(path: PathBuf) -> Self {
        let (sender, receiver) = std::sync::mpsc::channel();
        sender.send(Some(path)).unwrap();
        Self(receiver)
    }
}

#[cfg(feature = "native")]
mod native {
    use std::future::Future;
    use std::sync::mpsc;
    use std::thread;

    use egui::Context;
    use image::ImageFormat;
    use rfd::{AsyncFileDialog, FileHandle};

    use super::Pending;

    pub(super) fn image(ctx: &Context) -> Option<Pending> {
        // The extensions of the formats this build decodes.
        let extensions: Vec<&str> = ImageFormat::all()
            .filter(ImageFormat::reading_enabled)
            .flat_map(ImageFormat::extensions_str)
            .copied()
            .collect();
        let dialog = AsyncFileDialog::new()
            .set_title("Choose an image")
            .add_filter("Images", &extensions)
            .pick_file();
        Some(wait(ctx, dialog))
    }

    pub(super) fn file(ctx: &Context, title: &str) -> Option<Pending> {
        Some(wait(
            ctx,
            AsyncFileDialog::new().set_title(title).pick_file(),
        ))
    }

    pub(super) fn save(ctx: &Context, title: &str) -> Option<Pending> {
        Some(wait(
            ctx,
            AsyncFileDialog::new().set_title(title).save_file(),
        ))
    }

    pub(super) fn folder(ctx: &Context) -> Option<Pending> {
        Some(wait(ctx, AsyncFileDialog::new().pick_folder()))
    }

    /// Waits for `dialog` on its own thread. The dialog was already opened on
    /// this thread when its future was made.
    fn wait(
        ctx: &Context,
        dialog: impl Future<Output = Option<FileHandle>> + Send + 'static,
    ) -> Pending {
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let choice = pollster::block_on(dialog).map(|handle| handle.path().to_owned());
            let _ = sender.send(choice);
            ctx.request_repaint();
        });
        Pending(receiver)
    }
}

#[cfg(not(feature = "native"))]
mod native {
    use egui::Context;

    use super::Pending;

    pub(super) fn image(_: &Context) -> Option<Pending> {
        None
    }

    pub(super) fn file(_: &Context, _: &str) -> Option<Pending> {
        None
    }

    pub(super) fn save(_: &Context, _: &str) -> Option<Pending> {
        None
    }

    pub(super) fn folder(_: &Context) -> Option<Pending> {
        None
    }
}
