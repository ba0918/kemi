//! 写しの凍結（R-SESSION）。最初の `api/review` の応答の後に、両グループ単位のメタデータと
//! 内容を読んで写しを保存し、表示版に凍結した印を付ける裏のタスク。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use kemi_core::session::{FrozenUnit, SessionCopy};
use kemi_core::source::FileContent;

use crate::units::BuildState;
use crate::{AppState, Notice};

pub(crate) struct FreezeInput {
    pub source: Arc<dyn kemi_core::source::ReviewSource>,
    pub startup_unit: Option<kemi_core::domain::review::GroupBy>,
    pub startup: Arc<kemi_core::domain::review::ReviewMeta>,
    pub other: Option<crate::units::OtherUnit>,
    pub token: String,
}

/// 初回の一覧応答と、もう片方の単位の作成完了のどちらが先でも、両方が
/// そろった側だけが初回の入力を取り出す。更新後の表示版は使わない。
pub(crate) fn start_if_ready(state: &Arc<AppState>) {
    let input = {
        let mut initial = state
            .initial_review
            .lock()
            .expect("initial review poisoned");
        if let Some(other) = initial.as_ref().and_then(|input| input.other.as_ref())
            && matches!(other.state, BuildState::Waiting | BuildState::Building)
        {
            return;
        }
        initial.take()
    };
    if let Some(input) = input {
        tokio::spawn(freeze(state.clone(), input));
    }
}

async fn freeze(state: Arc<AppState>, input: FreezeInput) {
    let mut shutdown = state.stopping.shutdown.subscribe();
    if *shutdown.borrow() {
        return;
    }
    if let Some(other) = &input.other
        && let BuildState::Failed(reason) = &other.state
    {
        mark_unresumable(&state, reason.clone()).await;
        return;
    }
    let last_error = match read_copy(&input, &mut shutdown).await {
        Ok(Some(copy)) => {
            // 読み取りの間に submit の停止が始まっていたら、消したセッションを
            // 作り直さない（R-SESSION）。
            if *shutdown.borrow() {
                return;
            }
            if let Some(sink) = &state.session_sink {
                save_frozen_copy(&state, sink.clone(), copy, &input.token, &shutdown).await;
            }
            return;
        }
        Ok(None) => return,
        Err(error) => error,
    };

    mark_unresumable(
        &state,
        format!("cannot read the review contents: {last_error}"),
    )
    .await;
}

/// 写しを作れなかったセッションに、復元できない印を付ける。印は保存の門を持って保存先に
/// 書くので、門を待つところから blocking pool で行う。
async fn mark_unresumable(state: &Arc<AppState>, reason: String) {
    let state = Arc::clone(state);
    // ランタイムが止まる途中で取り消されたときは、印を付けるセッションも残らない。
    let _ = crate::session::blocking(move || mark_unresumable_now(&state, &reason)).await;
}

fn mark_unresumable_now(state: &AppState, reason: &str) {
    let _gate = state.persist.lock().expect("persist poisoned");
    if !*state.stopping.shutdown.borrow()
        && let Some(sink) = &state.session_sink
        && let Err(error) = sink.mark_unresumable(reason)
    {
        state.notices.notify(Notice::SessionNotSaved(error));
    }
}

/// 写しの内容を読む。失敗したら 3 回まで試す。途中で止まったら `Ok(None)`。
async fn read_copy(
    input: &FreezeInput,
    shutdown: &mut tokio::sync::watch::Receiver<bool>,
) -> Result<Option<SessionCopy>, String> {
    let (startup_unit, units) = {
        let mut units = vec![FrozenUnit {
            unit: input.startup_unit,
            review: input.startup.as_ref().clone(),
        }];
        if let Some(other) = &input.other
            && let BuildState::Ready(meta) = &other.state
        {
            units.push(FrozenUnit {
                unit: Some(other.unit),
                review: meta.as_ref().clone(),
            });
        }
        (input.startup_unit, units)
    };
    let mut ids = BTreeSet::new();
    for unit in &units {
        for group in &unit.review.groups {
            for file in &group.files {
                ids.insert(file.id.clone());
            }
        }
    }

    let mut last_error = String::new();
    for attempt in 0..3 {
        match read_contents(input.source.clone(), ids.clone()).await {
            Ok(contents) => {
                return Ok(Some(SessionCopy {
                    startup_unit,
                    units,
                    contents,
                }));
            }
            Err(error) => {
                last_error = error;
                if attempt < 2 {
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                        _ = shutdown.changed() => return Ok(None),
                    }
                }
            }
        }
    }

    Err(last_error)
}

/// 読んだ写しを保存し、保存できたら表示版に凍結した印を付ける。
async fn save_frozen_copy(
    state: &Arc<AppState>,
    sink: Arc<dyn crate::SessionSink>,
    copy: SessionCopy,
    token: &str,
    shutdown: &tokio::sync::watch::Receiver<bool>,
) {
    let prepared =
        match tokio::task::spawn_blocking(move || kemi_core::session::prepare_copy(copy)).await {
            Ok(Ok(copy)) => copy,
            Ok(Err(error)) => {
                state.notices.notify(Notice::SessionNotSaved(error));
                return;
            }
            Err(error) => {
                state.notices.notify(Notice::SessionNotSaved(
                    kemi_core::session::SessionError::Encode {
                        reason: error.to_string(),
                    },
                ));
                return;
            }
        };
    // 写しの保存は大きな書き込みなので、門とセッションのロックごと blocking pool で走らせる。
    let state = Arc::clone(state);
    let token = token.to_owned();
    let shutdown = shutdown.clone();
    let _ = crate::session::blocking(move || {
        let _gate = state.persist.lock().expect("persist poisoned");
        if *shutdown.borrow() {
            return;
        }
        let mut session = state.session.lock().expect("session poisoned");
        let mut snapshot = session.snapshot();
        snapshot
            .display
            .as_mut()
            .expect("initial display assigned")
            .frozen = Some(token.to_owned());
        match sink.save_frozen_copy(prepared, snapshot) {
            Ok(true) => {
                session
                    .state
                    .display
                    .as_mut()
                    .expect("initial display assigned")
                    .frozen = Some(token.to_owned())
            }
            Ok(false) => {}
            Err(error) => state.notices.notify(Notice::SessionNotSaved(error)),
        }
    })
    .await;
}

async fn read_contents(
    source: Arc<dyn kemi_core::source::ReviewSource>,
    ids: BTreeSet<String>,
) -> Result<BTreeMap<String, FileContent>, String> {
    let result = tokio::task::spawn_blocking(move || {
        let mut contents = BTreeMap::new();
        for id in ids {
            contents.insert(id.clone(), source.content(&id)?);
        }
        Ok::<_, kemi_core::source::SourceError>(contents)
    })
    .await;
    match result {
        Ok(Ok(contents)) => Ok(contents),
        Ok(Err(error)) => Err(error.to_string()),
        Err(error) => Err(error.to_string()),
    }
}
