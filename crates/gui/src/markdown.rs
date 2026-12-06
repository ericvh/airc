//! Presentation-only Markdown for messages. Links remain literal text.

use egui::{Color32, FontFamily, FontId, Stroke, TextFormat, text::LayoutJob};

use crate::theme::{ACCENT, BORDER, MUTED, SURFACE, TEXT};

pub(crate) fn layout(text: &str, width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    let style = TextFormat::simple(FontId::proportional(14.0), TEXT);
    if !text
        .bytes()
        .any(|byte| matches!(byte, b'*' | b'+' | b'~' | b'`' | b'[' | b'>' | b'#' | b'-'))
    {
        job.append(text, 0.0, style);
        return job;
    }
    let mut fence = false;
    let mut first = true;
    for line in text.split('\n') {
        if line.trim() == "```" {
            fence = !fence;
            continue;
        }
        if !first {
            job.append("\n", 0.0, style.clone());
        }
        first = false;
        if fence {
            job.append(line, 0.0, code(&style));
            continue;
        }
        let (line, lead, format) = if let Some(rest) = line.strip_prefix("> ") {
            (
                rest,
                "│  ",
                TextFormat {
                    color: MUTED,
                    ..style.clone()
                },
            )
        } else if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            (rest, "•  ", style.clone())
        } else if let Some(rest) = line.strip_prefix("## ").or_else(|| line.strip_prefix("# ")) {
            (
                rest,
                "",
                TextFormat {
                    font_id: FontId::new(18.0, crate::theme::bold_family()),
                    ..strong(&style)
                },
            )
        } else {
            (line, "", style.clone())
        };
        job.append(lead, 0.0, format.clone());
        inline(&mut job, line, &format);
    }
    job
}

fn strong(style: &TextFormat) -> TextFormat {
    TextFormat {
        font_id: FontId::new(style.font_id.size, crate::theme::bold_family()),
        color: Color32::WHITE,
        ..style.clone()
    }
}

fn code(style: &TextFormat) -> TextFormat {
    TextFormat {
        font_id: FontId::new(style.font_id.size, FontFamily::Monospace),
        background: SURFACE,
        ..style.clone()
    }
}

fn inline(job: &mut LayoutJob, mut line: &str, base: &TextFormat) {
    let after_last_link = line.rfind(')').map_or(line.len(), |at| line.len() - at - 1);
    while let Some(start) = line.find(['*', '+', '~', '`', '[']) {
        job.append(&line[..start], 0.0, base.clone());
        line = &line[start..];
        if line.len() > after_last_link
            && let Some(rest) = line.strip_prefix('[')
            && let Some((label, destination)) = rest.split_once("](")
            && let Some((url, tail)) = destination.split_once(')')
            && !label.is_empty()
            && !url.is_empty()
        {
            job.append(
                label,
                0.0,
                TextFormat {
                    underline: Stroke::new(1.0_f32, ACCENT),
                    color: ACCENT,
                    ..base.clone()
                },
            );
            job.append(" (", 0.0, base.clone());
            job.append(
                url,
                0.0,
                TextFormat {
                    color: MUTED,
                    ..base.clone()
                },
            );
            job.append(")", 0.0, base.clone());
            line = tail;
            continue;
        }
        let marker = ["**", "++", "~~", "*", "`"]
            .into_iter()
            .find(|marker| line.starts_with(marker));
        if let Some(marker) = marker
            && let Some((inner, tail)) = line[marker.len()..].split_once(marker)
            && !inner.trim().is_empty()
        {
            let style = match marker {
                "**" => strong(base),
                "++" => TextFormat {
                    underline: Stroke::new(1.0_f32, BORDER.gamma_multiply(2.1)),
                    ..base.clone()
                },
                "~~" => TextFormat {
                    strikethrough: Stroke::new(1.0_f32, MUTED),
                    ..base.clone()
                },
                "*" => TextFormat {
                    italics: true,
                    ..base.clone()
                },
                "`" => code(base),
                _ => unreachable!("known Markdown marker"),
            };
            job.append(inner, 0.0, style);
            line = tail;
        } else {
            job.append(&line[..1], 0.0, base.clone());
            line = &line[1..];
        }
    }
    job.append(line, 0.0, base.clone());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_chat_text_and_leaves_link_destinations_inert() {
        let job = layout(
            "> **review** the [build](https://example.test)\n```\na * b\n```",
            300.0,
        );
        assert_eq!(
            job.text,
            "│  review the build (https://example.test)\na * b"
        );
        assert!(
            job.sections
                .iter()
                .any(|section| section.format.underline.color == ACCENT)
        );
        assert!(
            job.sections
                .iter()
                .any(|section| section.format.font_id.family == FontFamily::Monospace)
        );
    }
}
