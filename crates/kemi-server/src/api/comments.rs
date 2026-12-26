//! コメントの作成・編集・削除・返信・解決のエンドポイント（`api/comment`、R-COMMENT）。

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use kemi_core::domain::comment::{self, CommentError, PlaceError};
use kemi_core::domain::explanation::{ExplanationSelection, MAX_OCCURRENCE, validate_selection};
use kemi_core::domain::review::{
    Author, Comment, CommentTarget, FileTarget, LineRange, PageTarget, Place, PlaceElement,
    PlaceKind, Point, Rect, Side, Suggestion,
};
use kemi_core::session::FileWritten;
use serde::Deserialize;
use serde_json::{Value, json};

use super::channel::notify_agent_state;
use super::json::page_comment_json;
use super::snapshot::{comment_ids, forget_removed};
use super::{ApiError, find_file, parse_side, side_lines};
use crate::session::persist;
use crate::{AppState, Event, Notice};

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub(super) enum CommentRequest {
    #[serde(rename = "add_explanation")]
    AddExplanation {
        explanation_revision: u64,
        block_id: String,
        body: String,
        #[serde(default)]
        suggestion: Option<String>,
        /// 形の誤りを axum の拒否文でなく、どこが悪いかの文で返すため、値のまま受けて
        /// `parse_selection` で読む。
        #[serde(default)]
        selection: Option<Value>,
    },
    Add {
        file_id: String,
        side: String,
        #[serde(default)]
        start_line: Option<u32>,
        #[serde(default)]
        end_line: Option<u32>,
        body: String,
        #[serde(default)]
        suggestion: Option<String>,
    },
    /// `--live` のページへのコメント（live.md の R-PAGE-COMMENT）。
    #[serde(rename = "add_page")]
    AddPage {
        page: PageRequest,
        body: String,
        /// 描き込みを重ねた PNG（base64）。画像とコメントを 1 回の要求で保存し、渡す前に
        /// 画像のパスが決まっているようにする。
        #[serde(default)]
        image: Option<String>,
    },
    /// 本文と suggestion を書き換える。suggestion を省くか null にすると外す。
    Edit {
        id: String,
        body: String,
        #[serde(default)]
        suggestion: Option<String>,
    },
    Delete {
        id: String,
    },
    Reply {
        id: String,
        body: String,
    },
    Resolve {
        id: String,
        resolved: bool,
    },
}

#[derive(Debug, Deserialize)]
pub(super) struct PageRequest {
    url: String,
    width: u32,
    places: Vec<PlaceRequest>,
}

#[derive(Debug, Deserialize)]
struct PlaceRequest {
    n: u32,
    kind: String,
    #[serde(default)]
    points: Vec<PointRequest>,
    #[serde(default)]
    elements: Vec<ElementRequest>,
}

#[derive(Debug, Deserialize)]
struct PointRequest {
    x: f64,
    y: f64,
}

#[derive(Debug, Deserialize)]
struct ElementRequest {
    selector: String,
    text: String,
    rect: RectRequest,
}

