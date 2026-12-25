//! いまの内容の、参照の範囲にかかる差分の行（R-EXPLANATION-LINES）。画面が抜粋と図の要素から
//! 開いたコードの保存した行と比べる相手で、保存した行と同じ 1 列の並びで返す。

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use kemi_core::domain::reference::ReferenceSide;
use kemi_core::domain::saved_lines::saved_lines;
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
    prepare_content(state, id, move |_, _, content| {
        let present = match query.side {
            ReferenceSide::Old => content.old.is_some(),
            ReferenceSide::New => content.new.is_some(),
        };
        if !present {
            return Err(ApiError::unprocessable("referenced side is absent"));
        }
        let lines = saved_lines(
            &side_lines(&content.old),
            &side_lines(&content.new),
            query.side,
            query.start,
            query.end,
        )
        .map_err(|_| ApiError::unprocessable("line range is outside this display version"))?;
        Ok(Json(json!({ "lines": lines })))
    })
    .await
}
