use super::*;

#[cfg(target_os = "linux")]
#[path = "../support/inotify.rs"]
mod inotify;
#[path = "../support/watcher.rs"]
mod watcher;

/// kemi が監視を作れなかったときの stderr の行の頭。文言は `src/notice.rs` のテストが固定する。
const UNAVAILABLE_LINE: &str = "kemi: cannot watch for changes";

// ---- 見張りの通知（R-LIVE） ----

/// `api/events` の SSE を読み、`update` を数える。
struct Updates {
    #[cfg(target_os = "linux")]
    _slot: tokio::sync::SemaphorePermit<'static>,
    #[cfg(target_os = "linux")]
    pid: u32,
    response: reqwest::Response,
    buffer: String,
    /// kemi の stderr に届いた分。
    stderr: process::Received,
}

impl Updates {
    async fn start(dir: &TempDir) -> (Kemi, Self) {
        #[cfg(target_os = "linux")]
        let slot = inotify::acquire().await;
        let kemi = Kemi::spawn(&dir.path, &["--worktree", "--no-open", "--port", "0"]);
        let response = open_events(&kemi.url).await;
        assert_eq!(response.status(), 200);
        let updates = Updates {
            #[cfg(target_os = "linux")]
            _slot: slot,
            #[cfg(target_os = "linux")]
            pid: kemi.child.id(),
            response,
            buffer: String::new(),
            stderr: kemi.stderr.received(),
        };
        (kemi, updates)
    }

    /// `within` のあいだに届いた `update` の数。
    async fn count(&mut self, within: std::time::Duration) -> usize {
        let deadline = tokio::time::Instant::now() + within;
        let mut count = 0;
        loop {
            count += self.drain();
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return count;
            }
            match tokio::time::timeout(remaining, self.response.chunk()).await {
                Ok(Ok(Some(chunk))) => self.buffer.push_str(&String::from_utf8_lossy(&chunk)),
                Ok(Ok(None) | Err(_)) | Err(_) => return count,
            }
        }
    }

    fn drain(&mut self) -> usize {
        let needle = "event: update";
        let mut count = 0;
        while let Some(index) = self.buffer.find(needle) {
            count += 1;
            self.buffer.drain(..index + needle.len());
        }
        count
    }

    /// `update` が届くまで `change` を繰り返す。見張りの登録（変化の後の登録し直しも）は
    /// 裏で進むので、登録の前の書き込みは取りこぼしうる。届いたら、続く通知が静まるまで待つ。
    async fn after_repeating(&mut self, mut change: impl FnMut(usize)) -> bool {
        for attempt in 0..30 {
            self.fail_if_unwatched();
            change(attempt);
            if self.count(std::time::Duration::from_millis(1000)).await > 0 {
                self.settle(std::time::Duration::from_millis(800)).await;
                return true;
            }
        }
        self.fail_if_unwatched();
        #[cfg(target_os = "linux")]
        inotify::report_timeout(self.pid);
        false
    }

    /// kemi が監視を作れなかったと stderr に出していたら、その行で落とす。
    fn fail_if_unwatched(&self) {
        let stderr = self.stderr.text();
        if let Some(line) = stderr
            .lines()
            .find(|line| line.starts_with(UNAVAILABLE_LINE))
        {
            watcher::fail_unavailable(line);
        }
    }

    /// `quiet` のあいだ `update` が届かなくなるまで待つ。通知が止まらない退行でテストが
    /// 止まり続けないよう、全体に期限を設け、過ぎたら受けた数を出して落とす。
    async fn settle(&mut self, quiet: std::time::Duration) {
        const LIMIT: std::time::Duration = std::time::Duration::from_secs(20);
        let deadline = tokio::time::Instant::now() + LIMIT;
        let mut received = 0;
        loop {
            let count = self.count(quiet).await;
            if count == 0 {
                return;
            }
            received += count;
            assert!(
                tokio::time::Instant::now() < deadline,
                "updates kept coming for {LIMIT:?} ({received} received)"
            );
        }
    }
}

