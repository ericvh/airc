//! Files dropped on the window stage in the composer they land on.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use airc_daemon::api::{self, Request, Written};
use egui::{Event, HoveredFile, Id, Pos2, RawInput, Rect};

use super::{Fixture, Screen};
use crate::app::drop::DROP_HERE;
use crate::attachment::Destination;
use crate::daemon::Stream;

/// A file a native window reports as dropped.
#[derive(Debug)]
struct Local(PathBuf);

impl egui::DroppedFile for Local {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|error| error.to_string())
    }
}

/// Where the composer `id` was last drawn.
fn composer_center(screen: &Screen, id: Id) -> Pos2 {
    screen
        .ctx
        .data(|data| data.get_temp::<(u64, Rect)>(id.with("drop-area")))
        .expect("the composer is drawn")
        .1
        .center()
}

fn hover(screen: &mut Screen, path: &Path, at: Pos2) {
    screen.paint_input(RawInput {
        events: vec![Event::PointerMoved(at)],
        hovered_files: vec![HoveredFile {
            path: Some(path.to_owned()),
            mime: String::new(),
        }],
        ..Default::default()
    });
}

fn drop_on(screen: &mut Screen, paths: &[&Path], at: Pos2) {
    screen.paint_input(RawInput {
        events: vec![Event::PointerMoved(at)],
        dropped_files: paths
            .iter()
            .map(|path| Arc::new(Local(path.to_path_buf())) as egui::DroppedFileHandle)
            .collect(),
        ..Default::default()
    });
}

#[test]
fn files_dropped_on_a_composer_stage_as_its_attachment() {
    let fixture = Fixture::new(2);
    let paths = fixture.state("owner");
    let api = fixture.start(&paths);
    let mut screen = Screen::new(&paths);
    let image_path = fixture.root.path().join("drop-report.png");
    image::RgbaImage::from_pixel(64, 40, image::Rgba([18, 108, 184, 255]))
        .save(&image_path)
        .unwrap();

    // Without a conversation, the drop target says why nothing is staged.
    screen.until("Open a conversation");
    hover(&mut screen, &image_path, Pos2::new(600.0, 400.0));
    assert!(
        screen
            .labels
            .iter()
            .any(|(label, _)| label == "Open a conversation to attach an image."),
        "{:?}",
        screen.labels
    );
    drop_on(&mut screen, &[&image_path], Pos2::new(600.0, 400.0));
    screen.until("Open a conversation to attach an image.");
    assert!(
        screen
            .chat
            .app
            .drafts
            .values()
            .all(|draft| draft.image.is_none())
    );

    let channel: api::Channel = api
        .call_as(&Request::ChannelCreate {
            name: "Drop zone".into(),
            observers: Vec::new(),
            max_hops: None,
            sub_ttl_ms: None,
            max_subs: None,
            idem: None,
        })
        .unwrap();
    let channel = channel.channel;
    screen.until("Message #Drop zone");
    let stream = Stream {
        channel: channel.clone(),
        sub: None,
    };
    let main = Destination {
        stream: stream.clone(),
        reply_to: None,
    };
    let main_id = Id::unique("send-message");

    // While a file hovers, the composer under the pointer shows the target.
    let at = composer_center(&screen, main_id);
    hover(&mut screen, &image_path, at);
    let target = screen
        .labels
        .iter()
        .find(|(label, _)| label == DROP_HERE)
        .map(|(_, position)| *position)
        .expect("the composer shows the drop target");
    assert!((target.y - at.y).abs() < 40.0, "{target:?} near {at:?}");

    // A dropped image stages as a chosen one does.
    drop_on(&mut screen, &[&image_path], at);
    screen.until("drop-report.png");
    assert_eq!(
        screen.chat.app.drafts[&main]
            .image
            .as_ref()
            .unwrap()
            .image
            .name,
        "drop-report.png"
    );
    screen.paint(Vec::new());
    assert!(screen.ctx.read_response(main_id).unwrap().enabled());

    // The staged image shows a thumbnail, and hovering shows it larger.
    let preview = screen
        .chat
        .app
        .drafts
        .get_mut(&main)
        .and_then(|draft| draft.image.as_mut())
        .and_then(|staged| {
            staged
                .preview(&screen.ctx)
                .map(|texture| texture.resolution())
        })
        .expect("the staged image has a preview");
    assert_eq!(preview, [64, 40]);
    let name = screen
        .labels
        .iter()
        .find(|(label, _)| label == "drop-report.png")
        .map(|(_, position)| *position)
        .unwrap();
    // A tooltip opens once the pointer has rested.
    screen.paint(vec![Event::PointerMoved(name)]);
    screen.wait_for("the preview tooltip", |screen| {
        (screen
            .labels
            .iter()
            .filter(|(label, _)| label == "drop-report.png")
            .count()
            >= 2)
            .then_some(())
    });
    assert!(!screen.labels.iter().any(|(label, _)| label == DROP_HERE));
    screen.click_control(main_id.with("remove-image"));
    assert!(screen.chat.app.drafts[&main].image.is_none());

    // A file that is not an image gets the chooser's refusal.
    let invalid = fixture.root.path().join("notes.png");
    std::fs::write(&invalid, b"not a PNG").unwrap();
    let at = composer_center(&screen, main_id);
    drop_on(&mut screen, &[&invalid], at);
    screen.until("Choose a PNG");
    assert!(screen.chat.app.drafts[&main].image.is_none());

    // A drop on the thread composer stages in the thread's draft.
    let root: Written = api
        .call_as(&Request::MessageSend {
            channel: channel.clone(),
            sub: None,
            text: "Drop replies here".to_owned(),
            mentions: Vec::new(),
            reply_to: None,
            idem: None,
        })
        .unwrap();
    screen.until("Drop replies here");
    screen.chat.open_thread(root.id.clone(), false, None);
    screen.until("Reply in thread");
    let thread = Destination {
        stream,
        reply_to: Some(root.id.clone()),
    };
    let reply = fixture.root.path().join("thread-drop.png");
    std::fs::copy(&image_path, &reply).unwrap();
    let at = composer_center(&screen, Id::unique("send-thread-reply"));
    drop_on(&mut screen, &[&reply, &image_path], at);
    screen.until("thread-drop.png");
    assert_eq!(
        screen.chat.app.drafts[&thread]
            .image
            .as_ref()
            .unwrap()
            .image
            .name,
        "thread-drop.png"
    );
    assert!(screen.chat.app.drafts[&main].image.is_none());
    screen.until("The first dropped file was attached.");

    api.call(&Request::Stop).unwrap();
}
