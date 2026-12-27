use std::sync::Arc;

use axum::body::Bytes;
use axum::{
    Json,
    extract::{Query, State},
};
use kemi_core::domain::agent::{AgentEvent, HandedComment};
use kemi_core::domain::explanation::{
    CONTEXT_CONTRACT_VERSION, CodeReferenceEntry, ExplanationDocument, ExplanationError,
    ExplanationHistory, ExplanationReference, ExplanationSection, ExplanationVersion,
    ReferenceContext, ReferenceUnit, RetainedVersions, explanation_line_budget, history_candidate,
    validate_update, validate_version,
};
use kemi_core::domain::review::{Comment, CommentTarget};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, ensure_display_persisted};
use crate::code_lines::{LinesError, Targets, confirm, explanation_lines};
use crate::explanation::reference_map;
use crate::screens::ConnectedScreens;
use crate::{AppState, Event, PersistGuarded};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Update {
    expected_revision: u64,
    base_display_version: String,
    sections: Vec<ExplanationSection>,
}

fn current_map(state: &AppState) -> Result<Vec<CodeReferenceEntry>, ApiError> {
    let review = state.review.read().expect("review poisoned");
    if let Some(reason) = &review.code_error {
        return Err(ApiError::conflict(reason.clone()));
    }
    let source = state.sources.current();
    let mut code = reference_map(&review.startup, review.startup_unit, source.as_ref());
    if let Some(other) = &review.other {
        let (_, meta) = review.meta(Some(other.unit)).map_err(|_| {
            ApiError::conflict("reference list is not ready for this display version")
        })?;
        code.extend(reference_map(&meta, Some(other.unit), source.as_ref()));
    }
    Ok(code)
}

/// 説明の参照を確かめる相手。今のレビューの参照の一覧と、反対の単位がまだできて
/// いないときに個別に引く `(単位, グループ, パス)` の要求（全ファイル参照だけが使う）。
fn update_references(
    review: &crate::units::ReviewState,
    source: &dyn kemi_core::source::ReviewSource,
    document: &ExplanationDocument,
) -> (Targets, Vec<(ReferenceUnit, String, String)>) {
    let targets = current_targets(review, source);
    let mut requested = Vec::new();
    if let Some(unit) = targets.unready {
        requested.extend(
            document
                .unit_code_references()
                .filter(|(wanted, ..)| *wanted == unit)
                .map(|(unit, group_id, path)| (unit, group_id.clone(), path.clone())),
        );
    }
    (targets, requested)
}

/// 現在のメタデータの一覧。反対の単位がまだできていなければ、その単位を「まだ利用できない」とする。
pub(crate) fn current_targets(
    review: &crate::units::ReviewState,
    source: &dyn kemi_core::source::ReviewSource,
) -> Targets {
    let mut targets = Targets::default();
    if review.code_error.is_some() {
        return targets;
    }
    targets.push_meta(&review.startup, review.startup_unit, source);
    if let Some(other) = &review.other {
        match review.meta(Some(other.unit)) {
            Ok((_, meta)) => targets.push_meta(&meta, Some(other.unit), source),
            Err(_) => targets.unready = Some(ReferenceUnit::from(other.unit)),
        }
    }
    targets
}

fn pages(state: &AppState, guarded: &PersistGuarded) -> Vec<String> {
    state.live.as_ref().map_or_else(Vec::new, |live| {
        std::iter::once(live.start.clone())
            .chain(
                live.snapshots
                    .lock()
                    .expect("snapshots poisoned")
                    .taken
                    .iter()
                    .map(|s| s.record.page.clone()),
            )
            .chain(guarded.registered_pages.iter().cloned())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    })
}

