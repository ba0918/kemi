//! ルーティングとハンドラ（R-SERVE, R-SUBMIT, R-COMMENT の API）。
//!
//! 内部 API の JSON 形は D7 として、この階層（`api` と子モジュール）で決める。

mod agent;
mod channel;
mod comments;
pub(crate) mod explanation;
mod file;
mod json;
mod lines;
mod mock;
mod parts;
mod rendered;
mod review_json;
mod snapshot;
mod submit;

use std::convert::Infallible;
use std::net::Ipv4Addr;
use std::sync::Arc;

use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::StreamExt;
use kemi_core::domain::content;
use kemi_core::domain::origin::Unknown;
use kemi_core::domain::review::{FileEntry, GroupBy, Side};
use kemi_core::source::{FileOrigin, ReviewSource, SourceError};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_stream::wrappers::BroadcastStream;

pub(crate) use self::agent::agent_router;
pub(crate) use self::channel::start_status_ticker;
use self::channel::{agent_json, hand_api, message_api};
use self::comments::comment_api;
use self::file::file_api;
pub(crate) use self::lines::CurrentLinesMemo;
use self::mock::{assign_mock, list_mock_files, list_mocks, mock_file};
use self::rendered::{render_file, repository_image, review_image};
use self::review_json::{current_explanation_json, review_json};
use self::snapshot::{SNAPSHOT_BODY_LIMIT, get_snapshot, list_snapshots, take_snapshot};
use self::submit::submit_api;
use crate::secret::same_secret;
use crate::units::{self, Unavailable};
use crate::{AppState, Event, Notice, PublicHost, ServerError, stop_with_error};

fn mutation_gate(
    state: &AppState,
) -> Result<std::sync::MutexGuard<'_, crate::PersistGuarded>, ApiError> {
    let gate = state.persist.lock().expect("persist poisoned");
    if state.stopping.is_closing() {
        return Err(ApiError::conflict("the review is being submitted"));
    }
    Ok(gate)
}

/// 保存の門を取ってから状態を書き換える処理を、門ごと blocking pool で走らせる。門は保存の
/// 書き込みの間ずっと持たれるので、ワーカーの上で待つと、保存の要らない要求までふさぐ。
async fn under_mutation_gate<T: Send + 'static>(
    state: &Arc<AppState>,
    work: impl FnOnce(&AppState) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    let state = Arc::clone(state);
    crate::session::blocking(move || {
        let _gate = mutation_gate(&state)?;
        work(&state)
    })
    .await
    .map_err(ApiError::internal)?
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/s/{token}/", get(index))
        .route("/s/{token}/assets/{*path}", get(asset))
        .route("/s/{token}/api/review", get(review))
        .route("/s/{token}/api/file/{id}", get(file_api))
        .route("/s/{token}/api/origin/{id}", get(origin))
        .route("/s/{token}/api/render/{id}", get(render_file))
        .route("/s/{token}/api/parts", post(parts::render_part))
        .route(
            "/s/{token}/api/highlight",
            post(parts::highlight_saved_lines),
        )
        .route("/s/{token}/api/lines/{id}", get(lines::current_lines))
        .route(
            "/s/{token}/api/explanation",
            get(explanation::get_version).post(explanation::hold_version),
        )
        .route("/s/{token}/api/image/review/{id}/{side}", get(review_image))
        .route(
            "/s/{token}/api/image/repo/{id}/{side}/{*path}",
            get(repository_image),
        )
        .route("/s/{token}/api/unit", post(unit_api))
        // ページへのコメントは描き込みの画像を同じ要求で運ぶので、スナップショットと同じ上限にする。
        .route(
            "/s/{token}/api/comment",
            post(comment_api).layer(axum::extract::DefaultBodyLimit::max(SNAPSHOT_BODY_LIMIT)),
        )
        .route("/s/{token}/api/message", post(message_api))
        .route("/s/{token}/api/hand", post(hand_api))
        .route("/s/{token}/api/state", post(state_api))
        .route("/s/{token}/api/submit", post(submit_api))
        .route("/s/{token}/api/events", get(events))
        .route(
            "/s/{token}/api/snapshot",
            post(take_snapshot).layer(axum::extract::DefaultBodyLimit::max(SNAPSHOT_BODY_LIMIT)),
        )
        .route("/s/{token}/api/snapshots", get(list_snapshots))
        .route("/s/{token}/api/snapshot/{id}", get(get_snapshot))
        .route("/s/{token}/api/mock", post(assign_mock))
        .route("/s/{token}/api/mocks", get(list_mocks))
        .route("/s/{token}/api/mock-files", get(list_mock_files))
        .with_state(state.clone())
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        // モックはトークンの外で配る（R-PAGE-MOCK）。トークンの検証の層の外に置く。
        .merge(
            Router::new()
                .route("/m/{secret}/{*path}", get(mock_file))
                .with_state(state),
        )
}

