use super::*;

#[cfg(target_os = "linux")]
#[path = "../../../../tests/support/inotify.rs"]
mod inotify;
#[path = "../../../../tests/support/watcher.rs"]
mod watcher;

struct SseStream {
    #[cfg(target_os = "linux")]
    _slot: tokio::sync::SemaphorePermit<'static>,
    stream: tokio::net::TcpStream,
    buffer: String,
    notices: Arc<RecordingNotices>,
}

impl SseStream {
    async fn start(source: Arc<dyn ReviewSource>) -> (TestServer, Self) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        #[cfg(target_os = "linux")]
        let slot = inotify::acquire().await;
        let server = TestServer::start_source(source).await;
        let port = server.port;
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        let request = format!(
            "GET /s/test-token/api/events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: text/event-stream\r\nConnection: keep-alive\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut sse = SseStream {
            #[cfg(target_os = "linux")]
            _slot: slot,
            stream,
            buffer: String::new(),
            notices: server.notices.clone(),
        };
        let mut chunk = [0u8; 2048];
        let read = tokio::time::timeout(WAIT_LIMIT, sse.stream.read(&mut chunk))
            .await
            .unwrap()
            .unwrap();
        sse.buffer
            .push_str(&String::from_utf8_lossy(&chunk[..read]));
        (server, sse)
    }

    async fn next_update(&mut self, timeout: Duration) -> bool {
        use tokio::io::AsyncReadExt;

        let deadline = Instant::now() + timeout;
        loop {
            if self.drain_updates() > 0 {
                return true;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            let mut chunk = [0u8; 2048];
            match tokio::time::timeout(remaining, self.stream.read(&mut chunk)).await {
                Ok(Ok(0)) | Err(_) | Ok(Err(_)) => return false,
                Ok(Ok(read)) => self
                    .buffer
                    .push_str(&String::from_utf8_lossy(&chunk[..read])),
            }
        }
    }

    async fn count_updates(&mut self, duration: Duration) -> usize {
        use tokio::io::AsyncReadExt;

        let deadline = Instant::now() + duration;
        let mut count = self.drain_updates();
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return count;
            }
            let mut chunk = [0u8; 2048];
            match tokio::time::timeout(remaining, self.stream.read(&mut chunk)).await {
                Ok(Ok(0)) | Err(_) | Ok(Err(_)) => return count,
                Ok(Ok(read)) => {
                    self.buffer
                        .push_str(&String::from_utf8_lossy(&chunk[..read]));
                    count += self.drain_updates();
                }
            }
        }
    }

    /// 見張りが効くまで、`touch` で見張られているものを書き換えては update を待つ。見張りの
    /// 登録は別スレッドで行われ、終わった合図が無いので、update が届いたことで登録を観測する。
    /// 書き換えては debounce（500 ms）より十分長く待ち、届かなかったときだけ書き換え直す
    /// （間を詰めると debounce が延び続けて update が出ない）。書き換え直したときは、前の
    /// 書き換えの update が遅れて後から届きうる。後に続く「通知しない」の検査に紛れ込まない
    /// よう、debounce と余裕の分だけ読み捨ててから戻る。1 回目で届いたときは待たない。
    async fn until_watched(&mut self, mut touch: impl FnMut(u32)) {
        let deadline = Instant::now() + WAIT_LIMIT;
        for round in 1.. {
            self.fail_if_unwatched();
            touch(round);
            if self.next_update(Duration::from_secs(2)).await {
                if round > 1 {
                    self.count_updates(Duration::from_secs(2)).await;
                }
                return;
            }
            if Instant::now() >= deadline {
                self.fail_if_unwatched();
                #[cfg(target_os = "linux")]
                inotify::report_timeout(std::process::id());
                panic!("no update event within {WAIT_LIMIT:?}");
            }
        }
    }

    /// サーバが監視を作れなかったと知らせていたら、その知らせで落とす。
    fn fail_if_unwatched(&self) {
        let notices = self.notices.notices.lock().unwrap();
        if let Some(notice) = notices
            .iter()
            .find(|notice| matches!(notice, Notice::ChangesNotWatched { .. }))
        {
            watcher::fail_unavailable(&format!("{notice:?}"));
        }
    }

    fn drain_updates(&mut self) -> usize {
        let needle = "event: update";
        let mut count = 0;
        while let Some(index) = self.buffer.find(needle) {
            count += 1;
            self.buffer.drain(..index + needle.len());
        }
        count
    }
}

