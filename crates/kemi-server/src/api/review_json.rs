//! レビュー一覧の応答。ファイル本体を読まずに分かる情報だけを返す。

use super::json::{page_comment_json, page_message_json};
use crate::session::Session;
use kemi_core::domain::explanation::ExplanationHistory;
use kemi_core::domain::review::{FileEntry, ReviewMeta};
use kemi_core::domain::saved_lines::SavedLineStore;
use kemi_core::source::ReviewSource;
use serde_json::{Value, json};

/// 画面に渡す説明。画面が読むのは今の版だけで、古い版は `api/explanation?revision=` で
/// 取りに来る。履歴の全版（最大 8 MB）を、一覧を取り直すたびに送らない。`lines` は今の版の
/// ブロックの ID から保存した行への表。
pub(super) fn current_explanation_json(
    history: Option<&ExplanationHistory>,
    lines: &SavedLineStore,
) -> Value {
    history.map_or(Value::Null, |history| {
        json!({
            "current_revision": history.current_revision,
            "versions": history.current().into_iter().collect::<Vec<_>>(),
            "lines": revision_lines(lines, history.current_revision),
        })
    })
}

/// 説明版 1 つの保存した行。ブロックの ID から、そのパーツの行への表（無ければ空の表）。
pub(super) fn revision_lines(lines: &SavedLineStore, revision: u64) -> Value {
    lines
        .explanation
        .get(&revision)
        .map_or_else(|| json!({}), |blocks| json!(blocks))
}

pub(super) fn review_json(
    review: &ReviewMeta,
    session: &Session,
    source: &dyn ReviewSource,
) -> Value {
    json!({
        "kemi": 1,
        "title": review.title,
        "subtitle": review.subtitle,
        "meta": review.meta,
        "approval": review.approval.iter().map(|approval| json!({
            "path": approval.path,
            "identity": approval.identity,
        })).collect::<Vec<_>>(),
        "groups": review.groups.iter().map(|group| json!({
            "id": group.id,
            "title": group.title,
            "why": group.why,
            "watch": group.watch,
            "files": group.files.iter().map(|file| file_json(file, session, source)).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "comments": session.state.comments.iter().map(|comment| page_comment_json(comment, &session.state.saved_lines)).collect::<Vec<_>>(),
        "messages": session.state.messages.iter().map(|message| page_message_json(message, &session.state.saved_lines)).collect::<Vec<_>>(),
    })
}

fn file_json(file: &FileEntry, session: &Session, source: &dyn ReviewSource) -> Value {
    let known = crate::explanation::entry_reference_metadata(file, source);
    json!({
        "id": file.id,
        "path": file.path,
        "old_path": file.old_path,
        "status": file.status.as_str(),
        "add": file.add,
        "del": file.del,
        "binary": file.binary,
        "old_size": file.old_size,
        "new_size": file.new_size,
        "focus": file.focus,
        "note": file.note,
        "noise": file.noise,
        "seen": session.state.seen.contains(&file.id),
        "collapsed": session.state
            .collapsed
            .get(&file.id)
            .copied()
            .unwrap_or(file.noise),
        "old_present": known.old_present,
        "new_present": known.new_present,
        "old_lines": known.old_lines,
        "new_lines": known.new_lines,
    })
}
