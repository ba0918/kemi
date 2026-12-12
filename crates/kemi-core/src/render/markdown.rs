//! Markdown の構文木からブロック列と HTML を作る。
//!
//! 構文木は 2 回歩く。1 回目でブロック（`CONTEXT.md`）の並びと行レンジを集め、旧新の
//! 整列から各ブロックの印を決める。2 回目で、その印と、差し込む旧のブロックを添えて
//! HTML を書く。どちらも同じ順で歩くので、ブロックの列は添字で対応づく。

mod writer;
use writer::Writer;

use ox_content_allocator::Allocator;
use ox_content_ast::{AlignKind, Document, ListItem, Node, TableRow};
use ox_content_parser::{Parser, ParserOptions};

use crate::domain::content;

use super::inline::{self, ImageContext, Inline, WordMarks};
use super::lines::{LineIndex, split_front_matter};
use super::{Highlight, ImageUrl, Mark, MarkdownInput, Rendered, Side, Unrenderable};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Paragraph,
    Heading(u8),
    Code,
    Html,
    Rule,
    FootnoteDefinition,
    TableRow {
        header: bool,
    },
    /// 中に段落を持たないリスト項目。
    ListItem,
    FrontMatter,
}

impl Kind {
    /// 旧と新で構造が同じなら 1 つに重ねる「文のブロック」か。
    pub(super) fn is_sentence(self) -> bool {
        matches!(self, Kind::Paragraph | Kind::Heading(_))
    }
}

/// ブロックの元になるノード。参照の寿命（`'r`）と構文木の寿命（`'a`）は別で、
/// 構文木は寿命に対して不変なので、短い借用からも作れるようにしておく。
pub(super) enum Source<'r, 'a> {
    Node(&'r Node<'a>),
    Row(&'r TableRow<'a>, &'r [AlignKind]),
    Item(&'r ListItem<'a>),
    FrontMatter(&'r str),
}

pub(super) struct BlockInfo<'r, 'a> {
    pub kind: Kind,
    pub source: Source<'r, 'a>,
    pub start: u32,
    pub end: u32,
    /// 文のブロックのインライン。構造の比較と語の印に使う。
    pub inline: Option<Inline>,
}

/// 片側の文書。
pub(super) struct SideDoc<'a> {
    pub side: Side,
    pub document: &'a Document<'a>,
    pub front_matter: bool,
    pub blocks: Vec<BlockInfo<'a, 'a>>,
    /// 正規化した全行。旧新の整列にだけ使うので、両側があるときだけ作る（ほかは空）。
    pub lines: &'a [String],
    image_context: ImageContext<'a>,
}

/// 新側の 1 ブロックをどう書くか。
pub(super) struct Decision {
    pub mark: Mark,
    pub words: Option<WordMarks>,
    /// このブロックの前に差し込む、旧側のブロックの添字。
    pub before: Vec<usize>,
}

pub(super) struct Plan {
    pub decisions: Vec<Decision>,
    /// 文書の末尾に差し込む旧側のブロック。
    pub trailing: Vec<usize>,
}

impl Plan {
    pub(super) fn uniform(count: usize, mark: Mark) -> Self {
        Plan {
            decisions: (0..count)
                .map(|_| Decision {
                    mark,
                    words: None,
                    before: Vec::new(),
                })
                .collect(),
            trailing: Vec::new(),
        }
    }
}

struct Prepared {
    front_lines: u32,
    front: Option<String>,
    body: String,
    lines: Vec<String>,
}

fn prepare(text: &str, aligned: bool) -> Prepared {
    let normalized = content::normalize(text);
    let (front_lines, front, body) = split_front_matter(&normalized);
    Prepared {
        front_lines,
        front: front.map(str::to_string),
        body: body.to_string(),
        lines: if aligned {
            content::lines(&normalized)
        } else {
            Vec::new()
        },
    }
}

fn parse<'a>(allocator: &'a Allocator, body: &'a str) -> Result<Document<'a>, Unrenderable> {
    Parser::with_options(allocator, body, ParserOptions::gfm())
        .parse()
        .map_err(|error| Unrenderable::Failed(error.to_string()))
}

pub(super) fn render(
    input: &MarkdownInput<'_>,
    highlight: Option<Highlight<'_>>,
    image_url: ImageUrl<'_>,
) -> Result<Rendered, Unrenderable> {
    if !content::within_auto_limit(input.old, input.new) {
        return Err(Unrenderable::TooLarge);
    }
    let aligned = input.old.is_some() && input.new.is_some();
    let old = input.old.map(|text| prepare(text, aligned));
    let new = input.new.map(|text| prepare(text, aligned));
    let old_allocator = Allocator::new();
    let new_allocator = Allocator::new();
    let old_document = old
        .as_ref()
        .map(|prepared| parse(&old_allocator, &prepared.body))
        .transpose()?;
    let new_document = new
        .as_ref()
        .map(|prepared| parse(&new_allocator, &prepared.body))
        .transpose()?;
    let old_side = old
        .as_ref()
        .zip(old_document.as_ref())
        .map(|(prepared, document)| {
            collect_side(
                Side::Old,
                prepared,
                document,
                ImageContext {
                    disabled: false,
                    side: Side::Old,
                    markdown_path: input.old_path,
                    review_paths: &input.review_paths.old,
                    repo_readable: input.repo_readable,
                },
            )
        });
    let new_side = new
        .as_ref()
        .zip(new_document.as_ref())
        .map(|(prepared, document)| {
            collect_side(
                Side::New,
                prepared,
                document,
                ImageContext {
                    disabled: false,
                    side: Side::New,
                    markdown_path: input.new_path,
                    review_paths: &input.review_paths.new,
                    repo_readable: input.repo_readable,
                },
            )
        });

    let mut writer = Writer::new(highlight, image_url, false);
    match (&old_side, &new_side) {
        (Some(old), None) => {
            let plan = Plan::uniform(old.blocks.len(), Mark::Deleted);
            writer.write_document(old, &plan, None);
        }
        (old, Some(new)) => {
            let plan = match old {
                Some(old) => super::overlay::plan(old, new),
                None => Plan::uniform(new.blocks.len(), Mark::Added),
            };
            writer.write_document(new, &plan, old.as_ref());
        }
        (None, None) => {}
    }
    Ok(writer.finish())
}

fn collect_side<'a>(
    side: Side,
    prepared: &'a Prepared,
    document: &'a Document<'a>,
    image_context: ImageContext<'a>,
) -> SideDoc<'a> {
    let mut collector = Collector {
        text: &prepared.body,
        index: LineIndex::new(&prepared.body),
        offset: prepared.front_lines,
        image_context: &image_context,
        blocks: Vec::new(),
    };
    if let Some(front) = &prepared.front {
        collector.blocks.push(BlockInfo {
            kind: Kind::FrontMatter,
            source: Source::FrontMatter(front),
            start: 1,
            end: prepared.front_lines,
            inline: None,
        });
    }
    collector.collect(&document.children);
    SideDoc {
        side,
        document,
        front_matter: prepared.front.is_some(),
        blocks: collector.blocks,
        lines: &prepared.lines,
        image_context,
    }
}

