use super::display_version::{DisplayVersionError, known_generation};
pub use super::json_size::canonical_size;
use super::parts::Part;
pub use super::parts_validation::MAX_OCCURRENCE;
use super::parts_validation::{PartError, PartRule, bound, id, string_bytes, text, validate_part};
pub(crate) use super::reference::nullable;
pub use super::reference::{ExplanationReference, ReferenceSide, ReferenceUnit};
use super::review::ExplanationTarget;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_REVISION: u64 = 9_007_199_254_740_991;

/// `kemi explain --context` が出す JSON の契約の版（`kemi`。R-EXPLANATION-CLI）。結果 JSON の
/// 契約の版とは別に数え、context の形を変えるときだけ進める。結果の版と一緒に進めると、
/// 形の変わらない context を読むスキルまで止まる。
pub const CONTEXT_CONTRACT_VERSION: u32 = 4;

// 説明の容量の上限（content-parts.md の上限の表）。更新時と保存・復元時で同じ値を使う。
/// 保持中の説明の版数。
pub(crate) const MAX_RETAINED_VERSIONS: usize = 128;
/// 説明本文の履歴の正準 JSON の合計バイト数。
pub(crate) const MAX_HISTORY_JSON_BYTES: usize = 8_388_608;
/// 説明・引用・parts の会話・未配達イベントの追加保存部分の正準 JSON の合計バイト数。
pub(crate) const MAX_ADDITIONAL_SAVED_JSON_BYTES: usize = 16_777_216;
/// 1 つの説明の文字列値の合計バイト数。
const MAX_EXPLANATION_STRING_BYTES: usize = 524_288;
/// 1 つの説明の正準 JSON のバイト数。
const MAX_EXPLANATION_JSON_BYTES: usize = 1_048_576;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExplanationHistory {
    pub current_revision: u64,
    pub versions: Vec<ExplanationVersion>,
}
impl ExplanationHistory {
    pub fn current(&self) -> Option<&ExplanationVersion> {
        self.versions
            .iter()
            .find(|v| v.revision == self.current_revision)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExplanationDocument {
    pub sections: Vec<ExplanationSection>,
}
impl ExplanationDocument {
    /// 単位を名指しするコードの参照を、節 → ブロック → 参照の順に `(単位, グループ, パス)` で返す。
    pub fn unit_code_references(&self) -> impl Iterator<Item = (ReferenceUnit, &String, &String)> {
        self.sections
            .iter()
            .flat_map(|section| &section.blocks)
            .flat_map(|block| &block.references)
            .filter_map(|reference| match reference {
                ExplanationReference::Code {
                    unit: Some(unit),
                    group_id,
                    path,
                    ..
                } => Some((*unit, group_id, path)),
                ExplanationReference::Code { .. } | ExplanationReference::Page { .. } => None,
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExplanationVersion {
    pub revision: u64,
    pub base_display_version: String,
    pub sections: Vec<ExplanationSection>,
}

pub fn validate_version(version: &ExplanationVersion) -> Result<(), ExplanationError> {
    if version.revision == 0 || version.revision > MAX_REVISION {
        return Err(ExplanationError::RevisionLimit);
    }
    let review = version
        .base_display_version
        .split_once(':')
        .map(|(review, _)| review)
        .unwrap_or("");
    known_generation(&version.base_display_version, review, u128::MAX)
        .map_err(ExplanationError::DisplayVersion)?;
    #[derive(Serialize)]
    struct DocumentRef<'a> {
        sections: &'a [ExplanationSection],
    }

    validate_sections(&version.sections)?;
    validate_explanation_size(&DocumentRef {
        sections: &version.sections,
    })?;
    validate_explanation_size(version)
}

/// 説明の保存した行を数える `LineBudget`。文字列値の合計は、版の本文の合計から数え始める
/// （版の番号は数値なので文字列値の合計に入らず、番号が決まる前に数え始められる）。
pub fn explanation_line_budget(
    base_display_version: &str,
    document: &ExplanationDocument,
) -> super::saved_lines::LineBudget {
    let mut budget = super::saved_lines::LineBudget::default();
    budget.strings(
        string_bytes(base_display_version).saturating_add(string_bytes(document)),
        MAX_EXPLANATION_STRING_BYTES,
    );
    budget
}

fn validate_explanation_size<T: Serialize + ?Sized>(value: &T) -> Result<(), ExplanationError> {
    bound(
        "explanation UTF-8 bytes",
        string_bytes(value),
        0,
        MAX_EXPLANATION_STRING_BYTES,
    )?;
    bound(
        "explanation canonical JSON bytes",
        canonical_size(value),
        0,
        MAX_EXPLANATION_JSON_BYTES,
    )?;
    Ok(())
}

pub struct RetainedVersions<'a> {
    pub comments: &'a [u64],
    pub events: &'a [u64],
    pub screens: &'a [u64],
    pub other_saved_bytes: usize,
    /// 説明版ごとの保存した行の保存表現のバイト数。追加保存部分の合計にだけ数え、説明本文の
    /// 履歴の合計には数えない（保存した行は説明の JSON 値の一部ではない）。版を外すと一緒に外れる。
    pub saved_lines: &'a std::collections::BTreeMap<u64, usize>,
}

pub fn history_candidate(
    versions: &[ExplanationVersion],
    incoming: ExplanationVersion,
    held: &RetainedVersions<'_>,
) -> Result<Vec<ExplanationVersion>, ExplanationError> {
    let current = incoming.revision;
    let mut candidate = versions.to_vec();
    candidate.push(incoming);
    candidate.sort_by_key(|v| v.revision);
    let mut sizes: Vec<_> = candidate.iter().map(canonical_size).collect();
    loop {
        let bytes = sizes.iter().copied().fold(0usize, usize::saturating_add);
        let lines = candidate
            .iter()
            .filter_map(|v| held.saved_lines.get(&v.revision))
            .copied()
            .fold(0usize, usize::saturating_add);
        if candidate.len() <= MAX_RETAINED_VERSIONS
            && bytes <= MAX_HISTORY_JSON_BYTES
            && bytes
                .saturating_add(lines)
                .saturating_add(held.other_saved_bytes)
                <= MAX_ADDITIONAL_SAVED_JSON_BYTES
        {
            return Ok(candidate);
        }
        let removable = candidate.iter().position(|v| {
            v.revision != current
                && !held.comments.contains(&v.revision)
                && !held.events.contains(&v.revision)
                && !held.screens.contains(&v.revision)
        });
        let index = removable.ok_or(ExplanationError::Capacity)?;
        candidate.remove(index);
        sizes.remove(index);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExplanationSection {
    pub id: String,
    pub title: String,
    pub blocks: Vec<ExplanationBlock>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExplanationBlock {
    pub id: String,
    pub part: Part,
    pub references: Vec<ExplanationReference>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExplanationQuote {
    pub section_title: String,
    pub block: ExplanationBlock,
}

/// 文字を選んで作った説明コメントが指す箇所。対象はブロックのままで、これは手がかり。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExplanationSelection {
    pub text: String,
    pub occurrence: u64,
}

pub const MAX_SELECTION_BYTES: usize = 65_536;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeReferenceEntry {
    pub unit: Option<ReferenceUnit>,
    pub group_id: String,
    pub path: String,
    pub old_present: bool,
    pub new_present: bool,
    pub old_lines: Option<u32>,
    pub new_lines: Option<u32>,
}

pub struct ReferenceContext<'a> {
    pub range: bool,
    pub review_id: &'a str,
    pub current_token: Option<&'a str>,
    pub issued_generation: u128,
    /// 行数がメタデータに無いエントリは、受け取りのときに読んだ行数を入れて渡す。
    pub code: &'a [CodeReferenceEntry],
    pub pages: &'a [String],
    /// 一覧がまだ利用できないグループ単位（コミットの範囲で、まだ作っていない側）。
    pub unready: Option<ReferenceUnit>,
    /// 行を確認するために読もうとして読めなかった `(単位, グループ, パス)`。
    pub unreadable: &'a [(Option<ReferenceUnit>, String, String)],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExplanationError {
    Structure(PartError),
    DisplayVersion(DisplayVersionError),
    RevisionConflict {
        expected: u64,
        current: u64,
    },
    RevisionLimit,
    Reference {
        path: String,
        reason: ReferenceFailure,
    },
    UnknownBlock,
    Capacity,
    /// 保存された説明コメントの対象が、作成時に作れない形。
    InvalidTarget,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceFailure {
    UnitShape,
    RangeShape,
    MissingOrAmbiguous,
    SideAbsent,
    LinesUnknown,
    LinesOutside,
    PageUnregistered,
    Unreadable,
    NotReady,
}
impl std::fmt::Display for ExplanationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Structure(e) => e.fmt(f),
            Self::DisplayVersion(e) => e.fmt(f),
            Self::RevisionConflict { expected, current } => write!(
                f,
                "expected_revision: conflict, expected {expected}, current {current}"
            ),
            Self::RevisionLimit => f.write_str("revision: explanation revision limit reached"),
            Self::Reference { path, reason } => write!(
                f,
                "{path}: {}",
                match reason {
                    ReferenceFailure::RangeShape =>
                        "line range must have both ends null or increasing positive integers",
                    ReferenceFailure::UnitShape =>
                        "unit must be file or commit for a commit range, and null otherwise",
                    ReferenceFailure::MissingOrAmbiguous =>
                        "reference target is missing or ambiguous for this display version",
                    ReferenceFailure::SideAbsent => "referenced side is absent",
                    ReferenceFailure::LinesUnknown =>
                        "line count is unknown for this display version",
                    ReferenceFailure::LinesOutside => "line range is outside this display version",
                    ReferenceFailure::PageUnregistered =>
                        "page must already be registered in this live review",
                    ReferenceFailure::Unreadable => "referenced content cannot be read",
                    ReferenceFailure::NotReady =>
                        "reference list is not ready for this display version",
                }
            ),
            Self::UnknownBlock => f.write_str("block_id: explanation block not found"),
            Self::Capacity => f.write_str(
                "explanation: retained history or additional saved content exceeds capacity",
            ),
            Self::InvalidTarget => f.write_str("explanation: invalid original target"),
        }
    }
}
impl std::error::Error for ExplanationError {}
impl From<PartError> for ExplanationError {
    fn from(e: PartError) -> Self {
        Self::Structure(e)
    }
}

pub fn quote_block(
    document: &ExplanationDocument,
    block_id: &str,
) -> Result<ExplanationQuote, ExplanationError> {
    for section in &document.sections {
        if let Some(block) = section.blocks.iter().find(|b| b.id == block_id) {
            return Ok(ExplanationQuote {
                section_title: section.title.clone(),
                block: block.clone(),
            });
        }
    }
    Err(ExplanationError::UnknownBlock)
}
/// 作成と復元で同じ規則を使う。表示上の文字列に `text` があるかはブラウザの描画で決まるので見ない。
pub fn validate_selection(
    part: &Part,
    selection: &ExplanationSelection,
) -> Result<(), ExplanationError> {
    match part {
        Part::Text { .. } | Part::Code { .. } => {}
        Part::Diagram { .. } | Part::Sequence { .. } | Part::Flow { .. } | Part::Excerpt { .. } => {
            return Err(PartError {
                path: "selection".into(),
                rule: PartRule::NotSelectable,
            }
            .into());
        }
    }
    bound(
        "selection.text",
        selection.text.len(),
        1,
        MAX_SELECTION_BYTES,
    )?;
    if selection.occurrence > MAX_OCCURRENCE {
        return Err(PartError {
            path: "selection.occurrence".into(),
            rule: PartRule::Occurrence,
        }
        .into());
    }
    Ok(())
}
/// 保存された説明コメントの対象を、復元の前に確かめる。版の範囲、block_id と引用の一致、
/// 引用したブロックの構造、選択。
pub fn validate_target(target: &ExplanationTarget) -> Result<(), ExplanationError> {
    id("explanation.block_id", &target.block_id)?;
    if target.revision == 0
        || target.revision > MAX_REVISION
        || target.quote.block.id != target.block_id
    {
        return Err(ExplanationError::InvalidTarget);
    }
    validate_document(&ExplanationDocument {
        sections: vec![ExplanationSection {
            id: "quote".into(),
            title: target.quote.section_title.clone(),
            blocks: vec![target.quote.block.clone()],
        }],
    })?;
    if let Some(selection) = &target.selection {
        validate_selection(&target.quote.block.part, selection)?;
    }
    Ok(())
}
pub fn block_outdated(original: &ExplanationBlock, sections: &[ExplanationSection]) -> bool {
    !sections.iter().flat_map(|s| &s.blocks).any(|b| {
        b.id == original.id && b.part == original.part && b.references == original.references
    })
}
pub fn validate_document(document: &ExplanationDocument) -> Result<(), ExplanationError> {
    validate_sections(&document.sections)?;
    validate_explanation_size(document)
}

fn validate_sections(sections: &[ExplanationSection]) -> Result<(), ExplanationError> {
    bound("sections", sections.len(), 1, 128)?;
    let mut section_ids = HashSet::new();
    let mut blocks = HashSet::new();
    for (i, section) in sections.iter().enumerate() {
        let path = format!("sections[{i}]");
        id(&format!("{path}.id"), &section.id)?;
        if !section_ids.insert(section.id.as_str()) {
            return Err(PartError {
                path: format!("{path}.id"),
                rule: PartRule::Duplicate,
            }
            .into());
        }
        text(&format!("{path}.title"), &section.title, 1, 120, true)?;
        bound(&format!("{path}.blocks"), section.blocks.len(), 1, 512)?;
        for (j, block) in section.blocks.iter().enumerate() {
            let path = format!("{path}.blocks[{j}]");
            id(&format!("{path}.id"), &block.id)?;
            if !blocks.insert(block.id.as_str()) {
                return Err(PartError {
                    path: format!("{path}.id"),
                    rule: PartRule::Duplicate,
                }
                .into());
            }
            validate_part(&block.part, &format!("{path}.part"))?;
            bound(&format!("{path}.references"), block.references.len(), 0, 32)?;
            for (k, reference) in block.references.iter().enumerate() {
                validate_reference_shape(reference, &format!("{path}.references[{k}]"))?;
            }
        }
    }
    bound("blocks", blocks.len(), 1, 512)?;
    Ok(())
}
fn reference_failure(path: &str, reason: ReferenceFailure) -> ExplanationError {
    ExplanationError::Reference {
        path: path.into(),
        reason,
    }
}
fn validate_reference_shape(
    reference: &ExplanationReference,
    path: &str,
) -> Result<(), ExplanationError> {
    match reference {
        ExplanationReference::Page { url } => text(&format!("{path}.url"), url, 1, 4096, true)?,
        ExplanationReference::Code {
            group_id,
            path: target,
            start_line,
            end_line,
            ..
        } => {
            text(&format!("{path}.group_id"), group_id, 1, 64, true)?;
            text(&format!("{path}.path"), target, 1, 4096, true)?;
            if !matches!((start_line, end_line), (None, None))
                && !matches!((start_line,end_line),(Some(a),Some(b)) if *a>0 && b>=a)
            {
                return Err(reference_failure(path, ReferenceFailure::RangeShape));
            }
        }
    }
    Ok(())
}
pub fn validate_references(
    document: &ExplanationDocument,
    base: &str,
    context: &ReferenceContext<'_>,
) -> Result<(), ExplanationError> {
    for (i, block) in document.sections.iter().flat_map(|s| &s.blocks).enumerate() {
        for (j, reference) in block.references.iter().enumerate() {
            let path = format!("blocks[{i}].references[{j}]");
            validate_reference_shape(reference, &path)?;
            match reference {
                ExplanationReference::Page { url } => {
                    if !context.pages.contains(url) {
                        return Err(reference_failure(&path, ReferenceFailure::PageUnregistered));
                    }
                }
                ExplanationReference::Code { unit, .. } => {
                    if unit.is_some() != context.range {
                        return Err(reference_failure(&path, ReferenceFailure::UnitShape));
                    }
                    if Some(base) == context.current_token {
                        check_code_target(&path, reference, context)?;
                    }
                }
            }
        }
        // 抜粋と要素の参照は保存する行を読むので、説明の基点によらず現在のメタデータで確かめる。
        validate_saved_references(&block.part, &format!("blocks[{i}].part"), context)?;
    }
    Ok(())
}
/// 返信・発言の parts の中の参照。返信は基点を持たないので、受け取った時点の現在のメタデータで確かめる。
pub fn validate_part_references(
    parts: &[Part],
    context: &ReferenceContext<'_>,
) -> Result<(), ExplanationError> {
    for (i, part) in parts.iter().enumerate() {
        validate_saved_references(part, &format!("parts[{i}]"), context)?;
    }
    Ok(())
}
fn validate_saved_references(
    part: &Part,
    path: &str,
    context: &ReferenceContext<'_>,
) -> Result<(), ExplanationError> {
    for saved in super::saved_lines::saved_references(part) {
        let path = format!("{path}.{}", saved.path);
        if let ExplanationReference::Code { unit, .. } = saved.reference
            && unit.is_some() != context.range
        {
            return Err(reference_failure(&path, ReferenceFailure::UnitShape));
        }
        check_code_target(&path, saved.reference, context)?;
        check_other_side_lines(&path, saved.reference, context)?;
    }
    Ok(())
}
/// 保存した行は両側を対応付けた差分の行なので、指していない側も行として読めなければならない。
fn check_other_side_lines(
    path: &str,
    reference: &ExplanationReference,
    context: &ReferenceContext<'_>,
) -> Result<(), ExplanationError> {
    let ExplanationReference::Code {
        unit,
        group_id,
        path: target,
        side,
        end_line: Some(_),
        ..
    } = reference
    else {
        return Ok(());
    };
    let Some(entry) = context
        .code
        .iter()
        .find(|e| e.unit == *unit && e.group_id == *group_id && e.path == *target)
    else {
        return Ok(());
    };
    let (present, lines) = match side {
        ReferenceSide::Old => (entry.new_present, entry.new_lines),
        ReferenceSide::New => (entry.old_present, entry.old_lines),
    };
    if present && lines.is_none() {
        return Err(reference_failure(path, ReferenceFailure::LinesUnknown));
    }
    Ok(())
}
/// Code 参照を、現在のメタデータの一覧で対象・片側・行の範囲まで確かめる。
fn check_code_target(
    path: &str,
    reference: &ExplanationReference,
    context: &ReferenceContext<'_>,
) -> Result<(), ExplanationError> {
    let ExplanationReference::Code {
        unit,
        group_id,
        path: target,
        side,
        start_line: _,
        end_line,
    } = reference
    else {
        return Ok(());
    };
    if end_line.is_some() && unit.is_some() && *unit == context.unready {
        return Err(reference_failure(path, ReferenceFailure::NotReady));
    }
    let mut matching = context
        .code
        .iter()
        .filter(|e| e.unit == *unit && e.group_id == *group_id && e.path == *target);
    let entry = matching
        .next()
        .ok_or_else(|| reference_failure(path, ReferenceFailure::MissingOrAmbiguous))?;
    if matching.next().is_some() {
        return Err(reference_failure(
            path,
            ReferenceFailure::MissingOrAmbiguous,
        ));
    }
    let (present, lines) = match side {
        ReferenceSide::Old => (entry.old_present, entry.old_lines),
        ReferenceSide::New => (entry.new_present, entry.new_lines),
    };
    if !present {
        return Err(reference_failure(path, ReferenceFailure::SideAbsent));
    }
    if let Some(end) = end_line {
        if context
            .unreadable
            .iter()
            .any(|(u, g, p)| u == unit && g == group_id && p == target)
        {
            return Err(reference_failure(path, ReferenceFailure::Unreadable));
        }
        let lines = lines.ok_or_else(|| reference_failure(path, ReferenceFailure::LinesUnknown))?;
        if *end > lines {
            return Err(reference_failure(path, ReferenceFailure::LinesOutside));
        }
    }
    Ok(())
}
pub fn validate_update(
    document: &ExplanationDocument,
    expected: u64,
    current: u64,
    base: &str,
    context: &ReferenceContext<'_>,
) -> Result<u64, ExplanationError> {
    if expected != current {
        return Err(ExplanationError::RevisionConflict { expected, current });
    }
    if current >= MAX_REVISION {
        return Err(ExplanationError::RevisionLimit);
    }
    known_generation(base, context.review_id, context.issued_generation)
        .map_err(ExplanationError::DisplayVersion)?;
    validate_document(document)?;
    validate_references(document, base, context)?;
    Ok(current + 1)
}

#[cfg(test)]
mod tests {
    fn sized_version(revision: u64, size: usize) -> super::ExplanationVersion {
        let mut sections = document("").sections;
        sections[0].blocks = (0..32)
            .map(|i| super::ExplanationBlock {
                id: format!("b{i}"),
                part: super::Part::Code {
                    body: String::new(),
                    language: "x".into(),
                    role: super::super::parts::Role::Example,
                    title: None,
                },
                references: vec![],
            })
            .collect();
        let mut version = super::ExplanationVersion {
            revision,
            base_display_version: "review:1".into(),
            sections,
        };
        let baseline = super::canonical_size(&serde_json::to_value(&version).unwrap());
        let mut remaining = size - baseline;
        for block in &mut version.sections[0].blocks {
            let count = remaining.min(32_768);
            if let super::Part::Code { body, .. } = &mut block.part {
                *body = "x".repeat(count);
            }
            remaining -= count;
        }
        assert_eq!(remaining, 0);
        assert_eq!(
            super::canonical_size(&serde_json::to_value(&version).unwrap()),
            size
        );
        version
    }

    #[test]
    fn history_and_saved_content_accept_exact_byte_limits_and_refuse_one_more() {
        let versions: Vec<_> = (1..=16).map(|r| sized_version(r, 500_000)).collect();
        let current = sized_version(17, 388_608);
        let protected: Vec<_> = (1..=16).collect();
        let held = super::RetainedVersions {
            comments: &protected,
            events: &[],
            screens: &[],
            other_saved_bytes: 8_388_608,
            saved_lines: &Default::default(),
        };
        assert!(super::history_candidate(&versions, current.clone(), &held).is_ok());
        assert!(super::history_candidate(&versions, sized_version(17, 388_609), &held).is_err());
        let held = super::RetainedVersions {
            other_saved_bytes: 8_388_609,
            ..held
        };
        assert!(super::history_candidate(&versions, current, &held).is_err());
        assert_eq!(versions.len(), 16);
    }

    #[test]
    fn saved_line_text_does_not_count_toward_the_canonical_json_size_or_the_history_total() {
        let versions: Vec<_> = (1..=16).map(|r| sized_version(r, 500_000)).collect();
        let current = sized_version(17, 388_608);
        let protected: Vec<_> = (1..=16).collect();
        let lines: std::collections::BTreeMap<u64, usize> =
            (1..=16).map(|r| (r, 524_288)).collect();
        let held = super::RetainedVersions {
            comments: &protected,
            events: &[],
            screens: &[],
            other_saved_bytes: 0,
            saved_lines: &lines,
        };
        assert!(super::history_candidate(&versions, current.clone(), &held).is_ok());
        let mut over = lines.clone();
        *over.get_mut(&1).unwrap() += 1;
        let held = super::RetainedVersions {
            saved_lines: &over,
            ..held
        };
        assert!(super::history_candidate(&versions, current, &held).is_err());
    }

    #[test]
    fn stored_version_budget_includes_the_base_token_and_rejects_malformed_references() {
        let mut version = sized_version(1, 400_000);
        version.base_display_version = "review:1".into();
        assert!(super::validate_version(&version).is_ok());
        version.sections[0].blocks[0].references=serde_json::from_value(serde_json::json!([{"type":"code","unit":null,"group_id":"g","path":"a","side":"new","start_line":null,"end_line":1}])).unwrap();
        assert!(super::validate_version(&version).is_err());
        version.sections[0].blocks[0].references.clear();
        version.base_display_version = "review:01".into();
        assert!(super::validate_version(&version).is_err());
        version.base_display_version = "review:1".into();
        let mut remaining = 524_288 - super::string_bytes(&serde_json::to_value(&version).unwrap());
        for block in &mut version.sections[0].blocks {
            if let super::Part::Code { body, .. } = &mut block.part {
                let count = remaining.min(32_768 - body.len());
                body.push_str(&"x".repeat(count));
                remaining -= count;
            }
        }
        assert_eq!(remaining, 0);
        assert!(super::validate_version(&version).is_ok());
        version.base_display_version = "reviewx:1".into();
        assert!(super::validate_version(&version).is_err());
    }

    #[test]
    fn required_reference_fields_unknown_fields_null_parts_and_duplicate_keys_are_refused() {
        for reference in [
            r#"{"type":"code","group_id":"g","path":"a","side":"new","start_line":null,"end_line":null}"#,
            r#"{"type":"page","url":"/","url":"/two"}"#,
            r#"{"type":"page","url":"/","extra":1}"#,
        ] {
            assert!(serde_json::from_str::<super::ExplanationReference>(reference).is_err());
        }
        for document in [
            r#"{"sections":[],"sections":[]}"#,
            r#"{"sections":null}"#,
            r#"{"sections":[{"id":"s","title":"t","blocks":[{"id":"b","part":null,"references":[]}]}]}"#,
        ] {
            assert!(serde_json::from_str::<super::ExplanationDocument>(document).is_err());
        }
    }

    #[test]
    fn role_position_and_reference_changes_make_the_original_block_outdated() {
        let mut input = document("text");
        input.sections[0].blocks[0].part=serde_json::from_value(serde_json::json!({"type":"flow","title":"f","role":"example","nodes":[{"id":"a","kind":"process","label":"A","position":{"x":160,"y":100}}],"edges":[]})).unwrap();
        let original = input.sections[0].blocks[0].clone();
        if let super::Part::Flow { role, .. } = &mut input.sections[0].blocks[0].part {
            *role = super::super::parts::Role::Confirmed;
        }
        assert!(super::block_outdated(&original, &input.sections));
        input.sections[0].blocks[0] = original.clone();
        if let super::Part::Flow { nodes, .. } = &mut input.sections[0].blocks[0].part {
            nodes[0].position.as_mut().unwrap().x += 1;
        }
        assert!(super::block_outdated(&original, &input.sections));
        input.sections[0].blocks[0] = original.clone();
        input.sections[0].blocks[0].references =
            serde_json::from_value(serde_json::json!([{"type":"page","url":"/page"}])).unwrap();
        assert!(super::block_outdated(&original, &input.sections));
    }

    #[test]
    fn explanation_budget_counts_all_string_values_without_normalization() {
        let mut input = document(&"日".repeat(16_384));
        for i in 1..11 {
            let mut block = input.sections[0].blocks[0].clone();
            block.id = format!("block{i}");
            input.sections[0].blocks.push(block);
        }
        assert!(super::validate_document(&input).is_err());
    }

    #[test]
    fn canonical_size_uses_utf8_and_required_escapes_without_whitespace() {
        assert_eq!(
            super::canonical_size(&serde_json::json!({"b":"日","a":"\n"})),
            "{\"a\":\"\\n\",\"b\":\"日\"}".len()
        );
    }

    #[test]
    fn only_unreferenced_old_versions_are_evicted_from_a_candidate() {
        let versions: Vec<_> = (1..=128)
            .map(|revision| super::ExplanationVersion {
                revision,
                base_display_version: "review:1".into(),
                sections: document("text").sections,
            })
            .collect();
        let next = super::ExplanationVersion {
            revision: 129,
            base_display_version: "review:1".into(),
            sections: document("next").sections,
        };
        let held = super::RetainedVersions {
            comments: &[1],
            events: &[2],
            screens: &[3],
            other_saved_bytes: 0,
            saved_lines: &Default::default(),
        };
        let candidate = super::history_candidate(&versions, next.clone(), &held).unwrap();
        assert_eq!(candidate.len(), 128);
        assert_eq!(candidate.last().unwrap().revision, 129);
        assert!(candidate.iter().all(|v| v.revision != 4));
        for revision in 1..=3 {
            assert!(candidate.iter().any(|v| v.revision == revision));
        }
        let all: Vec<_> = (1..=128).collect();
        let held = super::RetainedVersions {
            screens: &all,
            ..held
        };
        assert!(super::history_candidate(&versions, next, &held).is_err());
        assert_eq!(versions.len(), 128);
    }

    #[test]
    fn current_base_checks_exact_group_path_side_and_known_line_count() {
        let mut input = document("text");
        input.sections[0].blocks[0].references = serde_json::from_value(serde_json::json!([{"type":"code","unit":null,"group_id":"worktree","path":"src/a.rs","side":"new","start_line":1,"end_line":2}])).unwrap();
        let entries = [super::CodeReferenceEntry {
            unit: None,
            group_id: "worktree".into(),
            path: "src/a.rs".into(),
            old_present: false,
            new_present: true,
            old_lines: None,
            new_lines: Some(2),
        }];
        let context = super::ReferenceContext {
            review_id: "review",
            current_token: Some("review:2"),
            range: false,
            issued_generation: 2,
            code: &entries,
            pages: &[],
            unready: None,
            unreadable: &[],
        };
        assert!(super::validate_update(&input, 0, 0, "review:2", &context).is_ok());
        input.sections[0].blocks[0].references = serde_json::from_value(serde_json::json!([{"type":"code","unit":null,"group_id":"other","path":"src/a.rs","side":"new","start_line":1,"end_line":2}])).unwrap();
        assert!(super::validate_update(&input, 0, 0, "review:2", &context).is_err());
        assert!(super::validate_update(&input, 0, 0, "review:1", &context).is_ok());
        input.sections[0].blocks[0].references = serde_json::from_value(serde_json::json!([{"type":"code","unit":null,"group_id":"worktree","path":"src/a.rs","side":"old","start_line":null,"end_line":null}])).unwrap();
        assert!(super::validate_update(&input, 0, 0, "review:2", &context).is_err());
    }

    #[test]
    fn unknown_line_count_allows_whole_file_but_not_line_reference() {
        let mut input = document("text");
        let entries = [super::CodeReferenceEntry {
            unit: None,
            group_id: "worktree".into(),
            path: "src/a.rs".into(),
            old_present: false,
            new_present: true,
            old_lines: None,
            new_lines: None,
        }];
        let context = super::ReferenceContext {
            review_id: "review",
            current_token: Some("review:1"),
            range: false,
            issued_generation: 1,
            code: &entries,
            pages: &[],
            unready: None,
            unreadable: &[],
        };
        for (start, end, accepted) in [
            (None, None, true),
            (Some(1), Some(1), false),
            (None, Some(1), false),
            (Some(2), Some(1), false),
            (Some(0), Some(1), false),
        ] {
            input.sections[0].blocks[0].references = serde_json::from_value(serde_json::json!([{"type":"code","unit":null,"group_id":"worktree","path":"src/a.rs","side":"new","start_line":start,"end_line":end}])).unwrap();
            assert_eq!(
                super::validate_update(&input, 0, 0, "review:1", &context).is_ok(),
                accepted
            );
        }
    }

    #[test]
    fn page_references_only_use_registered_pages_even_at_old_base() {
        let mut input = document("text");
        input.sections[0].blocks[0].references =
            serde_json::from_value(serde_json::json!([{"type":"page","url":"/page?x=1"}])).unwrap();
        let context = super::ReferenceContext {
            review_id: "review",
            current_token: Some("review:2"),
            range: false,
            issued_generation: 2,
            code: &[],
            pages: &[],
            unready: None,
            unreadable: &[],
        };
        assert!(super::validate_update(&input, 0, 0, "review:1", &context).is_err());
        let pages = ["/page?x=1".to_string()];
        let context = super::ReferenceContext {
            pages: &pages,
            ..context
        };
        assert!(super::validate_update(&input, 0, 0, "review:1", &context).is_ok());
    }

    #[test]
    fn duplicate_sections_or_blocks_and_empty_sections_are_refused() {
        let context = super::ReferenceContext {
            review_id: "review",
            current_token: Some("review:1"),
            range: false,
            issued_generation: 1,
            code: &[],
            pages: &[],
            unready: None,
            unreadable: &[],
        };
        let mut input = document("text");
        input.sections.push(input.sections[0].clone());
        assert!(super::validate_update(&input, 0, 0, "review:1", &context).is_err());
        input.sections[1].id = "other".into();
        assert!(super::validate_update(&input, 0, 0, "review:1", &context).is_err());
        input.sections[1].blocks.clear();
        assert!(super::validate_update(&input, 0, 0, "review:1", &context).is_err());
    }

    fn selection(text: &str, occurrence: u64) -> super::ExplanationSelection {
        super::ExplanationSelection {
            text: text.into(),
            occurrence,
        }
    }

    fn text_part() -> super::Part {
        super::Part::Text {
            body: "body".into(),
        }
    }

    #[test]
    fn selection_text_accepts_one_to_65536_utf8_bytes() {
        assert!(super::validate_selection(&text_part(), &selection("x", 0)).is_ok());
        assert!(
            super::validate_selection(&text_part(), &selection(&"x".repeat(65_536), 0)).is_ok()
        );
        assert!(super::validate_selection(&text_part(), &selection("", 0)).is_err());
        assert!(
            super::validate_selection(&text_part(), &selection(&"x".repeat(65_537), 0)).is_err()
        );
    }

    #[test]
    fn selection_text_limit_counts_japanese_by_bytes_not_characters() {
        let boundary = "あ".repeat(21_845) + "x";
        assert_eq!(boundary.len(), 65_536);
        assert!(super::validate_selection(&text_part(), &selection(&boundary, 0)).is_ok());
        let over = "あ".repeat(21_846);
        assert_eq!(over.chars().count(), 21_846);
        let error = super::validate_selection(&text_part(), &selection(&over, 0)).unwrap_err();
        assert!(error.to_string().contains("selection.text"));
    }

    #[test]
    fn selection_occurrence_accepts_up_to_the_largest_safe_integer() {
        assert!(
            super::validate_selection(&text_part(), &selection("x", super::MAX_OCCURRENCE)).is_ok()
        );
        let error =
            super::validate_selection(&text_part(), &selection("x", super::MAX_OCCURRENCE + 1))
                .unwrap_err();
        assert!(error.to_string().contains("selection.occurrence"));
    }

    #[test]
    fn selection_is_accepted_on_code_blocks_and_refused_on_diagrams() {
        let code = super::Part::Code {
            body: "x".into(),
            language: "rust".into(),
            role: super::super::parts::Role::Example,
            title: None,
        };
        assert!(super::validate_selection(&code, &selection("x", 0)).is_ok());
        let diagram: super::Part = serde_json::from_value(
            serde_json::json!({"type":"diagram","source":"a = A\n| a |","title":"Grid","role":"example"}),
        )
        .unwrap();
        let error = super::validate_selection(&diagram, &selection("A", 0)).unwrap_err();
        assert!(error.to_string().contains("selection"));
    }

    #[test]
    fn selection_is_refused_on_an_excerpt_block() {
        let excerpt: super::Part = serde_json::from_value(serde_json::json!({"type":"excerpt","reference":{"type":"code","unit":null,"group_id":"g","path":"a","side":"new","start_line":1,"end_line":2}})).unwrap();
        let error = super::validate_selection(&excerpt, &selection("a", 0)).unwrap_err();
        assert!(error.to_string().contains("selection"));
    }

    #[test]
    fn changing_one_element_reference_makes_the_diagram_comment_outdated_and_key_order_does_not() {
        let flow = |references: &str| {
            let text = format!(
                r#"{{"sections":[{{"id":"s","title":"T","blocks":[{{"id":"b","references":[],"part":{{"type":"flow","title":"f","role":"example","nodes":[{{"id":"a","kind":"process","label":"A"}},{{"id":"c","kind":"process","label":"C"}}],"edges":[],"element_references":{references}}}}}]}}]}}"#
            );
            serde_json::from_str::<super::ExplanationDocument>(&text).unwrap()
        };
        let reference = |line: u32| {
            format!(
                r#"[{{"type":"code","unit":null,"group_id":"g","path":"a","side":"new","start_line":{line},"end_line":{line}}}]"#
            )
        };
        let original = flow(&format!(r#"{{"a":{},"c":{}}}"#, reference(1), reference(2)));
        let block = &original.sections[0].blocks[0];
        let reordered = flow(&format!(r#"{{"c":{},"a":{}}}"#, reference(2), reference(1)));
        assert!(!super::block_outdated(block, &reordered.sections));
        let changed = flow(&format!(r#"{{"a":{},"c":{}}}"#, reference(1), reference(3)));
        assert!(super::block_outdated(block, &changed.sections));
        let omitted: super::ExplanationDocument = serde_json::from_str(r#"{"sections":[{"id":"s","title":"T","blocks":[{"id":"b","references":[],"part":{"type":"flow","title":"f","role":"example","nodes":[{"id":"a","kind":"process","label":"A"},{"id":"c","kind":"process","label":"C"}],"edges":[]}}]}]}"#).unwrap();
        assert!(super::block_outdated(
            &flow("{}").sections[0].blocks[0],
            &omitted.sections
        ));
    }

    #[test]
    fn selection_requires_text_and_occurrence_and_refuses_unknown_keys() {
        for input in [
            r#"{"text":"x"}"#,
            r#"{"occurrence":0}"#,
            r#"{"text":"x","occurrence":0,"extra":1}"#,
            r#"{"text":"x","occurrence":-1}"#,
        ] {
            assert!(
                serde_json::from_str::<super::ExplanationSelection>(input).is_err(),
                "{input}"
            );
        }
    }

    fn document(body: &str) -> super::ExplanationDocument {
        serde_json::from_value(serde_json::json!({"sections":[{"id":"overview","title":"Title","blocks":[{"id":"intent","part":{"type":"text","body":body},"references":[]}]}]})).unwrap()
    }

    #[test]
    fn typed_content_ignores_json_key_order_and_escapes_but_not_text_normalization() {
        let original = document("日本語\r\n");
        let reordered: super::ExplanationDocument = serde_json::from_str(r#"{"sections":[{"blocks":[{"references":[],"part":{"body":"\u65e5\u672c\u8a9e\r\n","type":"text"},"id":"intent"}],"title":"Title","id":"overview"}]}"#).unwrap();
        assert_eq!(original, reordered);
        assert_ne!(original, document("日本語\n"));
        assert_ne!(original, document("日本語\r\n "));
    }

    #[test]
    fn quote_stays_unchanged_when_block_moves_title_changes_or_content_returns() {
        let original = document("original");
        let quote = super::quote_block(&original, "intent").unwrap();
        let mut renamed = original.clone();
        renamed.sections[0].title = "Renamed".into();
        assert!(!super::block_outdated(&quote.block, &renamed.sections));
        let blocks = std::mem::take(&mut renamed.sections[0].blocks);
        renamed.sections.push(super::ExplanationSection {
            id: "moved".into(),
            title: "Moved".into(),
            blocks,
        });
        assert!(!super::block_outdated(&quote.block, &renamed.sections));
        assert!(super::block_outdated(
            &quote.block,
            &document("changed").sections
        ));
        let empty = super::ExplanationDocument { sections: vec![] };
        assert!(super::block_outdated(&quote.block, &empty.sections));
        assert!(!super::block_outdated(&quote.block, &original.sections));
        assert_eq!(quote.section_title, "Title");
        assert_eq!(quote.block, original.sections[0].blocks[0]);
    }

    #[test]
    fn update_requires_expected_revision_and_a_known_review_base() {
        let input = document("text");
        let context = super::ReferenceContext {
            review_id: "review",
            current_token: Some("review:2"),
            range: false,
            issued_generation: 2,
            code: &[],
            pages: &[],
            unready: None,
            unreadable: &[],
        };
        assert!(super::validate_update(&input, 1, 0, "review:1", &context).is_err());
        assert!(super::validate_update(&input, 0, 0, "review:1", &context).is_ok());
        assert!(super::validate_update(&input, 0, 0, "other:1", &context).is_err());
        assert!(super::validate_update(&input, 0, 0, "review:3", &context).is_err());
        assert!(
            super::validate_update(
                &input,
                9_007_199_254_740_991,
                9_007_199_254_740_991,
                "review:1",
                &context
            )
            .is_err()
        );
    }
}
