//! Component 23: [`Markdown`] — pure-Rust zero-dependency Markdown parser & renderer
//! supporting headings, unordered/ordered lists, fenced code blocks, and inline bold/code spans.

use jian_ui::accesskit::Role;
use jian_ui::prelude::*;

use crate::theme::Theme;

/// Inline styled span parsed from a Markdown line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineSpan {
    Plain(String),
    Bold(String),
    Code(String),
}

/// Block-level AST element produced by [`parse_markdown`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownBlock {
    Heading {
        level: u8,
        spans: Vec<InlineSpan>,
    },
    Paragraph(Vec<InlineSpan>),
    ListItem {
        marker: String,
        spans: Vec<InlineSpan>,
    },
    CodeBlock {
        language: Option<String>,
        code: String,
    },
}

/// Parse inline `**bold**` and `` `code` `` spans within a single line of text.
pub fn parse_inline_spans(input: &str) -> Vec<InlineSpan> {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0usize;
    let mut plain_start = 0usize;

    let flush_plain = |out: &mut Vec<InlineSpan>, start: usize, end: usize| {
        if end > start {
            out.push(InlineSpan::Plain(input[start..end].to_string()));
        }
    };

    while i < bytes.len() {
        if bytes[i] == b'`' {
            if let Some(rel_end) = input[i + 1..].find('`') {
                flush_plain(&mut out, plain_start, i);
                let code_slice = &input[i + 1..i + 1 + rel_end];
                out.push(InlineSpan::Code(code_slice.to_string()));
                i = i + 2 + rel_end;
                plain_start = i;
                continue;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'*' {
            if let Some(rel_end) = input[i + 2..].find("**") {
                flush_plain(&mut out, plain_start, i);
                let bold_slice = &input[i + 2..i + 2 + rel_end];
                out.push(InlineSpan::Bold(bold_slice.to_string()));
                i = i + 4 + rel_end;
                plain_start = i;
                continue;
            }
        }
        let ch_len = input[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }
    flush_plain(&mut out, plain_start, input.len());
    out
}

/// Parse a subset of CommonMark into [`MarkdownBlock`]s.
pub fn parse_markdown(source: &str) -> Vec<MarkdownBlock> {
    let mut blocks = Vec::new();
    let mut in_code = false;
    let mut code_lang: Option<String> = None;
    let mut code_buf = String::new();

    for raw_line in source.lines() {
        let trimmed = raw_line.trim();
        if let Some(rest) = trimmed.strip_prefix("```") {
            if in_code {
                blocks.push(MarkdownBlock::CodeBlock {
                    language: code_lang.take(),
                    code: code_buf.trim_end_matches('\n').to_string(),
                });
                code_buf.clear();
                in_code = false;
            } else {
                let lang = rest.trim();
                code_lang = (!lang.is_empty()).then(|| lang.to_string());
                in_code = true;
            }
            continue;
        }
        if in_code {
            code_buf.push_str(raw_line);
            code_buf.push('\n');
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("### ") {
            blocks.push(MarkdownBlock::Heading {
                level: 3,
                spans: parse_inline_spans(rest),
            });
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            blocks.push(MarkdownBlock::Heading {
                level: 2,
                spans: parse_inline_spans(rest),
            });
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            blocks.push(MarkdownBlock::Heading {
                level: 1,
                spans: parse_inline_spans(rest),
            });
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            blocks.push(MarkdownBlock::ListItem {
                marker: "•".to_string(),
                spans: parse_inline_spans(rest),
            });
        } else if let Some((marker, rest)) = split_ordered_list(trimmed) {
            blocks.push(MarkdownBlock::ListItem {
                marker,
                spans: parse_inline_spans(rest),
            });
        } else {
            blocks.push(MarkdownBlock::Paragraph(parse_inline_spans(trimmed)));
        }
    }

    if in_code {
        blocks.push(MarkdownBlock::CodeBlock {
            language: code_lang,
            code: code_buf.trim_end_matches('\n').to_string(),
        });
    }
    blocks
}

fn split_ordered_list(line: &str) -> Option<(String, &str)> {
    let dot_pos = line.find(". ")?;
    if dot_pos == 0 || dot_pos > 4 {
        return None;
    }
    let digits = &line[..dot_pos];
    if digits.chars().all(|c| c.is_ascii_digit()) {
        Some((format!("{digits}."), &line[dot_pos + 2..]))
    } else {
        None
    }
}

/// Component 23: Rich Markdown view rendered onto `jian-ui` primitives.
pub struct Markdown {
    id: ElementId,
    source: String,
    theme: Theme,
}

impl Markdown {
    pub fn new(id: impl Into<ElementId>, source: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            theme: Theme::default(),
        }
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Markdown {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let blocks = parse_markdown(&self.source);
        let base_size = self.theme.density.font_size();
        let mut root = v_flex()
            .id(self.id)
            .w_full()
            .gap(self.theme.density.gap())
            .a11y_role(Role::Document);

        for block in blocks {
            match block {
                MarkdownBlock::Heading { level, spans } => {
                    let size = match level {
                        1 => base_size + 8.0,
                        2 => base_size + 4.0,
                        _ => base_size + 2.0,
                    };
                    root = root.child(
                        render_inline_row(&spans, size, 700, &self.theme).a11y_role(Role::Heading),
                    );
                }
                MarkdownBlock::Paragraph(spans) => {
                    root = root.child(render_inline_row(&spans, base_size, 400, &self.theme));
                }
                MarkdownBlock::ListItem { marker, spans } => {
                    root = root.child(
                        h_flex()
                            .pl(12.0)
                            .gap(6.0)
                            .items_center()
                            .child(text(marker).color(self.theme.accent).size(base_size))
                            .child(render_inline_row(&spans, base_size, 400, &self.theme)),
                    );
                }
                MarkdownBlock::CodeBlock { language, code } => {
                    let mut code_box = v_flex()
                        .w_full()
                        .p(10.0)
                        .gap(4.0)
                        .bg(self.theme.surface_elevated)
                        .border_1()
                        .border_color(self.theme.border)
                        .rounded(self.theme.radius_md);
                    if let Some(lang) = language {
                        code_box = code_box.child(
                            text(lang)
                                .color(self.theme.text_muted)
                                .size((base_size - 2.0).max(10.0)),
                        );
                    }
                    for line in code.lines() {
                        code_box = code_box.child(
                            text(line.to_string())
                                .font_family("monospace")
                                .color(self.theme.text_primary)
                                .size((base_size - 1.0).max(11.0)),
                        );
                    }
                    root = root.child(code_box);
                }
            }
        }
        root
    }
}

fn render_inline_row(spans: &[InlineSpan], size: f32, default_weight: u16, theme: &Theme) -> Div {
    let mut row = h_flex().flex_wrap().gap(4.0).items_center();
    for span in spans {
        match span {
            InlineSpan::Plain(s) => {
                row = row.child(
                    text(s.clone())
                        .color(theme.text_primary)
                        .size(size)
                        .weight(default_weight),
                );
            }
            InlineSpan::Bold(s) => {
                row = row.child(
                    text(s.clone())
                        .color(theme.text_primary)
                        .size(size)
                        .weight(700),
                );
            }
            InlineSpan::Code(s) => {
                row = row.child(
                    div()
                        .px(4.0)
                        .bg(theme.surface_elevated)
                        .rounded(theme.radius_sm)
                        .child(
                            text(s.clone())
                                .font_family("monospace")
                                .color(theme.accent)
                                .size((size - 1.0).max(11.0)),
                        ),
                );
            }
        }
    }
    row
}

impl IntoElement for Markdown {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}
