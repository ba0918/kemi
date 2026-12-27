//! グループ単位ごとのレビューの状態（R-UNIT）。起動時の単位はサーブ前に作り、
//! コミット範囲のもう片方の単位は最初の api/review の後に裏で作る。

use std::sync::Arc;

use kemi_core::domain::review::{FileEntry, Group, GroupBy, ReviewMeta};
use kemi_core::source::ReviewSource;
use serde_json::{Value, json};

use crate::{AppState, Event};

/// もう片方の単位の作成の状態。
#[derive(Clone)]
pub(crate) enum BuildState {
    /// 最初の api/review を待っている。
    Waiting,
    Building,
    Ready(Arc<ReviewMeta>),
    Failed(String),
}

#[derive(Clone)]
pub(crate) struct OtherUnit {
    pub unit: GroupBy,
    pub(crate) state: BuildState,
    /// 異なる表示世代の完成結果を現在へ混ぜない。初回凍結には当時の作成対象へ渡す。
    pub generation: u128,
}

pub(crate) struct ReviewState {
    pub code_error: Option<String>,
    /// 起動時の単位。コミット範囲以外は None（単位は 1 つだけ）。
    pub startup_unit: Option<GroupBy>,
    pub startup: Arc<ReviewMeta>,
    pub other: Option<OtherUnit>,
}

/// 指定された単位を今は返せない理由。
pub(crate) enum Unavailable {
    NoSuchUnit,
    NotReady,
}

impl ReviewState {
    pub fn new(units: &[GroupBy], startup: ReviewMeta) -> Self {
        ReviewState {
            code_error: None,
            startup_unit: units.first().copied(),
            startup: Arc::new(startup),
            other: units.get(1).map(|unit| OtherUnit {
                unit: *unit,
                state: BuildState::Waiting,
                generation: 1,
            }),
        }
    }

    /// 指定した単位（None は起動時の単位）のメタデータ。
    pub fn meta(
        &self,
        unit: Option<GroupBy>,
    ) -> Result<(Option<GroupBy>, Arc<ReviewMeta>), Unavailable> {
        match (unit, &self.other) {
            (None, _) => Ok((self.startup_unit, self.startup.clone())),
            (Some(unit), _) if Some(unit) == self.startup_unit => {
                Ok((self.startup_unit, self.startup.clone()))
            }
            (Some(unit), Some(other)) if other.unit == unit => match &other.state {
                BuildState::Ready(meta) => Ok((Some(unit), meta.clone())),
                BuildState::Waiting | BuildState::Building | BuildState::Failed(_) => {
                    Err(Unavailable::NotReady)
                }
            },
            _ => Err(Unavailable::NoSuchUnit),
        }
    }

    pub(crate) fn groups(&self) -> impl Iterator<Item = &Group> {
        let other = self.other.as_ref().and_then(|other| match &other.state {
            BuildState::Ready(meta) => Some(meta),
            BuildState::Waiting | BuildState::Building | BuildState::Failed(_) => None,
        });
        std::iter::once(&self.startup)
            .chain(other)
            .flat_map(|meta| meta.groups.iter())
    }

    /// どちらかの単位にあるファイルと、そのグループの title。
    pub fn find_file(&self, id: &str) -> Option<(FileEntry, String)> {
        self.groups().find_map(|group| {
            group
                .files
                .iter()
                .find(|file| file.id == id)
                .map(|file| (file.clone(), group.title.clone()))
        })
    }

    /// ページに渡す単位の一覧。コミット範囲以外は空。
    pub fn units_json(&self) -> Value {
        let (Some(startup), Some(other)) = (self.startup_unit, &self.other) else {
            return json!([]);
        };
        let (state, error) = match &other.state {
            BuildState::Waiting | BuildState::Building => ("building", None),
            BuildState::Ready(_) => ("ready", None),
            BuildState::Failed(reason) => ("failed", Some(reason.clone())),
        };
        json!([
            { "unit": startup.as_str(), "state": "ready", "error": null },
            { "unit": other.unit.as_str(), "state": state, "error": error },
        ])
    }
}

/// 最初の api/review の後に、もう片方の単位を作り始める。既に始めていれば何もしない。
pub(crate) fn start_if_waiting(state: &Arc<AppState>) {
    let (generation, source) = {
        let mut review = state.review.write().expect("review lock poisoned");
        let Some(other) = review.other.as_mut() else {
            return;
        };
        if !matches!(other.state, BuildState::Waiting) {
            return;
        }
        other.state = BuildState::Building;
        // 別の一覧要求が初回の単位も作り始めないよう、両方を更新してからロックを放す。
        with_initial_other(state, other.generation, |initial| {
            initial.state = BuildState::Building
        });
        (other.generation, state.sources.current())
    };
    spawn_build(state.clone(), source, generation);
}

/// 失敗した単位を作り直す。失敗していなければ false。
pub(crate) fn retry(state: &Arc<AppState>, unit: GroupBy) -> bool {
    let (generation, source) = {
        let mut review = state.review.write().expect("review lock poisoned");
        let Some(other) = review.other.as_mut() else {
            return false;
        };
        if other.unit != unit || !matches!(other.state, BuildState::Failed(_)) {
            return false;
        }
        other.state = BuildState::Building;
        (other.generation, state.sources.current())
    };
    let _ = state.events.send(Event::Unit);
    spawn_build(state.clone(), source, generation);
    true
}