pub(crate) async fn context(
    State(state): State<Arc<AppState>>,
    // 本文が後から届いても接続がリセットされず、応答を受け取れるようにする。
    _body: Bytes,
) -> Result<Json<Value>, ApiError> {
    ensure_display_persisted(&state).await?;
    // 保存の門は説明の更新が書き込みの間ずっと持つので、待つのはワーカーの外で行う。
    crate::session::blocking(move || {
        let gate = state.persist.lock().expect("persist poisoned");
        let code = current_map(&state)?;
        let pages = pages(&state, &gate);
        let session = state.session.lock().expect("session poisoned");
        let display = session.state.display.as_ref().expect("display assigned");
        Ok(Json(
            json!({"kemi":CONTEXT_CONTRACT_VERSION,"review":state.display_id,"diff_display_version":display.current,
            "explanation_revision":session.state.explanation.as_ref().map_or(0, |h| h.current_revision),
            "explanation":session.state.explanation.as_ref().and_then(|h| h.current()),
            "references":{"code":code,"pages":pages.iter().map(|url| json!({"url":url})).collect::<Vec<_>>()}}),
        ))
    })
    .await
    .map_err(ApiError::internal)?
}

fn comment_revisions(comments: &[Comment]) -> Vec<u64> {
    comments
        .iter()
        .filter_map(|comment| match &comment.target {
            CommentTarget::Explanation(target) => Some(target.revision),
            CommentTarget::File(_) | CommentTarget::Page(_) => None,
        })
        .collect()
}

/// 渡したが受け取られていない説明へのコメントの版。古い版を外す候補から守る。
fn event_revisions(events: &[AgentEvent]) -> Vec<u64> {
    events
        .iter()
        .flat_map(|AgentEvent::Handed(event)| {
            event.comments.iter().filter_map(|change| match change {
                HandedComment::Added(comment) | HandedComment::Edited(comment) => {
                    match &comment.target {
                        CommentTarget::Explanation(target) => Some(target.revision),
                        CommentTarget::File(_) | CommentTarget::Page(_) => None,
                    }
                }
                HandedComment::Deleted(_) => None,
            })
        })
        .collect()
}

/// 保存した行を作れなかった理由を HTTP の応答にする。追加保存部分の上限は、ほかの保存の
/// 上限と同じく 413 にする。
pub(super) fn lines_error(error: LinesError) -> ApiError {
    match error {
        LinesError::Unreadable => {
            ApiError::internal("saved lines could not be read after the references were confirmed")
        }
        LinesError::Strings(error) => ApiError::bad_request(error.to_string()),
        LinesError::Saved(error) => ApiError::too_large(error.to_string()),
    }
}

/// 説明の更新の誤りを HTTP の応答にする。版の衝突だけを 409 にする。
fn update_error(error: kemi_core::domain::explanation::ExplanationError) -> ApiError {
    match error {
        kemi_core::domain::explanation::ExplanationError::RevisionConflict { .. } => {
            ApiError::conflict(error.to_string())
        }
        kemi_core::domain::explanation::ExplanationError::Structure(_)
        | kemi_core::domain::explanation::ExplanationError::DisplayVersion(_)
        | kemi_core::domain::explanation::ExplanationError::RevisionLimit
        | kemi_core::domain::explanation::ExplanationError::Reference { .. }
        | kemi_core::domain::explanation::ExplanationError::UnknownBlock
        | kemi_core::domain::explanation::ExplanationError::Capacity
        | kemi_core::domain::explanation::ExplanationError::InvalidTarget => {
            ApiError::bad_request(error.to_string())
        }
    }
}

