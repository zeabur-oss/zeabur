//! A template's README as a small tree the web shows with its own components.
//!
//! Each catalog release from v0.6.3 on holds `templates/<id>/README.md`, `README.zh-TW.md` and
//! `README.zh-CN.md`, and lists the languages in the template file's `readmes`. [`parse`] reads
//! CommonMark into [`Block`]s and keeps only headings, paragraphs, lists, code blocks, inline
//! code, emphasis, strong text, http and https links and line breaks. Raw HTML and images are
//! dropped. A link to anything else, such as a screen of Zeabur, becomes its text.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// How deep lists and inline styles nest; deeper content becomes plain text.
const MAX_DEPTH: usize = 16;

/// A language a README is written in.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize, ToSchema,
)]
#[schema(as = ReadmeLanguage)]
#[derive(strum::VariantArray)]
pub enum Language {
    /// English, `README.md`.
    #[default]
    #[serde(rename = "en")]
    En,
    /// Traditional Chinese, `README.zh-TW.md`.
    #[serde(rename = "zh-TW")]
    ZhTw,
    /// Simplified Chinese, `README.zh-CN.md`.
    #[serde(rename = "zh-CN")]
    ZhCn,
}

impl Language {
    /// Every language.
    pub const ALL: &'static [Self] = <Self as strum::VariantArray>::VARIANTS;

    /// The tag the template file's `readmes` lists (`zh-TW`).
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::ZhTw => "zh-TW",
            Self::ZhCn => "zh-CN",
        }
    }

    /// The README of template `id` in this language, as a path of the catalog API
    /// (`templates/ghost/README.zh-TW.md`).
    #[must_use]
    pub fn path(self, id: &str) -> String {
        match self {
            Self::En => format!("templates/{id}/README.md"),
            Self::ZhTw | Self::ZhCn => format!("templates/{id}/README.{}.md", self.tag()),
        }
    }

    /// The language to read when a person wants `self` and the release has `listed`:
    /// `self`, else English; `None` when neither is there.
    #[must_use]
    pub fn pick(self, listed: &[String]) -> Option<Self> {
        [self, Self::En]
            .into_iter()
            .find(|l| listed.iter().any(|tag| tag == l.tag()))
    }
}

/// A block of a README.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
#[schema(as = ReadmeBlock)]
pub enum Block {
    /// A heading.
    Heading {
        /// 1 to 6, as `#` to `######`.
        level: u8,
        /// Its text.
        content: Vec<Inline>,
    },
    /// A paragraph.
    Paragraph {
        /// Its text.
        content: Vec<Inline>,
    },
    /// A list.
    List {
        /// Numbered, or with bullets.
        ordered: bool,
        /// Each item's blocks.
        #[schema(no_recursion)]
        items: Vec<Vec<Self>>,
    },
    /// Code, kept as written.
    Code {
        /// The language its fence names (`sh`).
        #[serde(skip_serializing_if = "Option::is_none")]
        language: Option<String>,
        /// The code.
        code: String,
    },
}

/// Text inside a block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
#[schema(as = ReadmeInline)]
pub enum Inline {
    /// Plain text.
    Text {
        /// The text.
        text: String,
    },
    /// Inline code.
    Code {
        /// The code.
        code: String,
    },
    /// Emphasised text.
    Emphasis {
        /// Its text.
        #[schema(no_recursion)]
        content: Vec<Self>,
    },
    /// Strong text.
    Strong {
        /// Its text.
        #[schema(no_recursion)]
        content: Vec<Self>,
    },
    /// A link to an http or https URL.
    Link {
        /// The URL.
        href: String,
        /// Its text.
        #[schema(no_recursion)]
        content: Vec<Self>,
    },
    /// A hard line break.
    LineBreak,
}

/// The blocks of the CommonMark `markdown`.
#[must_use]
pub fn parse(markdown: &str) -> Vec<Block> {
    Reader {
        events: Parser::new_ext(markdown, Options::empty()),
    }
    .blocks(0)
}

struct Reader<'a> {
    events: Parser<'a>,
}