fn spawn_build(state: Arc<AppState>, source: Arc<dyn ReviewSource>, generation: u128) {
    tokio::spawn(async move {
        let unit = {
            let review = state.review.read().expect("review lock poisoned");
            match review.other.as_ref() {
                Some(other) => other.unit,
                None => return,
            }
        };
        let result = tokio::task::spawn_blocking(move || source.review_unit(unit)).await;
        let _gate = state.persist.lock().expect("persist poisoned");
        if *state.stopping.shutdown.borrow() {
            state
                .initial_review
                .lock()
                .expect("initial review poisoned")
                .take();
            return;
        }
        let built = match result {
            Ok(Ok(meta)) => BuildState::Ready(Arc::new(meta)),
            Ok(Err(error)) => BuildState::Failed(error.to_string()),
            Err(error) => BuildState::Failed(error.to_string()),
        };
        with_initial_other(&state, generation, |other| other.state = built.clone());
        crate::freeze::start_if_ready(&state);
        {
            let mut review = state.review.write().expect("review lock poisoned");
            let Some(other) = review.other.as_mut() else {
                return;
            };
            if other.generation == generation {
                other.state = built;
            }
        }
        let _ = state.events.send(Event::Unit);
    });
}

pub(crate) fn start_initial_if_waiting(state: &Arc<AppState>) {
    let work = {
        let mut initial = state
            .initial_review
            .lock()
            .expect("initial review poisoned");
        initial.as_mut().and_then(|initial| {
            initial
                .other
                .as_mut()
                .filter(|other| matches!(other.state, BuildState::Waiting))
                .map(|other| {
                    other.state = BuildState::Building;
                    (initial.source.clone(), other.generation)
                })
        })
    };
    if let Some((source, generation)) = work {
        spawn_build(state.clone(), source, generation);
    }
}

pub(crate) async fn refresh(state: &Arc<AppState>) -> Result<(), crate::ServerError> {
    let _refresh = state.refresh.lock().await;
    let sources = state.sources.clone();
    let source = tokio::task::spawn_blocking(move || sources.prepare())
        .await
        .map_err(|e| crate::ServerError::Stopped(e.to_string()))?
        .map_err(crate::ServerError::Source)?;
    let prepared = source.clone();
    let startup = tokio::task::spawn_blocking(move || prepared.review())
        .await
        .map_err(|e| crate::ServerError::Stopped(e.to_string()))?
        .map_err(crate::ServerError::Source)?;
    let other = {
        state
            .review
            .read()
            .expect("review lock poisoned")
            .other
            .clone()
    };
    let other_meta = if let Some(other) = &other
        && matches!(other.state, BuildState::Ready(_))
    {
        let prepared = source.clone();
        let unit = other.unit;
        Some(Arc::new(
            tokio::task::spawn_blocking(move || prepared.review_unit(unit))
                .await
                .map_err(|e| crate::ServerError::Stopped(e.to_string()))?
                .map_err(crate::ServerError::Source)?,
        ))
    } else {
        None
    };
    // 版の保存と、公開・単位の状態の書き換えは門を持ったまま続けて行う。保存は書き込みを含むので、
    // 門ごと blocking pool で走らせる。もう片方の単位の作り直しと知らせも同じ処理の中で行い、
    // 要求が途中で切られても、状態を変えたのに作り直しが始まらないことが無いようにする。
    let state = state.clone();
    crate::session::blocking(move || {
        let start_build = {
            let _gate = state.persist.lock().expect("persist poisoned");
            if state.stopping.is_closing() {
                return Err(crate::ServerError::Stopped("the review is stopping".into()));
            }
            // 保存の間は一覧とセッションのロックを持たず、ファイルや一覧の要求は前の世代で答える。
            // 表示の版を書き換えるのは門を持つ処理だけなので、門を持つ間は次の版が古くならない。
            let (display, snapshot) = {
                let session = state.session.lock().expect("session poisoned");
                let display = session
                    .state
                    .display
                    .as_ref()
                    .expect("initial display assigned")
                    .next(&state.display_id)
                    .map_err(|e| crate::ServerError::Stopped(e.to_string()))?;
                let mut snapshot = session.snapshot();
                snapshot.display = Some(display.clone());
                (display, snapshot)
            };
            let generation = display.issued;
            if let Some(sink) = &state.session_sink {
                sink.save_issued_state(snapshot)
                    .map_err(crate::ServerError::Session)?;
            }
            // 保存の間に門を通らずに入った変更（見た・折りたたみ）はセッションに残し、表示の版
            // だけを差し替える。その変更は自分の保存で門を待ち、この後に書く。
            let mut review = state.review.write().expect("review lock poisoned");
            let mut session = state.session.lock().expect("session poisoned");
            state.sources.publish(source.clone());
            review.startup = Arc::new(startup);
            review.code_error = None;
            let mut start = false;
            if let Some(current) = review.other.as_mut() {
                current.generation = generation;
                current.state = if let Some(meta) = other_meta {
                    BuildState::Ready(meta)
                } else {
                    start = true;
                    BuildState::Building
                };
            }
            session.state.display = Some(display);
            start.then_some(generation)
        };
        if let Some(generation) = start_build {
            spawn_build(state.clone(), source, generation);
        }
        let _ = state.events.send(Event::Unit);
        Ok(())
    })
    .await
    .map_err(|e| crate::ServerError::Stopped(e.to_string()))?
}

/// 凍結の入力がまだ同じ世代の単位を待っていれば、その単位の状態を変える。
fn with_initial_other(state: &AppState, generation: u128, change: impl FnOnce(&mut OtherUnit)) {
    let mut initial = state
        .initial_review
        .lock()
        .expect("initial review poisoned");
    if let Some(initial) = initial.as_mut()
        && let Some(other) = initial.other.as_mut()
        && other.generation == generation
    {
        change(other);
    }
}