/// 新しい版を足し、容量に収まるまで古い版を外した保存状態の候補。
///
/// 画面が保持する版は、まずすべて外さずに収める。それで収まらないときだけ、通知の流れが
/// つながっていない画面の保持を数えずに収め直す（閉じた・読み込み直したページは保持を解放しない）。
fn explanation_candidate(
    guarded: &PersistGuarded,
    connected: &ConnectedScreens,
    session: &crate::session::Session,
    incoming: &ExplanationVersion,
    revision: u64,
    lines: std::collections::BTreeMap<String, kemi_core::domain::saved_lines::PartLines>,
) -> Result<kemi_core::session::SessionState, ApiError> {
    let comments = comment_revisions(&session.state.comments);
    let events = event_revisions(&session.state.channel.events);
    let mut candidate = session.snapshot();
    candidate.explanation = Some(ExplanationHistory {
        current_revision: revision,
        versions: vec![],
    });
    let mut explanation_lines = std::mem::take(&mut candidate.saved_lines.explanation);
    if !lines.is_empty() {
        explanation_lines.insert(revision, lines);
    }
    let line_sizes: std::collections::BTreeMap<u64, usize> = explanation_lines
        .iter()
        .map(|(revision, lines)| {
            (
                *revision,
                kemi_core::domain::explanation::canonical_size(lines),
            )
        })
        .collect();
    let other_saved_bytes = kemi_core::session::additional_saved_size(&candidate);
    let held = |counted: &dyn Fn(&str) -> bool| -> Vec<u64> {
        guarded
            .explanation_holds
            .iter()
            .filter(|(screen, _)| counted(screen))
            .flat_map(|(_, revisions)| revisions)
            .copied()
            .collect()
    };
    let fit = |screens: &[u64]| {
        history_candidate(
            session
                .state
                .explanation
                .as_ref()
                .map_or(&[], |h| h.versions.as_slice()),
            incoming.clone(),
            &RetainedVersions {
                comments: &comments,
                events: &events,
                screens,
                other_saved_bytes,
                saved_lines: &line_sizes,
            },
        )
    };
    let versions = match fit(&held(&|_| true)) {
        Err(ExplanationError::Capacity) => fit(&held(&|screen| connected.is_connected(screen))),
        fitted => fitted,
    }
    .map_err(|error| ApiError::too_large(error.to_string()))?;
    explanation_lines.retain(|revision, _| versions.iter().any(|v| v.revision == *revision));
    candidate.saved_lines.explanation = explanation_lines;
    candidate.explanation = Some(ExplanationHistory {
        current_revision: revision,
        versions,
    });
    candidate.refresh_explanation_comments();
    kemi_core::session::validate_additional(&candidate)
        .map_err(|error| ApiError::too_large(error.to_string()))?;
    Ok(candidate)
}

/// 説明の更新が参照を確かめる相手。保存の門と一覧とセッションのロックを持って読んだもの。
struct Captured {
    /// 読んだ時点の表示の版。コードが読めないときは None。
    token: Option<String>,
    targets: Targets,
    source: Arc<dyn kemi_core::source::ReviewSource>,
    /// 反対の単位がまだできていないときに個別に引く要求。
    requested: Vec<(ReferenceUnit, String, String)>,
    /// 更新の基準が読んだ時点の表示の版か。
    current_base: bool,
}

fn capture_references(
    state: &AppState,
    base_display_version: &str,
    document: &ExplanationDocument,
    saves: bool,
) -> Captured {
    let _gate = state.persist.lock().expect("persist poisoned");
    let review = state.review.read().expect("review poisoned");
    let session = state.session.lock().expect("session poisoned");
    let token = session
        .state
        .display
        .as_ref()
        .expect("display assigned")
        .current
        .clone();
    let token = review.code_error.is_none().then_some(token);
    let source = state.sources.current();
    let current_base = Some(base_display_version) == token.as_deref();
    let (targets, requested) = if current_base {
        update_references(&review, source.as_ref(), document)
    } else if saves {
        (current_targets(&review, source.as_ref()), Vec::new())
    } else {
        (Targets::default(), Vec::new())
    };
    Captured {
        token,
        targets,
        source,
        requested,
        current_base,
    }
}

