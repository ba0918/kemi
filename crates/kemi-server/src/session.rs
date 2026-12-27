//! セッション状態（R-SERVE）とセッションへの保存（R-SESSION）。
//! コメント、見た、折りたたみ、解決、返信、発言、往復の続きをメモリに持ち、変更のたびに
//! 保存先へも書く。

use std::sync::Arc;

use kemi_core::domain::review::FileEntry;
use kemi_core::session::SessionState;

use crate::{AppState, Notice};

#[derive(Default, Clone)]
pub struct Session {
    pub state: SessionState,
    /// `channel.events` からこれまでに外した起きたことの数。`kemi wait` の受け取りの
    /// 知らせ（何件目まで受け取ったか）を、重なっても二度外さないための起点。メモリだけに
    /// 置き、復元では 0 から数え直す（それより前の知らせは止まったサーバへのもので届かない）。
    pub received: u64,
}

impl Session {
    /// 保存された状態から読み戻す。
    pub fn from_state(state: SessionState) -> Self {
        Session {
            state: state.prepare_for_restore(),
            received: 0,
        }
    }

    /// 保存する状態の写し。
    pub(crate) fn snapshot(&self) -> SessionState {
        self.state.clone()
    }

    /// ファイルを畳むか。明示の設定が無ければ、ノイズのファイルを畳む（R-VIEW）。
    pub(crate) fn collapsed(&self, file: &FileEntry) -> bool {
        self.state
            .collapsed
            .get(&file.id)
            .copied()
            .unwrap_or(file.noise)
    }
}

/// 今の状態を保存先へ書く。失敗は警告だけで、レビューは終わらせない（R-SESSION）。
/// 書き込みは blocking pool で行い、終わるまで待つ（返った時には保存を終えている）。
pub(crate) async fn persist(state: &Arc<AppState>) {
    if state.session_sink.is_none() {
        return;
    }
    let state = Arc::clone(state);
    // ランタイムが止まる途中で取り消されたときは、保存できたかを返す相手もいない。
    let _ = blocking(move || persist_now(&state)).await;
}

/// [`persist`] の本体。門とスナップショットはここで取るので、門を待った順にあとの状態を書く。
/// 門を待つので、blocking pool の上の処理から呼ぶ。呼ぶ側はセッションのロックを離してから来る。
pub(crate) fn persist_now(state: &AppState) {
    let Some(sink) = &state.session_sink else {
        return;
    };
    // スナップショットと保存を 1 つずつ進め、遅い保存が新しい状態を上書きしないように
    // する。登録ページと画面が保持する説明の版も守るため、セッション mutex より広い
    // 範囲を守る。呼び出し側はセッション mutex を離してから来るので、ロックは persist →
    // session の一方向に保たれる。
    let _persist = state.persist.lock().expect("persist poisoned");
    let snapshot = state.session.lock().expect("session poisoned").snapshot();
    if let Err(error) = sink.save_state(snapshot) {
        state.notices.notify(Notice::SessionNotSaved(error));
    }
}

/// 要求が途中で切られても、最後まで走らせる。保存を待つ await で要求ごと落とされると、保存の
/// 後の知らせ（画面への通知、エージェントの待ちの起こし）が出ないので、そうした処理を包む。
/// 処理の中の panic は呼び出し側でそのまま起こし直す。取り消し（ランタイムの停止）だけを Err で返す。
pub(crate) async fn to_completion<T: Send + 'static>(
    work: impl std::future::Future<Output = T> + Send + 'static,
) -> Result<T, tokio::task::JoinError> {
    match tokio::spawn(work).await {
        Ok(value) => Ok(value),
        Err(error) => match error.try_into_panic() {
            Ok(payload) => std::panic::resume_unwind(payload),
            Err(error) => Err(error),
        },
    }
}

/// 保存先への書き込みを含む同期の処理を blocking pool で走らせ、終わるまで待つ。保存の門と
/// セッションの std mutex を待つ間も、ランタイムのワーカーをふさがない。処理の中の panic は
/// 呼び出し側でそのまま起こし直す。取り消し（ランタイムの停止）だけを Err で返す。
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, tokio::task::JoinError> {
    match tokio::task::spawn_blocking(work).await {
        Ok(value) => Ok(value),
        Err(error) => match error.try_into_panic() {
            Ok(payload) => std::panic::resume_unwind(payload),
            Err(error) => Err(error),
        },
    }
}

/// submit の確定後にセッションを消す。結果ファイルの保存に失敗していても消す（R-SESSION）。
pub(crate) fn delete_stored(state: &AppState) {
    let Some(sink) = &state.session_sink else {
        return;
    };
    if let Err(error) = sink.delete() {
        state.notices.notify(Notice::SessionNotDeleted(error));
    }
}