struct Collector<'c, 'a> {
    text: &'a str,
    index: LineIndex,
    offset: u32,
    image_context: &'c ImageContext<'a>,
    blocks: Vec<BlockInfo<'a, 'a>>,
}

impl<'c, 'a> Collector<'c, 'a> {
    fn range(&self, span: ox_content_ast::Span) -> (u32, u32) {
        let (start, end) = self
            .index
            .range_of(self.text, span.start as usize, span.end as usize);
        (start + self.offset, end + self.offset)
    }

    fn push(
        &mut self,
        kind: Kind,
        source: Source<'a, 'a>,
        span: ox_content_ast::Span,
        inline: Option<Inline>,
    ) {
        let (start, end) = self.range(span);
        self.blocks.push(BlockInfo {
            kind,
            source,
            start,
            end,
            inline,
        });
    }

    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "ox_content の構文木（外部の enum）。ここで扱わないノードは描かないのが意図"
    )]
    fn collect(&mut self, nodes: &'a [Node<'a>]) {
        for node in nodes {
            match node {
                Node::Paragraph(paragraph) => {
                    let inline = inline::flatten(&paragraph.children, self.image_context);
                    self.push(
                        Kind::Paragraph,
                        Source::Node(node),
                        paragraph.span,
                        Some(inline),
                    );
                }
                Node::Heading(heading) => {
                    let inline = inline::flatten(&heading.children, self.image_context);
                    self.push(
                        Kind::Heading(heading.depth),
                        Source::Node(node),
                        heading.span,
                        Some(inline),
                    );
                }
                Node::CodeBlock(code) => self.push(Kind::Code, Source::Node(node), code.span, None),
                Node::Html(html) => self.push(Kind::Html, Source::Node(node), html.span, None),
                Node::ThematicBreak(rule) => {
                    self.push(Kind::Rule, Source::Node(node), rule.span, None)
                }
                Node::FootnoteDefinition(definition) => self.push(
                    Kind::FootnoteDefinition,
                    Source::Node(node),
                    definition.span,
                    None,
                ),
                Node::BlockQuote(quote) => self.collect(&quote.children),
                Node::List(list) => {
                    for item in &list.children {
                        if has_paragraph(item) {
                            self.collect(&item.children);
                        } else {
                            self.push(Kind::ListItem, Source::Item(item), item.span, None);
                        }
                    }
                }
                Node::Table(table) => {
                    for (index, row) in table.children.iter().enumerate() {
                        self.push(
                            Kind::TableRow { header: index == 0 },
                            Source::Row(row, &table.align),
                            row.span,
                            None,
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

fn has_paragraph(item: &ListItem<'_>) -> bool {
    item.children
        .iter()
        .any(|child| matches!(child, Node::Paragraph(_)))
}

pub(super) fn render_part(
    body: &str,
    highlight: Option<Highlight<'_>>,
) -> Result<String, Unrenderable> {
    let prepared = prepare(body, false);
    let allocator = Allocator::new();
    let document = parse(&allocator, &prepared.body)?;
    let doc = collect_side(
        Side::New,
        &prepared,
        &document,
        ImageContext {
            disabled: true,
            side: Side::New,
            markdown_path: None,
            review_paths: &[],
            repo_readable: false,
        },
    );
    let mut writer = Writer::new(highlight, &|_| String::new(), true);
    writer.write_document(
        &doc,
        &Plan::uniform(doc.blocks.len(), Mark::Unchanged),
        None,
    );
    Ok(writer.finish().html)
}