impl Reader<'_> {
    /// The blocks up to the end of the enclosing tag, which it consumes. Text outside a
    /// paragraph, as in a tight list item, becomes a paragraph.
    fn blocks(&mut self, depth: usize) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut loose = Vec::new();
        while let Some(event) = self.events.next() {
            let Event::Start(tag) = event else {
                if matches!(event, Event::End(_)) {
                    break;
                }
                self.inline(event, depth, &mut loose);
                continue;
            };
            if depth >= MAX_DEPTH {
                push_text(&mut loose, &self.text());
                continue;
            }
            match tag {
                Tag::Paragraph => {
                    paragraph(&mut blocks, &mut loose);
                    let content = self.inlines(depth + 1);
                    if !content.is_empty() {
                        blocks.push(Block::Paragraph { content });
                    }
                }
                Tag::Heading { level, .. } => {
                    paragraph(&mut blocks, &mut loose);
                    blocks.push(Block::Heading {
                        level: heading_level(level),
                        content: self.inlines(depth + 1),
                    });
                }
                Tag::List(start) => {
                    paragraph(&mut blocks, &mut loose);
                    let items = self.items(depth + 1);
                    if !items.is_empty() {
                        blocks.push(Block::List {
                            ordered: start.is_some(),
                            items,
                        });
                    }
                }
                Tag::CodeBlock(kind) => {
                    paragraph(&mut blocks, &mut loose);
                    let language = match kind {
                        CodeBlockKind::Fenced(info) => info
                            .split_whitespace()
                            .next()
                            .filter(|l| !l.is_empty())
                            .map(str::to_owned),
                        CodeBlockKind::Indented => None,
                    };
                    blocks.push(Block::Code {
                        language,
                        code: self.text(),
                    });
                }
                Tag::BlockQuote(_) | Tag::Item => {
                    paragraph(&mut blocks, &mut loose);
                    blocks.extend(self.blocks(depth + 1));
                }
                Tag::Emphasis | Tag::Strong | Tag::Link { .. } | Tag::Image { .. } => {
                    self.inline(Event::Start(tag), depth, &mut loose);
                }
                Tag::HtmlBlock
                | Tag::FootnoteDefinition(_)
                | Tag::DefinitionList
                | Tag::DefinitionListTitle
                | Tag::DefinitionListDefinition
                | Tag::Table(_)
                | Tag::TableHead
                | Tag::TableRow
                | Tag::TableCell
                | Tag::Strikethrough
                | Tag::Superscript
                | Tag::Subscript
                | Tag::MetadataBlock(_) => self.skip(),
            }
        }
        paragraph(&mut blocks, &mut loose);
        blocks
    }

    /// The items of a list, up to its end.
    fn items(&mut self, depth: usize) -> Vec<Vec<Block>> {
        let mut items = Vec::new();
        while let Some(event) = self.events.next() {
            match event {
                Event::Start(Tag::Item) => items.push(self.blocks(depth)),
                Event::End(_) => break,
                Event::Start(_) => self.skip(),
                Event::Text(_)
                | Event::Code(_)
                | Event::InlineMath(_)
                | Event::DisplayMath(_)
                | Event::Html(_)
                | Event::InlineHtml(_)
                | Event::FootnoteReference(_)
                | Event::SoftBreak
                | Event::HardBreak
                | Event::Rule
                | Event::TaskListMarker(_) => {}
            }
        }
        items
    }

    /// The inline content up to the end of the enclosing tag.
    fn inlines(&mut self, depth: usize) -> Vec<Inline> {
        let mut inlines = Vec::new();
        while let Some(event) = self.events.next() {
            if matches!(event, Event::End(_)) {
                break;
            }
            self.inline(event, depth, &mut inlines);
        }
        inlines
    }

    /// Adds `event`, and the content of the tag it starts, to `out`.
    fn inline(&mut self, event: Event<'_>, depth: usize, out: &mut Vec<Inline>) {
        match event {
            Event::Text(text) => push_text(out, &text),
            Event::Code(code) => out.push(Inline::Code {
                code: code.into_string(),
            }),
            Event::SoftBreak => push_text(out, " "),
            Event::HardBreak => out.push(Inline::LineBreak),
            Event::Start(_) if depth >= MAX_DEPTH => push_text(out, &self.text()),
            Event::Start(Tag::Emphasis) => out.push(Inline::Emphasis {
                content: self.inlines(depth + 1),
            }),
            Event::Start(Tag::Strong) => out.push(Inline::Strong {
                content: self.inlines(depth + 1),
            }),
            Event::Start(Tag::Link { dest_url, .. }) => {
                let content = self.inlines(depth + 1);
                if is_web(&dest_url) {
                    out.push(Inline::Link {
                        href: dest_url.into_string(),
                        content,
                    });
                } else {
                    for inline in content {
                        if let Inline::Text { text } = &inline {
                            push_text(out, text);
                        } else {
                            out.push(inline);
                        }
                    }
                }
            }
            Event::Start(_) => self.skip(),
            Event::End(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::Html(_)
            | Event::InlineHtml(_)
            | Event::FootnoteReference(_)
            | Event::Rule
            | Event::TaskListMarker(_) => {}
        }
    }

    /// The text and code up to the end of the enclosing tag, without its structure.
    fn text(&mut self) -> String {
        let mut text = String::new();
        let mut open = 0_usize;
        for event in self.events.by_ref() {
            match event {
                Event::Start(_) => open += 1,
                Event::End(_) if open == 0 => break,
                Event::End(_) => open -= 1,
                Event::Text(t) | Event::Code(t) => text.push_str(&t),
                Event::SoftBreak | Event::HardBreak => text.push('\n'),
                Event::InlineMath(_)
                | Event::DisplayMath(_)
                | Event::Html(_)
                | Event::InlineHtml(_)
                | Event::FootnoteReference(_)
                | Event::Rule
                | Event::TaskListMarker(_) => {}
            }
        }
        text
    }

    /// Drops everything up to the end of the enclosing tag.
    fn skip(&mut self) {
        let mut open = 0_usize;
        for event in self.events.by_ref() {
            match event {
                Event::Start(_) => open += 1,
                Event::End(_) if open == 0 => break,
                Event::End(_) => open -= 1,
                Event::Text(_)
                | Event::Code(_)
                | Event::InlineMath(_)
                | Event::DisplayMath(_)
                | Event::Html(_)
                | Event::InlineHtml(_)
                | Event::FootnoteReference(_)
                | Event::SoftBreak
                | Event::HardBreak
                | Event::Rule
                | Event::TaskListMarker(_) => {}
            }
        }
    }
}