/// 差分のファイルを変えて `update` が届くのを確かめてから submit し、レビューの間に stderr に
/// 出た行をすべて返す。
#[cfg(target_os = "linux")]
async fn stderr_of_a_review_that_sees_an_update(dir: &TempDir) -> Vec<String> {
    let (mut kemi, mut updates) = Updates::start(dir).await;

    let updated = updates
        .after_repeating(|attempt| dir.write("a.txt", &format!("a3 {attempt}\n")))
        .await;
    assert!(updated, "changing a file in the diff sent no update");

    let response = kemi
        .post("api/submit", serde_json::json!({"verdict": "approved"}))
        .await;
    assert_eq!(response.status(), 200);
    drop(updates);
    let mut lines = kemi.preamble.clone();
    for line in kemi.stderr.by_ref().lines() {
        lines.push(line.unwrap());
    }
    let (status, _) = kemi.wait();
    assert_eq!(status.code(), Some(0));
    lines
}

#[tokio::test]
async fn worktree_change_to_a_file_outside_the_startup_diff_sends_update() {
    let dir = TempDir::new();
    worktree_with_an_unchanged_file(&dir);
    let (kemi, mut updates) = Updates::start(&dir).await;

    let updated = updates
        .after_repeating(|attempt| dir.write("b.txt", &format!("b2 {attempt}\n")))
        .await;

    assert!(
        updated,
        "changing a tracked file outside the diff sent no update"
    );
    assert!(review_paths(&kemi).await.contains(&"b.txt".to_string()));
    kemi.kill();
}

#[tokio::test]
async fn worktree_new_file_sends_update() {
    let dir = TempDir::new();
    worktree_with_an_unchanged_file(&dir);
    let (kemi, mut updates) = Updates::start(&dir).await;

    let updated = updates
        .after_repeating(|attempt| dir.write("new.txt", &format!("new {attempt}\n")))
        .await;

    assert!(updated, "creating a file sent no update");
    assert!(review_paths(&kemi).await.contains(&"new.txt".to_string()));
    kemi.kill();
}

#[tokio::test]
async fn worktree_change_in_a_directory_created_while_watching_sends_update() {
    let dir = TempDir::new();
    worktree_with_an_unchanged_file(&dir);
    let (kemi, mut updates) = Updates::start(&dir).await;
    assert!(
        updates
            .after_repeating(|attempt| dir.write("b.txt", &format!("b2 {attempt}\n")))
            .await
    );
    std::fs::create_dir_all(dir.path.join("fresh/inner")).unwrap();
    // 前の変化の通知が残っていると、次の書き込みを見ずに通ってしまう。
    updates.settle(std::time::Duration::from_millis(1500)).await;

    let updated = updates
        .after_repeating(|attempt| dir.write("fresh/inner/c.txt", &format!("c {attempt}\n")))
        .await;

    assert!(updated, "a change in a new directory sent no update");
    kemi.kill();
}

#[tokio::test]
async fn worktree_change_under_a_directory_renamed_away_and_back_sends_update() {
    let dir = TempDir::new();
    worktree_with_an_unchanged_file(&dir);
    std::fs::create_dir_all(dir.path.join("moved/inner")).unwrap();
    let (kemi, mut updates) = Updates::start(&dir).await;
    assert!(
        updates
            .after_repeating(|attempt| dir.write("b.txt", &format!("b2 {attempt}\n")))
            .await
    );
    std::fs::rename(dir.path.join("moved"), dir.path.join("away")).unwrap();
    std::fs::rename(dir.path.join("away"), dir.path.join("moved")).unwrap();
    // 前の変化の通知が残っていると、次の書き込みを見ずに通ってしまう。
    updates.settle(std::time::Duration::from_millis(1500)).await;

    let updated = updates
        .after_repeating(|attempt| dir.write("moved/inner/c.txt", &format!("c {attempt}\n")))
        .await;

    assert!(
        updated,
        "a change under a directory renamed back sent no update"
    );
    kemi.kill();
}

#[tokio::test]
async fn worktree_change_in_a_directory_no_longer_ignored_by_gitignore_sends_update() {
    let dir = TempDir::new();
    worktree_with_an_unchanged_file(&dir);
    let (kemi, mut updates) = Updates::start(&dir).await;
    assert!(
        updates
            .after_repeating(|attempt| dir.write("b.txt", &format!("b2 {attempt}\n")))
            .await
    );
    dir.write(".gitignore", "*.log\n");
    // 前の変化の通知が残っていると、次の書き込みを見ずに通ってしまう。
    updates.settle(std::time::Duration::from_millis(1500)).await;

    let updated = updates
        .after_repeating(|attempt| dir.write("build/new.txt", &format!("n {attempt}\n")))
        .await;

    assert!(
        updated,
        "a change in a directory .gitignore stopped ignoring sent no update"
    );
    kemi.kill();
}

