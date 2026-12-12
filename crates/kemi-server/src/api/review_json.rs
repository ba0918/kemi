//! レビュー一覧の応答。ファイル本体を読まずに分かる情報だけを返す。

use super::json::{page_comment_json, page_message_json};
use crate::session::Session;
use kemi_core::domain::explanation::ExplanationHistory;
use kemi_core::domain::review::{FileEntry, ReviewMeta};
use kemi_core::source::ReviewSource;
use serde_json::{Value, json};

/// 画面に渡す説明。画面が読むのは今の版だけで、古い版は `api/explanation?revision=` で
/// 取りに来る。履歴の全版（最大 8 MB）を、一覧を取り直すたびに送らない。
pub(super) fn current_explanation_json(history: Option<&ExplanationHistory>) -> Value {
    history.map_or(Value::Null, |history| {
        json!({
            "current_revision": history.current_revision,
            "versions": history.current().into_iter().collect::<Vec<_>>(),
        })
    })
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
        "comments": session.state.comments.iter().map(page_comment_json).collect::<Vec<_>>(),
        "messages": session.state.messages.iter().map(page_message_json).collect::<Vec<_>>(),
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
