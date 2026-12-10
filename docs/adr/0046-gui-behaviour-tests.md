# ADR 0046: Migrate desktop behaviour tests to executable Gherkin

## Status

Proposed. Desktop feature migration is pending.

## Context

`airc-gui` tests notification policy, settings, rendering, the timeline,
the composer, and application workflows. It uses local models, recorded
notifications, and headless egui frames. Its `Screen` fixture already
clicks labels, types, presses keys, waits for labels, and paints frames.
Twenty-four of its tests start loopback daemons through the same
library target.
[Desktop reference](../gui.md) ·
[Headless fixture](../../crates/gui/src/app/tests/fixture.rs)

The [workspace assessment](../workspace-behaviour-assessment.md#dispositions-by-crate-and-integration-family)
retained notification eligibility and formatting, recorded delivery and
withdrawal, and found that timeline, focus, scrolling, geometry, and
administration need egui event and widget observations. A step can feed
input to the headless screen and read the painted frame, so needing
those observations is not a reason to retain Rust under the
[decision rule](../crate-behaviour-migration.md#decision-rule). This ADR
replaces that disposition.

The working tree has 172 tests, 3 of them ignored; the baseline at
`2063a5d` ran 170, and uncommitted timeline work adds the rest. Laid out as Examples rows, they
show these gaps:

- Notification eligibility sets one condition per case. No row combines
  conditions, such as a muted and watched stream or a read row under Do
  Not Disturb, so the order in which `decide` applies them is untested.
  Mute and watch are tested with mentions only, and a mention in the
  main channel of a watched sub-channel is untested.
- The `gui.yaml` upgrade fixtures hold only default values, so a reset
  would pass as preservation.
- Peer states `Connected` with and without a saved address, daemon
  presence `Connected`, reply times in the same and an earlier year,
  three reactor-name forms, a GitLab issue reference, and most message
  kinds in the toolbar outline have no row.
- Routing refusals are checked with `is_err()`, not their text.
- Typography bounds, revise permissions for readers, and four of the
  six status-clear durations have no row.

## Decision

Migrate the desktop tests into features under
`crates/gui/tests/features/<subject>/`. The bindings use crate-internal
types such as `Alerts`, `Timeline`, and `Chat`, so they run in the
library's own test modules, with a runner there. Daemon-backed scenarios
run through the existing `Fixture` and `Screen`. Name the identity,
stream, event, and UI state that determine each result.

The daemon-backed notification journeys
`mentions_notify_unless_held_back_and_a_click_opens_them` and
`edits_and_retractions_show_and_take_back_their_notifications` belong to
[ADR 0040](0040-integration-behaviour-tests.md). This ADR owns every
other desktop test.

| Source | Disposition |
|---|---|
| `notify/tests.rs`, 10 tests | Scenarios and outlines in `notifications/eligibility.feature`, `notifications/lifecycle.feature`, and `notifications/generic-content.feature`. `escape_markup` and `cut` keep their limits in Rust as a split of `peer_text_is_escaped_flattened_and_cut`. |
| `settings.rs`, 8 tests | Scenarios with `gui.yaml` document strings and outlines over versions, refused documents, and refusing operations in `settings/gui-yaml.feature`. |
| `settings.rs`: `sizes_stay_within_what_a_window_takes` | Split. A `gui.yaml` window size outside the range opens at the bounded size, as a row of `settings/ranges.feature`. The clamp of non-finite floats stays in Rust: an internal calculation with no reader. |
| `app/compose.rs`, `composer.rs`, `succession.rs`, `mention.rs` | Outlines in `composer/routing.feature`, `composer/completion.feature`, and `composer/mentions.feature`. |
| `app/tests.rs` and `app/tests/*`, 22 daemon-backed tests | Scenarios in `workspace/`, `daemon-window/`, `composer/attachments.feature`, `composer/drafts.feature`, and `participants/direct.feature`. The three-daemon channel lifecycle test splits into one scenario per journey. Three of these need no daemon and drop it. `participant::get` equal to `participant::read` moves to an `airc-api` test. The SSH mismatch check stays with `airc_api::ssh`. |
| `app/tests.rs`: `closing_search_and_activity_cancels_only_its_own_jump` | Rust. It sets `pending_jump` directly because no user action produces that state deterministically. |
| `app/tests/fixture.rs`: `a_covering_widget_blocks_presses_until_it_is_gone` | Rust. It tests the harness, not the desktop. |
| `timeline/tests.rs`, 14 tests | Scenarios in `timeline/chronology.feature`, `timeline/scroll-anchor.feature`, and `timeline/row-actions.feature`. Row-cache keys, eviction, body reuse through `Arc::ptr_eq`, and fitted-height formulas stay in Rust as splits: internal caches and calculations with no reader. |
| `a_click_on_a_link_opens_its_web_address_and_nothing_else_does` | Split. Clicking a named link becomes a scenario. The sweep over a grid of points stays in Rust: generated cases. |
| `opening_and_repainting_a_stream_only_builds_nearby_rows`, `profile_timeline` | Rust: measurement. The first adds a scenario that a jump shows the first message. |
| `first_and_continued_rows_wrap_at_one_width`, `fence_width_uses_the_messages_pane_and_respects_the_composer_edge` | Rust: internal calculations. The second adds a scenario that a code panel ends before the composer edge. |
| `message/*`, 16 tests | Scenarios and outlines in `timeline/forwards.feature`, `timeline/saved.feature`, `timeline/row-actions.feature`, `rendering/tables.feature`, `rendering/forge-references.feature`, and `rendering/code-blocks.feature`. Cache reuse and height sums stay in Rust as splits. |
| `a_body_laid_out_again_from_kept_parts_matches_a_fresh_layout` | Rust: internal cache equality. |
| `a_forge_icon_stays_on_the_row_of_its_reference_at_every_width` | Rust: generated cases, a sweep over widths. |
| `markdown.rs`, `identifiers.rs`, `forge.rs`, `theme.rs`, `patch.rs`, `patch/parse.rs`, `people.rs` names, `imaging.rs` refusals | Outlines in `rendering/`, `participants/names.feature`, and `rendering/peer-text.feature`, which shares escaping wording with the notification features. Pixel equality, `Cow::Borrowed`, and the forge store's change flag stay in Rust as splits. |
| `syntax.rs`: `languages_and_their_aliases_share_a_name` | Outline in `rendering/code-blocks.feature`. |
| `syntax.rs`: the other 3 tests | Rust: ticket reuse, least-recently-used eviction, and size budgets of an internal cache. Two add scenarios that a Rust block is coloured and an unknown language is shown plain. |
| `typography.rs`: `values_outside_their_ranges_are_brought_in` | Outline in `settings/ranges.feature`. |
| `typography.rs`: the other 4 tests; `patch/pane.rs`: `diff_text_is_centered_and_uses_the_same_baseline_in_each_band` | Rust: glyph and column geometry calculations with no reader. |
| `imaging.rs`: `packed_pixels_match_box_thumbnails_including_alpha`; `people.rs`: `a_large_picture_becomes_a_small_square_within_the_limit` and `tints_are_stable_and_differ_between_identities`; `emoji.rs`: `native_emoji_raster_retains_color_and_alpha` | Rust: pixel equality, a byte budget over computed images, and a hash property. |
| `previews.rs`, 2 tests | Rust: texture reuse and the byte budget of an internal cache. The first adds a scenario that Escape closes the viewer. |
| `previews/profile.rs`: `profile_image_previews` | Rust: measurement. |
| `emoji/picker.rs`: `every_emoji_offered_for_reactions_and_statuses_is_a_reaction_emoji` | Rust: generated cases over `emojis::iter()`. |
| `emoji/*`, `preferences.rs`, other 4 tests | Scenarios in `reactions/picker.feature` and `reactions/summary.feature`. Catalogue counts stay in Rust as a split. |
| `commands.rs`: `table_has_unique_commands_ids_and_shortcuts` | Rust: generated cases, a pairwise loop over the command table. |
| `main.rs`: `icon_is_square`; `icons/inspector.rs`: `glyph_inspector` and `glyphs_stay_inside_their_square` | Rust: an image property, a tool that writes a PNG, and a loop over every glyph. |
| `update_check.rs`, `later.rs`, `daemon_label.rs`, `dialog/forms.rs`, `profile/form.rs`, `participant/model.rs` | Scenarios and outlines in `daemon-window/updates.feature`, `timeline/saved.feature`, `daemon-window/status.feature`, `participants/profile.feature`, and `workspace/`. |
| `service/*`, 16 tests | Scenarios and outlines in `service/command-install.feature`, `service/answers.feature`, and `daemon-window/network-form.feature`. |
| `service/command.rs`: `an_older_install_decided_before_a_newer_one_does_not_win`, `concurrent_installs_leave_one_whole_file` | Rust: non-linear control. Scoped threads race through a `Barrier`. |

New rows cover the gaps listed in the context.

Start with `notifications/eligibility.feature`. Add a row in which a
stream is both muted and watched, using only the first scenario's steps.
Then migrate the notification lifecycle, settings, and the remaining
families. Daemon-backed steps reuse the Node and CLI wording for sharing
a channel, sending, replying, and reading Activity. Apply the
[BDD guide](../bdd-best-practices.md) and the
[crate-local migration procedure](../crate-behaviour-migration.md).

## Consequences

The features show which UI state and event make a notification
eligible, which settings forms are accepted, how the timeline keeps its
place, and what each workflow shows. A missing combination appears as
an absent row.

Thirty-two Rust tests remain, three of them measurements, and about
sixteen split invariants, each for a reason named above. The crate gains
`airc-testing` as a development dependency, as
[ADR 0047](0047-shared-behaviour-test-crate.md) requires. Step matching
is checked at run time.

The desktop migration in ADR 0040 waits for the notification families
of this ADR.

## Verification

`cargo test --locked -p airc-gui` runs the native baseline: 167 passed
and 3 ignored. The baseline recorded one failure of
`connected_button_switches_local_daemons_and_keeps_their_drafts_separate`
on a concurrent run and a pass on a serial rerun. Whether that test is
flaky or limited by file descriptors is not established. Resolve it
before its scenario replaces it.

Map each assertion to a scenario observation or a retained test. Select
the eligibility outline by tag and reverse one expected decision. Check
the reported stream and exact decision, then run the full GUI targets.
Review each binding against its step text.
