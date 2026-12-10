//! Native AppKit menu adapter.

use std::sync::mpsc::{Receiver, channel};

use airc_gui::{
    Chat,
    commands::{Command, SPECS},
};
use egui::{Context, Event, Key, Modifiers, RawInput};
use muda::{
    CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem as Native, Submenu,
    accelerator::{Accelerator, Code, Modifiers as PlatformModifiers},
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSImage};
use objc2_foundation::NSString;

enum Item {
    Plain(MenuItem),
    Check(CheckMenuItem),
}

struct Entry {
    command: Command,
    item: Item,
    previous: Option<(bool, bool)>,
}

pub(super) struct Menus {
    _menu: Menu,
    events: Receiver<Command>,
    items: Vec<Entry>,
    clipboard: Option<arboard::Clipboard>,
}

impl Menus {
    pub fn install(ctx: &Context) -> muda::Result<Self> {
        let bar = Menu::new();
        let (sender, events) = channel();
        let repaint = ctx.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            if let Some(command) = Command::from_id(&event.id.0)
                && sender.send(command).is_ok()
            {
                repaint.request_repaint();
            }
        })));
        let mut items = Vec::new();
        let mut windows = None;
        let mut help = None;
        for title in [
            "AiRC",
            "File",
            "Edit",
            "View",
            "Conversation",
            "Window",
            "Help",
        ] {
            let menu = Submenu::new(title, true);
            if title == "AiRC" {
                menu.append(&Native::about(Some("About AiRC"), None))?;
                menu.append(&Native::separator())?;
            }
            for spec in SPECS.iter().filter(|spec| spec.menu == title) {
                if matches!(
                    spec.command,
                    Command::Cut
                        | Command::SelectAll
                        | Command::Search
                        | Command::PreviousConversation
                ) {
                    menu.append(&Native::separator())?;
                }
                let accelerator = spec.chord.and_then(accelerator);
                let item = if spec.checkable {
                    let item =
                        CheckMenuItem::with_id(spec.id, spec.title, true, false, accelerator);
                    menu.append(&item)?;
                    Item::Check(item)
                } else {
                    let item = MenuItem::with_id(spec.id, spec.title, true, accelerator);
                    menu.append(&item)?;
                    Item::Plain(item)
                };
                items.push(Entry {
                    command: spec.command,
                    item,
                    previous: None,
                });
            }
            match title {
                "AiRC" => menu.append_items(&[
                    &Native::separator(),
                    &Native::services(None),
                    &Native::separator(),
                    &Native::hide(Some("Hide AiRC")),
                    &Native::hide_others(None),
                    &Native::show_all(None),
                    &Native::separator(),
                    &Native::quit(Some("Quit AiRC")),
                ])?,
                "File" => {
                    menu.append_items(&[&Native::separator(), &Native::close_window(None)])?
                }
                "View" => menu.append_items(&[&Native::separator(), &Native::fullscreen(None)])?,
                "Window" => menu.append_items(&[
                    &Native::minimize(None),
                    &Native::zoom(None),
                    &Native::separator(),
                    &Native::bring_all_to_front(None),
                ])?,
                _ => {}
            }
            bar.append(&menu)?;
            if title == "Window" {
                windows = Some(menu);
            } else if title == "Help" {
                help = Some(menu);
            }
        }
        bar.init_for_nsapp();
        install_symbols();
        if let Some(windows) = windows {
            windows.set_as_windows_menu_for_nsapp();
        }
        if let Some(help) = help {
            help.set_as_help_menu_for_nsapp();
        }
        Ok(Self {
            _menu: bar,
            events,
            items,
            clipboard: None,
        })
    }

    pub fn sync(&mut self, chat: &Chat) {
        for Entry {
            command,
            item,
            previous,
        } in &mut self.items
        {
            let state = (
                chat.command_enabled(*command),
                chat.command_checked(*command),
            );
            if *previous == Some(state) {
                continue;
            }
            match item {
                Item::Plain(item) => item.set_enabled(state.0),
                Item::Check(item) => {
                    item.set_enabled(state.0);
                    item.set_checked(state.1);
                }
            }
            *previous = Some(state);
        }
    }

    pub fn dispatch(&mut self, chat: &mut Chat, raw: &mut RawInput) {
        while let Ok(command) = self.events.try_recv() {
            if let Some(entry) = self.items.iter_mut().find(|entry| entry.command == command) {
                entry.previous = None;
            }
            match command {
                Command::Copy => raw.events.push(Event::Copy),
                Command::Cut => raw.events.push(Event::Cut),
                Command::Paste => {
                    if self.clipboard.is_none() {
                        self.clipboard = arboard::Clipboard::new().ok();
                    }
                    if let Some(text) = self
                        .clipboard
                        .as_mut()
                        .and_then(|clip| clip.get_text().ok())
                    {
                        raw.events.push(Event::Paste(text.replace("\r\n", "\n")));
                    }
                }
                Command::Undo | Command::Redo | Command::SelectAll => {
                    let key = if command == Command::SelectAll {
                        Key::A
                    } else {
                        Key::Z
                    };
                    let modifiers = Modifiers {
                        mac_cmd: true,
                        command: true,
                        shift: command == Command::Redo,
                        ..Modifiers::NONE
                    };
                    for pressed in [true, false] {
                        raw.events.push(Event::Key {
                            key,
                            physical_key: Some(key),
                            pressed,
                            repeat: false,
                            modifiers,
                        });
                    }
                }
                _ => chat.invoke_command(command),
            }
        }
    }
}

