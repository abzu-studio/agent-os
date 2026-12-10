//! Markdown to paragraphs of styled spans (pulldown-cmark does the parsing).
//! Each paragraph is laid out on its own, so a streaming reply only
//! re-shapes the paragraph that is still growing.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const CODE: u8 = 4;
pub const STRIKE: u8 = 8;
pub const LINK: u8 = 16;

#[derive(Clone, Copy, PartialEq, Hash, Debug)]
pub enum Kind {
    Text,
    Heading(u8),
    Code,
    Quote,
    Rule,
    Table,
}

#[derive(Clone, Hash, Debug)]
pub struct Para {
    pub kind: Kind,
    /// List depth, and the item's bullet or number.
    pub indent: u8,
    pub marker: String,
    /// Text with style bits, and for links the link's index in `Doc::links`.
    pub spans: Vec<(String, u8, u16)>,
}

pub struct Doc {
    pub paras: Vec<Para>,
    pub links: Vec<String>,
}

struct B {
    doc: Doc,
    cur: Option<Para>,
    style: Vec<u8>,
    link: u16,
    lists: Vec<Option<u64>>,
    quote: u8,
    table: Option<Vec<Vec<String>>>,
}

impl B {
    fn open(&mut self, kind: Kind) -> &mut Para {
        let kind = if self.quote > 0 && kind == Kind::Text {
            Kind::Quote
        } else {
            kind
        };
        let indent = self.lists.len() as u8;
        self.cur.get_or_insert_with(|| Para {
            kind,
            indent,
            marker: String::new(),
            spans: Vec::new(),
        })
    }
    fn flush(&mut self) {
        if let Some(mut p) = self.cur.take() {
            while p.spans.last().is_some_and(|s| s.0.trim().is_empty()) && p.kind != Kind::Code {
                p.spans.pop();
            }
            if !p.spans.is_empty() || p.kind == Kind::Rule || !p.marker.is_empty() {
                self.doc.paras.push(p);
            }
        }
    }
    fn text(&mut self, t: &str, extra: u8) {
        if let Some(rows) = &mut self.table {
            if let Some(cell) = rows.last_mut().and_then(|r| r.last_mut()) {
                *cell += t;
            }
            return;
        }
        let st = self.style.last().copied().unwrap_or(0) | extra;
        let link = self.link;
        let p = self.open(Kind::Text);
        match p.spans.last_mut() {
            Some(s) if s.1 == st && s.2 == link => s.0 += t,
            _ => p.spans.push((t.into(), st, link)),
        }
    }
    fn push_style(&mut self, bit: u8) {
        let st = self.style.last().copied().unwrap_or(0) | bit;
        self.style.push(st);
    }
}