/// token・Host・Origin の検証は本文の解釈より先に行う。
async fn guard(State(state): State<Arc<AppState>>, request: Request, next: Next) -> Response {
    let path = request.uri().path().to_string();
    let token = path
        .strip_prefix("/s/")
        .and_then(|rest| rest.split('/').next());
    if !token.is_some_and(|token| same_secret(token.as_bytes(), state.token.as_bytes())) {
        return ApiError::not_found("page not found").into_response();
    }
    if request.method() == Method::POST
        && let Err(error) = validate_post(&state, request.headers())
    {
        return error.into_response();
    }
    next.run(request).await
}

/// 待ち受け先から決まる URL のホスト。wildcard (`0.0.0.0`) のときだけ共有アドレスに読み替える
/// （R-SERVE）。
pub fn session_host(bind: Ipv4Addr, share_address: Option<Ipv4Addr>) -> Ipv4Addr {
    if bind.is_unspecified() {
        share_address.unwrap_or(Ipv4Addr::LOCALHOST)
    } else {
        bind
    }
}

/// 利用者に見せる URL のホスト。公開用のホスト名があればその名前（R-SERVE）。
pub fn announced_host(
    bind: Ipv4Addr,
    share_address: Option<Ipv4Addr>,
    public_host: Option<&PublicHost>,
) -> String {
    match public_host {
        Some(name) => name.to_string(),
        None => session_host(bind, share_address).to_string(),
    }
}

pub fn session_url(
    listener: &TcpListener,
    token: &str,
    host: impl std::fmt::Display,
) -> Result<String, ServerError> {
    let address = listener.local_addr().map_err(ServerError::Io)?;
    Ok(format!("http://{host}:{}/s/{token}/", address.port()))
}

