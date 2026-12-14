use egui::{
    Align2, Atom, Color32, CursorIcon, FontId, Id, Painter, Popup, Pos2, Rect, Response, Role,
    Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};

use crate::theme::{BORDER, HOVER, MUTED, RAIL, SURFACE, TEXT, accent, on_selected, selected_fill};

/// Strength of the accent in the body of an idle or hovered two-tone glyph
/// on the study boards.
#[cfg(test)]
const DUOTONE_FILL: f32 = 0.4;
/// Strength of the accent in the body of a selected two-tone glyph on the
/// study boards.
#[cfg(test)]
const DUOTONE_LIFT: f32 = 0.75;

/// The tones of a two-tone glyph.
#[derive(Clone, Copy, Hash)]
pub(crate) struct Duotone {
    /// The outline and internal marks.
    pub primary: Color32,
    /// The accent fill of enclosed shapes.
    pub secondary: Color32,
    /// What the glyph sits on; it also separates overlapping parts.
    pub background: Color32,
}

impl Duotone {
    /// Use the active palette for an icon on `background`.
    pub(crate) fn on(ink: Color32, background: Color32) -> Self {
        Self::of(crate::theme::palette(), ink, background)
    }

    /// Keep the label colour for the outline. Lift the fill on a selection
    /// and dim it with the outline when the control is disabled.
    pub(crate) fn of(palette: crate::theme::Palette, ink: Color32, background: Color32) -> Self {
        let surface = palette.surface();
        let fill = if background == palette.selected {
            surface.lerp_to_gamma(palette.accent, 0.3)
        } else {
            surface
        };
        Self {
            primary: ink,
            secondary: fill.gamma_multiply(f32::from(ink.a()) / 255.),
            background,
        }
    }

    /// Details in `primary` over a body of the accent laid on `background`
    /// at `strength`, for the study boards.
    #[cfg(test)]
    pub(crate) fn accent(
        palette: crate::theme::Palette,
        primary: Color32,
        background: Color32,
        strength: f32,
    ) -> Self {
        Self {
            primary,
            secondary: background.lerp_to_gamma(palette.accent, strength),
            background,
        }
    }
}

