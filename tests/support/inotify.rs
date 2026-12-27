//! Linux の監視テストは、同じユーザーのほかのプロセスと inotify の上限を共有する。通知を待つ検査の
//! 同時実行を絞り、通知が届かずに時間切れになったときは、上限の確認に使う数を出す。

use tokio::sync::{Semaphore, SemaphorePermit};

// 監視を必要とするテストだけが、サーバの起動前から終了まで枠を持つ。
pub async fn acquire() -> SemaphorePermit<'static> {
    static SLOTS: Semaphore = Semaphore::const_new(2);
    SLOTS
        .acquire()
        .await
        .expect("the semaphore is never closed")
}

pub fn report_timeout(pid: u32) {
    // 失敗後に新しく監視を作っても、その時点ではほかのテストが枠を返していることがある。
    let descriptors = std::fs::read_dir(format!("/proc/{pid}/fd"))
        .map(|fds| {
            fds.filter_map(|entry| entry.and_then(|fd| std::fs::read_link(fd.path())).ok())
                .filter(|path| path == std::path::Path::new("anon_inode:inotify"))
                .count()
                .to_string()
        })
        .unwrap_or_else(|_| "unknown".to_string());
    eprintln!(
        "inotify descriptors in pid {pid}: {descriptors}. Check fs.inotify.max_user_instances, fs.inotify.max_user_watches and the open file limit"
    );
}
