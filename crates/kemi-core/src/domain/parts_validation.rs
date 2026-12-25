// 構造検証は ba0918/shoryo commit 46c6f764c1d373365a8902ffcc682245079363e6
// の explanation_validation.rs から適合。許諾文は同じディレクトリの parts.rs に保持する。
use std::collections::HashSet;

use serde::Serialize;

use super::parts::{Canvas, ElementReferences, FlowKind, Message, Part, Point, SequenceEvent};
use super::reference::ExplanationReference;

/// 選択引用の occurrence の上限。ブラウザの Number で失わない整数の上限。
pub const MAX_OCCURRENCE: u64 = 9_007_199_254_740_991;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartError {
    pub path: String,
    pub rule: PartRule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartRule {
    Bounds {
        min: usize,
        max: usize,
        actual: usize,
    },
    Blank,
    Identifier,
    Duplicate,
    Reference,
    Order,
    MissingCondition,
    GridSyntax,
    UnequalColumns,
    NotSelectable,
    Occurrence,
    LineReference,
    SavedLinesTotal {
        max: usize,
        actual: usize,
    },
}

impl std::fmt::Display for PartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: ", self.path)?;
        match &self.rule {
            PartRule::Bounds { min, max, actual } => {
                write!(f, "value/count {actual} must be in {min}..={max}")
            }
            PartRule::Blank => write!(f, "must not be blank"),
            PartRule::Identifier => write!(f, "must match [A-Za-z][A-Za-z0-9_-]{{0,63}}"),
            PartRule::Duplicate => write!(f, "duplicate identifier"),
            PartRule::Reference => write!(f, "reference must resolve within this diagram"),
            PartRule::Order => write!(f, "effective participant centers must strictly increase"),
            PartRule::MissingCondition => {
                write!(f, "decision-origin edge requires a condition label")
            }
            PartRule::GridSyntax => write!(f, "unrecognized grid diagram line"),
            PartRule::UnequalColumns => write!(f, "grid rows must have equal column counts"),
            PartRule::NotSelectable => write!(f, "only text and code blocks accept a selection"),
            PartRule::SavedLinesTotal { max, actual } => write!(
                f,
                "saved lines bring the string value total to {actual} UTF-8 bytes, over {max}"
            ),
            PartRule::LineReference => write!(
                f,
                "must be a code reference with increasing positive start_line and end_line"
            ),
            PartRule::Occurrence => write!(f, "must be an integer in 0..={}", MAX_OCCURRENCE),
        }
    }
}
impl std::error::Error for PartError {}
type Checked = Result<(), PartError>;
fn fail(path: &str, rule: PartRule) -> PartError {
    PartError {
        path: path.into(),
        rule,
    }
}
pub fn bound(path: &str, actual: usize, min: usize, max: usize) -> Checked {
    if (min..=max).contains(&actual) {
        Ok(())
    } else {
        Err(fail(path, PartRule::Bounds { min, max, actual }))
    }
}
pub fn text(path: &str, value: &str, min: usize, max: usize, nonblank: bool) -> Checked {
    bound(path, value.chars().count(), min, max)?;
    if nonblank && value.trim().is_empty() {
        Err(fail(path, PartRule::Blank))
    } else {
        Ok(())
    }
}
pub fn id(path: &str, value: &str) -> Checked {
    text(path, value, 1, 64, true)?;
    let mut chars = value.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(fail(path, PartRule::Identifier));
    }
    Ok(())
}
fn number(path: &str, value: Option<u32>, min: usize, max: usize) -> Checked {
    if let Some(value) = value {
        bound(path, value as usize, min, max)?;
    }
    Ok(())
}
fn canvas(path: &str, value: Option<&Canvas>) -> Checked {
    if let Some(value) = value {
        number(&format!("{path}.width"), Some(value.width), 64, 8192)?;
        number(&format!("{path}.height"), Some(value.height), 64, 8192)?;
    }
    Ok(())
}
fn point(path: &str, value: Option<&Point>) -> Checked {
    if let Some(value) = value {
        number(&format!("{path}.x"), Some(value.x), 0, 8192)?;
        number(&format!("{path}.y"), Some(value.y), 0, 8192)?;
    }
    Ok(())
}
fn reference(path: &str, value: &str, ids: &HashSet<&str>) -> Checked {
    id(path, value)?;
    if ids.contains(value) {
        Ok(())
    } else {
        Err(fail(path, PartRule::Reference))
    }
}
fn message(
    path: &str,
    from: &str,
    to: &str,
    label: &str,
    gap: Option<u32>,
    ids: &HashSet<&str>,
) -> Checked {
    reference(&format!("{path}.from"), from, ids)?;
    reference(&format!("{path}.to"), to, ids)?;
    text(&format!("{path}.label"), label, 1, 512, true)?;
    number(&format!("{path}.gap_after"), gap, 16, 512)
}
fn messages<'a>(
    path: &str,
    values: &'a [Message],
    ids: &HashSet<&str>,
    message_ids: &mut HashSet<&'a str>,
) -> Checked {
    bound(path, values.len(), 1, 96)?;
    for (i, m) in values.iter().enumerate() {
        let mpath = format!("{path}[{i}]");
        message_id(&mpath, m.id.as_deref(), message_ids)?;
        message(&mpath, &m.from, &m.to, &m.label, m.gap_after, ids)?;
    }
    Ok(())
}
/// message の任意の `id`。1 つの図の中で、枠の中の message を含めて一意。
fn message_id<'a>(path: &str, value: Option<&'a str>, seen: &mut HashSet<&'a str>) -> Checked {
    if let Some(value) = value {
        let path = format!("{path}.id");
        id(&path, value)?;
        if !seen.insert(value) {
            return Err(fail(&path, PartRule::Duplicate));
        }
    }
    Ok(())
}
/// 行の範囲を持つ Code 参照（抜粋と図の要素の参照）。全ファイル参照と Page 参照は拒む。
fn line_reference(path: &str, reference: &ExplanationReference) -> Checked {
    match reference {
        ExplanationReference::Code {
            group_id,
            path: target,
            start_line: Some(start),
            end_line: Some(end),
            ..
        } if *start > 0 && end >= start => {
            text(&format!("{path}.group_id"), group_id, 1, 64, true)?;
            text(&format!("{path}.path"), target, 1, 4096, true)
        }
        ExplanationReference::Code { .. } | ExplanationReference::Page { .. } => {
            Err(fail(path, PartRule::LineReference))
        }
    }
}
fn element_references(
    path: &str,
    table: Option<&ElementReferences>,
    ids: &HashSet<&str>,
) -> Checked {
    for (key, references) in table.into_iter().flatten() {
        let kpath = format!("{path}.element_references.{key}");
        if !ids.contains(key.as_str()) {
            return Err(fail(&kpath, PartRule::Reference));
        }
        bound(&kpath, references.len(), 1, 8)?;
        for (k, reference) in references.iter().enumerate() {
            line_reference(&format!("{kpath}[{k}]"), reference)?;
        }
    }
    Ok(())
}
/// JSON にしたときの文字列値（オブジェクトのキーを除く）の UTF-8 バイト数の合計。
/// `serde_json::Value` を作らず、直列化の途中で文字列の値だけを数える。
pub fn string_bytes<T: Serialize + ?Sized>(value: &T) -> usize {
    let mut bytes = 0;
    let mut serializer = serde_json::Serializer::with_formatter(
        std::io::sink(),
        StringValueBytes {
            in_key: false,
            bytes: &mut bytes,
        },
    );
    value
        .serialize(&mut serializer)
        .expect("the value serializes to JSON");
    bytes
}