pub(crate) struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }

    fn forbidden(message: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::FORBIDDEN,
            message: message.into(),
        }
    }

    fn not_found(message: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::NOT_FOUND,
            message: message.into(),
        }
    }

    fn conflict(message: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::CONFLICT,
            message: message.into(),
        }
    }

    fn too_large(message: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::PAYLOAD_TOO_LARGE,
            message: message.into(),
        }
    }

    fn unprocessable(message: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            message: message.into(),
        }
    }

    fn internal(error: impl std::fmt::Display) -> Self {
        ApiError {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: error.to_string(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

fn validate_post(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    let host = state
        .allowed
        .accept(
            headers
                .get(header::HOST)
                .and_then(|value| value.to_str().ok()),
        )
        .ok_or_else(|| ApiError::forbidden("Host does not match"))?;
    let expected_origin = format!("http://{host}");
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    if origin != Some(expected_origin.as_str()) {
        return Err(ApiError::forbidden("Origin does not match"));
    }
    Ok(())
}

/// 待ち受けアドレス・共有アドレス・公開用のホスト名から決まる、POST を受理する Host の範囲（R-SERVE）。
pub(crate) struct AllowedHosts {
    pub(crate) bind: Ipv4Addr,
    pub(crate) share_address: Option<Ipv4Addr>,
    pub(crate) public_host: Option<PublicHost>,
    pub(crate) port: u16,
}

impl AllowedHosts {
    /// 待ち受け port を伴い、ホスト部が `127.0.0.0/8`・バインドした具体アドレス・共有
    /// アドレス・公開用のホスト名のいずれかである Host だけを、受理した文字列のまま返す。
    /// wildcard (`0.0.0.0`) は範囲に含めない。
    fn accept<'a>(&self, host: Option<&'a str>) -> Option<&'a str> {
        let host = host?;
        let (name, port) = host.rsplit_once(':')?;
        if port.parse::<u16>().ok()? != self.port {
            return None;
        }
        let public = self
            .public_host
            .as_ref()
            .is_some_and(|public_host| public_host.matches(name));
        (public || self.accepts_address(name)).then_some(host)
    }

    fn accepts_address(&self, name: &str) -> bool {
        name.parse::<Ipv4Addr>().is_ok_and(|address| {
            address.is_loopback()
                || (!self.bind.is_unspecified() && address == self.bind)
                || self.share_address == Some(address)
        })
    }
}

/// 内容を読む。一覧にある id でも、再取得や裏での単位の作り直しで内容の計画が先に
/// 差し替わると、内容の側はその id をもう知らないことがある。一覧に並べた後にファイルが
/// 消えていることもある。どちらも git や I/O の失敗ではないので、レビューは終えず None を
/// 返す（一覧に無い id と同じ扱い。[`content_unavailable`]）。
async fn source_content(
    state: &AppState,
    file_id: &str,
) -> Result<Option<kemi_core::source::FileContent>, ApiError> {
    let source: Arc<dyn ReviewSource> = state.sources.clone();
    let file_id = file_id.to_string();
    let result = tokio::task::spawn_blocking(move || source.content(&file_id))
        .await
        .map_err(|error| runtime_error(state, error))?;
    content_result(state, result)
}

fn content_result(
    state: &AppState,
    result: Result<kemi_core::source::FileContent, SourceError>,
) -> Result<Option<kemi_core::source::FileContent>, ApiError> {
    match result {
        Ok(content) => Ok(Some(content)),
        Err(error) if content_unavailable(&error) => Ok(None),
        Err(error) => Err(runtime_error(state, error)),
    }
}

/// いまは内容を引けないだけで、レビューを終える失敗ではないもの。内容の側がもう知らない id と、
/// 一覧に並べた後に消えたファイル。消えたもの以外の I/O の失敗（権限が無いなど）は含めない。
fn content_unavailable(error: &SourceError) -> bool {
    match error {
        SourceError::UnknownFileId(_) => true,
        SourceError::Io { source, .. } => source.kind() == std::io::ErrorKind::NotFound,
        SourceError::Manifest(_) | SourceError::Focus(_) | SourceError::Git(_) => false,
    }
}

async fn prepare_content<T: Send + 'static>(
    state: Arc<AppState>,
    file_id: String,
    prepare: impl FnOnce(&AppState, &str, &kemi_core::source::FileContent) -> Result<T, ApiError>
    + Send
    + 'static,
) -> Result<T, ApiError> {
    prepare_content_if_known(state, file_id, move |state, file_id, content| {
        prepare(state, file_id, content.ok_or_else(file_not_found)?)
    })
    .await
}

/// [`prepare_content`] と同じく内容を読んで計算するが、内容の側がその id をもう知らない
/// ときも誤りにせず None を渡す（[`source_content`] と同じ扱い）。
async fn prepare_content_if_known<T: Send + 'static>(
    state: Arc<AppState>,
    file_id: String,
    prepare: impl FnOnce(
        &AppState,
        &str,
        Option<&kemi_core::source::FileContent>,
    ) -> Result<T, ApiError>
    + Send
    + 'static,
) -> Result<T, ApiError> {
    let source = state.sources.clone();
    let read_id = file_id.clone();
    let computing_state = state.clone();
    crate::preparation::prepare(
        &state.preparation,
        move || source.content(&read_id),
        move |result| {
            let content = content_result(&computing_state, result)?;
            prepare(&computing_state, &file_id, content.as_ref())
        },
    )
    .await
    .map_err(|error| runtime_error(&state, error))?
}

/// レビュー中の git・I/O 失敗はサーバを止め、CLI を終了コード 2 にする（R-SUBMIT）。
fn runtime_error(state: &AppState, error: impl std::fmt::Display) -> ApiError {
    let message = error.to_string();
    stop_with_error(state, message.clone());
    ApiError::internal(message)
}

async fn index(
    State(state): State<Arc<AppState>>,
    Path(_token): Path<String>,
) -> Result<Response, ApiError> {
    let mut response = serve_asset(&state, "index.html")?;
    // 枠に出すモックやスナップショットへ、トークンの URL を referrer として渡さない（R-PAGE-MOCK）。
    response.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    // トークンの URL を開いた人にだけ、中継のポートを通す cookie を入れる（R-PAGE-PROXY）。
    if let Some(live) = &state.live {
        response
            .headers_mut()
            .insert(header::SET_COOKIE, live.set_cookie());
    }
    Ok(response)
}

