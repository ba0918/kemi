//! 保存した行（R-EXPLANATION-LINES）。抜粋と図の要素の参照が、受け取った時点で指していた
//! 差分の行。ファイルを読まず、読んだ両側の行から切り出す。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::diff::{RowKind, align};
use super::parts::Part;
use super::reference::{ExplanationReference, ReferenceSide};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SavedLineKind {
    Unchanged,
    Add,
    Delete,
}

/// 1 列の差分の 1 行。無い側の行番号は None。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedLine {
    pub kind: SavedLineKind,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub text: String,
}

/// 範囲の終わりが、指した側の行数を超える。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutsideRange;

/// 旧側と新側の行を 1 列の差分の行に並べ、指した側の行番号が `start..=end` に入る最初の行から
/// 最後の行までを返す。並びはコードの見方の 1 列と同じで、変更の塊の中は消した行を先に、
/// 足した行を後に置く。
pub fn saved_lines(
    old: &[String],
    new: &[String],
    side: ReferenceSide,
    start: u32,
    end: u32,
) -> Result<Vec<SavedLine>, OutsideRange> {
    let count = match side {
        ReferenceSide::Old => old.len(),
        ReferenceSide::New => new.len(),
    };
    if start == 0 || end < start || end as usize > count {
        return Err(OutsideRange);
    }
    let unified = unified_lines(old, new);
    let pointed = |line: &SavedLine| {
        let number = match side {
            ReferenceSide::Old => line.old_line,
            ReferenceSide::New => line.new_line,
        };
        number.is_some_and(|n| (start..=end).contains(&n))
    };
    let first = unified.iter().position(pointed).ok_or(OutsideRange)?;
    let last = unified.iter().rposition(pointed).ok_or(OutsideRange)?;
    Ok(unified[first..=last].to_vec())
}

fn unified_lines(old: &[String], new: &[String]) -> Vec<SavedLine> {
    let mut lines = Vec::new();
    let mut removed = Vec::new();
    let mut added = Vec::new();
    for row in align(old, new) {
        let old_line = row
            .old
            .as_ref()
            .map(|line| (line.number, line.text.clone()));
        let new_line = row
            .new
            .as_ref()
            .map(|line| (line.number, line.text.clone()));
        let delete = |(number, text): (u32, String)| SavedLine {
            kind: SavedLineKind::Delete,
            old_line: Some(number),
            new_line: None,
            text,
        };
        let add = |(number, text): (u32, String)| SavedLine {
            kind: SavedLineKind::Add,
            old_line: None,
            new_line: Some(number),
            text,
        };
        match row.kind {
            RowKind::Equal => {
                lines.append(&mut removed);
                lines.append(&mut added);
                let (old_number, text) = old_line.expect("an equal row has both sides");
                lines.push(SavedLine {
                    kind: SavedLineKind::Unchanged,
                    old_line: Some(old_number),
                    new_line: new_line.map(|(number, _)| number),
                    text,
                });
            }
            RowKind::Delete => removed.extend(old_line.map(delete)),
            RowKind::Insert => added.extend(new_line.map(add)),
            RowKind::Replace => {
                removed.extend(old_line.map(delete));
                added.extend(new_line.map(add));
            }
        }
    }
    lines.append(&mut removed);
    lines.append(&mut added);
    lines
}

/// パーツの中で、保存した行を持つ参照の場所。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineSlot {
    Excerpt,
    Element { id: String, index: usize },
}

/// 保存した行を持つ、パーツの中の参照。`path` はパーツからの相対の場所
/// （`reference`、`element_references.<要素のID>[k]`）で、誤りと上限の対象フィールドに使う。
pub struct SavedReference<'a> {
    pub path: String,
    pub slot: LineSlot,
    pub reference: &'a ExplanationReference,
}

/// パーツの中の、保存した行を持つ参照（抜粋の参照と、図の要素の参照）。抜粋が先、要素の参照は
/// 要素の ID の順で、1 つの要素の中は書かれた順。
pub fn saved_references(part: &Part) -> Vec<SavedReference<'_>> {
    match part {
        Part::Excerpt { reference, .. } => vec![SavedReference {
            path: "reference".into(),
            slot: LineSlot::Excerpt,
            reference,
        }],
        Part::Diagram {
            element_references, ..
        }
        | Part::Sequence {
            element_references, ..
        }
        | Part::Flow {
            element_references, ..
        } => element_references
            .iter()
            .flatten()
            .flat_map(|(id, references)| {
                references
                    .iter()
                    .enumerate()
                    .map(move |(index, reference)| SavedReference {
                        path: format!("element_references.{id}[{index}]"),
                        slot: LineSlot::Element {
                            id: id.clone(),
                            index,
                        },
                        reference,
                    })
            })
            .collect(),
        Part::Text { .. } | Part::Code { .. } => Vec::new(),
    }
}

/// 1 つのパーツの保存した行。抜粋の行と、要素の ID ごとの参照の順の行。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartLines {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub excerpt: Option<Vec<SavedLine>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub elements: BTreeMap<String, Vec<Vec<SavedLine>>>,
}

