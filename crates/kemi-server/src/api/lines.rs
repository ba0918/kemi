//! いまの内容の、参照の範囲にかかる差分の行（R-EXPLANATION-LINES）。画面が抜粋と図の要素から
//! 開いたコードの保存した行と比べる相手で、保存した行と同じ 1 列の並びで返す。

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use kemi_core::domain::reference::ReferenceSide;
use kemi_core::domain::saved_lines::UnifiedLines;
use kemi_core::source::FileContent;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, find_file, prepare_content, side_lines};
use crate::AppState;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LinesQuery {
    side: ReferenceSide,
    start: u32,
    end: u32,
}

pub(super) async fn current_lines(
    State(state): State<Arc<AppState>>,
    Path((_token, id)): Path<(String, String)>,
    Query(query): Query<LinesQuery>,
) -> Result<Json<Value>, ApiError> {
    let (file, _) = find_file(&state, &id)?;
    if file.binary || file.content_skipped {
        return Err(ApiError::unprocessable("referenced content cannot be read"));
    }
    prepare_content(state, id, move |state, _, content| {
        let present = match query.side {
            ReferenceSide::Old => content.old.is_some(),
            ReferenceSide::New => content.new.is_some(),
        };
        if !present {
            return Err(ApiError::unprocessable("referenced side is absent"));
        }
        let unified = unified_lines(state, content);
        let lines = unified
            .slice(query.side, query.start, query.end)
            .map_err(|_| ApiError::unprocessable("line range is outside this display version"))?;
        Ok(Json(json!({ "lines": lines })))
    })
    .await
}

/// 最後に並べたファイルの 1 列の差分と、並べたときに読んだ両側のバイト。1 列の差分は読んだ
/// バイトだけで決まるので、同じバイトを読んだ要求には並べ直さずに使う。ディスクの内容が
/// 変わっていればバイトが違うので並べ直す。
pub(crate) struct CurrentLinesMemo {
    old: Option<Vec<u8>>,
    new: Option<Vec<u8>>,
    unified: Arc<UnifiedLines>,
}

fn unified_lines(state: &AppState, content: &FileContent) -> Arc<UnifiedLines> {
    let known = state
        .current_lines
        .lock()
        .expect("current lines lock poisoned")
        .as_ref()
        .filter(|memo| memo.old == content.old && memo.new == content.new)
        .map(|memo| memo.unified.clone());
    if let Some(unified) = known {
        return unified;
    }
    let unified = Arc::new(UnifiedLines::new(
        &side_lines(&content.old),
        &side_lines(&content.new),
    ));
    *state
        .current_lines
        .lock()
        .expect("current lines lock poisoned") = Some(CurrentLinesMemo {
        old: content.old.clone(),
        new: content.new.clone(),
        unified: unified.clone(),
    });
    unified
}
