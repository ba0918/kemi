//! submit・保留・実行時エラーでの後始末と終了コード。

use crate::report::{self, fail, warn};
use kemi_core::domain::submit::Verdict;
use kemi_server::{ServeControl, ServeOutcome, StoredSession, SuspendOutcome};
use std::sync::Arc;

/// 保留で待っている kemi wait に理由を返すのに待つ上限。返し終えればすぐ終わる。
const SUSPEND_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// 復元できるセッションが残るときだけ、機械が読む 1 行を stderr に出す（R-SESSION）。
fn print_resume_hint(stored_session: Option<&StoredSession>) {
    if let Some(stored_session) = stored_session
        && let Some(id) = stored_session.resumable_id()
    {
        eprintln!("{}", report::resume_line(&id));
    }
}

/// 保留の合図。unix は SIGINT と SIGTERM で、受け口を作った後に届いた合図は失わない。
/// ほかは Ctrl+C。
pub(super) struct Interrupts {
    #[cfg(unix)]
    signals: (tokio::signal::unix::Signal, tokio::signal::unix::Signal),
}

impl Interrupts {
    pub(super) fn install() -> Self {
        Interrupts {
            #[cfg(unix)]
            signals: {
                use tokio::signal::unix::{SignalKind, signal};
                (
                    signal(SignalKind::interrupt()).expect("install the SIGINT handler"),
                    signal(SignalKind::terminate()).expect("install the SIGTERM handler"),
                )
            },
        }
    }

    pub(super) async fn recv(&mut self) {
        #[cfg(unix)]
        tokio::select! {
            _ = self.signals.0.recv() => {}
            _ = self.signals.1.recv() => {}
        }
        #[cfg(not(unix))]
        {
            let _ = tokio::signal::ctrl_c().await;
        }
    }
}

/// レビューの終わり方。
pub(super) enum Ending {
    /// サーバが止まった（submit か、サーバの中の実行時エラー）。
    Stopped(Result<ServeOutcome, kemi_server::ServerError>),
    /// サーバの外の実行時エラー（起動時の説明を保存した後に、つなぎ先を書けないなど）。
    Failed(String),
    /// SIGINT / SIGTERM による保留。
    Interrupted,
}

/// 終わり方を stdout・セッションの片付け・終了コードにする。
pub(super) async fn finish_review(
    ending: Ending,
    stored_session: Option<Arc<StoredSession>>,
    control: &ServeControl,
    mut serving: tokio::task::JoinHandle<Result<ServeOutcome, kemi_server::ServerError>>,
) -> ! {
    match ending {
        Ending::Stopped(Ok(ServeOutcome::Submitted(document))) => finish_submitted(document),
        Ending::Stopped(Err(error)) => {
            fail_keeping_session(&error.to_string(), stored_session.as_deref())
        }
        Ending::Failed(message) => {
            serving.abort();
            fail_keeping_session(&message, stored_session.as_deref());
        }
        Ending::Interrupted => {
            let (submitted, waiting) = match control.suspend() {
                SuspendOutcome::Submitted { document, waiting } => (Some(document), waiting),
                SuspendOutcome::Suspended { waiting } => (None, waiting),
            };
            // submit と保留のどちらでも、待っている kemi wait の応答を返し終えるまで待つ。
            let joined = if waiting
                && let Ok(joined) = tokio::time::timeout(SUSPEND_GRACE, &mut serving).await
            {
                joined
            } else {
                // サーバの状態がセッションを握ったままだと、下の drop でロックを解放できない。
                serving.abort();
                serving.await
            };
            // stop が既に取り出されていても、abort より先に完了した submit の結果は残る。
            if let Ok(Ok(ServeOutcome::Submitted(document))) = joined {
                finish_submitted(document);
            }
            if let Some(document) = submitted {
                finish_submitted(document);
            }
            // 片付けた後のセッションは `<id>.files/` に書かない。abort しても接続ごとの
            // タスクは止まらず、処理中のスナップショットや画像が後から届くことがあるが、
            // それは書かれず、消した `<id>.files/` は作り直されない。
            close_suspended(stored_session.as_deref());
            print_resume_hint(stored_session.as_deref());
            drop(stored_session);
            std::process::exit(report::INTERRUPTED);
        }
    }
}

/// 実行時エラーで終わる。保留と同じくセッションを片付け、復元できるセッションが残るなら
/// 案内を出す（R-SESSION）。
fn fail_keeping_session(message: &str, stored_session: Option<&StoredSession>) -> ! {
    close_suspended(stored_session);
    print_resume_hint(stored_session);
    fail(message);
}

fn finish_submitted(document: serde_json::Value) -> ! {
    match serde_json::to_string(&document) {
        Ok(json) => report::write_stdout(&format!("{json}\n")),
        Err(error) => fail(&format!("cannot build the submit JSON: {error}")),
    }
    let code = document
        .get("verdict")
        .and_then(|value| value.as_str())
        .and_then(Verdict::parse)
        .map_or(report::ERROR, Verdict::exit_code);
    std::process::exit(code);
}

/// 保留か実行時エラーで終わるとき、会話の無い `--live` のセッションの `<id>.files/` を消す
/// （R-PAGE-SESSION）。失敗は警告だけにする（R-SESSION）。
fn close_suspended(stored_session: Option<&StoredSession>) {
    if let Some(stored_session) = stored_session
        && let Err(error) = stored_session.close_suspended()
    {
        warn(&format!("could not remove the session files: {error}"));
    }
}
