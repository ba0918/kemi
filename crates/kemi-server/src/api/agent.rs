//! エージェント用の API（agent-channel.md の R-AGENT-CLI, R-AGENT-WRITE, R-AGENT-LINK）。
//!
//! ページ用とは別のリスナー（`127.0.0.1` のみ）に、別の `Router` で載せる。ページ用の
//! `Origin` と `Host` の検証とは受理の規則が逆（ここは `Origin` を持たない要求だけを
//! 受ける）なので、同じ `Router` に混ぜると片方の検証を緩めることになる。
//!
//! - `POST /a/<token>/wait`: 前の wait が受け取った後に起きたことを返す。無ければ待つ
//!   （long-poll）。時間切れはサーバが決め、空で `{"timeout": true}` を返す。応答の
//!   `through` は、返した起きたことが何件目までか。
//! - `POST /a/<token>/received`: `kemi wait` が応答を受け取りきったことの知らせ
//!   （`{"through": n}`）。保存した起きたことは、これを受けて初めて外す。
//! - `POST /a/<token>/reply`: 返信と発言を書く。1 件でも誤りがあれば 1 件も書かない。

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::connect_info::ConnectInfo;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use futures_util::StreamExt;
use kemi_core::domain::agent::{AgentEvent, ContentWrite, validate_writes};
use kemi_core::parts::{WriteContent, validate_content};
use serde::Deserialize;
use serde_json::{Value, json};

use super::ApiError;
use super::channel::notify_agent_state;
use super::json::{
    agent_event_json, listed_comment_json, page_message_json, quote_lines_json, quote_place,
};
use crate::secret::same_secret;
use crate::session::{persist, persist_now};
use crate::{AppState, Event, Stop, SubmitState};

pub(crate) fn agent_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/a/{token}/wait", post(wait_api))
        .route("/a/{token}/reply", post(reply_api))
        .route("/a/{token}/received", post(received_api))
        .route("/a/{token}/context", post(super::explanation::context))
        .route("/a/{token}/explain", post(super::explanation::explain))
        // 書き込みの上限は件数と本文ごとの大きさ（R-AGENT-WRITE）で、要求全体の大きさでは
        // ない。上限の中の書き込みをまとめると既定の 2 MB を超えるので、本文の大きさでは
        // 断らない。ここに届くのはトークンを持つ同じマシンの要求だけ（R-AGENT-LINK）。
        .layer(DefaultBodyLimit::disable())
        .with_state(state.clone())
        .layer(middleware::from_fn_with_state(state, guard))
}

/// 受理の条件は本文の解釈より先に確かめる。接続元が分からない要求も断る。
async fn guard(State(state): State<Arc<AppState>>, request: Request, next: Next) -> Response {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(address)| address.ip());
    let token = request
        .uri()
        .path()
        .strip_prefix("/a/")
        .and_then(|rest| rest.split('/').next())
        .unwrap_or_default()
        .to_string();
    let expected = state.agent.token.as_deref().unwrap_or_default();
    let admitted = match peer {
        Some(peer) => admit(peer, request.headers(), &token, expected),
        None => Err(ApiError::forbidden("unknown peer")),
    };
    if let Err(error) = admitted {
        // 本文が後から届いても接続がリセットされず、拒否の応答を受け取れるようにする。
        let mut body = request.into_body().into_data_stream();
        while body.next().await.is_some() {}
        return error.into_response();
    }
    next.run(request).await
}

