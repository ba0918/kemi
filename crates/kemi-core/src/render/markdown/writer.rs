//! ブロックごとの変更と削除位置を反映し、HTML と行範囲を同じ順序で出力する。

use super::{BlockInfo, Kind, Plan, SideDoc, Source, has_paragraph};
use crate::render::inline::{self, Inline, Sink, WordMarks};
use crate::render::{Block, Highlight, ImageUrl, Mark, Rendered};
use ox_content_ast::{AlignKind, ListItem, Node, TableRow};

pub(super) struct Writer<'w> {
    part: bool,
    out: String,
    blocks: Vec<Block>,
    highlight: Option<Highlight<'w>>,
    image_url: ImageUrl<'w>,
    /// 0 より大きいあいだは、ブロックの属性を出さず、ブロックの列にも数えない
    /// （脚注の定義や、段落を持たないリスト項目の中身）。
    plain: usize,
    /// 表の中に差し込む位置になった、行でない旧のブロック。`<table>` の中に書くと
    /// ブラウザが表の前へ移して DOM の並びがブロックの列とずれるので、表の後に書く。
    deferred: Option<Vec<usize>>,
}

/// 文書を歩きながらブロックを書く。ブロックの列は `Collector` と同じ順で消費する。
struct Walk<'s, 'a, 'b> {
    doc: &'s SideDoc<'a>,
    plan: &'s Plan,
    old: Option<&'s SideDoc<'b>>,
    cursor: usize,
}

impl<'w> Writer<'w> {
    pub(super) fn new(
        highlight: Option<Highlight<'w>>,
        image_url: ImageUrl<'w>,
        part: bool,
    ) -> Self {
        Writer {
            part,
            out: String::new(),
            blocks: Vec::new(),
            highlight,
            image_url,
            plain: 0,
            deferred: None,
        }
    }

    pub(super) fn finish(self) -> Rendered {
        Rendered {
            html: self.out,
            blocks: self.blocks,
        }
    }