/// 文字列値のバイト数を数える直列化の書式。エスケープは元の 1 バイトとして数える。
struct StringValueBytes<'a> {
    in_key: bool,
    bytes: &'a mut usize,
}

impl serde_json::ser::Formatter for StringValueBytes<'_> {
    fn begin_object_key<W>(&mut self, _writer: &mut W, _first: bool) -> std::io::Result<()>
    where
        W: ?Sized + std::io::Write,
    {
        self.in_key = true;
        Ok(())
    }

    fn end_object_key<W>(&mut self, _writer: &mut W) -> std::io::Result<()>
    where
        W: ?Sized + std::io::Write,
    {
        self.in_key = false;
        Ok(())
    }

    fn write_string_fragment<W>(&mut self, _writer: &mut W, fragment: &str) -> std::io::Result<()>
    where
        W: ?Sized + std::io::Write,
    {
        if !self.in_key {
            *self.bytes += fragment.len();
        }
        Ok(())
    }

    fn write_char_escape<W>(
        &mut self,
        _writer: &mut W,
        _char_escape: serde_json::ser::CharEscape,
    ) -> std::io::Result<()>
    where
        W: ?Sized + std::io::Write,
    {
        if !self.in_key {
            *self.bytes += 1;
        }
        Ok(())
    }
}
/// 保存した行の本文を、参照の場所の順に文字列値の合計 `base` へ足し、`max` を超えさせた
/// 最初の参照の場所で拒む。場所は `prefix` を前に付けて示す（空なら付けない）。
pub fn saved_line_total(
    prefix: &str,
    base: usize,
    max: usize,
    saved: &[(String, usize)],
) -> Checked {
    let mut total = base;
    for (path, bytes) in saved {
        total = total.saturating_add(*bytes);
        if total > max {
            let path = if prefix.is_empty() {
                path.clone()
            } else {
                format!("{prefix}.{path}")
            };
            return Err(fail(
                &path,
                PartRule::SavedLinesTotal { max, actual: total },
            ));
        }
    }
    Ok(())
}
/// 1 つの返信・発言の parts の文字列値の合計バイト数。説明の上限とは別の項目。
pub const MAX_PARTS_STRING_BYTES: usize = 524_288;