/// Moves the text in `loose` into a paragraph of `blocks`.
fn paragraph(blocks: &mut Vec<Block>, loose: &mut Vec<Inline>) {
    if !loose.is_empty() {
        blocks.push(Block::Paragraph {
            content: std::mem::take(loose),
        });
    }
}

/// Adds `text` to the text at the end of `out`, or as new text.
fn push_text(out: &mut Vec<Inline>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(Inline::Text { text: last }) = out.last_mut() {
        last.push_str(text);
    } else {
        out.push(Inline::Text {
            text: text.to_owned(),
        });
    }
}

fn is_web(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

const fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Inline {
        Inline::Text {
            text: text.to_owned(),
        }
    }

    fn paragraph(content: Vec<Inline>) -> Block {
        Block::Paragraph { content }
    }

    #[test]
    fn keeps_every_supported_node() {
        let markdown = "\
## Getting started

Open **Overview**, then *Logs*.\\
See [Ghost](https://ghost.org/docs/) and `kubectl`.

1. One
2. Two

   ```sh
   kubectl get pods
   ```

- Loose
";
        assert_eq!(
            parse(markdown),
            [
                Block::Heading {
                    level: 2,
                    content: vec![text("Getting started")],
                },
                paragraph(vec![
                    text("Open "),
                    Inline::Strong {
                        content: vec![text("Overview")],
                    },
                    text(", then "),
                    Inline::Emphasis {
                        content: vec![text("Logs")],
                    },
                    text("."),
                    Inline::LineBreak,
                    text("See "),
                    Inline::Link {
                        href: "https://ghost.org/docs/".to_owned(),
                        content: vec![text("Ghost")],
                    },
                    text(" and "),
                    Inline::Code {
                        code: "kubectl".to_owned(),
                    },
                    text("."),
                ]),
                Block::List {
                    ordered: true,
                    items: vec![
                        vec![paragraph(vec![text("One")])],
                        vec![
                            paragraph(vec![text("Two")]),
                            Block::Code {
                                language: Some("sh".to_owned()),
                                code: "kubectl get pods\n".to_owned(),
                            },
                        ],
                    ],
                },
                Block::List {
                    ordered: false,
                    items: vec![vec![paragraph(vec![text("Loose")])]],
                },
            ]
        );
    }

    #[test]
    fn drops_raw_html_images_and_links_that_are_not_http() {
        let markdown = "\
<script>alert(1)</script>

<div onclick=\"x()\">block</div>

Hi <img src=x onerror=alert(1)> there ![logo](https://x.test/a.png).
Open [Networking](/projects/demo), [mail](mailto:a@b.test) or [run](javascript:alert(1)).
";
        let blocks = parse(markdown);
        assert_eq!(
            blocks,
            [paragraph(vec![text(
                "Hi  there . Open Networking, mail or run."
            )])]
        );
        let json = serde_json::to_string(&blocks).unwrap();
        for raw in [
            "<",
            "script",
            "onerror",
            "javascript",
            "logo",
            "png",
            "/projects",
        ] {
            assert!(!json.contains(raw), "{raw} in {json}");
        }
    }

    #[test]
    fn deep_nesting_becomes_text() {
        let markdown = "- ".repeat(10_000) + "deep";
        let blocks = parse(&markdown);
        let json = serde_json::to_string(&blocks).unwrap();
        assert!(json.contains("deep"));
        assert!(json.matches("\"list\"").count() <= MAX_DEPTH);
    }

    #[test]
    fn picks_the_language_else_english() {
        let listed = ["en".to_owned(), "zh-TW".to_owned()];
        assert_eq!(Language::ZhTw.pick(&listed), Some(Language::ZhTw));
        assert_eq!(Language::ZhCn.pick(&listed), Some(Language::En));
        assert_eq!(Language::ZhCn.pick(&[]), None);
        assert_eq!(
            Language::ZhTw.path("ghost"),
            "templates/ghost/README.zh-TW.md"
        );
        assert_eq!(Language::En.path("ghost"), "templates/ghost/README.md");
    }
}