/// エージェント用の API を受理するか（R-AGENT-LINK）。ループバックからの、`Origin` を
/// 持たない、トークンの合う要求だけ。`Origin` を断るのは、ブラウザの `POST`（`no-cors`
/// を含む）が必ず `Origin` を付けるから。
fn admit(peer: IpAddr, headers: &HeaderMap, token: &str, expected: &str) -> Result<(), ApiError> {
    if !peer.is_loopback() {
        return Err(ApiError::forbidden(
            "the agent API is only for this machine",
        ));
    }
    if headers.contains_key(header::ORIGIN) {
        return Err(ApiError::forbidden("requests from a browser are refused"));
    }
    if expected.is_empty() || !same_secret(token.as_bytes(), expected.as_bytes()) {
        return Err(ApiError::forbidden("the agent token does not match"));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
struct WaitRequest {
    /// 省略か null で待ち続ける。
    #[serde(default)]
    timeout_ms: Option<u64>,
}

/// 今返せるもの。
enum Ready {
    /// 返す起きたことと、そのうち保存されたもの（「渡した」）が何件目までか、と返す渡した 1 回分
    /// （行を作業中にする。R-AGENT-HAND）。
    Events(Vec<Value>, u64, Vec<AgentEvent>),
    /// レビューが submit 以外で終わった。理由つき。
    Stopped(String),
    Nothing,
}

async fn wait_api(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    let request: WaitRequest = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(error) => {
            return ApiError::bad_request(format!("invalid request: {error}")).into_response();
        }
    };
    {
        let mut agent = state.agent.link.lock().expect("agent poisoned");
        if agent.is_waiting() {
            return ApiError::conflict("another kemi wait is already waiting for this review")
                .into_response();
        }
        agent.wait_started();
    }
    let guard = WaitGuard {
        state: state.clone(),
        returned: None,
    };
    // 待ちが途中で切られても、呼ばれたことの保存と状態の知らせは最後まで行う（切られたときの
    // 状態は WaitGuard が戻す）。セッションのロックと保存の門は説明の更新が保存の間ずっと持つ
    // ので、待つのはワーカーの外で行う。blocking pool の処理は、待つ側が切られても最後まで走る。
    let called = state.clone();
    let _ = crate::session::blocking(move || {
        mark_called(&called);
        notify_agent_state(&called);
    })
    .await;

    let deadline = request
        .timeout_ms
        .map(|millis| tokio::time::Instant::now() + Duration::from_millis(millis));
    let mut shutdown = state.stopping.shutdown.subscribe();
    loop {
        let notified = state.agent.wake.notified();
        tokio::pin!(notified);
        // 確かめる前に通知を受ける用意をして、確かめた直後の通知を取りこぼさない。
        notified.as_mut().enable();
        match ready_off_worker(&state).await {
            Ready::Events(events, through, handed) => {
                return deliver(events, through, guard.returning(handed));
            }
            Ready::Stopped(reason) => return stopped(&reason),
            Ready::Nothing => {}
        }
        let timed_out = async {
            match deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = &mut notified => {}
            changed = shutdown.changed() => {
                if changed.is_err() {
                    return stopped("the review stopped");
                }
            }
            () = timed_out => {
                // 時間切れと同時に届いたものは、空で返さずに返す。
                return match ready_off_worker(&state).await {
                    Ready::Events(events, through, handed) => {
                        deliver(events, through, guard.returning(handed))
                    }
                    Ready::Stopped(reason) => stopped(&reason),
                    Ready::Nothing => Json(json!({ "timeout": true })).into_response(),
                };
            }
        }
    }
}

/// 待ちが終わったら（返し終えても、接続が切れても）作業中に戻す（R-AGENT-STATE）。
struct WaitGuard {
    state: Arc<AppState>,
    /// 返した渡した 1 回分。時間切れ・接続が切れた・止まったときは None。
    returned: Option<Vec<AgentEvent>>,
}

impl WaitGuard {
    fn returning(mut self, handed: Vec<AgentEvent>) -> Self {
        self.returned = Some(handed);
        self
    }
}

impl Drop for WaitGuard {
    fn drop(&mut self) {
        {
            let mut agent = self.state.agent.link.lock().expect("agent poisoned");
            let now = self.state.now();
            match &self.returned {
                Some(handed) => agent.wait_returned(now, handed),
                None => agent.wait_ended_empty(now),
            }
        }
        notify_agent_state(&self.state);
    }
}

/// `kemi wait` が一度でも呼ばれたことをセッション状態に残す。画面の「エージェントに渡す」は
/// これで出る（R-AGENT-STATE）。
fn mark_called(state: &AppState) {
    let changed = {
        let mut session = state.session.lock().expect("session poisoned");
        !std::mem::replace(&mut session.state.channel.called, true)
    };
    if changed {
        persist_now(state);
    }
}

/// [`ready`] を blocking pool で行う。セッションのロックは説明の更新が保存の間ずっと持つので、
/// 待つのはワーカーの外で行う。ランタイムが止まる途中で取り消されたら、止まったとして返す。
async fn ready_off_worker(state: &Arc<AppState>) -> Ready {
    let state = Arc::clone(state);
    crate::session::blocking(move || ready(&state))
        .await
        .unwrap_or_else(|_| Ready::Stopped("the review stopped".to_string()))
}

fn ready(state: &AppState) -> Ready {
    let (mut events, through, handed): (Vec<Value>, u64, Vec<AgentEvent>) = {
        let session = state.session.lock().expect("session poisoned");
        let events: Vec<Value> = session
            .state
            .channel
            .events
            .iter()
            .map(agent_event_json)
            .collect();
        let through = session.received + events.len() as u64;
        (events, through, session.state.channel.events.clone())
    };
    match &*state.stopping.stop.lock().expect("stop poisoned") {
        Some(Stop::Submitted(document)) => {
            events.push(json!({ "type": "submitted", "result": document }));
            return Ready::Events(events, through, handed);
        }
        Some(Stop::Failed(message)) => {
            return Ready::Stopped(format!("the review stopped with an error: {message}"));
        }
        Some(Stop::Suspended) => {
            return Ready::Stopped(
                "the review was suspended; it continues after kemi --resume".to_string(),
            );
        }
        None => {}
    }
    if events.is_empty() {
        Ready::Nothing
    } else {
        Ready::Events(events, through, handed)
    }
}

fn stopped(reason: &str) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "error": reason })),
    )
        .into_response()
}