pub fn validate_parts(parts: &[Part]) -> Checked {
    bound("parts", parts.len(), 1, 32)?;
    let mut budget = 0;
    for (i, part) in parts.iter().enumerate() {
        validate_part(part, &format!("parts[{i}]"))?;
        budget += string_bytes(part);
        bound("parts UTF-8 bytes", budget, 0, MAX_PARTS_STRING_BYTES)?;
    }
    Ok(())
}
pub fn validate_part(part: &Part, path: &str) -> Checked {
    match part {
        Part::Text { body } => text(&format!("{path}.body"), body, 0, 16_384, false),
        Part::Code {
            body,
            language,
            title,
            role: _,
        } => {
            text(&format!("{path}.body"), body, 0, 32_768, false)?;
            text(&format!("{path}.language"), language, 1, 64, true)?;
            if let Some(title) = title {
                text(&format!("{path}.title"), title, 1, 120, true)?;
            }
            Ok(())
        }
        Part::Diagram {
            title,
            source,
            element_references: table,
            role: _,
        } => {
            text(&format!("{path}.title"), title, 1, 120, true)?;
            text(&format!("{path}.source"), source, 1, 32_768, false)?;
            let nodes = grid(source, &format!("{path}.source"))?;
            element_references(path, table.as_ref(), &nodes)
        }
        Part::Excerpt { reference, title } => {
            line_reference(&format!("{path}.reference"), reference)?;
            if let Some(title) = title {
                text(&format!("{path}.title"), title, 1, 120, true)?;
            }
            Ok(())
        }
        Part::Sequence {
            title,
            participants,
            events,
            layout,
            canvas: area,
            element_references: table,
            role: _,
        } => {
            text(&format!("{path}.title"), title, 1, 120, true)?;
            bound(&format!("{path}.participants"), participants.len(), 1, 12)?;
            bound(&format!("{path}.events"), events.len(), 1, 96)?;
            let gap = layout
                .as_ref()
                .and_then(|l| l.participant_gap)
                .unwrap_or(220);
            if let Some(l) = layout {
                for (name, value) in [
                    ("participant_gap", l.participant_gap),
                    ("event_gap", l.event_gap),
                    ("self_loop_width", l.self_loop_width),
                ] {
                    number(&format!("{path}.layout.{name}"), value, 16, 512)?;
                }
            }
            canvas(&format!("{path}.canvas"), area.as_ref())?;
            let mut ids = HashSet::new();
            let mut previous = None;
            for (i, p) in participants.iter().enumerate() {
                let ppath = format!("{path}.participants[{i}]");
                id(&format!("{ppath}.id"), &p.id)?;
                if !ids.insert(p.id.as_str()) {
                    return Err(fail(&format!("{ppath}.id"), PartRule::Duplicate));
                }
                text(&format!("{ppath}.label"), &p.label, 1, 512, true)?;
                number(&format!("{ppath}.x"), p.x, 0, 8192)?;
                let center = p.x.unwrap_or(124 + i as u32 * gap);
                if previous.is_some_and(|x| center <= x) {
                    return Err(fail(&format!("{ppath}.x"), PartRule::Order));
                }
                previous = Some(center);
            }
            let mut count = 0;
            let mut frames = 0;
            let mut message_ids = HashSet::new();
            for (i, event) in events.iter().enumerate() {
                let epath = format!("{path}.events[{i}]");
                match event {
                    SequenceEvent::Message {
                        id: message_identifier,
                        from,
                        to,
                        label,
                        gap_after,
                        kind: _,
                    } => {
                        message_id(&epath, message_identifier.as_deref(), &mut message_ids)?;
                        message(&epath, from, to, label, *gap_after, &ids)?;
                        count += 1;
                    }
                    SequenceEvent::Loop {
                        condition,
                        messages: values,
                        gap_after,
                    } => {
                        frames += 1;
                        count += values.len();
                        text(&format!("{epath}.condition"), condition, 1, 512, true)?;
                        messages(&format!("{epath}.messages"), values, &ids, &mut message_ids)?;
                        number(&format!("{epath}.gap_after"), *gap_after, 16, 512)?;
                    }
                    SequenceEvent::Alt {
                        branches,
                        gap_after,
                    } => {
                        frames += 1;
                        bound(&format!("{epath}.branches"), branches.len(), 2, 8)?;
                        number(&format!("{epath}.gap_after"), *gap_after, 16, 512)?;
                        for (j, branch) in branches.iter().enumerate() {
                            let bpath = format!("{epath}.branches[{j}]");
                            text(
                                &format!("{bpath}.condition"),
                                &branch.condition,
                                1,
                                512,
                                true,
                            )?;
                            messages(
                                &format!("{bpath}.messages"),
                                &branch.messages,
                                &ids,
                                &mut message_ids,
                            )?;
                            count += branch.messages.len();
                        }
                    }
                }
            }
            bound(&format!("{path}.total messages"), count, 1, 96)?;
            bound(&format!("{path}.frames"), frames, 0, 12)?;
            element_references(path, table.as_ref(), &message_ids)
        }
        Part::Flow {
            title,
            nodes,
            edges,
            canvas: area,
            element_references: table,
            role: _,
        } => {
            text(&format!("{path}.title"), title, 1, 120, true)?;
            bound(&format!("{path}.nodes"), nodes.len(), 1, 32)?;
            bound(&format!("{path}.edges"), edges.len(), 0, 64)?;
            canvas(&format!("{path}.canvas"), area.as_ref())?;
            let mut ids = HashSet::new();
            for (i, node) in nodes.iter().enumerate() {
                let npath = format!("{path}.nodes[{i}]");
                id(&format!("{npath}.id"), &node.id)?;
                if !ids.insert(node.id.as_str()) {
                    return Err(fail(&format!("{npath}.id"), PartRule::Duplicate));
                }
                text(&format!("{npath}.label"), &node.label, 1, 512, true)?;
                point(&format!("{npath}.position"), node.position.as_ref())?;
                number(&format!("{npath}.width"), node.width, 80, 640)?;
                number(&format!("{npath}.height"), node.height, 32, 640)?;
            }
            let mut count = 0;
            for (i, edge) in edges.iter().enumerate() {
                let epath = format!("{path}.edges[{i}]");
                reference(&format!("{epath}.from"), &edge.from, &ids)?;
                reference(&format!("{epath}.to"), &edge.to, &ids)?;
                if nodes
                    .iter()
                    .any(|n| n.id == edge.from && n.kind == FlowKind::Decision)
                    && edge.label.is_none()
                {
                    return Err(fail(&format!("{epath}.label"), PartRule::MissingCondition));
                }
                if let Some(via) = &edge.via {
                    bound(&format!("{epath}.via"), via.len(), 0, 12)?;
                    count += via.len();
                    for (j, p) in via.iter().enumerate() {
                        point(&format!("{epath}.via[{j}]"), Some(p))?;
                    }
                }
                if let Some(label) = &edge.label {
                    text(&format!("{epath}.label.text"), &label.text, 1, 512, true)?;
                    point(&format!("{epath}.label.position"), label.position.as_ref())?;
                }
            }
            bound(&format!("{path}.total via points"), count, 0, 768)?;
            element_references(path, table.as_ref(), &ids)
        }
    }
}
fn token(value: &str) -> bool {
    !value.is_empty() && !value.chars().any(char::is_whitespace)
}
fn grid_definition(line: &str) -> Option<(&str, &str)> {
    line.match_indices('=').rev().find_map(|(i, _)| {
        let name = line[..i].trim();
        token(name).then_some((name, &line[i + 1..]))
    })
}
fn grid_edge(line: &str) -> Option<(&str, &str, &str)> {
    line.match_indices("->")
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .find_map(|(i, _)| {
            let from = line[..i].trim();
            let tail = line[i + 2..].trim();
            let (to, label) = tail
                .char_indices()
                .find(|(i, c)| *i > 0 && *c == ':')
                .map_or((tail, ""), |(j, _)| (&tail[..j], &tail[j + 1..]));
            let to = to.trim();
            (token(from) && token(to)).then_some((from, to, label))
        })
}
fn grid_label(label: &str, path: &str) -> Checked {
    // ブラウザの非dotAll文法で失われる行を保存しない。
    if label.contains(['\r', '\u{2028}', '\u{2029}']) {
        return Err(fail(path, PartRule::GridSyntax));
    }
    text(path, label, 0, 512, false)
}
/// grid の文法を確かめ、`source` で定義した node の ID を返す。
fn grid<'a>(source: &'a str, path: &str) -> Result<HashSet<&'a str>, PartError> {
    let mut ids = HashSet::new();
    let mut references = Vec::new();
    let mut edges = 0;
    let mut rows = 0;
    let mut columns = None;
    for (i, raw) in source.split_inclusive('\n').enumerate() {
        let raw = raw
            .strip_suffix('\n')
            .map_or(raw, |line| line.strip_suffix('\r').unwrap_or(line));
        // trimで消えるCRやUnicode行区切りも元ラベルの一部として拒否する。
        if raw.contains(['\r', '\u{2028}', '\u{2029}']) {
            return Err(fail(path, PartRule::GridSyntax));
        }
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let lpath = format!("{path}.line[{}]", i + 1);
        if let Some(row) = line.strip_prefix('|') {
            rows += 1;
            let cells: Vec<_> = row
                .strip_suffix('|')
                .unwrap_or(row)
                .split('|')
                .map(str::trim)
                .collect();
            bound(&format!("{lpath}.columns"), cells.len(), 0, 32)?;
            if columns.is_some_and(|n| n != cells.len()) {
                return Err(fail(&lpath, PartRule::UnequalColumns));
            }
            columns = Some(cells.len());
            for cell in cells {
                if cell != "." && !cell.is_empty() {
                    text(&lpath, cell, 1, 64, true)?;
                    references.push(cell);
                }
            }
        } else if let Some((from, to, label)) = grid_edge(line) {
            for value in [from, to] {
                text(&lpath, value, 1, 64, true)?;
                references.push(value);
            }
            grid_label(label.trim(), &format!("{lpath}.label"))?;
            edges += 1;
        } else if let Some((name, label)) = grid_definition(line) {
            text(&format!("{lpath}.id"), name, 1, 64, true)?;
            if !ids.insert(name) {
                return Err(fail(&lpath, PartRule::Duplicate));
            }
            let label = label.trim();
            grid_label(
                label.strip_prefix('?').unwrap_or(label).trim_start(),
                &format!("{lpath}.label"),
            )?;
        } else {
            return Err(fail(&lpath, PartRule::GridSyntax));
        }
    }
    bound(&format!("{path}.nodes"), ids.len(), 1, 64)?;
    bound(&format!("{path}.edges"), edges, 0, 128)?;
    bound(&format!("{path}.rows"), rows, 0, 64)?;
    if references.iter().any(|r| !ids.contains(r)) {
        return Err(fail(path, PartRule::Reference));
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::string_bytes;
    use crate::domain::parts::Part;

    /// 値の木を辿り、オブジェクトのキーを除く文字列値の UTF-8 バイト数を足す数え方。
    /// 直列化の書式で数える `string_bytes` が、これと同じ値になることを確かめる。
    fn walked(value: &Value) -> usize {
        match value {
            Value::String(text) => text.len(),
            Value::Array(values) => values.iter().map(walked).sum(),
            Value::Object(values) => values.values().map(walked).sum(),
            Value::Null | Value::Bool(_) | Value::Number(_) => 0,
        }
    }

    fn part(value: Value) -> Part {
        serde_json::from_value(value).expect("the test part is valid")
    }

    /// 型と構造の検証の結果。型で読めなければ、その理由を誤りとして返す。
    fn checked(value: Value) -> Result<(), String> {
        let part: Part = serde_json::from_value(value).map_err(|e| e.to_string())?;
        super::validate_part(&part, "part").map_err(|e| e.to_string())
    }

    fn code_reference(start: Value, end: Value) -> Value {
        json!({"type":"code","unit":null,"group_id":"worktree","path":"src/a.rs","side":"new","start_line":start,"end_line":end})
    }

    fn lines_reference() -> Value {
        code_reference(json!(10), json!(12))
    }

    #[test]
    fn saved_line_text_counts_toward_the_string_total_and_one_byte_over_names_the_reference() {
        let saved = |last: usize| {
            vec![
                ("blocks[0].part.reference".to_string(), 200),
                ("blocks[1].part.element_references.api[0]".to_string(), last),
            ]
        };
        assert_eq!(
            super::saved_line_total("", 524_000, 524_288, &saved(88)),
            Ok(())
        );
        let error = super::saved_line_total("", 524_000, 524_288, &saved(89)).unwrap_err();
        assert_eq!(error.path, "blocks[1].part.element_references.api[0]");
        assert!(error.to_string().contains("524289"), "{error}");
        let error = super::saved_line_total("parts", 524_100, 524_288, &saved(0)).unwrap_err();
        assert_eq!(error.path, "parts.blocks[0].part.reference");
    }

    #[test]
    fn excerpt_requires_a_code_reference_with_both_line_bounds() {
        assert_eq!(
            checked(json!({"type":"excerpt","reference":lines_reference()})),
            Ok(())
        );
        assert_eq!(
            checked(json!({"type":"excerpt","reference":lines_reference(),"title":"Update"})),
            Ok(())
        );
        for (name, value) in [
            (
                "whole file",
                json!({"type":"excerpt","reference":code_reference(json!(null), json!(null))}),
            ),
            (
                "start only",
                json!({"type":"excerpt","reference":code_reference(json!(1), json!(null))}),
            ),
            (
                "decreasing",
                json!({"type":"excerpt","reference":code_reference(json!(3), json!(2))}),
            ),
            (
                "page",
                json!({"type":"excerpt","reference":{"type":"page","url":"/"}}),
            ),
            (
                "body",
                json!({"type":"excerpt","reference":lines_reference(),"body":"let a = 1;"}),
            ),
            (
                "blank title",
                json!({"type":"excerpt","reference":lines_reference(),"title":" "}),
            ),
            (
                "null title",
                json!({"type":"excerpt","reference":lines_reference(),"title":null}),
            ),
            ("missing reference", json!({"type":"excerpt"})),
        ] {
            assert!(checked(value).is_err(), "{name}");
        }
    }

    fn sequence(element_references: Value) -> Value {
        json!({
            "type": "sequence", "title": "T", "role": "example",
            "participants": [{"id": "a", "label": "A"}, {"id": "b", "label": "B"}],
            "events": [
                {"type": "message", "id": "call", "from": "a", "to": "b", "label": "call", "kind": "call"},
                {"type": "loop", "condition": "c", "messages": [
                    {"type": "message", "id": "again", "from": "b", "to": "a", "label": "again", "kind": "return"}
                ]},
                {"type": "alt", "branches": [
                    {"condition": "x", "messages": [{"type": "message", "id": "yes", "from": "a", "to": "b", "label": "y", "kind": "call"}]},
                    {"condition": "z", "messages": [{"type": "message", "from": "b", "to": "a", "label": "w", "kind": "return"}]}
                ]}
            ],
            "element_references": element_references
        })
    }

    fn flow(element_references: Value) -> Value {
        json!({"type":"flow","title":"F","role":"example","nodes":[{"id":"start","kind":"start","label":"S"},{"id":"work","kind":"process","label":"W"}],"edges":[{"from":"start","to":"work"}],"element_references":element_references})
    }

    fn grid(element_references: Value) -> Value {
        json!({"type":"diagram","title":"G","role":"example","source":"api = API\nstore = ? Store\n| api | store |\napi -> store : save","element_references":element_references})
    }

    #[test]
    fn element_references_accept_ids_of_each_diagram_kind() {
        let one = json!([lines_reference()]);
        assert_eq!(
            checked(sequence(
                json!({"call": one, "again": one, "yes": [lines_reference(), lines_reference()]})
            )),
            Ok(())
        );
        assert_eq!(checked(flow(json!({"work": one}))), Ok(()));
        assert_eq!(checked(grid(json!({"api": one, "store": one}))), Ok(()));
        assert_eq!(checked(grid(json!({}))), Ok(()));
    }

    #[test]
    fn element_references_refuse_unknown_ids_empty_lists_whole_file_and_page_references() {
        let one = json!([lines_reference()]);
        for (name, value) in [
            ("unknown message", sequence(json!({"missing": one}))),
            ("participant", sequence(json!({"a": one}))),
            ("unknown node", flow(json!({"missing": one}))),
            ("unknown grid node", grid(json!({"missing": one}))),
            ("empty list", flow(json!({"work": []}))),
            (
                "whole file",
                flow(json!({"work": [code_reference(json!(null), json!(null))]})),
            ),
            ("page", flow(json!({"work": [{"type":"page","url":"/"}]}))),
            ("null", flow(json!(null))),
        ] {
            assert!(checked(value).is_err(), "{name}");
        }
        let duplicate = r#"{"type":"flow","title":"F","role":"example","nodes":[{"id":"work","kind":"process","label":"W"}],"edges":[],"element_references":{"work":[{"type":"code","unit":null,"group_id":"g","path":"a","side":"new","start_line":1,"end_line":1}],"work":[{"type":"code","unit":null,"group_id":"g","path":"a","side":"new","start_line":2,"end_line":2}]}}"#;
        assert!(serde_json::from_str::<Part>(duplicate).is_err());
        let error = checked(flow(json!({"missing": one}))).unwrap_err();
        assert!(error.contains("element_references.missing"), "{error}");
    }

    #[test]
    fn element_references_accept_eight_references_and_refuse_nine() {
        let references = |count: usize| json!({"work": vec![lines_reference(); count]});
        assert_eq!(checked(flow(references(8))), Ok(()));
        let error = checked(flow(references(9))).unwrap_err();
        assert!(error.contains("element_references.work"), "{error}");
    }

    #[test]
    fn sequence_message_ids_are_unique_across_alt_and_loop_frames() {
        assert_eq!(checked(sequence(json!({}))), Ok(()));
        let mut value = sequence(json!({}));
        value["events"][2]["branches"][1]["messages"][0]["id"] = json!("again");
        assert!(checked(value).is_err());
        let mut value = sequence(json!({}));
        value["events"][0]["id"] = json!("1bad");
        assert!(checked(value).is_err());
    }

    #[test]
    fn string_bytes_counts_string_values_by_their_original_bytes_and_not_keys() {
        let cases = [
            // `"`・`\`・改行・制御文字は、JSON では 2 バイト以上に書くが元の 1 バイトで数える。
            ("escapes", json!("a\"b\\c\nd\u{1}e"), 9),
            ("non-ascii", json!("あé😀"), 9),
            ("keys", json!({"key": "value", "あ": "い"}), 8),
            (
                "numbers, booleans and null",
                json!({"n": 12345, "f": 1.5, "b": true, "z": null, "s": "x"}),
                1,
            ),
            ("nested", json!([["ab"], {"k": ["cd", {"deep": "ef"}]}]), 6),
        ];
        for (name, value, expected) in cases {
            assert_eq!(string_bytes(&value), expected, "{name}");
            assert_eq!(walked(&value), expected, "{name}");
        }
    }

    #[test]
    fn string_bytes_of_parts_counts_tag_values_and_skips_absent_options() {
        let cases = [
            (
                "code without a title",
                part(json!({"type":"code","body":"let a = 1;","language":"rust","role":"example"})),
                // "code" 4 + body 10 + "rust" 4 + "example" 7
                25,
            ),
            (
                "code with a title",
                part(
                    json!({"type":"code","body":"let a = 1;","language":"rust","role":"example","title":"T"}),
                ),
                26,
            ),
            (
                "sequence with nested events and messages",
                part(json!({
                    "type": "sequence", "title": "T", "role": "proposal",
                    "participants": [{"id": "a", "label": "A"}, {"id": "b", "label": "B", "x": 300}],
                    "events": [
                        {"type": "message", "from": "a", "to": "b", "label": "call", "kind": "call"},
                        {"type": "loop", "condition": "c", "messages": [
                            {"type": "message", "from": "b", "to": "a", "label": "ret", "kind": "return", "gap_after": 20}
                        ]},
                        {"type": "alt", "branches": [
                            {"condition": "x", "messages": [{"type": "message", "from": "a", "to": "b", "label": "y", "kind": "call"}]},
                            {"condition": "z", "messages": [{"type": "message", "from": "b", "to": "a", "label": "w", "kind": "return"}]}
                        ]}
                    ],
                    "layout": {"participant_gap": 200}
                })),
                // "sequence" 8 + "T" 1 + "proposal" 8 + 参加者 4
                // + message 17 + loop (4 + 1 + 18) + alt (3 + 15 + 17)
                96,
            ),
        ];
        for (name, part, expected) in cases {
            assert_eq!(string_bytes(&part), expected, "{name}");
            let value = serde_json::to_value(&part).expect("a part serializes");
            assert_eq!(walked(&value), expected, "{name}");
        }
    }
}
