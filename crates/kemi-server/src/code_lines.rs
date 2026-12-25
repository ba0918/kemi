//! 行を指す参照の受け取り時の確認と、保存した行の読み取り（R-EXPLANATION-LINES）。
//! 行を指されたエントリだけを読む。ブロックの参照は指された側だけ、抜粋と図の要素の参照は
//! 保存した行を作るので両側を読む。

use std::collections::{BTreeMap, HashMap};

use kemi_core::domain::explanation::{
    CodeReferenceEntry, ExplanationReference, ReferenceSide, ReferenceUnit,
};
use kemi_core::domain::parts::Part;
use kemi_core::domain::parts_validation::PartError;
use kemi_core::domain::review::{GroupBy, ReviewMeta, Side};
use kemi_core::domain::saved_lines::{
    LineBudget, PartLines, SavedLine, Taken, UnifiedLines, saved_references,
};
use kemi_core::source::{ReviewSource, SourceError};

use crate::explanation::entry_reference_metadata;

/// 参照を確かめる相手の 1 件。context に出すエントリと、内容を読むためのファイル id。
struct Target {
    entry: CodeReferenceEntry,
    file_id: String,
    /// バイナリや内容を省いたファイルは、内容を読み込まない。
    loadable: bool,
}

type Key = (Option<ReferenceUnit>, String, String);

/// 参照を確かめる相手。現在のメタデータの一覧と、一覧がまだ利用できない単位。
#[derive(Default)]
pub(crate) struct Targets {
    targets: Vec<Target>,
    pub unready: Option<ReferenceUnit>,
}

impl Targets {
    pub fn push_meta(
        &mut self,
        meta: &ReviewMeta,
        unit: Option<GroupBy>,
        source: &dyn ReviewSource,
    ) {
        let unit = unit.map(ReferenceUnit::from);
        for group in &meta.groups {
            for file in &group.files {
                let known = entry_reference_metadata(file, source);
                self.targets.push(Target {
                    entry: CodeReferenceEntry {
                        unit,
                        group_id: group.id.clone(),
                        path: file.path.clone(),
                        old_present: known.old_present,
                        new_present: known.new_present,
                        old_lines: known.old_lines,
                        new_lines: known.new_lines,
                    },
                    file_id: file.id.clone(),
                    loadable: !file.binary && !file.content_skipped,
                });
            }
        }
    }

    /// 1 つだけに決まる相手。2 つ以上や無いときは確かめる側が理由を出すので、ここでは読まない。
    fn unique(&self, reference: &ExplanationReference) -> Option<(&Target, ReferenceSide)> {
        let ExplanationReference::Code {
            unit,
            group_id,
            path,
            side,
            ..
        } = reference
        else {
            return None;
        };
        let mut matching = self.targets.iter().filter(|t| {
            t.entry.unit == *unit && t.entry.group_id == *group_id && t.entry.path == *path
        });
        let target = matching.next()?;
        matching.next().is_none().then_some((target, *side))
    }
}

fn side(side: ReferenceSide) -> Side {
    match side {
        ReferenceSide::Old => Side::Old,
        ReferenceSide::New => Side::New,
    }
}

fn has_lines(reference: &ExplanationReference) -> bool {
    matches!(
        reference,
        ExplanationReference::Code {
            end_line: Some(_),
            ..
        }
    )
}

/// 確かめるために読んだ結果。行数を入れた一覧と、読めなかった参照先と、保存した行を切り出す
/// 1 列の差分（ファイルごとに 1 回だけ並べる。どちらかの側を読めなかったファイルは None）。
pub(crate) struct Confirmed {
    pub code: Vec<CodeReferenceEntry>,
    pub unreadable: Vec<Key>,
    targets: Targets,
    unified: HashMap<String, Option<UnifiedLines>>,
}

/// 保存した行を作れなかった理由。どれも、参照を確かめた後で応答にする。
#[derive(Debug)]
pub(crate) enum LinesError {
    /// 確かめ終えた参照の行を切り出せない。確かめる側が先に拒んでいるはずの場合。
    Unreadable,
    /// 文字列値の合計の上限を超えた。超えさせた最初の参照の場所を持つ。
    Strings(PartError),
    /// 作った保存した行だけで、追加保存部分の上限を超えた。
    Saved(PartError),
}

