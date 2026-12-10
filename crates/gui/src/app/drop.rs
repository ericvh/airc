//! Files dragged onto the window stage as composer attachments.
//!
//! A dropped file goes through the same path as a file chosen with
//! **Attach an image**: [`Chat::stage_image`] queues
//! [`Query::LoadAttachment`](crate::daemon::Query::LoadAttachment), and the
//! composer shows the image or the reason it was refused.

use egui::{Align2, Color32, Context, FontId, Id, LayerId, Order, Pos2, Rect, Stroke, StrokeKind};

use crate::attachment::Destination;
use crate::composer;
use crate::theme::{SURFACE, WARNING, accent};

use super::Chat;

/// Text of the drop target over a composer.
pub(super) const DROP_HERE: &str = "Drop to attach an image";

/// Where files dragged over the window would go.
enum Target {
    /// The composer of this destination, drawn at this rectangle.
    Composer(Destination, Rect),
    /// No composer takes files now, for this reason.
    Refused(&'static str),
}

impl Chat {
    /// Shows the drop target while files hover over the window, and stages
    /// the first dropped file in the composer it lands on. Runs after the
    /// composers were drawn in this pass.
    pub(super) fn drop_files(&mut self, ctx: &Context) {
        let (hovering, dropped, pointer) = ctx.input(|input| {
            (
                !input.raw.hovered_files.is_empty(),
                input.raw.dropped_files.clone(),
                input.pointer.latest_pos(),
            )
        });
        if !hovering && dropped.is_empty() {
            return;
        }
        let target = self.drop_target(ctx, pointer);
        if hovering {
            paint(ctx, &target);
        }
        let Some(first) = dropped.first() else {
            return;
        };
        match target {
            Target::Refused(reason) => self.app.note = Some((reason.to_owned(), true)),
            Target::Composer(destination, _) => {
                if dropped.len() > 1 {
                    self.app.note = Some((
                        "A message carries one image. The first dropped file was attached."
                            .to_owned(),
                        false,
                    ));
                }
                self.stage_image(destination, first.path().to_owned());
            }
        }
    }

    fn drop_target(&self, ctx: &Context, pointer: Option<Pos2>) -> Target {
        let Some(stream) = self.app.stream.clone() else {
            return Target::Refused("Open a conversation to attach an image.");
        };
        if self.app.modal.is_some()
            || self.app.profile.is_some()
            || self.app.daemon.is_some()
            || self.app.patch.is_some()
            || self.app.reaction_menu.is_some()
        {
            return Target::Refused("Close the open pane to attach an image.");
        }
        if !self.app.can_write() {
            return Target::Refused("This conversation does not accept messages from you.");
        }
        let main = composer::drop_area(ctx, Id::unique("send-message")).map(|rect| {
            let destination = Destination {
                stream: stream.clone(),
                reply_to: None,
            };
            (destination, rect)
        });
        let thread = self
            .app
            .thread
            .as_ref()
            .and_then(|thread| Some((thread.key.stream.clone(), thread.root.clone()?)))
            .and_then(|(stream, root)| {
                let rect = composer::drop_area(ctx, Id::unique("send-thread-reply"))?;
                let destination = Destination {
                    stream,
                    reply_to: Some(root),
                };
                Some((destination, rect))
            });
        let under_pointer = |candidate: &Option<(Destination, Rect)>| {
            candidate
                .as_ref()
                .is_some_and(|(_, rect)| pointer.is_some_and(|pointer| rect.contains(pointer)))
        };
        let chosen = if under_pointer(&thread) {
            thread
        } else if under_pointer(&main) {
            main
        } else if thread.is_some() && composer::has_thread_focus(ctx) {
            thread
        } else {
            main.or(thread)
        };
        let Some((destination, rect)) = chosen else {
            return Target::Refused("Open a conversation to attach an image.");
        };
        let busy = self.app.pending_write.is_some()
            || self
                .app
                .drafts
                .get(&destination)
                .is_some_and(|draft| draft.loading_image);
        if busy {
            return Target::Refused("Wait for the message or image in progress to finish.");
        }
        Target::Composer(destination, rect)
    }
}

/// Draws the drop target above the window.
fn paint(ctx: &Context, target: &Target) {
    let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("file-drop")));
    let screen = ctx.content_rect();
    painter.rect_filled(screen, 0.0, Color32::from_black_alpha(110));
    let font = FontId::proportional(15.0);
    match target {
        Target::Composer(_, rect) => {
            let area = rect.expand(4.0);
            painter.rect(
                area,
                10.0,
                SURFACE.gamma_multiply(0.92),
                Stroke::new(2.0, accent()),
                StrokeKind::Outside,
            );
            painter.text(
                area.center(),
                Align2::CENTER_CENTER,
                DROP_HERE,
                font,
                accent(),
            );
        }
        Target::Refused(reason) => {
            let galley = painter.layout_no_wrap((*reason).to_owned(), font, WARNING);
            let area = Rect::from_center_size(screen.center(), galley.size())
                .expand2(egui::vec2(18.0, 12.0));
            painter.rect(
                area,
                10.0,
                SURFACE,
                Stroke::new(1.0, WARNING),
                StrokeKind::Outside,
            );
            painter.galley(area.center() - galley.size() / 2.0, galley, WARNING);
        }
    }
}