pub(crate) async fn explain(
    State(state): State<Arc<AppState>>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let update: Update =
        serde_json::from_slice(&body).map_err(|error| ApiError::bad_request(error.to_string()))?;
    ensure_display_persisted(&state).await?;
    let document = ExplanationDocument {
        sections: update.sections,
    };
    kemi_core::domain::explanation::validate_document(&document)
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    let saves = document
        .sections
        .iter()
        .flat_map(|s| &s.blocks)
        .any(|block| !kemi_core::domain::saved_lines::saved_references(&block.part).is_empty());
    // 保存の門は、ほかの説明の更新や状態の保存が書き込みの間ずっと持つので、待つのはワーカーの外で行う。
    let captured = {
        let state = Arc::clone(&state);
        let base = update.base_display_version.clone();
        crate::session::blocking(move || {
            let captured = capture_references(&state, &base, &document, saves);
            (captured, document)
        })
    };
    let (
        Captured {
            token: captured_token,
            targets,
            source,
            requested,
            current_base,
        },
        document,
    ) = captured.await.map_err(ApiError::internal)?;
    let blocks: Vec<_> = document.sections.iter().flat_map(|s| &s.blocks).collect();
    let links: Vec<ExplanationReference> = if current_base {
        blocks
            .iter()
            .flat_map(|block| block.references.iter().cloned())
            .collect()
    } else {
        Vec::new()
    };
    let saved: Vec<ExplanationReference> = blocks
        .iter()
        .flat_map(|block| {
            kemi_core::domain::saved_lines::saved_references(&block.part)
                .into_iter()
                .map(|saved| saved.reference.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    // 保存した行は、保存の門とセッションのロックを取る前に、ランタイムのスレッドの外で作る。
    // 上限を超えると分かった時点で作るのを止め、その誤りは参照を確かめた後に返す。
    let budget = explanation_line_budget(&update.base_display_version, &document);
    let built = document.clone();
    let (mut confirmed, selected, lines) = tokio::task::spawn_blocking(move || {
        let selected = if requested.is_empty() {
            Vec::new()
        } else {
            source.select_references(&requested)?
        };
        let confirmed = confirm(
            targets,
            source.as_ref(),
            &links.iter().collect::<Vec<_>>(),
            &saved.iter().collect::<Vec<_>>(),
        );
        let blocks: Vec<_> = built.sections.iter().flat_map(|s| &s.blocks).collect();
        let lines = explanation_lines(&confirmed, &blocks, budget);
        Ok::<_, kemi_core::source::SourceError>((confirmed, selected, lines))
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    confirmed.code.extend(selected);
    // 検査、保存、状態への反映は保存の門とセッションのロックを持ったまま続けて行う。保存は書き込みを
    // 含むので、ロックごと blocking pool で走らせる。
    crate::session::blocking(move || {
        let mut gate = super::mutation_gate(&state)?;
        let sink = state
            .session_sink
            .as_ref()
            .filter(|_| state.agent.token.is_some())
            .ok_or_else(|| {
                ApiError::conflict("explanation requires a persistent session and agent endpoint")
            })?;
        let (code_available, range) = {
            let review = state.review.read().expect("review poisoned");
            (review.code_error.is_none(), review.startup_unit.is_some())
        };
        let mut session = state.session.lock().expect("session poisoned");
        let display = session.state.display.as_ref().expect("display assigned");
        let current_token = code_available.then_some(display.current.as_str());
        if (Some(update.base_display_version.as_str()) == current_token || saves)
            && captured_token.as_deref() != current_token
        {
            return Err(ApiError::conflict(
                "display version changed during reference validation; retrieve context and retry",
            ));
        }
        let pages = pages(&state, &gate);
        let revision = validate_update(
            &document,
            update.expected_revision,
            session
                .state
                .explanation
                .as_ref()
                .map_or(0, |h| h.current_revision),
            &update.base_display_version,
            &ReferenceContext {
                review_id: &state.display_id,
                current_token,
                range,
                issued_generation: display.issued,
                code: &confirmed.code,
                pages: &pages,
                unready: confirmed.unready(),
                unreadable: &confirmed.unreadable,
            },
        )
        .map_err(update_error)?;
        let incoming = ExplanationVersion {
            revision,
            base_display_version: update.base_display_version,
            sections: document.sections.clone(),
        };
        validate_version(&incoming).map_err(|error| ApiError::bad_request(error.to_string()))?;
        let lines = lines.map_err(lines_error)?;
        let candidate =
            explanation_candidate(&gate, &state.screens, &session, &incoming, revision, lines)?;
        sink.save_explanation_state(candidate.clone())
            .map_err(ApiError::internal)?;
        // 外した版の保持は、もう指す版が無い。外すのはつながっていない画面の保持だけで、
        // つながっている画面の保持が指す版は外していない。
        if let Some(history) = &candidate.explanation {
            let kept = |revision: &u64| history.versions.iter().any(|v| v.revision == *revision);
            gate.explanation_holds.retain(|_, revisions| {
                revisions.retain(kept);
                !revisions.is_empty()
            });
        }
        session.state.explanation = candidate.explanation;
        session.state.comments = candidate.comments;
        session.state.saved_lines = candidate.saved_lines;
        let result =
            json!({"revision":revision,"base_display_version":incoming.base_display_version});
        let _ = state.events.send(Event::Explanation(result.clone()));
        Ok(Json(result))
    })
    .await
    .map_err(ApiError::internal)?
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct VersionQuery {
    revision: Option<u64>,
}

pub(super) async fn get_version(
    State(state): State<Arc<AppState>>,
    Query(query): Query<VersionQuery>,
) -> Result<Json<Value>, ApiError> {
    // セッションのロックは説明の更新が保存の間ずっと持つので、待つのはワーカーの外で行う。
    crate::session::blocking(move || version_now(&state, &query))
        .await
        .map_err(ApiError::internal)?
}

fn version_now(state: &AppState, query: &VersionQuery) -> Result<Json<Value>, ApiError> {
    let session = state.session.lock().expect("session poisoned");
    let history = session
        .state
        .explanation
        .as_ref()
        .ok_or_else(|| ApiError::not_found("no explanation yet"))?;
    let revision = query.revision.unwrap_or(history.current_revision);
    let version = history
        .versions
        .iter()
        .find(|version| version.revision == revision)
        .ok_or_else(|| ApiError::not_found("explanation revision is no longer available"))?;
    let mut value = json!(version);
    value["lines"] = super::review_json::revision_lines(&session.state.saved_lines, revision);
    Ok(Json(value))
}

/// 通知の流れに添える画面の識別子の上限。ページが作る識別子は 32 文字。
const MAX_SCREEN_BYTES: usize = 128;

/// 通知の流れに添えた画面の識別子を検査する。空と上限を超えるものは断る。
pub(super) fn validate_screen(screen: &str) -> Result<(), ApiError> {
    if screen.is_empty() {
        return Err(ApiError::bad_request("screen identity is required"));
    }
    if screen.len() > MAX_SCREEN_BYTES {
        return Err(ApiError::bad_request(format!(
            "screen identity must be at most {MAX_SCREEN_BYTES} bytes"
        )));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum HoldRequest {
    RegisterPage { url: String },
    Hold { screen: String, revision: u64 },
    Release { screen: String, revision: u64 },
}

pub(super) async fn hold_version(
    State(state): State<Arc<AppState>>,
    Json(request): Json<HoldRequest>,
) -> Result<Json<Value>, ApiError> {
    // 保存の門は説明の更新が書き込みの間ずっと持つので、待つのはワーカーの外で行う。
    crate::session::blocking(move || hold_now(&state, request))
        .await
        .map_err(ApiError::internal)?
}

fn hold_now(state: &AppState, request: HoldRequest) -> Result<Json<Value>, ApiError> {
    let mut gate = state.persist.lock().expect("persist poisoned");
    let session = state.session.lock().expect("session poisoned");
    match request {
        HoldRequest::RegisterPage { url } => {
            if state.live.is_none() {
                return Err(ApiError::bad_request(
                    "pages can be registered only in a live review",
                ));
            }
            if !kemi_core::domain::live::is_registrable_page(&url) {
                return Err(ApiError::bad_request(
                    "page must be a path and query in this live review",
                ));
            }
            gate.registered_pages.insert(url);
        }
        HoldRequest::Hold { screen, revision } => {
            if screen.is_empty() {
                return Err(ApiError::bad_request("screen identity is required"));
            }
            let exists = session
                .state
                .explanation
                .as_ref()
                .is_some_and(|h| h.versions.iter().any(|v| v.revision == revision));
            if !exists {
                return Err(ApiError::not_found(
                    "explanation revision is no longer available",
                ));
            }
            gate.explanation_holds
                .entry(screen)
                .or_default()
                .insert(revision);
        }
        HoldRequest::Release { screen, revision } => {
            let holds = &mut gate.explanation_holds;
            if let Some(held) = holds.get_mut(&screen) {
                held.remove(&revision);
                if held.is_empty() {
                    holds.remove(&screen);
                }
            }
        }
    }
    Ok(Json(json!({})))
}