#[derive(Debug, Deserialize)]
struct RectRequest {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// ページへのコメントのグループ（R-INPUT の `--live` の行）。
const PAGE_GROUP_ID: &str = "page";
const PAGE_GROUP_TITLE: &str = "Page";

pub(super) async fn comment_api(
    State(state): State<Arc<AppState>>,
    Path(_token): Path<String>,
    Json(request): Json<CommentRequest>,
) -> Result<Json<Value>, ApiError> {
    crate::session::to_completion(comment_request(state, request))
        .await
        .map_err(ApiError::internal)?
}

async fn comment_request(
    state: Arc<AppState>,
    request: CommentRequest,
) -> Result<Json<Value>, ApiError> {
    match &request {
        CommentRequest::AddExplanation { body, .. }
        | CommentRequest::Add { body, .. }
        | CommentRequest::AddPage { body, .. }
        | CommentRequest::Edit { body, .. }
        | CommentRequest::Reply { body, .. } => {
            kemi_core::parts::validate_plain_body(body)
                .map_err(|error| ApiError::too_large(error.to_string()))?;
        }
        CommentRequest::Delete { .. } | CommentRequest::Resolve { .. } => {}
    }
    match request {
        CommentRequest::AddExplanation {
            explanation_revision,
            block_id,
            body,
            suggestion,
            selection,
        } => {
            add_explanation_comment(
                &state,
                explanation_revision,
                &block_id,
                body,
                suggestion,
                selection,
            )
            .await
        }
        CommentRequest::Add {
            file_id,
            side,
            start_line,
            end_line,
            body,
            suggestion,
        } => {
            add_comment(
                &state, file_id, &side, start_line, end_line, body, suggestion,
            )
            .await
        }
        CommentRequest::AddPage { page, body, image } => {
            add_page_comment(&state, page, body, image).await
        }
        CommentRequest::Edit {
            id,
            body,
            suggestion,
        } => edit_comment(&state, &id, body, suggestion).await,
        CommentRequest::Delete { id } => delete_comment(&state, id).await,
        CommentRequest::Reply { id, body } => reply_to_comment(&state, &id, body).await,
        CommentRequest::Resolve { id, resolved } => resolve_comment(&state, &id, resolved).await,
    }
}

/// 本文と suggestion を書き換える。行レンジ・side・quote・作成時の内容ハッシュも、ページの
/// 場所と画像も変えない（R-COMMENT、live.md の R-PAGE-COMMENT）。
async fn edit_comment(
    state: &Arc<AppState>,
    id: &str,
    body: String,
    suggestion: Option<String>,
) -> Result<Json<Value>, ApiError> {
    let id = id.to_owned();
    let value = super::under_mutation_gate(state, move |state| {
        let mut session = state.session.lock().expect("session poisoned");
        let index = comment_index(&session.state.comments, &id)?;
        match session.state.comments[index].file() {
            Some(file) => {
                let range = file
                    .start_line
                    .zip(file.end_line)
                    .map(|(start, end)| LineRange { start, end });
                comment::validate_comment(file.side, range, suggestion.as_deref())
                    .map_err(|error| ApiError::bad_request(comment_error_message(error)))?;
            }
            None if suggestion.is_some() => {
                return Err(ApiError::bad_request(comment_error_message(
                    CommentError::SuggestionRequiresNewSide,
                )));
            }
            None => {}
        }
        // 保存の上限で断ったときに戻すための写し。上の拒否では要らないので、書き換える直前に取る。
        let previous = session.clone();
        let comment = &mut session.state.comments[index];
        if let Some(file) = comment.file_mut() {
            file.suggestion = suggestion.map(|replacement| Suggestion { replacement });
        }
        comment.body = body;
        let value = page_comment_json(&session.state.comments[index], &session.state.saved_lines);
        session.state.channel.note_comment(&id);
        if let Err(error) = kemi_core::session::validate_additional(&session.state) {
            *session = previous;
            return Err(ApiError::too_large(error.to_string()));
        }
        Ok(value)
    })
    .await?;
    persist(state).await;
    notify_agent_state(state);
    Ok(Json(value))
}

async fn delete_comment(state: &Arc<AppState>, id: String) -> Result<Json<Value>, ApiError> {
    let id = super::under_mutation_gate(state, move |state| {
        let mut session = state.session.lock().expect("session poisoned");
        let index = comment_index(&session.state.comments, &id)?;
        // id は再利用しない。採番は last_comment が進むだけで、削除では戻さない。
        let removed = session.state.comments.remove(index);
        // 消したコメントの返信の保存した行も消す。残すと、保存を続け追加保存部分に数え続ける。
        for reply in &removed.replies {
            session.state.saved_lines.posts.remove(&reply.id);
        }
        session.state.channel.note_comment(&id);
        // 返事を待っていたコメントが消えて残りの行が無くなったら、状態を移す（R-AGENT-STATE）。
        // ロックはほかと同じくセッション → エージェントの順に取る。
        state
            .agent
            .link
            .lock()
            .expect("agent poisoned")
            .comment_deleted(
                session.state.channel.called,
                state.now(),
                &session.state.comments,
            );
        Ok(id)
    })
    .await?;
    persist(state).await;
    notify_agent_state(state);
    Ok(Json(json!({ "id": id, "deleted": true })))
}

async fn reply_to_comment(
    state: &Arc<AppState>,
    id: &str,
    body: String,
) -> Result<Json<Value>, ApiError> {
    let id = id.to_owned();
    let value = super::under_mutation_gate(state, move |state| {
        let mut session = state.session.lock().expect("session poisoned");
        let index = comment_index(&session.state.comments, &id)?;
        // 保存の上限で断ったときに戻すための写し。上の拒否では要らないので、書き換える直前に取る。
        let previous = session.clone();
        let reply_id = session.state.add_reply(&id, Author::Reviewer, body.into());
        session.state.channel.note_reply(&id, &reply_id);
        let value = page_comment_json(&session.state.comments[index], &session.state.saved_lines);
        if let Err(error) = kemi_core::session::validate_additional(&session.state) {
            *session = previous;
            return Err(ApiError::too_large(error.to_string()));
        }
        Ok(value)
    })
    .await?;
    persist(state).await;
    let _ = state.events.send(Event::Thread(value.clone()));
    notify_agent_state(state);
    Ok(Json(value))
}

async fn resolve_comment(
    state: &Arc<AppState>,
    id: &str,
    resolved: bool,
) -> Result<Json<Value>, ApiError> {
    let id = id.to_owned();
    let value = super::under_mutation_gate(state, move |state| {
        let mut session = state.session.lock().expect("session poisoned");
        let index = comment_index(&session.state.comments, &id)?;
        // 保存の上限で断ったときに戻すための写し。上の拒否では要らないので、書き換える直前に取る。
        let previous = session.clone();
        let comment = &mut session.state.comments[index];
        comment.resolved = resolved;
        let value = page_comment_json(&session.state.comments[index], &session.state.saved_lines);
        if let Err(error) = kemi_core::session::validate_additional(&session.state) {
            *session = previous;
            return Err(ApiError::too_large(error.to_string()));
        }
        Ok(value)
    })
    .await?;
    persist(state).await;
    Ok(Json(value))
}

fn comment_index(comments: &[Comment], id: &str) -> Result<usize, ApiError> {
    comments
        .iter()
        .position(|comment| comment.id == id)
        .ok_or_else(comment_not_found)
}

async fn add_comment(
    state: &Arc<AppState>,
    file_id: String,
    side: &str,
    start_line: Option<u32>,
    end_line: Option<u32>,
    body: String,
    suggestion: Option<String>,
) -> Result<Json<Value>, ApiError> {
    let side = parse_side(side)?;
    let range = match (start_line, end_line) {
        (None, None) => None,
        (Some(start), Some(end)) => Some(LineRange { start, end }),
        _ => {
            return Err(ApiError::bad_request(
                "start_line and end_line must both be given",
            ));
        }
    };
    let (file, group_title) = find_file(state, &file_id)?;

    // ファイル全体の行に分けてハッシュを求めるので、行データと同じ枠で async ワーカーの外で行う。
    let (quote, content_hash, suggestion) =
        super::prepare_content(state.clone(), file_id.clone(), move |_, _, content| {
            let lines = match side {
                Side::Old => side_lines(&content.old),
                Side::New => side_lines(&content.new),
            };
            comment::validate_comment(side, range, suggestion.as_deref())
                .map_err(|error| ApiError::bad_request(comment_error_message(error)))?;
            let quote = match range {
                Some(range) => comment::quote_for(&lines, range)
                    .map_err(|error| ApiError::bad_request(comment_error_message(error)))?,
                None => Vec::new(),
            };
            Ok((quote, comment::content_hash(&lines), suggestion))
        })
        .await?;

    let comment = super::under_mutation_gate(state, move |state| {
        let mut session = state.session.lock().expect("session poisoned");
        let (id, seq) = session.state.issue_comment_id();
        let comment = Comment {
            id,
            seq,
            group_id: file.group_id.clone(),
            group_title,
            body,
            replies: Vec::new(),
            resolved: false,
            outdated: false,
            target: CommentTarget::File(FileTarget {
                file_id,
                path: file.path.clone(),
                side,
                start_line: range.map(|range| range.start),
                end_line: range.map(|range| range.end),
                quote,
                content_hash,
                suggestion: suggestion.map(|replacement| Suggestion { replacement }),
            }),
        };
        session.state.channel.note_comment(&comment.id);
        session.state.comments.push(comment.clone());
        Ok(comment)
    })
    .await?;
    persist(state).await;
    notify_agent_state(state);

    if let Some(file) = comment.file() {
        state.notices.notify(Notice::CommentAdded {
            path: file.path.clone(),
            side: file.side,
            lines: file.start_line.zip(file.end_line),
        });
    }
    // 作ったばかりのファイルへのコメントには返信も説明の引用も無く、保存した行を引かない。
    Ok(Json(page_comment_json(&comment, &Default::default())))
}

async fn add_page_comment(
    state: &Arc<AppState>,
    page: PageRequest,
    body: String,
    image: Option<String>,
) -> Result<Json<Value>, ApiError> {
    if state.live.is_none() {
        return Err(ApiError::bad_request(
            "page comments exist only in a review of a running page",
        ));
    }
    let places = page
        .places
        .into_iter()
        .map(place_from_request)
        .collect::<Result<Vec<_>, ApiError>>()?;
    let places = comment::validate_places(places)
        .map_err(|error| ApiError::bad_request(place_error_message(error)))?;

    // 画像の書き込みも門の中で行うので、門ごと blocking pool で走らせる。
    let (comment, image_unsaved) = super::under_mutation_gate(state, move |state| {
        let (id, seq) = state
            .session
            .lock()
            .expect("session poisoned")
            .state
            .issue_comment_id();
        // 画像はセッションのロックの外で書く。書けなくてもコメントは画像なしで残す。
        // 書いてからコメントが入るまでは、スナップショットと別の画像の書き込みを止める。その間に
        // 20 MB の規則が掛かると、まだ状態に無いこの画像を、削除したコメントの画像と見誤る
        // ことがある。ロックは persist → session → snapshots の順。
        let image = image.map(|image| save_image(state, &id, &image));
        let image_unsaved = matches!(image, Some(ImageSaved::NoRoom));
        let image = match image {
            Some(ImageSaved::Saved(path)) => Some(path),
            Some(ImageSaved::NoRoom | ImageSaved::NotSaved) | None => None,
        };
        let comment = Comment {
            id,
            seq,
            group_id: PAGE_GROUP_ID.to_string(),
            group_title: PAGE_GROUP_TITLE.to_string(),
            body,
            replies: Vec::new(),
            resolved: false,
            outdated: false,
            target: CommentTarget::Page(PageTarget {
                url: page.url,
                width: page.width,
                places,
                image,
            }),
        };
        let mut session = state.session.lock().expect("session poisoned");
        session.state.channel.note_comment(&comment.id);
        session.state.page_comment_saved = true;
        // 画像を書く間に足されたコメントがあっても、作成順（通し番号の順）に並べる。
        let at = session
            .state
            .comments
            .partition_point(|other| other.seq < comment.seq);
        session.state.comments.insert(at, comment.clone());
        Ok((comment, image_unsaved))
    })
    .await?;
    persist(state).await;
    notify_agent_state(state);
    if let CommentTarget::Page(page) = &comment.target {
        state.notices.notify(Notice::PageCommentAdded {
            url: page.url.clone(),
            width: page.width,
            places: page.places.len(),
        });
    }
    let mut answer = page_comment_json(&comment, &Default::default());
    if image_unsaved {
        // 20 MB の規則で保存しなかったことは画面に出す（R-PAGE-SESSION）。
        answer["image_unsaved"] = json!(true);
    }
    Ok(Json(answer))
}

async fn add_explanation_comment(
    state: &Arc<AppState>,
    revision: u64,
    block_id: &str,
    body: String,
    suggestion: Option<String>,
    selection: Option<Value>,
) -> Result<Json<Value>, ApiError> {
    if suggestion.is_some() {
        return Err(ApiError::bad_request(
            "explanation comments cannot have suggestions",
        ));
    }
    let selection = parse_selection(selection).map_err(ApiError::bad_request)?;
    let block_id = block_id.to_owned();
    let value = super::under_mutation_gate(state, move |state| {
        let mut session = state.session.lock().expect("session poisoned");
        let version = session
            .state
            .explanation
            .as_ref()
            .and_then(|history| history.versions.iter().find(|v| v.revision == revision))
            .ok_or_else(|| ApiError::not_found("explanation revision is no longer available"))?;
        let document = kemi_core::domain::explanation::ExplanationDocument {
            sections: version.sections.clone(),
        };
        let quote = kemi_core::domain::explanation::quote_block(&document, &block_id)
            .map_err(|error| ApiError::not_found(error.to_string()))?;
        if let Some(selection) = &selection {
            validate_selection(&quote.block.part, selection)
                .map_err(|error| ApiError::bad_request(error.to_string()))?;
        }
        let mut candidate = session.snapshot();
        let (id, seq) = candidate.issue_comment_id();
        let comment = Comment {
            id,
            seq,
            group_id: String::new(),
            group_title: String::new(),
            body,
            replies: vec![],
            resolved: false,
            outdated: false,
            target: CommentTarget::Explanation(kemi_core::domain::review::ExplanationTarget {
                revision,
                block_id,
                quote,
                selection,
            }),
        };
        candidate.channel.note_comment(&comment.id);
        candidate.comments.push(comment);
        candidate.refresh_explanation_comments();
        kemi_core::session::validate_additional(&candidate)
            .map_err(|error| ApiError::too_large(error.to_string()))?;
        let value = page_comment_json(
            candidate.comments.last().expect("new comment appended"),
            &candidate.saved_lines,
        );
        session.state.last_comment = candidate.last_comment;
        session.state.last_seq = candidate.last_seq;
        session.state.comments = candidate.comments;
        session.state.channel = candidate.channel;
        Ok(value)
    })
    .await?;
    persist(state).await;
    notify_agent_state(state);
    Ok(Json(value))
}

/// 作成要求の `selection` の形を読む。無いか null なら選択なし。上限と図の拒否は
/// 復元と同じ `validate_selection` に任せる。
fn parse_selection(value: Option<Value>) -> Result<Option<ExplanationSelection>, String> {
    let object = match value {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(object)) => object,
        Some(_) => return Err("selection: must be an object with text and occurrence".into()),
    };
    if let Some(key) = object
        .keys()
        .find(|key| !matches!(key.as_str(), "text" | "occurrence"))
    {
        return Err(format!("selection.{key}: unknown field"));
    }
    let text = object
        .get("text")
        .and_then(Value::as_str)
        .ok_or("selection.text: must be a string")?;
    // `1.0` や `-1` は as_u64 で読めないので、整数の表記だけが通る。
    let occurrence = object
        .get("occurrence")
        .and_then(Value::as_u64)
        .ok_or_else(|| {
            format!("selection.occurrence: must be an integer in 0..={MAX_OCCURRENCE}")
        })?;
    Ok(Some(ExplanationSelection {
        text: text.into(),
        occurrence,
    }))
}