pub fn parse(src: &str) -> Doc {
    let mut b = B {
        doc: Doc {
            paras: Vec::new(),
            links: Vec::new(),
        },
        cur: None,
        style: Vec::new(),
        link: 0,
        lists: Vec::new(),
        quote: 0,
        table: None,
    };
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for ev in Parser::new_ext(src, opts) {
        match ev {
            Event::Start(t) => match t {
                Tag::Paragraph => {
                    // The first paragraph of a list item continues its marker.
                    if b.cur.as_ref().is_some_and(|p| !p.spans.is_empty()) {
                        b.flush();
                    }
                }
                Tag::Heading { level, .. } => {
                    b.flush();
                    let n = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        _ => 4,
                    };
                    b.open(Kind::Heading(n));
                }
                Tag::CodeBlock(k) => {
                    b.flush();
                    let p = b.open(Kind::Code);
                    if let CodeBlockKind::Fenced(l) = k {
                        p.marker = l.split_whitespace().next().unwrap_or("").into();
                    }
                }
                Tag::BlockQuote(_) => {
                    b.flush();
                    b.quote += 1;
                }
                Tag::List(start) => {
                    b.flush();
                    b.lists.push(start);
                }
                Tag::Item => {
                    b.flush();
                    let depth = b.lists.len();
                    let marker = match b.lists.last_mut() {
                        Some(Some(n)) => {
                            *n += 1;
                            format!("{}.", *n - 1)
                        }
                        _ => ["•", "◦", "▪"][(depth + 2) % 3].into(),
                    };
                    b.open(Kind::Text).marker = marker;
                }
                Tag::Table(_) => {
                    b.flush();
                    b.table = Some(Vec::new());
                }
                Tag::TableHead | Tag::TableRow => {
                    if let Some(r) = &mut b.table {
                        r.push(Vec::new());
                    }
                }
                Tag::TableCell => {
                    if let Some(r) = b.table.as_mut().and_then(|r| r.last_mut()) {
                        r.push(String::new());
                    }
                }
                Tag::Emphasis => b.push_style(ITALIC),
                Tag::Strong => b.push_style(BOLD),
                Tag::Strikethrough => b.push_style(STRIKE),
                Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => {
                    b.doc.links.push(dest_url.into_string());
                    b.link = b.doc.links.len() as u16;
                    b.push_style(LINK);
                }
                _ => {}
            },
            Event::End(t) => match t {
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item => b.flush(),
                TagEnd::CodeBlock => {
                    if let Some(s) = b.cur.as_mut().and_then(|p| p.spans.last_mut())
                        && s.0.ends_with('\n')
                    {
                        s.0.pop();
                    }
                    b.flush();
                }
                TagEnd::BlockQuote(_) => {
                    b.flush();
                    b.quote = b.quote.saturating_sub(1);
                }
                TagEnd::List(_) => {
                    b.flush();
                    b.lists.pop();
                }
                TagEnd::Table => {
                    if let Some(rows) = b.table.take() {
                        b.open(Kind::Table).spans.push((table(&rows), 0, 0));
                        b.flush();
                    }
                }
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                    b.style.pop();
                }
                TagEnd::Link | TagEnd::Image => {
                    b.style.pop();
                    b.link = 0;
                }
                _ => {}
            },
            Event::Text(t) => {
                if b.cur.as_ref().is_some_and(|p| p.kind == Kind::Code) {
                    if let Some(p) = &mut b.cur {
                        match p.spans.last_mut() {
                            Some(s) => s.0 += &t,
                            None => p.spans.push((t.into_string(), 0, 0)),
                        }
                    }
                } else {
                    b.text(&t, 0);
                }
            }
            Event::Code(t) => b.text(&t, CODE),
            Event::Html(t) | Event::InlineHtml(t) => b.text(&t, 0),
            Event::InlineMath(t) | Event::DisplayMath(t) => b.text(&t, CODE),
            Event::SoftBreak => b.text(" ", 0),
            Event::HardBreak => b.text("\n", 0),
            Event::Rule => {
                b.flush();
                b.open(Kind::Rule);
                b.flush();
            }
            Event::TaskListMarker(done) => b.text(if done { "☑ " } else { "☐ " }, 0),
            Event::FootnoteReference(t) => b.text(&format!("[{t}]"), 0),
        }
    }
    b.flush();
    b.doc
}

/// A table as aligned monospace text, the header ruled off.
fn table(rows: &[Vec<String>]) -> String {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let width = |c: usize| {
        rows.iter()
            .filter_map(|r| r.get(c))
            .map(|s| s.chars().count())
            .max()
            .unwrap_or(0)
    };
    let w: Vec<usize> = (0..cols).map(width).collect();
    let mut out = String::new();
    for (i, r) in rows.iter().enumerate() {
        let cells: Vec<String> = (0..cols)
            .map(|c| {
                let s = r.get(c).map_or("", |s| s.trim());
                format!("{s}{}", " ".repeat(w[c].saturating_sub(s.chars().count())))
            })
            .collect();
        out += cells.join("  │  ").trim_end();
        out.push('\n');
        if i == 0 {
            let rule: Vec<String> = w.iter().map(|&n| "─".repeat(n)).collect();
            out += &rule.join("──┼──");
            out.push('\n');
        }
    }
    out.pop();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks() {
        let d = parse(
            "# Title\n\nSome **bold** and `code` [link](http://x).\n\n- one\n- two\n  1. a\n\n```rust\nfn main() {}\n```\n\n| a | b |\n|---|---|\n| 1 | 22 |\n",
        );
        let k: Vec<Kind> = d.paras.iter().map(|p| p.kind).collect();
        assert_eq!(
            k,
            [
                Kind::Heading(1),
                Kind::Text,
                Kind::Text,
                Kind::Text,
                Kind::Text,
                Kind::Code,
                Kind::Table
            ]
        );
        assert_eq!(d.paras[2].marker, "•");
        assert_eq!(d.paras[4].marker, "1.");
        assert_eq!(d.paras[4].indent, 2);
        assert_eq!(d.paras[5].marker, "rust");
        assert_eq!(d.paras[5].spans[0].0, "fn main() {}");
        assert_eq!(d.links, ["http://x"]);
        assert!(d.paras[1].spans.iter().any(|s| s.1 == BOLD && s.0 == "bold"));
        assert!(d.paras[6].spans[0].0.contains("1  │  22"));
    }

    #[test]
    fn loose_list() {
        let d = parse("1. first\n\n   more\n2. second\n");
        assert_eq!(d.paras.len(), 3);
        assert_eq!(d.paras[0].marker, "1.");
        assert_eq!(d.paras[1].marker, "");
        assert_eq!(d.paras[1].indent, 1);
        assert_eq!(d.paras[2].marker, "2.");
    }
}