async fn asset(
    State(state): State<Arc<AppState>>,
    Path((_token, path)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    serve_asset(&state, &format!("assets/{path}"))
}

fn serve_asset(state: &AppState, path: &str) -> Result<Response, ApiError> {
    let asset = state
        .assets
        .get(path)
        .ok_or_else(|| ApiError::not_found(format!("{path} not found")))?;
    let mime = asset.mime;
    let mut response = asset.into_body().into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, header::HeaderValue::from_static(mime));
    Ok(response)
}

#[derive(Debug, Deserialize)]
struct ReviewQuery {
    #[serde(default)]
    refresh: Option<String>,
    /// `file` か `commit`。省略時は起動時の単位。
    #[serde(default)]
    unit: Option<String>,
}

fn parse_unit(unit: &str) -> Result<GroupBy, ApiError> {
    GroupBy::parse(unit).ok_or_else(|| ApiError::bad_request("unit must be file or commit"))
}

async fn review(
    State(state): State<Arc<AppState>>,
    Path(_token): Path<String>,
    Query(query): Query<ReviewQuery>,
) -> Result<Json<Value>, ApiError> {
    let unit = query.unit.as_deref().map(parse_unit).transpose()?;
    ensure_display_persisted(&state).await?;
    if query.refresh.as_deref() == Some("1") {
        units::refresh(&state).await.map_err(ApiError::internal)?;
    }
    // 一覧とセッションのロックは再取得や説明の更新が保存の間ずっと持つので、待つのはワーカーの
    // 外で行う。
    crate::session::blocking(move || {
        let (mut body, page_comment_saved, code_error) = {
            let review = state.review.read().expect("review lock poisoned");
            let (shown, meta) = review.meta(unit).map_err(|reason| match reason {
                Unavailable::NoSuchUnit => ApiError::not_found("no such unit"),
                Unavailable::NotReady => ApiError::conflict("that unit is not ready yet"),
            })?;
            let session = state.session.lock().expect("session poisoned");
            let mut body = review_json(&meta, &session, state.sources.current().as_ref());
            body["unit"] = json!(shown.map(GroupBy::as_str));
            body["units"] = review.units_json();
            body["diff_display_version"] = if review.code_error.is_some() {
                Value::Null
            } else {
                json!(session.state.display.as_ref().map(|d| &d.current))
            };
            body["code_unavailable"] = json!(review.code_error);
            body["explanation"] = current_explanation_json(
                session.state.explanation.as_ref(),
                &session.state.saved_lines,
            );
            (
                body,
                session.state.page_comment_saved,
                review.code_error.clone(),
            )
        };
        body["agent"] = agent_json(&state);
        body["live"] = state.live.as_ref().map_or(Value::Null, |live| live.json());
        body["watcher_unavailable"] = json!(state.watcher_unavailable);
        // ページへのコメントの始め方の案内を出すかは、画面がこれで決める（live.md の R-PAGE-COMMENT）。
        if let Some(live) = body["live"].as_object_mut() {
            if let Some(reason) = code_error {
                live.insert("code".into(), json!(false));
                live.insert("code_unavailable".into(), json!(reason));
            }
            live.insert("page_comment_saved".to_string(), json!(page_comment_saved));
        }
        // 起動時の単位を返した後に、もう片方を裏で作り始める（R-UNIT, R-SERVE）。
        units::start_if_waiting(&state);
        // 応答を返した後に、写しの凍結を裏で始める（R-SESSION）。
        units::start_initial_if_waiting(&state);
        crate::freeze::start_if_ready(&state);
        Ok(Json(body))
    })
    .await
    .map_err(ApiError::internal)?
}

pub(super) async fn ensure_display_persisted(state: &Arc<AppState>) -> Result<(), ApiError> {
    if state
        .display_ready
        .load(std::sync::atomic::Ordering::SeqCst)
    {
        return Ok(());
    }
    let state = Arc::clone(state);
    crate::session::blocking(move || save_issued_display(&state))
        .await
        .map_err(ApiError::internal)?
}

