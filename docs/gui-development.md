# Desktop development

[Desktop guide](gui.md) · [Source map](architecture.md#desktop-client) · [Settings format](gui-settings.md) · [Test commands](rust-development.md#test-suites)

| Task | Reference |
|---|---|
| Check the appearance of a change | [Visual studies](#visual-studies), [window inspectors](#window-inspectors), [accent colour](#accent-colour), [glyphs](#glyphs) |
| Trace a repaint or layout change | [Rendering](#rendering), [frame diagnostics](#frame-diagnostics), [daemon watches](#daemon-watches) |
| Compare performance | [Pointer movement](#pointer-movement), [Settings panes](#settings-panes), [Channel settings panes](#channel-settings-panes), [timeline](#timeline-profile), [Metal pacing](#metal-pacing), [author changes](#native-scroll-profile-with-author-changes), [image previews](#image-preview-profile) |
| Build the app and disk image | [macOS packaging](#macos-application-and-disk-image), [release procedure](release.md) |

## Visual studies

Open the [published visual study gallery](https://hugosereno.com/airc/visual-studies/)
to compare icons, colours, and desktop layouts.

Use the same layout for every visual study. To generate the gallery locally,
run this command from the repository root with Python 3 and the workspace
Rust toolchain.

```sh
python3 scripts/visual-studies.py
```

Open `target/visual-studies/index.html`. The gallery embeds all the PNGs
and works offline. **App size** maps one application point to one CSS pixel
at 100% browser zoom. The renderer samples two pixels per point. **2×**
shows those pixels individually. **Fit width** reduces wide sheets to fit
the window. Switching accents keeps the same position on the sheet.

| Studies | What to inspect |
|---|---|
| 01 · [Outlined duotone](../crates/gui/src/icons/outline_study.rs) | [Every icon](#outlined-duotone-comparison) before and after the switch to outlined duotone at six sizes, with examples in context |
| 02–04 · [Style, shade and context](../crates/gui/src/icons/duotone.rs) | Outline, tint, solid and line treatments, fill strength and legibility on different surfaces |
| 05–07 · [Rail selection, state pairs and contrast](../crates/gui/src/icons/duotone.rs) | Eleven selection treatments, the change from idle to selected and the measured contrast ratios |
| 08–10 · [Glyph inventory](#glyph-sheet), [two-tone navigation](#two-tone-glyphs) and [accent tones](#regenerate-the-tones-board) | The current glyphs, states and colour roles |
| 11–15 · [Window inspectors](#window-inspectors), [checklist and diff](../crates/gui/src/message/body.rs) and [patch review](../crates/gui/src/patch/pane.rs) | Current application layouts at their native sizes |
| 16 · [Icon refinement](#icon-refinement) | The original, intermediate and default rail, composer and Send button in context |
| 17 · [Brand mark](#brand-mark) | The original logo and three alternatives at rail and Dock sizes |
| 18 · [Monogram](#monogram) | Three speech bubble treatments with a continuous A or a dotted right stroke, including 16 pt samples at two pixel densities |
| 19 · [Folded Ai](#folded-ai) | A horizontal cut in the right stroke of the A, with variations in tail length and spacing |

Use `--output PATH` to choose another directory. Pass `--gallery-only` to
rebuild the HTML from an existing set of PNGs. The individual inspector
commands below still write the unframed images used in the manual.

### Add a visual study

1. Keep the renderer in an ignored test beside the component. Use the
   [shared study layout](../crates/gui/src/visual_study.rs) for the study
   number, title, question or scope, theme, accent and scale.
2. Put the baseline first and keep the same letter for each variant
   throughout the sheet. Compare the same content at actual application
   sizes. Include an enlarged view where fine detail matters. The
   [icon grid](../crates/gui/src/icons/study.rs) shows 48 pt detail and
   13 pt inline, 15 pt sidebar, 16 pt menu, 17 pt toolbar and 21 pt rail
   samples. A size column tests every glyph at that size.
3. Use `Study::write` to follow the main comparison with labelled examples
   in context, relevant states or measurements. End with a short note on
   what to check. Use `Study::both` to compare lavender and pink. For a
   single current-state capture, use `visual_study::reference` to keep the
   original size and omit the variant key.
4. Register the test, filename stem and title in the
   [generator](../scripts/visual-studies.py) in sheet order. Set the
   suffixes to `BOTH` for a lavender and pink pair. Regenerate the gallery and
   check the result at app size. Keep the source in the repository and the
   generated review files in the output directory.

### Outlined duotone comparison

Generate only study 01 and open `target/visual-studies/outlined.html`.

```sh
python3 scripts/visual-studies.py --outlined
```

Use the arrows or the group menu to browse eight pages. **A** shows
the [previous designs](../crates/gui/src/icons/rounded.rs), compiled only
for tests. **B** uses the [default painter](../crates/gui/src/icons/outlined.rs)
from the application. Switch between lavender and pink to check the accent fill.

| Page | What to compare |
|---|---|
| Overview | The eight rail glyphs and six common actions, with examples in the sidebar, menu, toolbar, rail and settings |
| Messages | Conversation, saved message, editing and sharing actions |
| People and channels | Membership, feeds, notifications and channel structure |
| Access and time | Visibility, keys, history and archive actions |
| Tools and forge | The AiRC mark, search, information and source changes |
| Controls | Buttons, arrows and both disclosure states |
| Formatting and checklists | The eleven composer tools, three task states and the plain bullet |
| Settings and channels | All navigation glyphs, with idle, hovered and selected examples at 17 pt |

The comparison includes every entry from `Icon::sheet()`.
Rail glyphs also appear with their filled baseline on the overview.
`Glyph::SHEET` supplies the settings and channel destinations. Each sample
runs through `default_glyphs_fit_at_every_size` at every grid size.

For just the PNGs, run
`cargo test -p airc-gui --lib outlined_comparison -- --ignored --nocapture`.
The test writes `airc-icons.png` and `airc-icons-pink.png` for the overview
and adds a page name to each further pair. Set `AIRC_BOARDS` to change the
destination from `airc-boards` in the system temporary directory.

### Icon refinement

Run `python3 scripts/visual-studies.py --refinement` and open
`target/visual-studies/refinement.html`. Choose **App size** to judge the
controls at their usual size. The [renderer](../crates/gui/src/icons/outlined/refinement.rs)
uses the same letters throughout. **C · Simple** is the app default. It
uses the production painter, with a list for Activity, a bell for Notices
and a plus to attach a file. **A** preserves the previous outlined icons.
**B** adjusts their spacing and weight. A and B live in the test build.

| Page | What to inspect |
|---|---|
| Navigation | Compare the full rail and sidebar, especially the 15 pt conversation icons, the Join arrow and the difference between Activity and the Notices bell. |
| Composer | Compare all eleven formatting tools, attachment and Send with an empty draft and while writing. Bold is hovered in the second set. |
| Send button | Compare the 19 pt glyph in a 42 × 27 pt target when disabled, ready and hovered or focused. The enlarged views magnify the actual pixels four times. |

Switch between lavender, pink and mint to check the controls against
different accent colours. The mockups use sample conversations and drafts.
They share the rail logo, formatting glyphs, dividers and Send rendering
with the app. The [composer widgets](../crates/gui/src/widgets/compose.rs)
also run in the glyph inspector. The formatting toolbar wraps at narrow
widths and omits the divider when a group starts a line. The editor owns
draft validation, text changes and keyboard shortcuts.

### Brand mark

Run `python3 scripts/visual-studies.py --brand` and open
`target/visual-studies/brand.html`. The [study](../crates/gui/src/icons/brand_study.rs)
compares **A · Original**, **B · Mesh**, **C · Monogram** and **D · Duet**.
Mesh keeps the three connected peers inside a speech outline. Monogram
uses the tail of a speech bubble as the crossbar of an A. Duet pairs
two speech bubbles.

Check the 34 pt mark above Home at **App size**. Later stays selected in
all four rails. Switch between lavender, pink and mint to compare accent
colours. The Dock examples use Lavender across all three sheets, except
for A, which preserves the original mint icon.

### Monogram

Run `python3 scripts/visual-studies.py --monogram` and open
`target/visual-studies/monogram.html`. All three pages use **C from study 17**
as the first column. The first two pages pair the same bubble treatments.
**Bubble** keeps the two strokes of the A joined. **Ai** separates the
right stroke and adds a dot. **Letterforms** uses the floating bubble in
three more variations on the lowercase i.

Start with the 16 pt marks at **App size**. Can you see a speech tail
and, on the second page, a separate dot? The [renderer](../crates/gui/src/icons/brand_study/monogram.rs)
draws the mark independently at one and two pixels per point. The
enlargements below the samples show those pixels without smoothing.
Compare the same marks above Home and on the lavender Dock icons.

### Folded Ai

Run `python3 scripts/visual-studies.py --folded` and open
`target/visual-studies/folded.html`. **A** repeats the original monogram
from study 17. In **B · Sketch**, a horizontal cut lets the folded tip of
the A double as the dot of an i. The speech bubble follows the same
diagonal as the right leg. **C** widens the space between the tail and
the left stroke. **D** raises the bottom of the bubble to lengthen its
tail. Check both gaps at 16 pt, then compare the marks in the rail.

The [application painter](../crates/gui/src/icons/brand.rs) uses **B**
for the 34 pt rail logo and **C** for marks up to and including 24 pt.
The mark occupies 64% of the application icon's width, so both the 16 pt
and 32 pt macOS icons use C at 1× and 2×.

## Window inspectors

Run the inspectors from the repository root. Replace the corresponding
sheet when a pane changes.

### Channel window

The channel inspector renders the window once per pane to a PNG, with a
sample group and without a daemon (`AIRC_CHANNEL` names the file).
[`images/channel.png`](images/channel.png) is that sheet at half size,
reduced to 256 colours.

```sh
AIRC_CHANNEL="$PWD/docs/images/channel.png" cargo test -p airc-gui --lib channel_inspector -- --ignored --nocapture
```

### Settings window

The window sizes itself to the available viewport, up to 800 by 620
points, and keeps that size across panes. In a viewport too short for the
navigation at its full size the navigation is drawn closer, so every pane
stays in view at the smallest window. Long panes scroll.

The settings inspector renders the window once per pane to a PNG, with a
sample identity, sample mailbox registrations, and without a daemon
(`AIRC_SETTINGS` names the file). [`images/settings.png`](images/settings.png)
is that sheet at half size, reduced to 256 colours.

```sh
AIRC_SETTINGS="$PWD/docs/images/settings.png" cargo test -p airc-gui --lib settings_inspector -- --ignored --nocapture
```

Set `AIRC_SETTINGS_ACTIVITY` to `messages`, `journal`, `queue` or
`exchange` to render the corresponding [activity view](gui-connections.md#inspect-activity)
on its own. Use `busy` to check the compact grid with 10,000 messages
or `paused` to see the same grid with playback paused.
Choose a separate output file for these single-window captures.

```sh
AIRC_SETTINGS_ACTIVITY=busy AIRC_SETTINGS=/tmp/airc-busy.png cargo test -p airc-gui --lib settings_inspector -- --ignored --nocapture
```

## Accent colour

[Appearance](gui.md#accent-colour) sets `preferences.accent` in `gui.yaml`.
The swatches start with Lavender (`#454b83`), the default for AiRC and the
visual studies, followed by Mint and the eight dark-appearance accents
from macOS System Settings. The accent applies to selection fills, marks,
links, toggles, badges, primary buttons, rail glyphs and the rail logo.
The Dock and bundle icons stay lavender.

### Contrast rules

`theme::Tone` sets a fixed relative luminance for each use of the accent.
Equal luminance gives equal CIE lightness across hues.

| Tone | Use | Contrast | Luminance, L\* |
|---|---|---|---|
| Wash | Selected row or pill background | 1.4:1 against the lightest supporting panel and 9.3:1 with white text | 0.046, 26 |
| Surface | Active switch, chosen segment, primary button and outlined glyph fills | Lightest tone that keeps 4.6:1 with white | 0.178, 49 |
| Mark | Text, links, marks and count badges with dark text | 7:1 against Wash or higher against other panels | 0.625, 83 |

Scale the linear channels together to preserve chromaticity. If the most
saturated form cannot reach the target, mix it with white. For Wash,
move halfway towards grey at that luminance to give panels a subtle tint.
Vivid accents retain more colour in Surface and Mark. Mint keeps the
earlier accent and selection fill, within 2.5 lightness units of Mark
and Wash. Banners, saved marks and dark text on the accent keep the
brightness of their mint counterparts and take the chosen hue.

Tests check luminance for every swatch and several custom colours,
4.5:1 text contrast on each fill and 3:1 Surface contrast against the
sidebar, surface, toolbar and rail.

### Apply the palette

- On macOS **System** reads `NSColor.controlAccentColor` at launch and
  on focus. Other platforms use Lavender.
- An accent change triggers timeline layout and syntax highlighting
  in the new palette.
- `logicraft-ui` receives the mark and selection fill via `set_accent`
  as tint and fill. Mint keeps the library's own colours.
- `widgets::segments` adapts tabs and segmented controls from `logicraft-ui`.
  The frame supplies the only border. The selected segment uses Surface.

### Regenerate the tones board

After changing a tone or swatch, replace [the board](images/tones.png).
It shows measured lightness and example uses on both the sidebar and a panel.

```sh
AIRC_TONES="$PWD/docs/images/tones.png" cargo test -p airc-gui --lib accent_tones_board -- --ignored
```

![Wash, Surface and Mark for each swatch, with examples of controls, badges and links](images/tones.png)

## Glyphs

AiRC uses outlined duotone glyphs by default. The
[shared painter](../crates/gui/src/icons/outlined.rs) draws on a 24-unit
grid with angular corners and flat ends. The stroke scales from 2.12 units
with a minimum width of 1.1 points. Enclosed shapes can take an accent fill.
Open marks such as Plus and Check use the outline colour alone.

Use [`Icon::paint`](../crates/gui/src/icons.rs) on the message background.
On other surfaces, pass `Duotone::on(ink, background)` to
`Icon::paint_duotone` so gaps between overlapping parts match the control.
Formatting tools, navigation icons and checklist markers share the painter.

Menus use glyphs for distinct actions such as copying an identity, opening a
folder, or opening the calendar. Date and reminder presets and option lists
such as roles, reasons, and filenames use text. The forward destination
picker marks conversation types when both groups and direct conversations
are listed. The macOS menu bar uses SF Symbols in selected command groups.
[Apple's menu guidelines](https://developer.apple.com/design/human-interface-guidelines/menus)

### Glyph sheet

The glyph inspector renders every glyph to a PNG with the application's
painter, tessellator, theme, fonts and widgets.

```sh
cargo test -p airc-gui --lib glyph_inspector -- --ignored --nocapture
```

The inspector renders each glyph at 72 points over its design grid and
at 13, 17 and 21 points. A panel shows the rail, sidebar rows, conversation
header, message actions with one hovered control, menu, caption and composer.

The inspector and the app share [`ConversationHeader`](../crates/gui/src/widgets/conversation_header.rs).
Its 50 pt toolbar uses a 17 pt title and 19 pt icons. Each action keeps a
34 × 32 pt target as the pane narrows. The title truncates to fit the space
left by the controls. Hover over it to see the full path. The app supplies
the menu actions and displays sub-channel information and history controls
below the toolbar.

- `AIRC_GLYPHS` sets the output path. The default is `airc-glyphs.png`
  in the temporary directory.
- `AIRC_GLYPHS_FILTER` selects glyphs whose names contain the given text.
- The `glyphs!` macro lists all `Icon` and `FormatIcon` variants automatically.
  `glyphs_stay_inside_their_square` checks their drawing bounds.

Regenerate [the sheet](images/glyphs.png) after changing a glyph.

```sh
AIRC_GLYPHS=docs/images/glyphs.png cargo test -p airc-gui --lib glyph_inspector -- --ignored
```

![Desktop glyphs on the design grid, at three sizes and in context](images/glyphs.png)

### Two-tone glyphs

The rail and the settings and channel windows use these navigation colours.
[Surface and Wash](#contrast-rules) follow the chosen accent.

| State | Outline and internal marks | Fill | Background |
|---|---|---|---|
| Idle | Muted text | Surface | Panel |
| Hovered | Bright text | Surface | Hover highlight |
| Selected | Bright text | Surface mixed 30% towards the accent | Wash |
| Disabled | Dimmed muted text | Dimmed fill | Underlying row |

Count badges use the accent with bold dark text. A rail-coloured ring
separates each badge from its glyph. The pill is at least 16 points
wide and expands with the count. Counts above nine display as **9+**.

Regenerate [the 256-colour sheet](images/duotone.png) after changing a
navigation glyph. It shows each at 48 points and at its actual size in
lavender and pink.

```sh
AIRC_DUOTONE="$PWD/docs/images/duotone.png" cargo test -p airc-gui --lib duotone_inspector -- --ignored
```

![Two-tone glyphs at 48 points and in idle, hovered and selected states](images/duotone.png)

The [historical design study](../crates/gui/src/icons/duotone.rs) separates secondary
regions from primary details. It compares outline, tint, solid and line
styles, shade strengths across states and eleven ways to indicate a
selection. The boards show WCAG contrast ratios for each pair of tones.
The test `rail_bodies_stand_out_from_what_they_sit_on` checks the
contrast limits of the historical Lift treatment (I) in mint. The current
rail uses the outline and fill colours described above.

```sh
cargo test -p airc-gui --lib duotone -- --ignored
```

`AIRC_BOARDS` sets the output directory (default `airc-boards` in the
temporary directory).

## Rendering

Worker threads send local API requests. The workspace applies completed
requests before painting each frame. The timeline requests pages of up to
80 entries and fetches older pages on demand. [Desktop architecture](architecture.md#desktop-client)

### Row layout

The timeline derives grouping when a page arrives, then indexes row heights
and measures the visible rows plus a small overscan. It caches text layout
for the current page, width, and pixel scale. A refreshed page drops layouts
for entries whose content or grouping changed, and for entries that disappeared.
A saved mark, activity footer, or forwarded preview refreshes only the
affected part of its row. Card name changes refresh the headers, mention
formatting, membership lines, and activity labels that use the changed name.
The first readable card in a channel (`first_card`) shows **Set display
name to …**. Participants can publish their first card long after joining.
A rename (`renamed_from`) shows both names. A card that keeps the name has no row.
When syntax highlighting is ready, the affected body layout is rebuilt.
The existing image textures and preview measurements remain available as rows
move through the viewport.
Egui's eased scroll animation drives jumps and its smoothed scroll input
drives wheel scrolling. Trackpad overscroll and momentum retain their
bounce. When the timeline sets an explicit offset to open a page, follow
the end or correct a row's position, it suppresses bounce for that frame.
Otherwise egui can spring back towards the previous page's bounds and
keep requesting frames after the new page is in place.

A view at the end of a stream stays at the end when entries arrive. Before it
draws a new page, the client measures the rows the end shows and places the
view at the new end, so an entry leaving the top of the page does not shift
the view for a frame.
A decoded preview draws at its fitted size as soon as it arrives. A row
already on screen keeps its placeholder space until it leaves the viewport.
When the row compacts, the timeline corrects the viewport before painting
and carries wheel or scrollbar movement forward.

### Highlighting and image caches

At startup the background worker loads the bundled
grammars while idle and primes matching rules for Rust, Python, JavaScript,
and JSON. It gives queued messages priority between grammars. The first
block of each language gets extra time for grammar setup. Completed
highlighting is cached in memory by language and code text. Past 128
blocks, the least recently laid out completed block leaves the cache.

Inline and viewer textures share a session-local memory cache. It retains
up to 48 entries and 96 MiB of texture pixels, keeps the open image
available, and evicts the least recently used entries as needed. Reopening
an image while its texture is cached reuses the prepared pixels. The
client keeps recently measured preview sizes separately so a texture
eviction leaves the row's height intact. The daemon stores the original
attachment under the channel's retention rules.

### Frame diagnostics

The desktop tests run without a display. The headless build uses the same
egui fonts and exercises panels and message controls against local daemons.
[Test commands](rust-development.md#test-suites)

With `AIRC_GUI_FRAMES` set in its environment, the client prints to stderr,
every ten seconds, the number of frames it drew and the source locations
that asked for them most. With `AIRC_GUI_FRAMES=verbose` it also prints each
frame with its causes. The client repaints on demand.

### Native windows

macOS uses Metal (wgpu) with a frame latency of one. Other platforms
use OpenGL. Vertical sync paces presentation. The UI thread begins
drawing when the backend requests a frame.

Avoid nested event loops during a frame. Blocking file and message
dialogs, `NSAlert` `runModal` and programmatic context menus can cause
winit on macOS to handle a second event during the frame and abort.
`picker::Pending` opens file and folder choosers as sheets and reads
the result on a later frame. Use asynchronous or sheet APIs for other
native UI.

### Daemon watches

One thread waits on the daemon's change counter (`changes`). When it
advances, workers refresh visible views over one persistent connection
per view. They wake the window only if a result changes. Frames do no
polling.

- Without a change, workers refresh the workspace every 15 seconds and
  other views every 30 seconds to pick up time-dependent changes.
- The workspace ignores the local API connection count and the number
  of times each version or suite warning has been observed. Repeating a
  warning leaves the timeline alone. A change to the warning or affected
  peers still refreshes the window. The daemon reports the full counts.
- When the window is minimized or occluded, only unread Activity stays
  active for [notifications](gui.md#notifications). Other watches resume
  and refresh when the window becomes visible.

## Performance measurements

The measurements below describe the builds and workloads listed in each
section. The timeline benchmark measures CPU work. The native probes
measure application frame intervals. Neither measures GPU presentation.

### Pointer movement

Moving the pointer redraws the workspace. In a seven-second macOS sample
of the original build, 1,806 of 3,855 main-thread samples included shape
tessellation, 122 included tooltip code and 29 included hit testing.
These are inclusive stack counts. The [control mesh cache](../crates/gui/src/icons/mesh.rs)
reuses triangles across consecutive frames while the glyph, position,
size, colours, display scale and edge feathering match. egui evicts an
unused entry after a frame. Inline marks that scroll with text still draw
their paths directly.

Control and sidebar tooltips skip setup away from the pointer. Open
tooltips still receive updates and buttons keep their accessible labels.
The message toolbar first checks the bounds of the row and its strip,
then checks which row owns the overlap.

| Pointer path | Median frame before / after | p95 before / after | Instructions per frame before / after |
|---|---:|---:|---:|
| Timeline | 194 / 149 µs | 246 / 194 µs | 2.68 / 1.96 million |
| Navigation rail | 182 / 143 µs | 227 / 182 µs | 2.51 / 1.90 million |
| Channel list | 182 / 144 µs | 219 / 189 µs | 2.51 / 1.91 million |
| Composer | 180 / 142 µs | 217 / 176 µs | 2.50 / 1.89 million |

The release comparison used an Apple M1 Pro, macOS 27.2.1, Rust 1.100.1,
default features and a headless egui window of 1,352 × 848 points at 2×.
A temporary probe ran the GUI at `cae858ae` and with these changes,
in before / after / after / before order. Both read a 46-entry conversation
through a read-only relay to the running local daemon. Each process ran
five sweeps per path, feeding pointer positions at a simulated 120 Hz.
The table gives medians across ten sweeps per build. Frame times cover
the UI pass and CPU tessellation for the last 400 of 500 frames per sweep.
The process instruction counter covers all 500. Timeline sweep medians
ranged from 192–209 µs before and 147–154 µs after. The probe excludes
native event delivery, GPU rendering and presentation.

### Settings panes

Settings and channel navigation reuse the [control mesh cache](../crates/gui/src/icons/mesh.rs).
Identity reuses the result of the compact contact check while the full
token stays the same. A change to the signed name triggers a new check.
The Keyboard shortcuts pane reserves the measured space of offscreen
menu groups. It lays them out again when they return, when the layout
changes or when building the accessibility tree.

Measure the first visit separately from pointer movement. Opening
**Other daemons** starts local registry discovery in the background.
Other panes can open without a registry scan. A scan reuses one bounded
read buffer and still checks each candidate against the live daemon.

On an Apple M1 Pro with macOS 27.2.1 and Rust 1.100.1, a temporary
release probe compared the same source snapshot (base `b156befe` plus
the concurrent peer and inspector changes) with and without the Settings
optimisations. Both used the running daemon through a read-only relay.
It returned ten channels, six peer rows and four timeline entries.
There were no ignored chats or mailbox registrations.

| Pane | Million retired instructions per frame | Thousand cycles per frame | Instructions per cycle |
|---|---:|---:|---:|
| Profile | 2.18 → 1.85 | 612 → 555 | 3.57 → 3.33 |
| Status | 2.28 → 1.94 | 617 → 534 | 3.70 → 3.64 |
| Identity | 2.57 → 1.79 | 720 → 500 | 3.58 → 3.58 |
| Ignored chat | 2.01 → 1.68 | 573 → 471 | 3.51 → 3.58 |
| Appearance | 2.19 → 1.87 | 587 → 546 | 3.74 → 3.43 |
| Messages | 2.19 → 1.86 | 610 → 504 | 3.59 → 3.70 |
| Notifications | 2.03 → 1.71 | 552 → 470 | 3.69 → 3.62 |
| Privacy | 2.24 → 1.92 | 595 → 534 | 3.77 → 3.58 |
| Keyboard shortcuts | 3.96 → 3.06 | 1,039 → 822 | 3.81 → 3.72 |
| Daemon | 2.63 → 2.30 | 705 → 630 | 3.73 → 3.66 |
| Peers | 2.62 → 2.30 | 707 → 634 | 3.71 → 3.62 |
| Mailboxes | 2.03 → 1.71 | 532 → 473 | 3.83 → 3.61 |
| Network | 2.46 → 2.14 | 648 → 584 | 3.80 → 3.66 |
| Other daemons | 2.24 → 1.97 | 573 → 552 | 3.87 → 3.58 |

The probe used the same headless window and process order as the
[pointer measurement](#pointer-movement). After 30 warmup frames it
moved the pointer across navigation and content. Each column gives the
median of ten sweeps per build. Each sweep measured the GUI process's
hardware counters (`ri_instructions` and `ri_cycles` from
`proc_pid_rusage`) across 300 frames, including CPU tessellation.
Summing pane medians gives 16.5% fewer instructions and 13.9% fewer
cycles for equal use of the panes. Cycle savings varied between 11%
and 19% across the two pairs of processes.

With about 22,000 local registry records, opening Profile through
background work settling fell from 9.55 billion to 99 million retired
instructions. The first visit to Other daemons rose from 90 million
to 9.33 billion. These totals include warmup and discovery on a worker
thread. They measure CPU work across two visits per build, independent
of how soon the window accepts input.

In a separate measurement with 47 timeline entries, removing 22,451
orphaned test registrations reduced the first Other daemons visit from
9.57 billion to 98 million instructions and from 3.88 billion to 56
million cycles. The same GUI executable ran twice on either side of the
cleanup. With [automatic collection](daemon.md#local-daemon-discovery)
enabled, the first scan collected 232 further orphans and cost 261 million
instructions and 123 million cycles. The next two visits in fresh
processes averaged 105 million instructions and 73 million cycles.

### Channel settings panes

The [channel window](../crates/gui/src/channel_window.rs) keeps the
workspace live. Once the window is opaque it skips tessellation of
background text entirely inside its rounded border. When either settings
window is open, hidden message actions skip hit testing. The targets return
on the first frame after closing. Focused actions, open menus and the
accessibility tree keep their controls.

The palette retains the fill used by controls and navigation icons.
**Following** checks the list of sub-channels when shown. **Invitations** checks
compact invitation support once per window. **Grant access** verifies
the signed name when the contact changes and looks up the current local
name on each frame. Saving clears the check along with the field.

A temporary release probe compared `3fff90c0` with these changes on an
Apple M1 Pro running macOS 27.2.1 and Rust 1.100.1. A read-only relay to
the local daemon at `3fff90c0` supplied ten channels. The selected group
had six members, three sub-channels, 57 timeline entries and a
configured forge. The local admin could open all eleven panes. There was no
published guide and the daemon held no renewable helpers. A separate
Grant access pass used the daemon's signed contact without submitting it.

The probe moved the pointer across navigation and content in a headless
1,352 × 848 point window at 2× after 30 warmup frames per pane. Each sweep
covered 300 frames including CPU tessellation. The parent read the GUI
process's PMU counters (`ri_instructions` and `ri_cycles` from
`proc_pid_rusage`) at both ends of each sweep. Four pairs of processes
ran six sweeps per build per pane, reversing order between sweeps and
between pairs. Each column gives the median of 24 sweeps per build.
The counts exclude the daemon, native event delivery, GPU and presentation.

| Pane | Million retired instructions per frame | Thousand cycles per frame | Instructions per cycle |
|---|---:|---:|---:|
| Notifications | 2.577 → 2.388 | 736 → 673 | 3.50 → 3.55 |
| Following | 2.851 → 2.661 | 789 → 733 | 3.62 → 3.62 |
| Keys | 2.574 → 2.381 | 721 → 656 | 3.56 → 3.63 |
| Invitations | 2.831 → 2.633 | 789 → 731 | 3.59 → 3.61 |
| Grant access | 2.721 → 2.531 | 764 → 705 | 3.56 → 3.59 |
| Helpers | 2.751 → 2.560 | 791 → 720 | 3.48 → 3.56 |
| Guide | 2.586 → 2.397 | 782 → 687 | 3.31 → 3.49 |
| Policy | 2.642 → 2.455 | 771 → 682 | 3.44 → 3.61 |
| Sub-channels | 2.745 → 2.555 | 800 → 724 | 3.44 → 3.53 |
| Forge | 2.708 → 2.523 | 787 → 708 | 3.45 → 3.57 |
| Archive & delete | 2.653 → 2.467 | 727 → 660 | 3.65 → 3.74 |
| Grant access with signed contact | 3.672 → 2.584 | 1072 → 685 | 3.43 → 3.77 |

Across the 264 matched pairs of sweeps for the eleven default panes,
the median reduction was 7.0% in instructions and 8.0% in cycles.
Instructions fell in every pair and cycles fell in 226 pairs. Summing
the per-pane medians in the table gives reductions of 7.0% and 9.2%
respectively. With a signed contact, the median paired reductions were
29.6% and 36.4%.

Most of the savings on the default panes came from the workspace behind
the dialog. Drawing the dialog alone over twelve sweeps per build cut
the sum of the default panes' median instruction counts by 1.4%.
With a signed contact the dialog alone used 55.7% fewer instructions.

### Timeline profile

The timeline profile compares eager layout with the viewport cache. It drives
an 80-entry page of mixed message kinds and lengths at 780 × 525 points,
with 12 warm-up frames and three 240-frame runs per mode. The timings include
egui layout and CPU tessellation.

```sh
cargo test --release -p airc-gui --no-default-features profile_timeline -- --ignored --nocapture
```

On an Apple M1 Pro (arm64 macOS 27.2.1, rustc 1.100.1, release profile,
base `ecb8aee` with the grouped-timeline changes), the following ranges were measured.

| Mode | Row layouts per run | p50 | p95 |
|---|---:|---:|---:|
| Eager | 19,200 | 0.086–0.089 ms | 0.094–0.257 ms |
| Viewport cache | 60 | 0.038 ms | 0.098–0.100 ms |

Later measurements on arm64 macOS 27.2.1 with rustc 1.100.1 used the
same viewport cache. `AIRC_PROFILE_REVISED` edits one quarter of the page
and retracts one eighth.

| Build | Row layouts per run | Cached p50 | Cached p95 |
|---|---:|---:|---:|
| `b2de462`, three runs | 58 | 0.042 ms | 0.191–0.206 ms |
| `b4dbe4c` | 75 | 0.047–0.048 ms | 0.229–0.245 ms |
| `b4dbe4c` with `AIRC_PROFILE_REVISED` | — | 0.049–0.050 ms | 0.214–0.243 ms |

Cached edit marks and retraction placeholders added no measurable frame
time. Eager layout took p50 0.544–0.560 ms at both `b4dbe4c` and `bf40301`.

#### Changes in eager layout time

A first-parent bisect from `ecb8aee` (eager p50 0.094 ms) to `bf40301`
found two increases in desktop code. The egui 0.38 upgrade (`4f7d419`)
left the time unchanged.

| Commit | Eager p50 | Cause, from `sample` of the eager workload |
|---|---:|---|
| `61228c7` | 0.091 ms | |
| `66c9065`, monospaced identifiers in text | 0.175–0.200 ms | `identifiers::append` scans each row's text and tests every word |
| `4f7d419`, egui 0.38 | 0.194–0.195 ms | |
| `8ada2cb`, Lato at a measure | 0.526–0.535 ms | `Typography::column`, called by each row's layout, asks egui for the width of 77 glyphs. Resolving the face for each glyph accounted for 54% of main-thread samples |

#### Layout and parsing optimizations

The comparison at `03a098f` used three interleaved runs per build on
arm64 macOS 27.2.1 with rustc 1.100.1.

| Build | Eager p50 | Viewport cache p50 |
|---|---:|---:|
| `03a098f` | 0.547–0.606 ms | 0.047–0.065 ms |
| Column advance kept in the context per face, size, and scale | 0.219–0.231 ms | 0.048–0.060 ms |
| Identifier scan by byte, prose words rejected without the full test | 0.191–0.202 ms | 0.048–0.055 ms |

The rest of the gap to 0.094 ms was the identifier scan (about a quarter of
the eager frame), the escape pass, and the wider markdown layout of
`66c9065`.

At `97f6688`, `samply` of the eager workload put 26% of the samples in
`identifiers::append` (21% in its own byte loop), 18% in the markdown
renderer, 7% in the escape pass, 15% in tessellation, and 14% in egui's
galley cache. The next comparison used three interleaved runs per build on
arm64 macOS 27.2.1 with rustc 1.100.1 (load average 11–55).

| Build | Eager p50 | Viewport cache p50 |
|---|---:|---:|
| `97f6688` | 0.196–0.207 ms | 0.046–0.051 ms |
| Borrow unchanged escaped text. The identifier scan classifies bytes by table and tests only words with a colon, a digit, or 16 hex digits | 0.161–0.167 ms | 0.048–0.051 ms |
| The printable test of the escape pass without short-circuits, compiled to vector compares | 0.145–0.154 ms | 0.047–0.051 ms |
| Parsed body parts kept per message text | 0.113–0.116 ms | 0.046–0.050 ms |

With `AIRC_PROFILE_REVISED`, eager p50 was 0.114–0.115 ms. The parts of a
message body (escaped, scanned, and parsed into layout jobs) are kept by
their text, kind of row, addressed names, forge settings, and typography,
and reused at any width. A body with a highlighted code block is laid out
anew, since its highlighting arrives later. A row laid out again, after a
change of width or an invalidation, then lays out galleys only. An
identifier scan that updated the word state by masks instead of branching
at each word boundary was slower (0.155–0.158 ms) and was not kept.

In the eager row layout that remains, the header takes about a third
of the time to format timestamps and build default preferences per row.
This profile installs no preferences. Galley layout and egui's hashing of
layout jobs take most of the body's share.

In the original eager workload, macOS `sample` showed the UTF-8 escape pass,
text layout hashing, and tessellation among the active stacks. A printable
ASCII fast path avoids the escape pass for ordinary text, and cached galleys
reuse the escaped layout as rows re-enter view. The benchmark measures CPU
frame work for a synthetic conversation. It excludes daemon round trips and
GPU presentation.

### Metal pacing

A native Metal probe drove the timeline in both directions through 36
synthetic 3840 × 2160 image attachments. The release build injected one
36-point wheel event per frame for 420 frames after 45 warm-up frames.
With the UI-thread sleep in `2129854`, two runs measured median frame
intervals of 9.21–9.28 ms and 6–18 intervals over 12 ms per run. With
Metal pacing alone, medians were 8.32–8.33 ms and 0–5 intervals were
over 12 ms. These are application frame-start intervals on arm64 macOS
27.2.1 with rustc 1.100.1.

### Native scroll profile with author changes

An optimized native Metal probe compared `97c0999` with targeted row
invalidation on an Apple M1 Pro running arm64 macOS 27.2.1 and rustc 1.100.1.
A loopback daemon served four delegated identities that alternated across 36
messages with Rust and Python code blocks and 3840 × 2160 PNG attachments.
The 1180 × 780 point window ran at 2× scale. Each run injected one 108-point
wheel event per frame, with 480 warm-up and 480 measured frames and a change
of direction every 240 frames. Each workload ran twice with the build order
reversed on the second repeat. The update workloads either toggled an
offscreen saved mark or changed display names, with 20 daemon writes per run.

| Workload | UI p95 before (ms) | UI p95 after (ms) | Frame interval p95 before (ms) | Frame interval p95 after (ms) |
|---|---:|---:|---:|---:|
| Scroll with alternating authors | 0.738–1.285 | 1.132–1.213 | 9.572–11.018 | 9.755–10.707 |
| Scroll with offscreen saved-mark changes | 1.259–1.412 | 0.171–0.875 | 9.543–9.703 | 8.659–9.041 |
| Scroll with live display-name changes | 1.159–1.587 | 0.596–1.050 | 9.397–9.816 | 8.649–9.354 |

UI timings cover `Chat::show` through paint-shape generation. Frame intervals
measure time between application frame starts and exclude direct measurement
of GPU presentation. Both builds showed all four authors and all 20 revised
names in each profile run. Painted content varied under the same scroll
input. During the profile runs, code blocks were present in 371–375 of 480
frames before the change and all 480 after it. The steady scroll measurements
varied between repeats.

### Image preview profile

```sh
cargo test --release -p airc-gui profile_image_previews -- --ignored --nocapture
```

The workload uses synthetic screenshots with pane boundaries and fine edges.
It measures decoding and preparing texture pixels on the CPU, excluding
daemon requests and GPU uploads. Measurements are from arm64 macOS 27.2.1
with rustc 1.100.1 and the default desktop features. Each case has one warm-up
and 30 measured runs. The baseline uses `e97e193` with the profiling harness.
The optimized column shows the range across two runs of the workload.

| Image | Target | Baseline p50 / p95 | Optimized p50 / p95 |
|---|---|---:|---:|
| PNG 1024 × 576 | Inline | 10.10 / 12.32 ms | 1.03–1.05 / 1.33–1.34 ms |
| PNG 3840 × 2160 | Inline | 43.96 / 46.37 ms | 12.14–12.31 / 12.96–13.58 ms |
| JPEG 3840 × 2160 | Inline | 52.28 / 53.35 ms | 20.84–20.91 / 21.31–22.31 ms |
| PNG 3840 × 2160 | Viewer | 141.39 / 145.01 ms | 9.17–9.31 / 9.83–10.45 ms |
| PNG 7979 × 2298 | Viewer | 145.48 / 146.90 ms | 34.63–34.77 / 35.84–37.15 ms |

## macOS application and disk image

```sh
scripts/package-macos.sh                     # ad hoc signatures
scripts/package-macos.sh --sign              # Developer ID, notarized when credentials are set
```

Packaging requires an Apple silicon Mac, the `aarch64-apple-darwin` target,
Xcode command line tools and Python 3. The deployment target and
`LSMinimumSystemVersion` are macOS 11.0. The script builds the release
client and command without installing anything with Cargo.

| Output under `target/macos` | Contents |
|---|---|
| `AiRC.app` | Bundle assembled from `scripts/macos/Info.plist.in` |
| `AiRC-VERSION-macos-aarch64.dmg` | Application disk image |
| `airc-VERSION-macos-aarch64.zip` | Command alone |

`Contents/MacOS` holds `airc-gui` beside `airc`. The client name avoids
a collision between `AiRC` and `airc` on case-insensitive volumes.
[Installing the bundled command](gui-connections.md#how-the-macos-bundle-installs-the-command)

### Signing and notarization

- Without `--sign`, every program has an ad hoc signature, and other machines
  block the first launch of a downloaded copy. See
  [Opening an unsigned build](gui.md#opening-an-unsigned-build). `--sign` signs the command, the bundle, and
  the image with the hardened runtime and a secure timestamp, using
  `AIRC_SIGNING_IDENTITY` or else the keychain's first "Developer ID
  Application" identity. The programs need no entitlements.
- With `--sign`, `notarytool` notarizes when `APPLE_KEYCHAIN_PROFILE`, or
  `APPLE_API_KEY`, `APPLE_API_ISSUER`, and `APPLE_API_KEY_PATH`, or
  `APPLE_ID`, `APPLE_PASSWORD`, and `APPLE_TEAM_ID` are set. The app is
  notarized and stapled before the image is made, so a copy dragged to
  `/Applications` opens offline. Then the image is notarized and stapled,
  and the zip is notarized. A rejection prints Apple's log. Stapling and
  its validation are retried. `spctl` assesses the image and the app on it.

### Disk image checks and icon

- The image's window shows `README.txt` under the icons, with the install
  steps and the [first-launch steps](gui.md#opening-an-unsigned-build).
- `dmgbuild`, pinned by hash in `scripts/macos/dmg-requirements.txt` and
  installed into `target/dmg-venv`, writes the image's window layout from
  `scripts/macos/dmg/settings.py`. No Finder session or Automation
  permission is needed.
- Before signing the image, the script mounts it and checks the
  `Applications` link, the window layout, `Info.plist`, the icon, that the
  binaries contain only arm64, the bundle's signature, and that each program answers
  `--version` with its own name.
- The bundle uses `crates/gui/assets/icon/airc.icns`. The window and
  Dock use `airc-512.png`. Run `python3 scripts/render-icon.py` on macOS
  to regenerate both. Cargo renders each size with the [folded Ai painter](#folded-ai)
  and the default Lavender palette. `iconutil` packages the ten images.
- macOS supplies the notification icon from the app bundle. If a banner
  still shows an older icon, check which copies of `AiRC.app` Launch
  Services has registered for `com.github.hugoferreira.airc`. Local
  development builds share that identifier with the packaged app.