/// `links` はブロックの参照（行数が分からないときだけ、指された側を読む）、`saved` は抜粋と
/// 要素の参照（両側を読む）。同じファイルの同じ側は 1 回だけ読む。
pub(crate) fn confirm(
    targets: Targets,
    source: &dyn ReviewSource,
    links: &[&ExplanationReference],
    saved: &[&ExplanationReference],
) -> Confirmed {
    let mut wanted: Vec<(String, Side)> = Vec::new();
    let mut want = |file_id: &str, side: Side| {
        if !wanted.iter().any(|(f, s)| f == file_id && *s == side) {
            wanted.push((file_id.to_string(), side));
        }
    };
    for reference in links.iter().filter(|r| has_lines(r)) {
        if let Some((target, pointed)) = targets.unique(reference) {
            let (present, lines) = match pointed {
                ReferenceSide::Old => (target.entry.old_present, target.entry.old_lines),
                ReferenceSide::New => (target.entry.new_present, target.entry.new_lines),
            };
            if target.loadable && present && lines.is_none() {
                want(&target.file_id, side(pointed));
            }
        }
    }
    for reference in saved {
        if let Some((target, _)) = targets.unique(reference)
            && target.loadable
        {
            if target.entry.old_present {
                want(&target.file_id, Side::Old);
            }
            if target.entry.new_present {
                want(&target.file_id, Side::New);
            }
        }
    }
    let reads: HashMap<_, _> = wanted
        .into_iter()
        .map(|(file_id, side)| {
            let read = source
                .content_side(&file_id, side)
                .map_err(|_: SourceError| ());
            ((file_id, side), read)
        })
        .collect();
    let mut unreadable = Vec::new();
    let code = targets
        .targets
        .iter()
        .map(|target| {
            let mut entry = target.entry.clone();
            for (side, lines) in [
                (Side::Old, &mut entry.old_lines),
                (Side::New, &mut entry.new_lines),
            ] {
                // 読んだ側は、覚えていた行数ではなく、いま読んだ内容の行数で確かめる。ディスクから
                // 読むエントリは、表示を更新する前に書き換わっていることがある。
                match reads.get(&(target.file_id.clone(), side)) {
                    Some(Ok(Some(bytes))) => *lines = line_count(bytes),
                    Some(Ok(None)) => *lines = None,
                    Some(Err(())) => unreadable.push((
                        target.entry.unit,
                        target.entry.group_id.clone(),
                        target.entry.path.clone(),
                    )),
                    None => {}
                }
            }
            entry
        })
        .collect();
    let mut unified = HashMap::new();
    for reference in saved {
        if let Some((target, _)) = targets.unique(reference)
            && target.loadable
            && !unified.contains_key(&target.file_id)
        {
            let side_lines = |side: Side| match reads.get(&(target.file_id.clone(), side)) {
                Some(Ok(Some(bytes))) if kemi_core::domain::content::is_binary(bytes) => None,
                Some(Ok(bytes)) => Some(text_lines(bytes.as_deref())),
                Some(Err(())) => None,
                None => Some(Vec::new()),
            };
            let lines = side_lines(Side::Old)
                .zip(side_lines(Side::New))
                .map(|(old, new)| UnifiedLines::new(&old, &new));
            unified.insert(target.file_id.clone(), lines);
        }
    }
    Confirmed {
        code,
        unreadable,
        targets,
        unified,
    }
}

fn text_lines(bytes: Option<&[u8]>) -> Vec<String> {
    bytes.map_or_else(Vec::new, |bytes| {
        kemi_core::domain::content::lines(&String::from_utf8_lossy(bytes))
    })
}

fn line_count(bytes: &[u8]) -> Option<u32> {
    if kemi_core::domain::content::is_binary(bytes) {
        return None;
    }
    u32::try_from(text_lines(Some(bytes)).len()).ok()
}

impl Confirmed {
    pub fn unready(&self) -> Option<ReferenceUnit> {
        self.targets.unready
    }

    /// 確かめ終えた参照の保存した行。両側を読めていなければ None（確かめる側が先に拒んでいる）。
    fn lines(&self, reference: &ExplanationReference) -> Option<&[SavedLine]> {
        let ExplanationReference::Code {
            start_line: Some(start),
            end_line: Some(end),
            ..
        } = reference
        else {
            return None;
        };
        let (target, pointed) = self.targets.unique(reference)?;
        self.unified
            .get(&target.file_id)?
            .as_ref()?
            .slice(pointed, *start, *end)
            .ok()
    }

    /// パーツの保存した行。参照の場所は `prefix` から数え、`budget` に足す。追加保存部分の上限を
    /// 超えた後の行は写さない（そのときは呼び出し側が最後に `LinesError::Saved` で拒む）。
    pub fn part_lines(
        &self,
        part: &Part,
        prefix: &str,
        budget: &mut LineBudget,
    ) -> Result<PartLines, LinesError> {
        let mut lines = PartLines::default();
        for saved in saved_references(part) {
            let read = self.lines(saved.reference).ok_or(LinesError::Unreadable)?;
            let path = format!("{prefix}.{}", saved.path);
            match budget.take(&path, read).map_err(LinesError::Strings)? {
                Taken::Keep => lines.insert(&saved.slot, read.to_vec()),
                Taken::Skip => {}
            }
        }
        Ok(lines)
    }
}

/// 説明のブロックの保存した行。ブロックの ID から引く。
pub(crate) fn explanation_lines(
    confirmed: &Confirmed,
    blocks: &[&kemi_core::domain::explanation::ExplanationBlock],
    mut budget: LineBudget,
) -> Result<BTreeMap<String, PartLines>, LinesError> {
    let mut lines = BTreeMap::new();
    for (i, block) in blocks.iter().enumerate() {
        if saved_references(&block.part).is_empty() {
            continue;
        }
        let part = confirmed.part_lines(&block.part, &format!("blocks[{i}].part"), &mut budget)?;
        lines.insert(block.id.clone(), part);
    }
    saved_within(&budget)?;
    Ok(lines)
}

/// 作った保存した行が追加保存部分の上限に収まっているか。
pub(crate) fn saved_within(budget: &LineBudget) -> Result<(), LinesError> {
    match budget.saved_over() {
        Some(error) => Err(LinesError::Saved(error.clone())),
        None => Ok(()),
    }
}
