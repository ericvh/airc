//! The renderer's inline text: styles, inline code, links, forge
//! references, mentions and measurements.

use egui::{Color32, FontFamily, FontId, Stroke, TextFormat};
use pulldown_cmark::HeadingLevel;

use crate::{identifiers, theme};
use theme::{INLINE_CODE, MUTED, PROSE, TEXT, accent};

use super::super::{CheckState, FORGE_ICON_SPACE, Link, address, split_underline};
use super::Renderer;

impl Renderer<'_> {
    pub(super) fn write(&mut self, text: &str, style: TextFormat) {
        self.flush_break();
        identifiers::append(&mut self.job, &theme::literal_text(text, true), &style);
    }

    pub(super) fn inline_code(&mut self, text: &str) {
        use crate::forge::Kind;

        // A task report may put the commit label inside the backticks.
        // Keep commands, arbitrary snippets and explicit link labels literal.
        if self.links.is_empty()
            && let Some(found) = self.forge.and_then(|forge| forge.first(text))
            && found.range.end == text.len()
            && matches!(found.kind, Kind::Commit | Kind::File)
        {
            let prefix = &text[..found.range.start];
            if !prefix.is_empty() {
                let label = prefix.trim_end();
                if found.kind != Kind::Commit
                    || !(label.eq_ignore_ascii_case("commit")
                        || label.eq_ignore_ascii_case("local commit"))
                {
                    return self.write_code(text);
                }
                self.write_code(label);
                self.write(&prefix[label.len()..], self.style());
            }
            self.write_reference(text, found, &self.code_style());
        } else {
            self.write_code(text);
        }
    }

    pub(super) fn write_code(&mut self, text: &str) {
        let style = self.code_style();
        if text.contains('\t') {
            self.write(&text.replace('\t', "    "), style);
        } else {
            self.write(text, style);
        }
    }

    pub(super) fn inline(&mut self, mut text: &str, progress: Option<&str>, escaped: bool) {
        if let Some(rest) = progress.and_then(|mark| text.strip_prefix(mark)) {
            self.check(CheckState::Active);
            text = rest;
        }
        let style = self.style();
        if !escaped {
            while let Some((before, value, after)) = split_underline(text) {
                self.plain(before, style.clone());
                self.write(
                    value,
                    TextFormat {
                        underline: Stroke::new(1.0_f32, style.color),
                        ..style.clone()
                    },
                );
                text = after;
            }
        }
        if !text.is_empty() {
            self.plain(text, style);
        }
    }

    /// Writes bare web addresses and configured forge references as links.
    fn plain(&mut self, mut text: &str, style: TextFormat) {
        while self.links.is_empty() {
            let web = address(text);
            let limit = web.as_ref().map_or(text.len(), |range| range.start);
            if let Some(found) = self.forge.and_then(|forge| forge.first(&text[..limit])) {
                let end = found.range.end;
                self.words(&text[..found.range.start], style.clone());
                self.write_reference(text, found, &style);
                text = &text[end..];
            } else if let Some(range) = web {
                self.words(&text[..range.start], style.clone());
                let label = &text[range.clone()];
                let link = self.write_link(label, label.to_owned(), None, &style);
                self.targets.push(link);
                text = &text[range.end..];
            } else {
                break;
            }
        }
        if !text.is_empty() {
            self.words(text, style);
        }
    }

    fn write_reference(&mut self, text: &str, found: crate::forge::Reference, style: &TextFormat) {
        let label = &text[found.range];
        let mut link = self.write_link(label, found.url, Some(found.kind), style);
        // Keep one icon and a continuous code background across all ranges.
        let end = self.job.text.len();
        for (start, url) in found.lines {
            let start = end - label.len() + start;
            link.label.end = start - 1;
            self.targets.push(link);
            link = Link {
                label: start..end,
                preview: self.forge.and_then(|f| f.preview(&url)).map(Box::new),
                url,
                forge: None,
            };
        }
        self.targets.push(link);
    }

    fn write_link(
        &mut self,
        label: &str,
        url: String,
        forge: Option<crate::forge::Kind>,
        style: &TextFormat,
    ) -> Link {
        self.flush_break();
        let offset = self.job.text.len();
        if forge.is_some() {
            // Room for the icon, which the body paints over this space:
            // about one em wide.
            self.write(
                FORGE_ICON_SPACE,
                TextFormat {
                    color: accent(),
                    background: Color32::TRANSPARENT,
                    background_margin: egui::Margin::ZERO,
                    extra_letter_spacing: style.font_id.size * 0.3,
                    ..style.clone()
                },
            );
        }
        let format = TextFormat {
            color: accent(),
            underline: Stroke::new(1.0, accent()),
            ..style.clone()
        };
        if forge == Some(crate::forge::Kind::File) {
            self.job.append(
                label,
                0.0,
                TextFormat {
                    font_id: FontId::monospace(self.typography.code_size()),
                    color: TEXT.lerp_to_gamma(accent(), 0.65),
                    underline: Stroke::new(1.0, accent().gamma_multiply(0.45)),
                    ..format
                },
            );
        } else if forge == Some(crate::forge::Kind::Commit) {
            let hash = label.rsplit('@').next().unwrap_or(label);
            let (visible, suffix) = label.split_at(label.len() - hash.len().saturating_sub(10));
            let mut format = format;
            if !label.contains('/') && format.font_id.family != FontFamily::Monospace {
                format.font_id =
                    FontId::monospace(crate::typography::monospaced(format.font_id.size));
            }
            self.job.append(visible, 0.0, format);
            // Keep the whole hash in egui's selectable text while only
            // the identifying prefix takes space on the line.
            if !suffix.is_empty() {
                self.job.append(
                    suffix,
                    0.0,
                    TextFormat {
                        line_height: style.line_height,
                        ..TextFormat::simple(FontId::monospace(f32::EPSILON), Color32::TRANSPARENT)
                    },
                );
            }
        } else if forge.is_some() && label.contains('/') {
            // Keep a single underline across the repository and issue number.
            self.job.append(&theme::literal(label, true), 0.0, format);
        } else {
            self.write(label, format);
        }
        Link {
            label: offset..self.job.text.len(),
            preview: self.forge.and_then(|f| f.preview(&url)).map(Box::new),
            url,
            forge,
        }
    }

    /// Writes text that holds no link, with each mention in it marked.
    fn words(&mut self, mut text: &str, style: TextFormat) {
        while let Some(found) = crate::mention::first(text, self.addressed) {
            if found.start > 0 {
                self.prose(&text[..found.start], style.clone());
            }
            self.write(&text[found.clone()], self.typography.mention(style.clone()));
            text = &text[found.end..];
        }
        if !text.is_empty() {
            self.prose(text, style);
        }
    }

    /// Keep a measurement on one line. Code, destinations and literal
    /// link labels bypass this substitution.
    fn prose(&mut self, text: &str, style: TextFormat) {
        const UNITS: &[&str] = &[
            "ns", "µs", "μs", "us", "ms", "s", "sec", "min", "h", "B", "kB", "KB", "MB", "GB",
            "TB", "KiB", "MiB", "GiB", "TiB", "Hz", "kHz", "MHz", "GHz", "px", "pt", "%", "°C",
            "°F", "mm", "cm", "m", "km", "g", "kg",
        ];
        let mut start = 0;
        if self.links.is_empty() {
            for (space, _) in text.match_indices(' ') {
                if !text[..space].ends_with(|ch: char| ch.is_ascii_digit()) {
                    continue;
                }
                let next = &text[space + 1..];
                let unit = next
                    .split(|ch: char| !ch.is_alphanumeric() && !matches!(ch, '%' | '°' | '_'))
                    .next()
                    .unwrap_or_default();
                if UNITS.contains(&unit) {
                    self.write(&text[start..space], style.clone());
                    self.write("\u{a0}", style.clone());
                    start = space + 1;
                }
            }
        }
        self.write(&text[start..], style);
    }

    pub(super) fn style(&self) -> TextFormat {
        let level = self.heading.map(|level| match level {
            HeadingLevel::H1 => 1,
            HeadingLevel::H2 => 2,
            _ => 3,
        });
        let mut style = match level {
            Some(level) => self.typography.heading(level, Color32::WHITE),
            None if self.table_header => TextFormat {
                font_id: FontId::new(self.typography.size, theme::bold_family()),
                ..self.typography.body(Color32::WHITE)
            },
            None if self.strong != 0 => self.typography.strong(Color32::WHITE),
            None => self
                .typography
                .body(if self.quote > 0 { MUTED } else { PROSE }),
        };
        style.italics = self.emphasis != 0;
        // The text of a finished checklist item recedes.
        if self.items.last() == Some(&Some(CheckState::Done)) {
            style.color = MUTED;
        }
        if self.strike != 0 {
            style.strikethrough = Stroke::new(1.0_f32, style.color);
        }
        if !self.links.is_empty() {
            style.color = accent();
            style.underline = Stroke::new(1.0_f32, accent());
        }
        style
    }

    pub(super) fn code_style(&self) -> TextFormat {
        let style = self.style();
        TextFormat {
            font_id: FontId::new(self.typography.code_size(), FontFamily::Monospace),
            background: INLINE_CODE,
            background_margin: egui::Margin::symmetric(3, 0),
            background_corner_radius: egui::CornerRadius::same(3),
            expand_bg: 0.0,
            line_height: Some(self.typography.leading()),
            ..style
        }
    }
}