impl PartLines {
    /// 参照の順に足す。同じ要素の参照は `index` の順に届く。
    pub fn insert(&mut self, slot: &LineSlot, lines: Vec<SavedLine>) {
        match slot {
            LineSlot::Excerpt => self.excerpt = Some(lines),
            LineSlot::Element { id, .. } => {
                self.elements.entry(id.clone()).or_default().push(lines);
            }
        }
    }

    /// パーツの保存した行を持つ参照すべてに、行がそろっているか。
    pub fn covers(&self, part: &Part) -> bool {
        saved_references(part)
            .iter()
            .all(|saved| match &saved.slot {
                LineSlot::Excerpt => self.excerpt.is_some(),
                LineSlot::Element { id, index } => self
                    .elements
                    .get(id)
                    .is_some_and(|lines| lines.len() > *index),
            })
    }

    pub fn text_bytes(&self) -> usize {
        self.excerpt.as_deref().map_or(0, text_bytes)
            + self
                .elements
                .values()
                .flatten()
                .map(|lines| text_bytes(lines))
                .sum::<usize>()
    }
}

/// レビューの保存した行。説明は版ごとにブロックの ID から、返信・発言はその ID と
/// parts の位置から引く。どれも書いた形のパーツの外に持ち、エージェントへ返す JSON に載せない。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedLineStore {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub explanation: BTreeMap<u64, BTreeMap<String, PartLines>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub posts: BTreeMap<String, BTreeMap<usize, PartLines>>,
}

impl SavedLineStore {
    pub fn is_empty(&self) -> bool {
        self.explanation.is_empty() && self.posts.is_empty()
    }
}

/// 保存した行の本文の UTF-8 バイト数。文字列値の合計に足す量。
pub fn text_bytes(lines: &[SavedLine]) -> usize {
    lines.iter().map(|line| line.text.len()).sum()
}

#[cfg(test)]
mod tests {
    use super::{SavedLine, SavedLineKind, saved_lines};
    use crate::domain::reference::ReferenceSide;

    fn lines(text: &str) -> Vec<String> {
        crate::domain::content::lines(text)
    }

    fn numbered(count: u32) -> String {
        (1..=count).map(|n| format!("line {n}\n")).collect()
    }

    #[test]
    fn saved_lines_for_new_lines_10_to_12_include_the_deleted_line_between_them() {
        let old = numbered(13);
        let new = old.replace("line 11\n", "");
        let new = new.replacen("line 12\n", "line 12\nadded\n", 1);
        let saved = saved_lines(&lines(&old), &lines(&new), ReferenceSide::New, 10, 12).unwrap();
        let shape: Vec<_> = saved
            .iter()
            .map(|l| (l.kind, l.old_line, l.new_line, l.text.as_str()))
            .collect();
        assert_eq!(
            shape,
            [
                (SavedLineKind::Unchanged, Some(10), Some(10), "line 10"),
                (SavedLineKind::Delete, Some(11), None, "line 11"),
                (SavedLineKind::Unchanged, Some(12), Some(11), "line 12"),
                (SavedLineKind::Add, None, Some(12), "added"),
            ]
        );
    }

    #[test]
    fn saved_lines_of_an_unchanged_range_are_only_unchanged_lines() {
        let old = numbered(20);
        let new = old.replace("line 2\n", "changed\n");
        let saved = saved_lines(&lines(&old), &lines(&new), ReferenceSide::Old, 5, 7).unwrap();
        assert_eq!(
            saved,
            (5..=7)
                .map(|n| SavedLine {
                    kind: SavedLineKind::Unchanged,
                    old_line: Some(n),
                    new_line: Some(n),
                    text: format!("line {n}"),
                })
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_range_ending_one_line_past_the_side_is_refused() {
        let old = lines(&numbered(3));
        let new = lines(&numbered(5));
        assert!(saved_lines(&old, &new, ReferenceSide::New, 4, 5).is_ok());
        assert!(saved_lines(&old, &new, ReferenceSide::New, 4, 6).is_err());
        assert!(saved_lines(&old, &new, ReferenceSide::Old, 1, 4).is_err());
        assert!(saved_lines(&[], &new, ReferenceSide::Old, 1, 1).is_err());
    }

    #[test]
    fn saved_lines_differ_when_a_line_is_inserted_before_the_range_and_match_again_when_it_is_removed()
     {
        let old = lines(&numbered(10));
        let new = lines(
            &numbered(10)
                .replace("line 3\n", "line 3\nline 4\n")
                .replace("line 6\n", "edited\n"),
        );
        let saved = saved_lines(&old, &new, ReferenceSide::New, 6, 8).unwrap();
        let shifted = lines(&format!(
            "inserted\n{}",
            numbered(10)
                .replace("line 3\n", "line 3\nline 4\n")
                .replace("line 6\n", "edited\n")
        ));
        assert_ne!(
            saved,
            saved_lines(&old, &shifted, ReferenceSide::New, 6, 8).unwrap()
        );
        assert_eq!(
            saved,
            saved_lines(&old, &new, ReferenceSide::New, 6, 8).unwrap()
        );
    }
}