#[tokio::test]
async fn live_worktree_change_sends_update() {
    let repo = TempRepo::new();
    repo.write("a.txt", "one\n");
    repo.commit("base");
    repo.write("a.txt", "initial change\n");
    let source = Arc::new(GitSource::new(repo.path.clone(), GitMode::Worktree));
    let (server, mut sse) = SseStream::start(source).await;
    sse.until_watched(|round| repo.write("a.txt", &format!("two {round}\n")))
        .await;

    server.stop();
}

#[tokio::test]
async fn live_manifest_path_change_sends_update() {
    let dir = TempRepo::new();
    dir.write("old.txt", "one\n");
    dir.write("new.txt", "one\n");
    let json =
        r#"{"groups":[{"diffs":[{"path":"a.txt","old_path":"old.txt","new_path":"new.txt"}]}]}"#;
    let source = Arc::new(ManifestSource::from_json(json, &dir.path).unwrap());
    let (server, mut sse) = SseStream::start(source).await;
    sse.until_watched(|round| dir.write("new.txt", &format!("two {round}\n")))
        .await;

    server.stop();
}

#[tokio::test]
async fn live_ref_change_sends_update_and_other_git_writes_are_ignored() {
    let repo = TempRepo::new();
    repo.write("a.txt", "one\n");
    let base = repo.commit("base");
    let source = Arc::new(GitSource::new(
        repo.path.clone(),
        GitMode::Range {
            from: base,
            to: "HEAD".to_string(),
            group_by: GroupBy::Commit,
        },
    ));
    let (server, mut sse) = SseStream::start(source).await;
    // 対象の ref を進めて、見張りが効いてから確かめる（効く前なら何も確かめずに通る）。
    sse.until_watched(|round| {
        repo.write("probe.txt", &format!("{round}\n"));
        repo.commit(&format!("probe {round}"));
    })
    .await;

    // `--to`（HEAD）以外の ref、たとえば別ブランチの更新は監視対象ではない。
    repo.git(&["branch", "other"]);
    assert_eq!(
        sse.count_updates(Duration::from_millis(1000)).await,
        0,
        "another branch ref sent an event"
    );

    // `.git` の他の書き込みも監視対象ではない。
    std::fs::write(repo.path.join(".git/not-a-ref.txt"), "x").unwrap();
    assert_eq!(
        sse.count_updates(Duration::from_millis(1000)).await,
        0,
        "unrelated .git write sent an event"
    );

    // 対象の ref が進めば通知する。
    repo.write("b.txt", "two\n");
    repo.commit("second");
    assert!(
        sse.next_update(WAIT_LIMIT).await,
        "no update event for the new commit"
    );

    server.stop();
}