/// 起きたことを返す。ここでは保存した起きたことを外さない。本文を書き終えても相手が
/// 受け取りきったとは限らない（途中で切れた `kemi wait` は何も出さずに終わる）ので、外すのは
/// 受け取りの知らせ（[`received_api`]）を受けてから。知らせが来なければ次の wait が
/// もう一度受け取る。待ちの印は本文を書き終えた後に外す。
fn deliver(events: Vec<Value>, through: u64, guard: WaitGuard) -> Response {
    let bytes = Bytes::from(json!({ "events": events, "through": through }).to_string());
    let delivered = futures_util::stream::once(async move {
        drop(guard);
    })
    .filter_map(|()| async { None::<Result<Bytes, Infallible>> });
    let body =
        futures_util::stream::once(async move { Ok::<_, Infallible>(bytes) }).chain(delivered);
    let mut response = Response::new(Body::from_stream(body));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json"),
    );
    response
}

#[derive(Debug, Deserialize)]
struct ReceivedRequest {
    through: u64,
}

/// `kemi wait` が応答を受け取りきった。その応答で返した起きたことまでを外して保存する。
/// 前に外した分は数えないので、同じ知らせが重なっても、遅れて届いても二度は外さない。
async fn received_api(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    let request: ReceivedRequest = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(error) => {
            return ApiError::bad_request(format!("invalid request: {error}")).into_response();
        }
    };
    // セッションのロックと保存の門は説明の更新が保存の間ずっと持つので、外すところから保存までを
    // ワーカーの外で続けて行う。
    let _ = crate::session::blocking(move || {
        let removed = {
            let mut session = state.session.lock().expect("session poisoned");
            let pending = request.through.saturating_sub(session.received);
            let removed = usize::try_from(pending)
                .unwrap_or(usize::MAX)
                .min(session.state.channel.events.len());
            session.state.channel.events.drain(..removed);
            session.received += removed as u64;
            removed
        };
        if removed > 0 {
            persist_now(&state);
        }
    })
    .await;
    Json(json!({})).into_response()
}