/// 発行した表示の版を保存する。門を待つ間に別の要求が保存し終えていれば、書かずに返す。
fn save_issued_display(state: &AppState) -> Result<(), ApiError> {
    let _gate = state.persist.lock().expect("persist poisoned");
    if state
        .display_ready
        .load(std::sync::atomic::Ordering::SeqCst)
    {
        return Ok(());
    }
    let snapshot = state.session.lock().expect("session poisoned").snapshot();
    if let Some(sink) = &state.session_sink {
        sink.save_issued_state(snapshot)
            .map_err(ApiError::internal)?;
    }
    state
        .display_ready
        .store(true, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

#[derive(Debug, Deserialize)]
struct ExpandQuery {
    #[serde(default)]
    from: Option<usize>,
    #[serde(default)]
    to: Option<usize>,
    /// "on" で上限を無視して有効化、"off" で無効化。
    #[serde(default)]
    highlight: Option<String>,
    /// "1" で暗いテーマ。
    #[serde(default)]
    dark: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OriginQuery {
    /// "1" で上限を超えるファイルでも由来を求める。
    #[serde(default)]
    force: Option<String>,
}

/// 最終形のファイルの由来（R-ORIGIN）。差分とは別に、表示の後から取りに来る。
///
/// 由来の計算の失敗はレビューを終えない（R-SUBMIT の例外）。変更ブロックを 1 つも
/// 持たない由来を返し、画面は由来の無いブロックを「特定できない」と出す。
async fn origin(
    State(state): State<Arc<AppState>>,
    Path((_token, id)): Path<(String, String)>,
    Query(query): Query<OriginQuery>,
) -> Result<Json<Value>, ApiError> {
    let (file, _) = find_file(&state, &id)?;
    let force = query.force.as_deref() == Some("1");
    let source: Arc<dyn ReviewSource> = state.sources.clone();
    let file_id = id.clone();
    let origin = match tokio::task::spawn_blocking(move || source.origin(&file_id, force)).await {
        Ok(Ok(origin)) => origin,
        // 内容の計画が差し替わる途中の食い違い（source_content と同じ）。
        Ok(Err(SourceError::UnknownFileId(_))) => return Err(file_not_found()),
        Ok(Err(error)) => Some(unknown_origin(&state, &file.path, error)),
        Err(error) => Some(unknown_origin(&state, &file.path, error)),
    };
    Ok(Json(match origin {
        Some(origin) => origin_json(&id, &origin),
        None => json!({ "id": id, "available": false }),
    }))
}

/// 計算に失敗したファイルの由来。変更ブロックもコミットも 1 つも持たない。
fn unknown_origin(state: &AppState, path: &str, error: impl std::fmt::Display) -> FileOrigin {
    state.notices.notify(Notice::OriginUnknown {
        path: path.to_string(),
        reason: error.to_string(),
    });
    FileOrigin {
        enabled: true,
        blocks: Vec::new(),
        commits: Vec::new(),
    }
}

fn origin_json(id: &str, origin: &FileOrigin) -> Value {
    let commits: serde_json::Map<String, Value> = origin
        .commits
        .iter()
        .map(|commit| {
            (
                commit.sha.clone(),
                json!({ "subject": commit.subject, "body": commit.body, "merge": commit.merge }),
            )
        })
        .collect();
    json!({
        "id": id,
        "available": true,
        "enabled": origin.enabled,
        "blocks": origin.blocks.iter().map(|block| json!({
            "row": block.row,
            "unknown": match block.unknown {
                Unknown::None => "none",
                Unknown::Some => "some",
                Unknown::All => "all",
            },
            "entries": block.entries.iter().map(|entry| json!({
                "sha": entry.sha,
                "merge": entry.merge,
                "target": entry.target.as_ref().map(|target| json!({
                    "path": target.path,
                    "side": target.side.as_str(),
                    "line": target.line,
                })),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "commits": commits,
    })
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum UnitRequest {
    /// 作れなかった単位を作り直す。
    Retry { unit: String },
}

async fn unit_api(
    State(state): State<Arc<AppState>>,
    Path(_token): Path<String>,
    Json(request): Json<UnitRequest>,
) -> Result<Json<Value>, ApiError> {
    let UnitRequest::Retry { unit } = request;
    if !units::retry(&state, parse_unit(&unit)?) {
        return Err(ApiError::conflict("cannot be retried now"));
    }
    let units = state
        .review
        .read()
        .expect("review lock poisoned")
        .units_json();
    Ok(Json(json!({ "units": units })))
}

fn parse_side(side: &str) -> Result<Side, ApiError> {
    Side::parse(side).ok_or_else(|| ApiError::bad_request("side must be new or old"))
}

#[derive(Debug, Deserialize)]
struct StateRequest {
    file_id: String,
    #[serde(default)]
    seen: Option<bool>,
    #[serde(default)]
    collapsed: Option<bool>,
}

async fn state_api(
    State(state): State<Arc<AppState>>,
    Path(_token): Path<String>,
    Json(request): Json<StateRequest>,
) -> Result<Json<Value>, ApiError> {
    // セッションのロックは説明の更新が保存の間ずっと持つので、引くところから保存までを
    // ワーカーの外で続けて行う。
    crate::session::blocking(move || {
        let value = mark_file(&state, &request)?;
        crate::session::persist_now(&state);
        Ok(Json(value))
    })
    .await
    .map_err(ApiError::internal)?
}

/// ファイルの見た・折りたたみを書き換え、書き換えた後の状態を返す。保存はしない。
fn mark_file(state: &AppState, request: &StateRequest) -> Result<Value, ApiError> {
    let (file, _) = find_file(state, &request.file_id)?;
    let mut session = state.session.lock().expect("session poisoned");
    if let Some(seen) = request.seen {
        if seen {
            session.state.seen.insert(request.file_id.clone());
        } else {
            session.state.seen.remove(&request.file_id);
        }
    }
    if let Some(collapsed) = request.collapsed {
        session
            .state
            .collapsed
            .insert(request.file_id.clone(), collapsed);
    }
    Ok(json!({
        "id": request.file_id,
        "seen": session.state.seen.contains(&request.file_id),
        "collapsed": session.collapsed(&file),
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventsQuery {
    /// 画面の識別子。説明の版の保持を要求するときと同じもの。
    screen: Option<String>,
}

async fn events(
    State(state): State<Arc<AppState>>,
    Path(_token): Path<String>,
    Query(query): Query<EventsQuery>,
) -> Result<Sse<impl futures_util::Stream<Item = Result<SseEvent, Infallible>>>, ApiError> {
    if let Some(screen) = &query.screen {
        explanation::validate_screen(screen)?;
    }
    // 応答のヘッダを返す前に数えるので、ヘッダを受け取った画面はつながっているとみなされる。
    let connection = query.screen.map(|screen| state.screens.connect(screen));
    let receiver = state.events.subscribe();
    let mut shutdown = state.stopping.shutdown.subscribe();
    // submit 後の graceful shutdown は接続が閉じるまで待つので、SSE は停止通知で終端する。
    let stop = async move {
        loop {
            if *shutdown.borrow() {
                break;
            }
            if shutdown.changed().await.is_err() {
                break;
            }
        }
    };
    let stream = BroadcastStream::new(receiver)
        .take_until(stop)
        .filter_map(move |event| {
            // 流れが捨てられたとき（ページを閉じた、接続が切れた、停止した）に数から外す。
            let _connection = &connection;
            async move {
                let (name, data) = match event {
                    Ok(Event::Update) => ("update", "{}".to_string()),
                    Ok(Event::Unit) => ("unit", "{}".to_string()),
                    Ok(Event::Thread(comment)) => ("thread", comment.to_string()),
                    Ok(Event::Message(message)) => ("message", message.to_string()),
                    Ok(Event::Agent(agent)) => ("agent", agent.to_string()),
                    Ok(Event::Snapshots) => ("snapshots", "{}".to_string()),
                    Ok(Event::Explanation(value)) => ("explanation", value.to_string()),
                    // 取りこぼした通知は、どれだったか分からない。ページは更新があったもの
                    // として扱い、スレッドと発言とエージェントの状態を取り直す。
                    Err(_) => ("lagged", "{}".to_string()),
                };
                Some(Ok::<_, Infallible>(
                    SseEvent::default().event(name).data(data),
                ))
            }
        });
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

/// どちらかのグループ単位にあるファイルと、そのグループの title。
fn find_file(state: &AppState, id: &str) -> Result<(FileEntry, String), ApiError> {
    state
        .review
        .read()
        .expect("review lock poisoned")
        .find_file(id)
        .ok_or_else(file_not_found)
}

fn file_not_found() -> ApiError {
    ApiError::not_found("file not found")
}

/// 一覧で内容を読まないと決めたエントリ（上限を超える untracked、通常のファイルでない
/// untracked。R-INPUT-3）の内容を求められたとき。
fn content_not_read() -> ApiError {
    ApiError::unprocessable("referenced content cannot be read")
}

fn side_lines(bytes: &Option<Vec<u8>>) -> Vec<String> {
    bytes
        .as_deref()
        .map(|bytes| content::lines(&String::from_utf8_lossy(bytes)))
        .unwrap_or_default()
}