/// コメントの画像を保存した結果。
enum ImageSaved {
    /// 書いた画像の絶対パス。
    Saved(String),
    /// 20 MB の規則で入らなかった。
    NoRoom,
    /// セッションの無いレビュー、base64 として読めない値、書き込みの失敗。
    NotSaved,
}

/// 画像を `<id>.files/` に書く。保存しなかったときのパスは `null`（submit の契約が許す）。
fn save_image(state: &AppState, id: &str, image: &str) -> ImageSaved {
    use base64::Engine;
    let (Some(sink), Some(live)) = (state.session_sink.as_ref(), state.live.as_deref()) else {
        return ImageSaved::NotSaved;
    };
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(image) else {
        return ImageSaved::NotSaved;
    };
    let write = sink.save_image(id, &bytes, &comment_ids(state));
    forget_removed(state, live, &write.removed_snapshots);
    match write.written {
        FileWritten::Saved(path) => ImageSaved::Saved(path.to_string_lossy().into_owned()),
        FileWritten::NoRoom => ImageSaved::NoRoom,
        FileWritten::Failed(error) => {
            state.notices.notify(Notice::CommentImageNotSaved(error));
            ImageSaved::NotSaved
        }
    }
}

fn place_from_request(place: PlaceRequest) -> Result<Place, ApiError> {
    let kind = PlaceKind::parse(&place.kind)
        .ok_or_else(|| ApiError::bad_request("a place kind must be element, arrow or pen"))?;
    Ok(Place {
        n: place.n,
        kind,
        points: place
            .points
            .into_iter()
            .map(|point| Point {
                x: point.x,
                y: point.y,
            })
            .collect(),
        elements: place
            .elements
            .into_iter()
            .map(|element| PlaceElement {
                selector: element.selector,
                text: element.text,
                rect: Rect {
                    x: element.rect.x,
                    y: element.rect.y,
                    w: element.rect.w,
                    h: element.rect.h,
                },
            })
            .collect(),
    })
}

fn place_error_message(error: PlaceError) -> String {
    match error {
        PlaceError::NoPlace => "a page comment needs at least one place".to_string(),
        PlaceError::NumberFromOne => "place numbers start at 1".to_string(),
        PlaceError::DuplicateNumber(n) => format!("place number {n} is used twice"),
        PlaceError::MissingNumber(n) => {
            format!("place numbers run from 1 without gaps, and {n} is missing")
        }
    }
}

fn comment_not_found() -> ApiError {
    ApiError::not_found("comment not found")
}

fn comment_error_message(error: CommentError) -> String {
    match error {
        CommentError::LineNumberOutOfRange => "line numbers start at 1".to_string(),
        CommentError::ReversedRange => "line range is reversed".to_string(),
        CommentError::FileWideMustBeNewSide => {
            "file-wide comments can only be on the new side".to_string()
        }
        CommentError::SuggestionRequiresNewSide => {
            "suggestions can only be on new-side line comments".to_string()
        }
        CommentError::SuggestionRequiresRange => "suggestion requires a line range".to_string(),
        CommentError::QuoteOutOfBounds => "line range exceeds the file".to_string(),
    }
}