/// Declares a glyph enum and, for the glyph inspector, its sheet: every
/// glyph in declaration order with its label. A variant with a payload
/// gives the values the sheet shows after `in`, as `(value, label)` pairs.
macro_rules! glyphs {
    ($(#[$meta:meta])* $vis:vis enum $name:ident {
        $($(#[$doc:meta])* $variant:ident $(($payload:ty) in $samples:expr)?,)+
    }) => {
        $(#[$meta])*
        $vis enum $name {
            $($(#[$doc])* $variant $(($payload))?,)+
        }

        #[cfg(test)]
        impl $name {
            /// Every glyph in sheet order, with its label.
            pub(crate) fn sheet() -> Vec<(Self, &'static str)> {
                let mut sheet = Vec::new();
                $(glyphs!(@push sheet $variant $(($payload) in $samples)?);)+
                sheet
            }
        }
    };
    (@push $sheet:ident $variant:ident) => {
        $sheet.push((Self::$variant, stringify!($variant)))
    };
    (@push $sheet:ident $variant:ident ($payload:ty) in $samples:expr) => {
        for (value, label) in $samples {
            $sheet.push((Self::$variant(value), label));
        }
    };
}

glyphs! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub(crate) enum Icon {
        Brand,
        Home,
        Direct,
        Unread,
        Bookmark,
        /// Takes a message off the saved list.
        BookmarkRemove,
        Compose,
        /// Edits or renames what exists, apart from [`Icon::Compose`],
        /// which starts something new.
        Pencil,
        /// Removes or retracts content.
        Trash,
        /// Shows what is known about an entry.
        Info,
        /// Reveals ignored chat.
        Eye,
        /// Hides what is ignored; also privacy.
        EyeOff,
        /// A countdown.
        Hourglass,
        /// Leaves a conversation, the reverse of [`Icon::Join`].
        Leave,
        /// A status: a face without the plus of [`Icon::React`].
        Smile,
        /// Settings.
        Gear,
        /// Help.
        Help,
        Join,
        Person,
        PersonAdd,
        PersonRemove,
        Search,
        FindInList,
        Plus,
        Channel,
        Branch,
        /// A forge issue.
        Issue,
        /// A pull or merge request.
        ChangeRequest,
        /// A commit.
        Commit,
        Lock,
        Unlock,
        ShieldCheck,
        Key,
        /// The Activity destination in the rail.
        Activity,
        Bell,
        BellOff,
        Feed,
        Archive,
        RestoreArchive,
        Clock,
        Calendar,
        History,
        Folder,
        Terminal,
        Refresh,
        Details,
        More,
        MoreVertical,
        Close,
        Reply,
        Forward,
        React,
        Copy,
        Expand,
        /// A diff or patch, before the count of its changed lines.
        Diff,
        Check,
        ChevronRight,
        /// On the button that returns a timeline to its newest message.
        ArrowDown,
        Disclosure(bool) in [(false, "Disclosure(closed)"), (true, "Disclosure(open)")],
        /// Open the attachment picker.
        Attach,
        /// Start a task request from a channel draft.
        NewTask,
        Send,
        /// An image, on the control that attaches one.
        Picture,
        Formatting(FormatIcon) in FormatIcon::sheet(),
    }
}

glyphs! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub(crate) enum FormatIcon {
        Bold,
        Italic,
        Underline,
        Strike,
        Heading,
        Link,
        Ordered,
        Bulleted,
        Quote,
        Code,
        CodeBlock,
    }
}

impl Icon {
    /// Paint the standard outlined glyph on the message background.
    pub fn paint(self, painter: &Painter, center: Pos2, size: f32, ink: Color32) {
        // Inline marks move with the text while scrolling.
        outlined::Outlined::new(
            painter,
            center,
            size,
            Duotone::on(ink, crate::theme::BACKGROUND),
        )
        .icon(self);
    }

    /// Paint the glyph with the outline, fill and cutout colours of its surface.
    pub fn paint_duotone(self, painter: &Painter, center: Pos2, size: f32, tones: Duotone) {
        mesh::paint(painter, mesh::Design::Control(self), center, size, tones);
    }

    pub fn button(
        self,
        ui: &mut Ui,
        id: Id,
        label: &str,
        visible: bool,
        selected: bool,
    ) -> Response {
        let (_, rect) = ui.allocate_space(vec2(30.0, 28.0));
        self.control(
            ui,
            rect,
            Control {
                id,
                label,
                visible,
                selected,
            },
        )
    }

    pub fn control(self, ui: &Ui, rect: Rect, style: Control<'_>) -> Response {
        control(ui, rect, style, |ui, response, tones| {
            self.paint_duotone(ui.painter(), response.rect.center(), 17.0, tones);
        })
    }

    pub fn menu<R>(
        self,
        ui: &mut Ui,
        id: Id,
        label: &str,
        reveal: bool,
        content: impl FnOnce(&mut Ui) -> R,
    ) -> Option<R> {
        let open = Popup::is_id_open(ui.ctx(), id.with("popup"));
        let response = self.button(ui, id, label, reveal || open, open);
        Popup::menu(&response)
            .show(content)
            .map(|response| response.inner)
    }

    /// A leading glyph for a menu button or submenu, with no separate focus target.
    pub fn menu_glyph(self) -> Atom<'static> {
        const SIZE: f32 = 16.0;
        const LABEL_PADDING: f32 = 4.0;
        Atom::paint(vec2(SIZE + LABEL_PADDING, SIZE), move |ui, args| {
            let center = args.rect.left_center() + vec2(SIZE / 2.0, 0.0);
            self.paint_duotone(ui.painter(), center, SIZE, Duotone::on(MUTED, SURFACE));
        })
    }

    /// A labeled menu item using the same button behavior as text-only items.
    pub fn menu_item(self, ui: &mut Ui, label: &str) -> Response {
        ui.button((self.menu_glyph(), label))
    }

    pub fn destination(
        self,
        ui: &mut Ui,
        id: Id,
        label: &str,
        selected: bool,
        badge: usize,
        height: f32,
    ) -> Response {
        let (_, rect) = ui.allocate_space(vec2(52.0, height));
        let response = ui.interact(rect, id, Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, selected, label));
        let icon_height = (height - 18.0).min(30.0);
        let icon = Rect::from_center_size(
            pos2(rect.center().x, rect.top() + 2.0 + icon_height / 2.0),
            vec2(33.0, icon_height),
        );
        let background = if selected {
            selected_fill()
        } else if response.hovered() {
            SURFACE
        } else {
            RAIL
        };
        if selected || response.hovered() {
            ui.painter().rect_filled(icon, 8.0, background);
        }
        if response.has_focus() {
            ui.painter()
                .rect_stroke(icon, 8.0, Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
        }
        let color = if !enabled {
            MUTED.gamma_multiply(0.45)
        } else if selected {
            accent()
        } else if response.hovered() {
            TEXT
        } else {
            MUTED
        };
        let ink = if enabled && selected { TEXT } else { color };
        self.paint_duotone(
            ui.painter(),
            icon.center(),
            21.,
            Duotone::on(ink, background),
        );
        ui.painter().text(
            pos2(rect.center().x, rect.bottom() - 10.0),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(10.5),
            color,
        );
        if badge > 0 {
            let text = if badge > 9 {
                "9+".to_owned()
            } else {
                badge.to_string()
            };
            paint_badge(ui, pos2(icon.right() - 1.0, rect.top() + 7.0), text);
        }
        response.on_hover_cursor(CursorIcon::PointingHand)
    }
}

/// Height of a count badge, in points; also its least width.
const BADGE_HEIGHT: f32 = 16.0;

/// Paints a count badge centred near `center`: a pill in the strong fill of
/// the palette ([`crate::theme::strong`]) with the count in bold in the
/// colour for text on it, as wide as the count needs,
/// in a ring of the rail's colour that separates it from the glyph under it.
/// The pill is placed on whole pixels so its edges and the digits stay sharp.
fn paint_badge(ui: &Ui, center: Pos2, text: String) {
    use egui::emath::GuiRounding as _;
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(
        text,
        FontId::new(10.0, crate::theme::bold_family()),
        crate::theme::strong().1,
    );
    let width = (galley.size().x + 8.0).max(BADGE_HEIGHT);
    let pill = Rect::from_center_size(center, vec2(width, BADGE_HEIGHT))
        .round_to_pixels(ui.pixels_per_point());
    let ring = pill.expand(1.5);
    painter.rect_filled(ring, ring.height() / 2.0, RAIL);
    let (fill, on) = crate::theme::strong();
    painter.rect_filled(pill, pill.height() / 2.0, fill);
    let at = (pill.center() - galley.size() / 2.0).round_to_pixels(ui.pixels_per_point());
    painter.galley(at, galley, on);
}

/// Points along a circle from `from` to `to` degrees (clockwise on screen
/// when `to > from`), at most 10 degrees apart.
fn arc(center: (f32, f32), radius: f32, from: f32, to: f32) -> Vec<(f32, f32)> {
    let steps = ((to - from).abs() / 10.0).ceil().max(1.0) as usize;
    (0..=steps)
        .map(|step| {
            let angle = (from + (to - from) * step as f32 / steps as f32).to_radians();
            (
                center.0 + radius * angle.cos(),
                center.1 + radius * angle.sin(),
            )
        })
        .collect()
}

pub(crate) struct Control<'a> {
    pub id: Id,
    pub label: &'a str,
    pub visible: bool,
    pub selected: bool,
}

/// A square control of a toolbar: hidden until `style.visible` or focused,
/// filled when hovered, focused, or selected. `glyph` receives the colours of
/// the control in its current state.
pub(crate) fn control(
    ui: &Ui,
    rect: Rect,
    style: Control<'_>,
    glyph: impl FnOnce(&Ui, &Response, Duotone),
) -> Response {
    let focused = ui.memory(|mem| mem.has_focus(style.id));
    let exposed = style.visible || focused;
    // Focusable hidden targets stay in the tab order without taking a click
    // intended for underlying text. Pointer-driven areas reveal them first.
    let sense = if exposed {
        Sense::click()
    } else {
        Sense::focusable_noninteractive()
    };
    let response = ui.interact(rect, style.id, sense);
    response.widget_info(|| {
        WidgetInfo::selected(Role::Button, ui.is_enabled(), style.selected, style.label)
    });
    if exposed {
        let background = if style.selected {
            selected_fill()
        } else if response.hovered() || focused {
            HOVER
        } else {
            crate::theme::TOOLBAR
        };
        if style.selected || response.hovered() || focused {
            ui.painter().rect_filled(rect, 6.0, background);
        }
        let on_fill = if style.selected {
            on_selected()
        } else {
            accent()
        };
        if focused {
            ui.painter()
                .rect_stroke(rect, 6.0, Stroke::new(1.0_f32, on_fill), StrokeKind::Inside);
        }
        let color = if !ui.is_enabled() {
            MUTED.gamma_multiply(0.45)
        } else if style.selected {
            on_fill
        } else {
            TEXT
        };
        glyph(ui, &response, Duotone::on(color, background));
    }
    // Every button still participates in focus and hit testing. Only the
    // hovered one needs tooltip layout. Keep descriptions for screen readers.
    if response.hovered() || response.is_tooltip_open() || ui.ctx().has_accesskit_node(style.id) {
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(style.label)
    } else {
        response
    }
}

mod brand;
pub(crate) mod checklist;
mod mesh;
mod outlined;

#[cfg(test)]
mod rounded;

#[cfg(test)]
pub(crate) mod inspector;

#[cfg(test)]
mod brand_study;

#[cfg(test)]
mod outline_study;

#[cfg(test)]
mod study;

#[cfg(test)]
mod duotone;

pub(crate) mod settings;