#[tokio::test]
async fn worktree_change_in_a_directory_no_longer_ignored_by_info_exclude_sends_update() {
    let dir = TempDir::new();
    worktree_with_an_unchanged_file(&dir);
    dir.write(".git/info/exclude", "scratch/\n");
    dir.write("scratch/old.txt", "o\n");
    let (kemi, mut updates) = Updates::start(&dir).await;
    assert!(
        updates
            .after_repeating(|attempt| dir.write("b.txt", &format!("b2 {attempt}\n")))
            .await
    );
    dir.write(".git/info/exclude", "");
    // 前の変化の通知が残っていると、次の書き込みを見ずに通ってしまう。
    updates.settle(std::time::Duration::from_millis(1500)).await;

    let updated = updates
        .after_repeating(|attempt| dir.write("scratch/new.txt", &format!("n {attempt}\n")))
        .await;

    assert!(
        updated,
        "a change in a directory info/exclude stopped ignoring sent no update"
    );
    kemi.kill();
}

#[tokio::test]
async fn worktree_writes_to_ignored_paths_and_dot_git_send_no_update() {
    let dir = TempDir::new();
    worktree_with_an_unchanged_file(&dir);
    let (kemi, mut updates) = Updates::start(&dir).await;
    // 見張りが登録し終わったことを、見張る側への変更で確かめてから書く。
    assert!(
        updates
            .after_repeating(|attempt| dir.write("b.txt", &format!("b2 {attempt}\n")))
            .await
    );

    for round in 0..5 {
        dir.write("build/out.o", &format!("o {round}\n"));
        dir.write("build/deep/x.o", &format!("x {round}\n"));
        dir.write("debug.log", &format!("log {round}\n"));
        dir.write(".git/kemi-e2e.txt", &format!("git {round}\n"));
    }

    assert_eq!(
        updates.count(std::time::Duration::from_millis(1500)).await,
        0,
        "writes to ignored paths or .git sent an update"
    );
    kemi.kill();
}

#[tokio::test]
async fn worktree_watch_lets_a_directory_in_the_work_tree_be_renamed_and_removed() {
    let dir = TempDir::new();
    worktree_with_an_unchanged_file(&dir);
    // 差分のファイルと、変わっていない追跡済みのファイルを両方持つディレクトリ。
    dir.write("sub/inner/changed.txt", "c1\n");
    dir.write("sub/inner/same.txt", "s1\n");
    git(&dir.path, &["add", "sub"]);
    git(&dir.path, &["commit", "-q", "-m", "sub"]);
    dir.write("sub/inner/changed.txt", "c2\n");
    let (kemi, mut updates) = Updates::start(&dir).await;
    // 見張りが登録し終わったことを、そのディレクトリの中への変更で確かめてから動かす。
    assert!(
        updates
            .after_repeating(|attempt| dir.write("sub/inner/same.txt", &format!("s2 {attempt}\n")))
            .await
    );

    std::fs::rename(dir.path.join("sub"), dir.path.join("moved"))
        .expect("renaming a directory in the work tree while watching");
    std::fs::remove_dir_all(dir.path.join("moved"))
        .expect("removing a directory in the work tree while watching");

    assert!(!review_paths(&kemi).await.is_empty());
    kemi.kill();
}

// 上限は Linux だけ（macOS と Windows は根の再帰の見張り 1 つで、ディレクトリを数えない）。
#[cfg(target_os = "linux")]
#[tokio::test]
async fn worktree_over_the_directory_limit_watches_only_the_diff_and_says_so_once() {
    let within = TempDir::new();
    worktree_with_an_unchanged_file(&within);
    let over = TempDir::new();
    worktree_with_an_unchanged_file(&over);
    for index in 0..10_001 {
        std::fs::create_dir_all(over.path.join(format!("many/d{index}"))).unwrap();
    }

    let usual = stderr_of_a_review_that_sees_an_update(&within).await;
    let fallen_back = stderr_of_a_review_that_sees_an_update(&over).await;

    // 文言は契約ではないので、上限の内側のレビューより 1 行だけ多いことで確かめる。
    assert_eq!(
        fallen_back.len(),
        usual.len() + 1,
        "within the limit: {usual:?}, over the limit: {fallen_back:?}"
    );
}