/// Sets the image on the installed item while keeping its action, shortcut,
/// and checked state under muda's control.
fn install_symbols() {
    let Some(bar) =
        MainThreadMarker::new().and_then(|mtm| NSApplication::sharedApplication(mtm).mainMenu())
    else {
        return;
    };
    for spec in SPECS {
        let Some(symbol) = menu_symbol(spec.command) else {
            continue;
        };
        if let Some(menu) = bar
            .itemWithTitle(&NSString::from_str(spec.menu))
            .and_then(|item| item.submenu())
            && let Some(item) = menu.itemWithTitle(&NSString::from_str(spec.title))
            && let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(symbol),
                None,
            )
        {
            image.setTemplate(true);
            item.setImage(Some(&image));
        }
    }
}

/// Symbols for the menu groups whose actions have recognizable images.
fn menu_symbol(command: Command) -> Option<&'static str> {
    Some(match command {
        Command::Settings => "gearshape",
        Command::Profile => "person.crop.circle",
        Command::Daemon => "server.rack",
        Command::NewChannel => "number",
        Command::NewDirect => "bubble.left.and.bubble.right",
        Command::Join => "arrow.right.to.line",
        Command::Invite => "person.badge.plus",
        Command::Attach => "paperclip",
        Command::Cut => "scissors",
        Command::Copy => "doc.on.doc",
        Command::Paste => "doc.on.clipboard",
        Command::Search => "magnifyingglass",
        Command::Filter => "line.3.horizontal.decrease",
        Command::Reply => "arrowshape.turn.up.left",
        Command::Reaction => "face.smiling",
        Command::Watch => "bell",
        _ => return None,
    })
}

fn accelerator((key, command, shift, alt): (Key, bool, bool, bool)) -> Option<Accelerator> {
    let code = match key {
        Key::A => Code::KeyA,
        Key::C => Code::KeyC,
        Key::D => Code::KeyD,
        Key::J => Code::KeyJ,
        Key::K => Code::KeyK,
        Key::N => Code::KeyN,
        Key::V => Code::KeyV,
        Key::X => Code::KeyX,
        Key::Z => Code::KeyZ,
        Key::Num0 => Code::Digit0,
        Key::Num1 => Code::Digit1,
        Key::Num2 => Code::Digit2,
        Key::Num3 => Code::Digit3,
        Key::Num4 => Code::Digit4,
        Key::Comma => Code::Comma,
        Key::Equals => Code::Equal,
        Key::Minus => Code::Minus,
        Key::ArrowUp => Code::ArrowUp,
        Key::ArrowDown => Code::ArrowDown,
        _ => return None,
    };
    let mut modifiers = PlatformModifiers::empty();
    modifiers.set(PlatformModifiers::META, command);
    modifiers.set(PlatformModifiers::SHIFT, shift);
    modifiers.set(PlatformModifiers::ALT, alt);
    Some(Accelerator::new(modifiers, code))
}