#[derive(Debug, Deserialize)]
struct ReplyRequest {
    writes: Vec<WriteRequest>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum WriteRequest {
    Reply {
        comment_id: String,
        #[serde(flatten)]
        content: WriteContent,
        /// 案（live.md の R-PAGE-VARIANT）はまだ作っていないので、どのレビューでもキーがあれば断る。
        /// 値が null でもキーはあるので、`Option` の既定の読み方（null を無いものとする）は使わない。
        #[serde(default, deserialize_with = "key_present")]
        variants: Option<serde::de::IgnoredAny>,
        #[serde(default, deserialize_with = "key_present")]
        applied: Option<serde::de::IgnoredAny>,
    },
    Message {
        #[serde(flatten)]
        content: WriteContent,
    },
}

/// キーがあれば、値が null でも `Some` にする。キーが無いときは `#[serde(default)]` の `None`。
fn key_present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<serde::de::IgnoredAny>, D::Error> {
    serde::de::IgnoredAny::deserialize(deserializer).map(Some)
}

async fn reply_api(
    State(state): State<Arc<AppState>>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    crate::session::to_completion(write_replies(state, body))
        .await
        .map_err(ApiError::internal)?
}

async fn write_replies(state: Arc<AppState>, body: Bytes) -> Result<Json<Value>, ApiError> {
    let request: ReplyRequest = serde_json::from_slice(&body)
        .map_err(|error| ApiError::bad_request(format!("invalid writes: {error}")))?;
    let writes = request
        .writes
        .into_iter()
        .map(|write| match write {
            WriteRequest::Reply {
                variants: Some(_), ..
            } => Err(ApiError::bad_request(
                "variants are not supported yet; send the reply without them",
            )),
            WriteRequest::Reply {
                applied: Some(_), ..
            } => Err(ApiError::bad_request(
                "applied is not supported yet; send the reply without it",
            )),
            WriteRequest::Reply {
                comment_id,
                content,
                ..
            } => validate_content(content.0)
                .map(|content| ContentWrite::Reply {
                    comment_id,
                    content,
                })
                .map_err(|error| ApiError::bad_request(error.to_string())),
            WriteRequest::Message { content } => validate_content(content.0)
                .map(|content| ContentWrite::Message { content })
                .map_err(|error| ApiError::bad_request(error.to_string())),
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    let post_lines = confirm_post_lines(&state, &writes).await?;

    let (ids, threads, quotes, messages) = {
        let mut session = state.session.lock().expect("session poisoned");
        // submit は結果を組み立てるときにセッションのロックを取るので、ロックの中で確かめれば、
        // 書けた書き込みは必ず結果に入る。submit が先に始まっていれば、結果に入らないので書かない。
        if matches!(
            *state.stopping.submit_state.lock().expect("submit poisoned"),
            SubmitState::Claimed
        ) {
            return Err(ApiError::conflict(
                "the review is being submitted; print its result with kemi --result",
            ));
        }
        validate_writes(&writes, &session.state.comments, &session.state.messages)
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        if let Some(post_lines) = &post_lines
            && session.state.display.as_ref().map(|d| d.current.as_str())
                != post_lines.captured.as_deref()
        {
            return Err(ApiError::conflict(
                "display version changed during reference validation; retrieve context and retry",
            ));
        }
        // 保存の上限で断ったときに戻すための写し。上の拒否では要らないので、書き換える直前に取る。
        let previous = session.clone();
        let applied = session.state.apply_agent_writes(writes);
        let ids = applied.ids;
        if let Some(post_lines) = post_lines {
            for (id, lines) in ids.iter().zip(post_lines.lines) {
                if !lines.is_empty() {
                    session.state.saved_lines.posts.insert(id.clone(), lines);
                }
            }
        }
        let touched = applied.touched;
        let messages: Vec<Value> = applied
            .message_indices
            .iter()
            .map(|&index| {
                page_message_json(&session.state.messages[index], &session.state.saved_lines)
            })
            .collect();
        // 同じブロックを引用するスレッドが何件あっても、引用の行は 1 つだけ作って持ち、各スレッドへは
        // 送るときに足す（スレッドごとに写しを作ってから送ると、写しがスレッドの数だけ溜まる）。
        let mut quotes: BTreeMap<(u64, String), Value> = BTreeMap::new();
        let threads: Vec<(Value, Option<(u64, String)>)> = touched
            .iter()
            .filter_map(|id| {
                session
                    .state
                    .comments
                    .iter()
                    .find(|comment| &comment.id == id)
            })
            .map(|comment| {
                let lines = &session.state.saved_lines;
                let place = quote_place(comment).map(|(revision, block_id)| {
                    let place = (revision, block_id.to_string());
                    quotes
                        .entry(place.clone())
                        .or_insert_with(|| quote_lines_json(lines, revision, block_id));
                    place
                });
                (listed_comment_json(comment, lines), place)
            })
            .collect();
        if let Err(error) = kemi_core::session::validate_additional(&session.state) {
            *session = previous;
            return Err(ApiError::too_large(error.to_string()));
        }
        // 返信のスレッドと発言の行を消し、状態を表のとおりに移す（R-AGENT-STATE, R-AGENT-HAND）。
        // セッションのロックの中で行う（ロックは session → agent の順）。外で行うと、その間に人間が
        // 同じスレッドを渡し直して受け取り待ちにした行を、この古い返信が消してしまう。
        state
            .agent
            .link
            .lock()
            .expect("agent poisoned")
            .agent_wrote(
                session.state.channel.called,
                state.now(),
                &touched,
                !messages.is_empty(),
                &session.state.comments,
            );
        (ids, threads, quotes, messages)
    };
    persist(&state).await;
    for (mut thread, place) in threads {
        if let Some(place) = place {
            thread["quote_lines"] = quotes.get(&place).cloned().unwrap_or(Value::Null);
        }
        let _ = state.events.send(Event::Thread(thread));
    }
    for message in messages {
        let _ = state.events.send(Event::Message(message));
    }
    notify_agent_state(&state);
    Ok(Json(json!({ "ids": ids })))
}

/// 返信・発言の保存した行。書き込みの順に、parts の位置から引く表。
struct PostLines {
    /// 確かめた時点の差分表示版。書く時点で変わっていたら書かない。
    captured: Option<String>,
    lines: Vec<std::collections::BTreeMap<usize, kemi_core::domain::saved_lines::PartLines>>,
}

/// 返信・発言の中の抜粋と要素の参照を、受け取った時点のサーバの現在のメタデータで確かめ、
/// 保存した行を読む。1 件でも誤りがあれば全体を拒否する。参照が無ければ何も読まない。
async fn confirm_post_lines(
    state: &Arc<AppState>,
    writes: &[ContentWrite],
) -> Result<Option<PostLines>, ApiError> {
    use kemi_core::domain::saved_lines::saved_references;
    let parts_of = |write: &ContentWrite| match write {
        ContentWrite::Reply { content, .. } | ContentWrite::Message { content } => {
            content.parts().map(<[_]>::to_vec).unwrap_or_default()
        }
    };
    let all: Vec<Vec<kemi_core::domain::parts::Part>> = writes.iter().map(parts_of).collect();
    let saved: Vec<_> = all
        .iter()
        .flatten()
        .flat_map(|part| {
            saved_references(part)
                .into_iter()
                .map(|saved| saved.reference.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    if saved.is_empty() {
        return Ok(None);
    }
    let (captured, targets, source, range) = {
        let review = state.review.read().expect("review poisoned");
        let session = state.session.lock().expect("session poisoned");
        let token = session.state.display.as_ref().map(|d| d.current.clone());
        let source = state.sources.current();
        let targets = super::explanation::current_targets(&review, source.as_ref());
        (token, targets, source, review.startup_unit.is_some())
    };
    let review_id = state.display_id.clone();
    let unready_captured = captured.clone();
    // 確かめと保存した行づくりは、ランタイムのスレッドの外で行う。書き込みごとに確かめてから
    // 作り、上限を超えると分かった時点で止める。
    let lines = tokio::task::spawn_blocking(move || {
        let confirmed = crate::code_lines::confirm(
            targets,
            source.as_ref(),
            &[],
            &saved.iter().collect::<Vec<_>>(),
        );
        let context = kemi_core::domain::explanation::ReferenceContext {
            range,
            review_id: &review_id,
            current_token: unready_captured.as_deref(),
            issued_generation: 0,
            code: &confirmed.code,
            pages: &[],
            unready: confirmed.unready(),
            unreadable: &confirmed.unreadable,
        };
        let mut budget = kemi_core::domain::saved_lines::LineBudget::default();
        let mut lines = Vec::new();
        for parts in &all {
            kemi_core::domain::explanation::validate_part_references(parts, &context)
                .map_err(|error| ApiError::bad_request(error.to_string()))?;
            budget.strings(
                parts
                    .iter()
                    .map(kemi_core::domain::parts_validation::string_bytes)
                    .sum(),
                kemi_core::domain::parts_validation::MAX_PARTS_STRING_BYTES,
            );
            let mut table = std::collections::BTreeMap::new();
            for (i, part) in parts.iter().enumerate() {
                if saved_references(part).is_empty() {
                    continue;
                }
                let part_lines = confirmed
                    .part_lines(part, &format!("parts[{i}]"), &mut budget)
                    .map_err(super::explanation::lines_error)?;
                table.insert(i, part_lines);
            }
            lines.push(table);
        }
        crate::code_lines::saved_within(&budget).map_err(super::explanation::lines_error)?;
        Ok::<_, ApiError>(lines)
    })
    .await
    .map_err(ApiError::internal)??;
    Ok(Some(PostLines { captured, lines }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn a_request_from_another_machine_is_refused() {
        let lan = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));

        assert!(admit(lan, &HeaderMap::new(), "secret", "secret").is_err());
        assert!(
            admit(
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                &HeaderMap::new(),
                "secret",
                "secret"
            )
            .is_ok()
        );
    }

    #[test]
    fn a_request_carrying_an_origin_is_refused() {
        let mut headers = HeaderMap::new();
        headers.insert(header::ORIGIN, "null".parse().expect("a valid header"));

        assert!(
            admit(
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                &headers,
                "secret",
                "secret"
            )
            .is_err()
        );
    }

    #[test]
    fn a_request_with_another_token_is_refused() {
        let local = IpAddr::V4(Ipv4Addr::LOCALHOST);

        assert!(admit(local, &HeaderMap::new(), "secreT", "secret").is_err());
        assert!(admit(local, &HeaderMap::new(), "", "").is_err());
    }
}