    pub(super) fn write_document(
        &mut self,
        doc: &SideDoc<'_>,
        plan: &Plan,
        old: Option<&SideDoc<'_>>,
    ) {
        let mut walk = Walk {
            doc,
            plan,
            old,
            cursor: 0,
        };
        if doc.front_matter {
            self.next_block(&mut walk);
        }
        self.write_nodes(&doc.document.children, &mut walk);
        if let Some(old) = old {
            self.write_old_blocks(old, &plan.trailing);
        }
    }

    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "ox_content の構文木（外部の enum）。ここで扱わないノードは描かないのが意図"
    )]
    fn write_nodes(&mut self, nodes: &[Node<'_>], walk: &mut Walk<'_, '_, '_>) {
        for node in nodes {
            match node {
                Node::Paragraph(_)
                | Node::Heading(_)
                | Node::CodeBlock(_)
                | Node::Html(_)
                | Node::ThematicBreak(_)
                | Node::FootnoteDefinition(_) => {
                    if self.plain > 0 {
                        self.write_plain_block(node, walk);
                    } else {
                        self.next_block(walk);
                    }
                }
                Node::BlockQuote(quote) => {
                    self.out.push_str("<blockquote>\n");
                    self.write_nodes(&quote.children, walk);
                    self.out.push_str("</blockquote>\n");
                }
                Node::List(list) => self.write_list(list, walk),
                Node::Table(table) => {
                    // 表の直前に差し込む旧ブロックは、表を開く前に書く（表の中には置けない）。
                    if self.plain == 0 && !table.children.is_empty() {
                        self.write_before(walk);
                    }
                    self.out.push_str("<table class=\"kb-table\">\n");
                    let outer = self.deferred.replace(Vec::new());
                    for (index, row) in table.children.iter().enumerate() {
                        if index == 0 {
                            self.out.push_str("<thead>\n");
                        } else if index == 1 {
                            self.out.push_str("<tbody>\n");
                        }
                        if self.plain > 0 {
                            self.write_row(row, &table.align, index == 0, walk.doc, "");
                        } else if index == 0 {
                            self.write_current(walk);
                        } else {
                            self.next_block(walk);
                        }
                        if index == 0 {
                            self.out.push_str("</thead>\n");
                        }
                    }
                    if table.children.len() > 1 {
                        self.out.push_str("</tbody>\n");
                    }
                    self.out.push_str("</table>\n");
                    let deferred = std::mem::replace(&mut self.deferred, outer);
                    if let (Some(old), Some(deferred)) = (walk.old, deferred) {
                        self.write_old_blocks(old, &deferred);
                    }
                }
                _ => {}
            }
        }
    }

    fn write_list(&mut self, list: &ox_content_ast::List<'_>, walk: &mut Walk<'_, '_, '_>) {
        let tightness = if list.spread { "loose" } else { "tight" };
        if list.ordered {
            self.out.push_str("<ol class=\"");
            self.out.push_str(tightness);
            if let Some(start) = list.start.filter(|start| *start != 1) {
                self.out.push_str("\" start=\"");
                self.out.push_str(&start.to_string());
            }
            self.out.push_str("\">\n");
        } else {
            self.out.push_str("<ul class=\"");
            self.out.push_str(tightness);
            self.out.push_str("\">\n");
        }
        for item in &list.children {
            if has_paragraph(item) {
                self.out.push_str(if item.checked.is_some() {
                    "<li class=\"task\">"
                } else {
                    "<li>"
                });
                write_checkbox(&mut self.out, item);
                self.write_nodes(&item.children, walk);
                self.out.push_str("</li>\n");
            } else if self.plain > 0 {
                self.write_item(item, "", walk.doc);
            } else {
                self.next_block(walk);
            }
        }
        self.out
            .push_str(if list.ordered { "</ol>\n" } else { "</ul>\n" });
    }

    /// 次のブロックを、その印と、前に差し込む旧のブロックを添えて書く。
    fn next_block(&mut self, walk: &mut Walk<'_, '_, '_>) {
        self.write_before(walk);
        self.write_current(walk);
    }

    fn write_before(&mut self, walk: &Walk<'_, '_, '_>) {
        if let Some(old) = walk.old {
            self.write_old_blocks(old, &walk.plan.decisions[walk.cursor].before);
        }
    }

    fn write_current(&mut self, walk: &mut Walk<'_, '_, '_>) {
        let index = walk.cursor;
        walk.cursor += 1;
        let info = &walk.doc.blocks[index];
        let decision = &walk.plan.decisions[index];
        self.write_block(walk.doc, info, decision.mark, decision.words.as_ref());
    }

    /// 消した旧のブロックを差し込む。表の外に置く表の行は、続く分をまとめて表にする。
    /// 表の中に置く行でないブロックは、表を閉じた後に回す。
    fn write_old_blocks(&mut self, old: &SideDoc<'_>, indexes: &[usize]) {
        let mut open_table = false;
        for index in indexes {
            let info = &old.blocks[*index];
            let is_row = matches!(info.kind, Kind::TableRow { .. });
            if !is_row && let Some(deferred) = &mut self.deferred {
                deferred.push(*index);
                continue;
            }
            if is_row && self.deferred.is_none() && !open_table {
                self.out
                    .push_str("<table class=\"kb-table kb-del-table\">\n");
                open_table = true;
            } else if !is_row && open_table {
                self.out.push_str("</table>\n");
                open_table = false;
            }
            self.write_block(old, info, Mark::Deleted, None);
        }
        if open_table {
            self.out.push_str("</table>\n");
        }
    }

    /// ブロックの属性。属性を出さない深さでは空で、ブロックの列にも数えない。
    fn attributes(
        &mut self,
        doc: &SideDoc<'_>,
        info: &BlockInfo<'_, '_>,
        mark: Mark,
        class: &str,
    ) -> String {
        if self.part || self.plain > 0 {
            return if class.is_empty() {
                String::new()
            } else {
                format!(" class=\"{class}\"")
            };
        }
        self.blocks.push(Block {
            side: doc.side,
            start: info.start,
            end: info.end,
            mark,
        });
        format!(
            " class=\"kb{}{}{class}\" data-kemi-block=\"{}:{}-{}\"",
            mark.class(),
            if class.is_empty() { "" } else { " " },
            doc.side.as_str(),
            info.start,
            info.end
        )
    }

    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "ox_content の構文木（外部の enum）。ここで扱わないノードは描かないのが意図"
    )]
    fn write_block(
        &mut self,
        doc: &SideDoc<'_>,
        info: &BlockInfo<'_, '_>,
        mark: Mark,
        words: Option<&WordMarks>,
    ) {
        match &info.source {
            Source::Node(node) => match node {
                Node::Paragraph(_) | Node::Heading(_) => {
                    let (open, close) = match info.kind {
                        Kind::Heading(depth) => (format!("<h{depth}"), format!("</h{depth}>\n")),
                        Kind::Paragraph
                        | Kind::Code
                        | Kind::Html
                        | Kind::Rule
                        | Kind::FootnoteDefinition
                        | Kind::TableRow { .. }
                        | Kind::ListItem
                        | Kind::FrontMatter => ("<p".to_string(), "</p>\n".to_string()),
                    };
                    let attributes = self.attributes(doc, info, mark, "");
                    self.out.push_str(&open);
                    self.out.push_str(&attributes);
                    self.out.push('>');
                    if let Some(inline) = &info.inline {
                        self.write_inline(inline, words);
                    }
                    self.out.push_str(&close);
                }
                Node::CodeBlock(code) => {
                    let attributes = self.attributes(doc, info, mark, "");
                    self.out.push_str("<pre");
                    self.out.push_str(&attributes);
                    self.out.push('>');
                    self.write_code(code.lang, code.value);
                    self.out.push_str("</pre>\n");
                }
                Node::Html(html) => {
                    let attributes = self.attributes(doc, info, mark, "kb-html");
                    self.out.push_str("<pre");
                    self.out.push_str(&attributes);
                    self.out.push('>');
                    inline::push_escaped(&mut self.out, html.value.trim_end_matches('\n'));
                    self.out.push_str("</pre>\n");
                }
                Node::ThematicBreak(_) => {
                    let attributes = self.attributes(doc, info, mark, "");
                    self.out.push_str("<hr");
                    self.out.push_str(&attributes);
                    self.out.push_str(">\n");
                }
                Node::FootnoteDefinition(definition) => {
                    let attributes = self.attributes(doc, info, mark, "kb-footnote");
                    self.out.push_str("<div");
                    self.out.push_str(&attributes);
                    self.out.push_str("><sup class=\"kb-fnlabel\">[");
                    inline::push_escaped(
                        &mut self.out,
                        definition.label.unwrap_or(definition.identifier),
                    );
                    self.out.push_str("]</sup>\n");
                    self.plain += 1;
                    let plan = Plan::uniform(0, mark);
                    let mut inner = Walk {
                        doc,
                        plan: &plan,
                        old: None,
                        cursor: 0,
                    };
                    self.write_nodes(&definition.children, &mut inner);
                    self.plain -= 1;
                    self.out.push_str("</div>\n");
                }
                _ => {}
            },
            Source::Row(row, align) => {
                let header = matches!(info.kind, Kind::TableRow { header: true });
                let attributes = self.attributes(doc, info, mark, "");
                self.write_row(row, align, header, doc, &attributes);
            }
            Source::Item(item) => {
                let attributes = self.attributes(doc, info, mark, "");
                self.write_item(item, &attributes, doc);
            }
            Source::FrontMatter(text) => {
                let attributes = self.attributes(doc, info, mark, "kb-front");
                self.out.push_str("<pre");
                self.out.push_str(&attributes);
                self.out.push('>');
                inline::push_escaped(&mut self.out, text.trim_end_matches('\n'));
                self.out.push_str("</pre>\n");
            }
        }
    }

    /// 属性を持たない（ブロックに数えない）ブロックの書き出し。脚注の定義や、段落を
    /// 持たないリスト項目の中身がこれになる。
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "ox_content の構文木（外部の enum）。ここで扱わないノードは描かないのが意図"
    )]
    fn write_plain_block(&mut self, node: &Node<'_>, walk: &mut Walk<'_, '_, '_>) {
        let (kind, inline) = match node {
            Node::Paragraph(paragraph) => (
                Kind::Paragraph,
                Some(inline::flatten(
                    &paragraph.children,
                    &walk.doc.image_context,
                )),
            ),
            Node::Heading(heading) => (
                Kind::Heading(heading.depth),
                Some(inline::flatten(&heading.children, &walk.doc.image_context)),
            ),
            Node::CodeBlock(_) => (Kind::Code, None),
            Node::Html(_) => (Kind::Html, None),
            Node::ThematicBreak(_) => (Kind::Rule, None),
            Node::FootnoteDefinition(_) => (Kind::FootnoteDefinition, None),
            _ => return,
        };
        let info = BlockInfo {
            kind,
            source: Source::Node(node),
            start: 0,
            end: 0,
            inline,
        };
        self.write_block(walk.doc, &info, Mark::Unchanged, None);
    }

    fn write_inline(&mut self, inline: &Inline, words: Option<&WordMarks>) {
        let mut sink = Sink {
            out: &mut self.out,
            image_url: self.image_url,
        };
        inline::write(&mut sink, inline, words);
    }

    fn write_code(&mut self, lang: Option<&str>, value: &str) {
        let body = value.strip_suffix('\n').unwrap_or(value);
        let lines: Vec<&str> = if body.is_empty() {
            Vec::new()
        } else {
            body.split('\n').collect()
        };
        self.out.push_str("<code");
        let language = lang.map(str::trim).filter(|lang| !lang.is_empty());
        if let Some(language) = language {
            self.out.push_str(" class=\"language-");
            inline::push_attribute(&mut self.out, language);
            self.out.push('"');
        }
        self.out.push('>');
        let highlighted = self
            .highlight
            .and_then(|highlight| highlight(language.unwrap_or(""), body))
            .filter(|html| html.len() == lines.len());
        match highlighted {
            Some(html) => self.out.push_str(&html.join("\n")),
            None => {
                for (index, line) in lines.iter().enumerate() {
                    if index > 0 {
                        self.out.push('\n');
                    }
                    inline::push_escaped(&mut self.out, line);
                }
            }
        }
        self.out.push_str("</code>");
    }

    fn write_row(
        &mut self,
        row: &TableRow<'_>,
        align: &[AlignKind],
        header: bool,
        doc: &SideDoc<'_>,
        attributes: &str,
    ) {
        self.out.push_str("<tr");
        self.out.push_str(attributes);
        self.out.push_str(">\n");
        let tag = if header { "th" } else { "td" };
        for (index, cell) in row.children.iter().enumerate() {
            self.out.push('<');
            self.out.push_str(tag);
            match align.get(index).copied().unwrap_or(AlignKind::None) {
                AlignKind::Left => self.out.push_str(" style=\"text-align:left\""),
                AlignKind::Center => self.out.push_str(" style=\"text-align:center\""),
                AlignKind::Right => self.out.push_str(" style=\"text-align:right\""),
                AlignKind::None => {}
            }
            self.out.push('>');
            let inline = inline::flatten(&cell.children, &doc.image_context);
            self.write_inline(&inline, None);
            self.out.push_str("</");
            self.out.push_str(tag);
            self.out.push_str(">\n");
        }
        self.out.push_str("</tr>\n");
    }

    /// 段落を持たない項目。中身（入れ子のリストなど）は属性の無い入れ物として書く。
    fn write_item(&mut self, item: &ListItem<'_>, attributes: &str, doc: &SideDoc<'_>) {
        self.out.push_str("<li");
        self.out.push_str(attributes);
        self.out.push('>');
        write_checkbox(&mut self.out, item);
        self.plain += 1;
        let plan = Plan::uniform(0, Mark::Unchanged);
        let mut inner = Walk {
            doc,
            plan: &plan,
            old: None,
            cursor: 0,
        };
        self.write_nodes(&item.children, &mut inner);
        self.plain -= 1;
        self.out.push_str("</li>\n");
    }
}

fn write_checkbox(out: &mut String, item: &ListItem<'_>) {
    match item.checked {
        Some(true) => out.push_str("<input type=\"checkbox\" checked disabled> "),
        Some(false) => out.push_str("<input type=\"checkbox\" disabled> "),
        None => {}
    }
}
