//! Message previews for surfaces that accept only plain text.

use pulldown_cmark::{Event, Parser, Tag, TagEnd, TextMergeWithOffset};

use super::{active_mark, options, split_underline};

/// Keep link labels, image descriptions and literal code. The caller
/// escapes the resulting text (including decoded entities) for display.
pub(crate) fn plain_text(source: &str) -> String {
    let mut output = String::new();
    let mut code = false;
    let mut item_start = false;
    let events = Parser::new_ext(source, options()).into_offset_iter();
    for (event, range) in TextMergeWithOffset::new(events) {
        match event {
            Event::Start(Tag::Item) => {
                output.push(' ');
                item_start = true;
                continue;
            }
            Event::Start(Tag::Paragraph) if item_start => continue,
            Event::Start(Tag::CodeBlock(_)) => {
                output.push(' ');
                code = true;
            }
            Event::End(TagEnd::CodeBlock) => {
                output.push(' ');
                code = false;
            }
            Event::Text(value) if !code => {
                let mut text = value.as_ref();
                if item_start
                    && let Some(mark) = active_mark(source, range.start)
                    && let Some(rest) = text.strip_prefix(mark)
                {
                    output.push_str("◐ ");
                    text = rest;
                }
                if !source[range].contains("\\+") {
                    while let Some((before, value, after)) = split_underline(text) {
                        output.push_str(before);
                        output.push_str(value);
                        text = after;
                    }
                }
                output.push_str(text);
            }
            Event::Text(value)
            | Event::Code(value)
            | Event::Html(value)
            | Event::InlineHtml(value) => {
                output.push_str(&value);
            }
            Event::TaskListMarker(done) => output.push_str(if done { "☑ " } else { "☐ " }),
            Event::SoftBreak
            | Event::HardBreak
            | Event::Rule
            | Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::TableCell
                | TagEnd::HtmlBlock,
            ) => output.push(' '),
            _ => {}
        }
        item_start = false;
    }
    output
}