#[tokio::test]
async fn live_worktree_read_does_not_send_update() {
    let repo = TempRepo::new();
    repo.write("a.txt", "one\n");
    repo.commit("base");
    repo.write("a.txt", "initial change\n");
    let source = Arc::new(GitSource::new(repo.path.clone(), GitMode::Worktree));
    let (server, mut sse) = SseStream::start(source).await;
    // 見張りが効いてから確かめる（効く前なら何も確かめずに通る）。
    sse.until_watched(|round| repo.write("a.txt", &format!("change {round}\n")))
        .await;
    // api/review はファイルを読む。読み取り（Access）は更新ではない。
    let response = http()
        .get(format!(
            "http://127.0.0.1:{}/s/test-token/api/review",
            server.port
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let _ = response.text().await.unwrap();

    assert!(
        !sse.next_update(Duration::from_millis(700)).await,
        "read-only access must not send an update"
    );
    server.stop();
}

#[tokio::test]
async fn live_rewritten_history_comment_outdated_with_original_group() {
    let (repo, base) = range_repo();
    let server = TestServer::start_source(Arc::new(range_source(
        &repo,
        &base,
        "HEAD",
        GroupBy::Commit,
    )))
    .await;
    let per_commit = server.get_json("api/review").await;
    let old_sha = per_commit["groups"][1]["id"].as_str().unwrap().to_string();
    let file = file_in(&per_commit, 1, "a.txt")["id"].clone();
    server
        .post(
            "api/comment",
            json!({"op": "add", "file_id": file, "side": "new",
                   "start_line": 1, "end_line": 1, "body": "書き換え前"}),
        )
        .await;

    repo.git(&["commit", "--amend", "-q", "-m", "fix: three (amended)"]);
    let refreshed = server.get_json("api/review?refresh=1").await;
    assert_ne!(refreshed["groups"][1]["id"], old_sha.as_str());
    let response = server
        .post("api/submit", json!({"verdict": "changes_requested"}))
        .await;
    assert_eq!(response.status(), 200);
    let document = server.finish().await;

    let comment = &document["comments"][0];
    assert_eq!(comment["group_id"], old_sha.as_str());
    assert_eq!(comment["group_title"], "fix: three");
    assert_eq!(comment["outdated"], true);
}

/// 見張りを作ろうとすると断られる。
fn refused_watcher() -> kemi_server::CreateWatcher {
    Arc::new(|_| Err(notify::Error::generic("no watcher in this test")))
}

/// 見張りを作れ、何も届けない。OS の見張りを使わずに「作れたとき」を試す。
fn silent_watcher() -> kemi_server::CreateWatcher {
    Arc::new(|_| Ok(Box::new(notify::NullWatcher)))
}

fn changes_not_watched(notices: &RecordingNotices) -> usize {
    notices
        .notices
        .lock()
        .unwrap()
        .iter()
        .filter(|notice| matches!(notice, Notice::ChangesNotWatched { .. }))
        .count()
}

/// 未コミットの変更が 1 つある worktree。
fn changed_worktree() -> (TempRepo, Arc<GitSource>) {
    let repo = TempRepo::new();
    repo.write("a.txt", "one\n");
    repo.commit("base");
    repo.write("a.txt", "initial change\n");
    let source = Arc::new(GitSource::new(repo.path.clone(), GitMode::Worktree));
    (repo, source)
}

#[tokio::test]
async fn a_watcher_that_cannot_be_created_is_reported_once_and_the_review_still_submits() {
    let (_repo, source) = changed_worktree();
    let server = TestServer::launch(Launch {
        watcher: refused_watcher(),
        ..Launch::new(source)
    })
    .await;
    let notices = server.notices.clone();

    assert_eq!(server.get("api/review").await.status(), 200);
    let response = server
        .post("api/submit", json!({"verdict": "approved"}))
        .await;
    assert_eq!(response.status(), 200);
    server.finish().await;

    assert_eq!(changes_not_watched(&notices), 1);
}

/// 一覧に出ているパス。
fn review_paths(review: &Value) -> Vec<String> {
    review["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["files"].as_array().unwrap())
        .map(|file| file["path"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn without_a_watcher_the_page_is_told_and_a_refetch_still_reads_the_work_tree() {
    let (repo, source) = changed_worktree();
    let server = TestServer::launch(Launch {
        watcher: refused_watcher(),
        ..Launch::new(source)
    })
    .await;

    let review: Value = server.get("api/review").await.json().await.unwrap();
    assert_eq!(review["watcher_unavailable"], true);
    assert_eq!(review_paths(&review), ["a.txt"]);

    repo.write("b.txt", "added during the review\n");
    let refreshed: Value = server
        .get("api/review?refresh=1")
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(refreshed["watcher_unavailable"], true);
    assert_eq!(review_paths(&refreshed), ["a.txt", "b.txt"]);
}

#[tokio::test]
async fn with_a_watcher_the_page_is_not_told_it_is_unwatched() {
    let (_repo, source) = changed_worktree();
    let server = TestServer::launch(Launch {
        watcher: silent_watcher(),
        ..Launch::new(source)
    })
    .await;

    let review: Value = server.get("api/review").await.json().await.unwrap();
    assert_eq!(review["watcher_unavailable"], false);
}

#[tokio::test]
async fn a_watcher_that_is_created_reports_nothing() {
    let (_repo, source) = changed_worktree();
    let server = TestServer::launch(Launch {
        watcher: silent_watcher(),
        ..Launch::new(source)
    })
    .await;
    let notices = server.notices.clone();

    let response = server
        .post("api/submit", json!({"verdict": "approved"}))
        .await;
    assert_eq!(response.status(), 200);
    server.finish().await;

    assert_eq!(changes_not_watched(&notices), 0);
    assert!(
        !notices.any(|notice| matches!(notice, Notice::WorkTreeNotWatched(_))),
        "a watcher that accepts every directory fell back"
    );
}
