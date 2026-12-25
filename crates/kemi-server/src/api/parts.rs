use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use kemi_core::domain::parts::Part;
use kemi_core::domain::parts_validation::validate_parts;
use kemi_core::render::render_part_markdown;
use serde_json::{Value, json};

use super::{ApiError, ExpandQuery};
use crate::AppState;
use crate::highlight::Highlighter;

pub(super) async fn render_part(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ExpandQuery>,
    body: String,
) -> Result<Json<Value>, ApiError> {
    let part: Part =
        serde_json::from_str(&body).map_err(|error| ApiError::bad_request(error.to_string()))?;
    validate_parts(std::slice::from_ref(&part))
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    let Part::Text { body } = part else {
        return Err(ApiError::bad_request(
            "only text parts use Markdown rendering",
        ));
    };
    let dark = query.dark.as_deref() == Some("1");
    let rendering = state.clone();
    // 構文の読み込みとハイライトは CPU を使うので、行データと同じ枠で async ワーカーの外で行う。
    let html = crate::preparation::compute(&state.preparation, move || {
        let highlight = |lang: &str, code: &str| {
            rendering
                .highlighter
                .get_or_init(Highlighter::new)
                .highlight_code(lang, code, dark)
        };
        render_part_markdown(&body, Some(&highlight))
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(|error| ApiError::unprocessable(error.to_string()))?;
    Ok(Json(json!({"html": html})))
}

/// 色付けを頼む保存した行。パスの拡張子で構文を選ぶ。
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SavedLinesRequest {
    path: String,
    lines: Vec<kemi_core::domain::saved_lines::SavedLine>,
}

/// 保存した行の色付け（R-EXPLANATION-LINES）。保存した行は色付けせずに保存し、画面に出すときに
/// ここで行ごとの HTML にする。色付けできなければ `html` は null で、画面は無地で出す。
pub(super) async fn highlight_saved_lines(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ExpandQuery>,
    body: String,
) -> Result<Json<Value>, ApiError> {
    let request: SavedLinesRequest =
        serde_json::from_str(&body).map_err(|error| ApiError::bad_request(error.to_string()))?;
    let dark = query.dark.as_deref() == Some("1");
    let rendering = state.clone();
    let html = crate::preparation::compute(&state.preparation, move || {
        rendering
            .highlighter
            .get_or_init(Highlighter::new)
            .highlight_saved(&request.path, &request.lines, dark)
    })
    .await
    .map_err(ApiError::internal)?;
    Ok(Json(json!({"html": html})))
}
