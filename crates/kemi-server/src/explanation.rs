//! 説明の初期化と、入力ソースのメタデータから作るコード参照。

use std::collections::BTreeMap;

use kemi_core::domain::explanation::{
    CodeReferenceEntry, ExplanationDocument, ExplanationHistory, ExplanationVersion,
    ReferenceContext, ReferenceUnit, explanation_line_budget, validate_update, validate_version,
};
use kemi_core::domain::saved_lines::{PartLines, saved_references};

use crate::code_lines::{LinesError, Targets, confirm, explanation_lines};
use kemi_core::domain::review::{GroupBy, ReviewMeta, Status};

/// 起動時の説明。反対の単位の一覧はまだ無いので、その単位を行で指す参照は拒否する（全ファイル参照は個別に引く）。
/// 戻り値は説明の履歴と、その版の保存した行。
pub(crate) fn initial_history(
    document: ExplanationDocument,
    source: &dyn kemi_core::source::ReviewSource,
    review: &ReviewMeta,
    units: &[GroupBy],
    display: &kemi_core::domain::display_version::DisplayVersions,
    review_id: &str,
    pages: &[String],
) -> Result<(ExplanationHistory, BTreeMap<String, PartLines>), crate::ServerError> {
    let mut targets = Targets::default();
    targets.push_meta(review, units.first().copied(), source);
    targets.unready = units.get(1).copied().map(ReferenceUnit::from);
    let requested: Vec<_> = document
        .unit_code_references()
        .filter(|(unit, ..)| Some(GroupBy::from(*unit)) != units.first().copied())
        .map(|(unit, group_id, path)| (unit, group_id.clone(), path.clone()))
        .collect();
    let selected = source
        .select_references(&requested)
        .map_err(crate::ServerError::Source)?;
    let blocks: Vec<_> = document.sections.iter().flat_map(|s| &s.blocks).collect();
    let links: Vec<_> = blocks.iter().flat_map(|b| &b.references).collect();
    let saved: Vec<_> = blocks
        .iter()
        .flat_map(|b| saved_references(&b.part))
        .map(|saved| saved.reference)
        .collect();
    let mut confirmed = confirm(targets, source, &links, &saved);
    confirmed.code.extend(selected);
    let revision = validate_update(
        &document,
        0,
        0,
        &display.current,
        &ReferenceContext {
            review_id,
            current_token: Some(&display.current),
            range: !units.is_empty(),
            issued_generation: display.issued,
            code: &confirmed.code,
            pages,
            unready: confirmed.unready(),
            unreadable: &confirmed.unreadable,
        },
    )
    .map_err(|error| crate::ServerError::Stopped(error.to_string()))?;
    let lines = explanation_lines(
        &confirmed,
        &blocks,
        explanation_line_budget(&display.current, &document),
    );
    let version = ExplanationVersion {
        revision,
        base_display_version: display.current.clone(),
        sections: document.sections.clone(),
    };
    validate_version(&version).map_err(|error| crate::ServerError::Stopped(error.to_string()))?;
    let lines = lines.map_err(|error| {
        crate::ServerError::Stopped(match error {
            LinesError::Unreadable => {
                "saved lines could not be read after the references were confirmed".into()
            }
            LinesError::Strings(error) | LinesError::Saved(error) => error.to_string(),
        })
    })?;
    Ok((
        ExplanationHistory {
            current_revision: revision,
            versions: vec![version],
        },
        lines,
    ))
}

pub(crate) fn reference_map(
    meta: &ReviewMeta,
    unit: Option<GroupBy>,
    source: &dyn kemi_core::source::ReviewSource,
) -> Vec<CodeReferenceEntry> {
    let unit = unit.map(ReferenceUnit::from);
    meta.groups
        .iter()
        .flat_map(|group| {
            group.files.iter().map(move |file| {
                let known = entry_reference_metadata(file, source);
                CodeReferenceEntry {
                    unit,
                    group_id: group.id.clone(),
                    path: file.path.clone(),
                    old_present: known.old_present,
                    new_present: known.new_present,
                    old_lines: known.old_lines,
                    new_lines: known.new_lines,
                }
            })
        })
        .collect()
}

pub(crate) fn entry_reference_metadata(
    file: &kemi_core::domain::review::FileEntry,
    source: &dyn kemi_core::source::ReviewSource,
) -> kemi_core::source::ReferenceMetadata {
    let mut known =
        source
            .reference_metadata(&file.id)
            .unwrap_or(kemi_core::source::ReferenceMetadata {
                old_present: file.status != Status::Add,
                new_present: file.status != Status::Delete,
                old_lines: None,
                new_lines: None,
            });
    if file.binary || file.content_skipped {
        known.old_lines = None;
        known.new_lines = None;
    }
    known
}
