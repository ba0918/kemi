use super::*;

struct GenerationSource {
    inner: Arc<dyn ReviewSource>,
    gates: Arc<Vec<GenerationGate>>,
    next: Arc<AtomicUsize>,
    generation: Option<usize>,
}

impl ReviewSource for GenerationSource {
    fn content_side(
        &self,

        file_id: &str,

        side: kemi_core::domain::review::Side,
    ) -> Result<Option<Vec<u8>>, SourceError> {
        Ok(self.content(file_id)?.into_side(side))
    }

    fn fork(&self) -> Result<Option<Arc<dyn ReviewSource>>, SourceError> {
        Ok(Some(Arc::new(Self {
            inner: self.inner.fork()?.unwrap_or_else(|| self.inner.clone()),
            gates: self.gates.clone(),
            next: self.next.clone(),
            generation: Some(self.next.fetch_add(1, Ordering::SeqCst)),
        })))
    }
    fn review(&self) -> Result<ReviewMeta, SourceError> {
        self.inner.review()
    }
    fn content(&self, id: &str) -> Result<FileContent, SourceError> {
        self.inner.content(id)
    }
    fn units(&self) -> Vec<GroupBy> {
        self.inner.units()
    }
    fn review_unit(&self, unit: GroupBy) -> Result<ReviewMeta, SourceError> {
        if unit == GroupBy::Commit
            && let Some(index) = self.generation
            && let Some(gate) = self.gates.get(index)
        {
            gate.entered.notify_one();
            let _ = gate.release.lock().unwrap().recv();
        }
        self.inner.review_unit(unit)
    }
}

struct UnitFailureSource {
    inner: Arc<dyn ReviewSource>,
    fail: Arc<AtomicBool>,
}

impl ReviewSource for UnitFailureSource {
    fn content_side(
        &self,

        file_id: &str,

        side: kemi_core::domain::review::Side,
    ) -> Result<Option<Vec<u8>>, SourceError> {
        Ok(self.content(file_id)?.into_side(side))
    }

    fn fork(&self) -> Result<Option<Arc<dyn ReviewSource>>, SourceError> {
        Ok(Some(Arc::new(Self {
            inner: self.inner.fork()?.unwrap_or_else(|| self.inner.clone()),
            fail: self.fail.clone(),
        })))
    }
    fn review(&self) -> Result<ReviewMeta, SourceError> {
        self.inner.review()
    }
    fn content(&self, id: &str) -> Result<FileContent, SourceError> {
        self.inner.content(id)
    }
    fn units(&self) -> Vec<GroupBy> {
        self.inner.units()
    }
    fn review_unit(&self, unit: GroupBy) -> Result<ReviewMeta, SourceError> {
        if unit == GroupBy::Commit && self.fail.load(Ordering::SeqCst) {
            Err(SourceError::Git("cannot compute opposite unit".into()))
        } else {
            self.inner.review_unit(unit)
        }
    }
}

async fn check_initial_copy_order(reverse: bool) {
    let repo = TempRepo::new();
    repo.write("a.txt", "base\n");
    let base = repo.commit("base");
    repo.write("a.txt", "D1\n");
    repo.commit("D1");
    let (release1, receiver1) = std::sync::mpsc::channel();
    let (release2, receiver2) = std::sync::mpsc::channel();
    let gates = Arc::new(vec![
        GenerationGate {
            entered: tokio::sync::Notify::new(),
            release: Mutex::new(receiver1),
        },
        GenerationGate {
            entered: tokio::sync::Notify::new(),
            release: Mutex::new(receiver2),
        },
    ]);
    let source = Arc::new(GenerationSource {
        inner: Arc::new(range_source(&repo, &base, "HEAD", GroupBy::File)),
        gates: gates.clone(),
        next: Arc::new(AtomicUsize::new(0)),
        generation: None,
    });
    let sink = Arc::new(RecordingSink::default());
    let server = AgentServer::start_with_sink(source, sink.clone()).await;
    let d1: Value = server.page.get("api/review").await.json().await.unwrap();
    tokio::time::timeout(WAIT_LIMIT, gates[0].entered.notified())
        .await
        .unwrap();
    repo.write("b.txt", "D2\n");
    repo.commit("D2");
    let d2: Value = tokio::time::timeout(WAIT_LIMIT, async {
        server
            .page
            .get("api/review?refresh=1")
            .await
            .json()
            .await
            .unwrap()
    })
    .await
    .unwrap();
    assert_eq!(d2["diff_display_version"], "01TESTREVIEW:2");
    tokio::time::timeout(WAIT_LIMIT, gates[1].entered.notified())
        .await
        .unwrap();
    if reverse {
        release2.send(()).unwrap();
        eventually(
            "the D2 opposite unit becoming readable",
            async || server.page.get("api/review?unit=commit").await.status(),
            |status| *status == 200,
        )
        .await;
        assert!(sink.copies.lock().unwrap().is_empty());
    }
    release1.send(()).unwrap();
    // D1 の写しは D2 のもう片方の単位を待たずに終わる。
    eventually(
        "the D1 copy finishing",
        async || {
            sink.states
                .lock()
                .unwrap()
                .iter()
                .filter_map(|s| s.display.clone())
                .collect::<Vec<_>>()
        },
        |displays| displays.iter().any(|d| d.frozen.is_some()),
    )
    .await;
    let copies = sink.copies.lock().unwrap();
    let copy = copies.last().unwrap();
    assert_eq!(copy.units.len(), 2);
    assert_eq!(copy.units[0].review.groups[0].files.len(), 1);
    assert_eq!(copy.units[1].review.groups.len(), 1);
    drop(copies);
    let saved = sink.last_state();
    let display = saved.display.unwrap();
    assert_eq!(
        display.current,
        d2["diff_display_version"].as_str().unwrap()
    );
    assert_eq!(
        display.frozen.as_deref(),
        d1["diff_display_version"].as_str()
    );
    assert_eq!(display.issued, 2);
    if !reverse {
        release2.send(()).unwrap();
    }
    server.page.task.abort();
}

fn files_of(review: &Value) -> Vec<Value> {
    review["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["files"].as_array().unwrap().clone())
        .collect()
}

/// レビューの読み取り（`review`）を、読み終えたときに数える。
struct ReviewCountingSource {
    inner: FakeSource,
    reviews: AtomicUsize,
}

impl ReviewSource for ReviewCountingSource {
    fn content_side(
        &self,

        file_id: &str,

        side: kemi_core::domain::review::Side,
    ) -> Result<Option<Vec<u8>>, SourceError> {
        Ok(self.content(file_id)?.into_side(side))
    }

    fn review(&self) -> Result<ReviewMeta, SourceError> {
        let review = self.inner.review();
        self.reviews.fetch_add(1, Ordering::SeqCst);
        review
    }

    fn content(&self, file_id: &str) -> Result<FileContent, SourceError> {
        self.inner.content(file_id)
    }
}

impl TestServer {
    /// もう片方の単位が `state` になるまで api/review を読み直す。
    async fn wait_unit(&self, state: &str) -> Value {
        eventually(
            &format!("the other unit becoming {state}"),
            async || self.get_json("api/review").await,
            |review| review["units"][1]["state"] == state,
        )
        .await
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn initial_copy_stays_at_d1_while_d2_is_published_and_its_opposite_unit_is_pending() {
    check_initial_copy_order(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn current_d2_opposite_unit_can_finish_before_the_initial_d1_copy_without_rewinding() {
    check_initial_copy_order(true).await;
}

#[tokio::test]
async fn a_failed_opposite_unit_candidate_keeps_both_published_lists_and_the_generation() {
    let repo = TempRepo::new();
    repo.write("a.txt", "base\n");
    let base = repo.commit("base");
    repo.write("a.txt", "D1\n");
    repo.commit("D1");
    let fail = Arc::new(AtomicBool::new(false));
    let sink = Arc::new(RecordingSink::default());
    sink.copy_already_saved.store(true, Ordering::SeqCst);
    let server = AgentServer::start_with_sink(
        Arc::new(UnitFailureSource {
            inner: Arc::new(range_source(&repo, &base, "HEAD", GroupBy::File)),
            fail: fail.clone(),
        }),
        sink,
    )
    .await;
    let first: Value = server.page.get("api/review").await.json().await.unwrap();
    let (_, other) = eventually(
        "the opposite unit being built",
        async || {
            let response = server.page.get("api/review?unit=commit").await;
            let status = response.status();
            (status, response.json::<Value>().await.unwrap_or_default())
        },
        |(status, _)| *status == 200,
    )
    .await;
    repo.write("b.txt", "D2\n");
    repo.commit("D2");
    fail.store(true, Ordering::SeqCst);
    assert_eq!(server.page.get("api/review?refresh=1").await.status(), 500);
    let unchanged: Value = server.page.get("api/review").await.json().await.unwrap();
    let unchanged_other: Value = server
        .page
        .get("api/review?unit=commit")
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(unchanged["groups"], first["groups"]);
    assert_eq!(unchanged_other["groups"], other["groups"]);
    assert_eq!(
        unchanged["diff_display_version"],
        first["diff_display_version"]
    );
    fail.store(false, Ordering::SeqCst);
    let current: Value = server
        .page
        .get("api/review?refresh=1")
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(current["diff_display_version"], "01TESTREVIEW:2");
    server.page.task.abort();
}

#[tokio::test]
async fn unit_background_first_review_does_not_wait_for_the_other_unit() {
    let (repo, base) = range_repo();
    let (release, gate) = std::sync::mpsc::channel();
    let source = Arc::new(GatedSource {
        inner: Box::new(range_source(&repo, &base, "HEAD", GroupBy::File)),
        gated: GroupBy::Commit,
        gate: std::sync::Mutex::new(gate),
    });
    let server = TestServer::start_source(source).await;

    let review = tokio::time::timeout(WAIT_LIMIT, server.get_json("api/review"))
        .await
        .expect("api/review must not wait for the other unit");

    assert_eq!(review["unit"], "file");
    assert_eq!(review["units"][0]["unit"], "file");
    assert_eq!(review["units"][1]["unit"], "commit");
    assert_eq!(review["units"][1]["state"], "building");
    release.send(()).unwrap();
    server.wait_unit("ready").await;
    let per_commit = server.get_json("api/review?unit=commit").await;
    assert_eq!(per_commit["unit"], "commit");
    assert_eq!(per_commit["groups"].as_array().unwrap().len(), 2);
    server.stop();
}

#[tokio::test]
async fn unit_failure_keeps_review_and_retries() {
    let (repo, base) = range_repo();
    let fail = Arc::new(AtomicBool::new(true));
    let sink = Arc::new(RecordingSink::default());
    let server = TestServer::start_with_session(
        Arc::new(UnitFailureSource {
            inner: Arc::new(range_source(&repo, &base, "HEAD", GroupBy::File)),
            fail: fail.clone(),
        }),
        sink.clone(),
    )
    .await;

    let review = server.get_json("api/review").await;
    let failed = server.wait_unit("failed").await;

    let reason = failed["units"][1]["error"].as_str().unwrap();
    assert!(!reason.is_empty());
    let reasons = eventually(
        "the incomplete initial copy being marked unresumable",
        async || sink.unusable.lock().unwrap().clone(),
        |reasons| !reasons.is_empty(),
    )
    .await;
    assert_eq!(reasons, [reason]);
    assert!(sink.copies.lock().unwrap().is_empty());
    let file_id = review["groups"][0]["files"][0]["id"].as_str().unwrap();
    let file = http()
        .get(format!("{}api/file/{file_id}", server.url))
        .send()
        .await
        .unwrap();
    assert_eq!(file.status(), 200, "the review must go on");

    fail.store(false, Ordering::SeqCst);
    let retry = server
        .post("api/unit", json!({"op": "retry", "unit": "commit"}))
        .await;
    assert_eq!(retry.status(), 200);
    server.wait_unit("ready").await;
    server.stop();
}

#[tokio::test]
async fn unit_comments_both_in_submit_with_their_group_ids() {
    let (repo, base) = range_repo();
    let server =
        TestServer::start_source(Arc::new(range_source(&repo, &base, "HEAD", GroupBy::File))).await;
    let final_form = server.get_json("api/review").await;
    server.wait_unit("ready").await;
    let per_commit = server.get_json("api/review?unit=commit").await;
    let first_sha = per_commit["groups"][0]["id"].as_str().unwrap().to_string();

    for (file, body) in [
        (file_in(&final_form, 0, "a.txt"), "最終形へ"),
        (file_in(&per_commit, 0, "a.txt"), "コミットへ"),
    ] {
        let response = server
            .post(
                "api/comment",
                json!({
                    "op": "add", "file_id": file["id"], "side": "new",
                    "start_line": 1, "end_line": 1, "body": body
                }),
            )
            .await;
        assert_eq!(response.status(), 200);
    }
    // 単位を行き来して表示しても、前の単位のコメントは古くならない。
    let _ = server.get_json("api/review?unit=file").await;
    let response = server
        .post("api/submit", json!({"verdict": "approved"}))
        .await;
    assert_eq!(response.status(), 200);
    let document = server.finish().await;

    let comments = document["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 2);
    assert_eq!(comments[0]["group_id"], "all");
    assert_eq!(comments[0]["body"], "最終形へ");
    assert_eq!(comments[1]["group_id"], first_sha.as_str());
    assert_eq!(comments[1]["group_title"], "feat: two");
    assert!(comments.iter().all(|comment| comment["outdated"] == false));
}

/// 復元したコミット範囲のレビューでは、もう片方の単位を作り終える前（作っていない・作れなかった）
/// に submit しても、その単位のファイルに付けたコメントを保存した内容で確認し、`outdated` に
/// しない（R-UNIT: 単位を切り替えても前の単位のコメントは outdated にならない）。
#[tokio::test]
async fn a_resumed_range_submitted_before_the_other_unit_is_built_keeps_its_comments_current() {
    let (repo, base) = range_repo();
    // 新しいレビューとして写しを保存し、コミットごとの単位のファイルにコメントを付ける。
    let first_sink = Arc::new(RecordingSink::default());
    let first = TestServer::start_with_session(
        Arc::new(range_source(&repo, &base, "HEAD", GroupBy::File)),
        first_sink.clone(),
    )
    .await;
    let _ = first.get_json("api/review").await;
    first.wait_unit("ready").await;
    let per_commit = first.get_json("api/review?unit=commit").await;
    let commented = file_in(&per_commit, 0, "a.txt")["id"].clone();
    let response = first
        .post(
            "api/comment",
            json!({
                "op": "add", "file_id": commented, "side": "new",
                "start_line": 1, "end_line": 1, "body": "コミットへ"
            }),
        )
        .await;
    assert_eq!(response.status(), 200);
    let copy = eventually(
        "the frozen copy being saved",
        async || first_sink.copies.lock().unwrap().first().cloned(),
        Option::is_some,
    )
    .await
    .unwrap();
    let saved = first_sink.last_state();
    first.stop();
    let to_sha = repo.git(&["rev-parse", "HEAD"]);
    let info = SessionInfo {
        id: "01TESTRESUMEDRANGE".to_string(),
        created: 1,
        updated: 1,
        workspace: repo.path.clone(),
        workspace_key: "0000000000000000".to_string(),
        mode: SessionMode::Range {
            from: base.clone(),
            to: "HEAD".to_string(),
            from_sha: base.clone(),
            to_sha,
        },
        title: "range".to_string(),
        total_files: 2,
    };

    // 一覧を一度も取らない（Waiting）ときと、作るのに失敗した（Failed）ときに submit する。
    for list_first in [false, true] {
        let sink = Arc::new(RecordingSink::default());
        *sink.initial.lock().unwrap() = Some(saved.clone());
        sink.copy_already_saved.store(true, Ordering::SeqCst);
        let resumed = TestServer::start_with_session(
            Arc::new(UnitFailureSource {
                inner: Arc::new(kemi_core::source::FrozenSource::new(&info, copy.clone())),
                fail: Arc::new(AtomicBool::new(true)),
            }),
            sink,
        )
        .await;
        if list_first {
            let _ = resumed.get_json("api/review").await;
            resumed.wait_unit("failed").await;
        }

        let response = resumed
            .post("api/submit", json!({"verdict": "approved"}))
            .await;
        assert_eq!(response.status(), 200);
        let document = resumed.finish().await;

        let comments = document["comments"].as_array().unwrap();
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0]["body"], "コミットへ");
        assert_eq!(comments[0]["outdated"], false, "listed first: {list_first}");
    }
}

#[tokio::test]
async fn unit_seen_separate_per_unit() {
    let (repo, base) = range_repo();
    let server =
        TestServer::start_source(Arc::new(range_source(&repo, &base, "HEAD", GroupBy::File))).await;
    let final_form = server.get_json("api/review").await;
    server.wait_unit("ready").await;
    let final_a = file_in(&final_form, 0, "a.txt")["id"].clone();

    let response = server
        .post("api/state", json!({"file_id": final_a, "seen": true}))
        .await;
    assert_eq!(response.status(), 200);

    let final_form = server.get_json("api/review?unit=file").await;
    let per_commit = server.get_json("api/review?unit=commit").await;
    assert_eq!(file_in(&final_form, 0, "a.txt")["seen"], true);
    assert!(
        files_of(&per_commit)
            .iter()
            .filter(|file| file["path"] == "a.txt")
            .all(|file| file["seen"] == false)
    );
    server.stop();
}

#[tokio::test]
async fn unit_focus_applies_to_both_units() {
    let (repo, base) = range_repo();
    repo.write(
        "focus.json",
        r#"{"files":[{"path":"a.txt","note":"ここ"}]}"#,
    );
    let source = FocusSource::from_path(
        Box::new(range_source(&repo, &base, "HEAD", GroupBy::File)),
        std::path::Path::new("focus.json"),
        &repo.path,
    )
    .unwrap();
    let server = TestServer::start_source(Arc::new(source)).await;

    let final_form = server.get_json("api/review").await;
    server.wait_unit("ready").await;
    let per_commit = server.get_json("api/review?unit=commit").await;

    assert_eq!(file_in(&final_form, 0, "a.txt")["focus"], true);
    let marked: Vec<Value> = files_of(&per_commit)
        .into_iter()
        .filter(|file| file["path"] == "a.txt")
        .collect();
    assert_eq!(marked.len(), 2);
    assert!(
        marked
            .iter()
            .all(|file| file["focus"] == true && file["note"] == "ここ")
    );
    server.stop();
}

#[tokio::test]
async fn origin_api_returns_blocks_for_final_files_only() {
    let (repo, base) = range_repo();
    let last = repo.git(&["rev-parse", "HEAD"]);
    let server =
        TestServer::start_source(Arc::new(range_source(&repo, &base, "HEAD", GroupBy::File))).await;
    let final_form = server.get_json("api/review").await;
    server.wait_unit("ready").await;
    let per_commit = server.get_json("api/review?unit=commit").await;

    let final_a = file_in(&final_form, 0, "a.txt")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let origin = server.get_json(&format!("api/origin/{final_a}")).await;
    assert_eq!(origin["available"], true);
    assert_eq!(origin["enabled"], true);
    let block = &origin["blocks"][0];
    assert_eq!(block["entries"][0]["sha"], last.as_str());
    assert_eq!(block["entries"][0]["target"]["side"], "new");
    assert_eq!(block["unknown"], "none");
    assert_eq!(origin["commits"][last.as_str()]["subject"], "fix: three");

    let commit_a = file_in(&per_commit, 0, "a.txt")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let none = server.get_json(&format!("api/origin/{commit_a}")).await;
    assert_eq!(none["available"], false);
    server.stop();
}

#[tokio::test]
async fn origin_api_large_file_opt_in() {
    let repo = TempRepo::new();
    let lines: String = (1..=10_001).map(|n| format!("line {n}\n")).collect();
    repo.write("big.txt", &lines);
    let base = repo.commit("base");
    repo.write("big.txt", &lines.replacen("line 5000\n", "changed\n", 1));
    repo.commit("change");
    let server =
        TestServer::start_source(Arc::new(range_source(&repo, &base, "HEAD", GroupBy::File))).await;
    let review = server.get_json("api/review").await;
    let id = review["groups"][0]["files"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let default = server.get_json(&format!("api/origin/{id}")).await;
    assert_eq!(default["available"], true);
    assert_eq!(default["enabled"], false);
    assert_eq!(default["blocks"], json!([]));

    let forced = server.get_json(&format!("api/origin/{id}?force=1")).await;
    assert_eq!(forced["enabled"], true);
    assert_eq!(forced["blocks"].as_array().unwrap().len(), 1);
    server.stop();
}

#[tokio::test]
async fn origin_git_failure_keeps_review_and_comments_submittable() {
    let (repo, base) = range_repo();
    let middle = repo.git(&["rev-parse", "HEAD~1"]);
    let server =
        TestServer::start_source(Arc::new(range_source(&repo, &base, "HEAD", GroupBy::File))).await;
    let final_form = server.get_json("api/review").await;
    server.wait_unit("ready").await;
    let final_a = file_in(&final_form, 0, "a.txt")["id"].clone();
    // 範囲の途中のコミットが読めないと、由来の git log と blame が失敗する。
    // 表示する内容（両端の版）はまだ読める。
    std::fs::remove_file(
        repo.path
            .join(".git/objects")
            .join(&middle[..2])
            .join(&middle[2..]),
    )
    .unwrap();
    let file = server
        .get_json(&format!("api/file/{}", final_a.as_str().unwrap()))
        .await;
    assert_eq!(file["binary"], false);

    let origin = server
        .get_json(&format!("api/origin/{}", final_a.as_str().unwrap()))
        .await;
    assert_eq!(
        origin["commits"],
        json!({}),
        "no commit may be named: {origin}"
    );
    assert!(
        server
            .notices
            .any(|notice| matches!(notice, Notice::OriginUnknown { path, .. } if path == "a.txt"))
    );
    let response = server
        .post(
            "api/comment",
            json!({
                "op": "add", "file_id": final_a, "side": "new",
                "start_line": 1, "end_line": 1, "body": "残る"
            }),
        )
        .await;
    assert_eq!(response.status(), 200);
    let response = server
        .post("api/submit", json!({"verdict": "approved"}))
        .await;
    assert_eq!(response.status(), 200);
    let document = server.finish().await;
    assert_eq!(document["comments"][0]["body"], "残る");
}

#[tokio::test]
async fn live_refresh_both_units_adds_new_commit_unseen() {
    let (repo, base) = range_repo();
    let server =
        TestServer::start_source(Arc::new(range_source(&repo, &base, "HEAD", GroupBy::File))).await;
    server.get_json("api/review").await;
    server.wait_unit("ready").await;
    let per_commit = server.get_json("api/review?unit=commit").await;
    let first_a = file_in(&per_commit, 0, "a.txt")["id"].clone();
    server
        .post("api/state", json!({"file_id": first_a, "seen": true}))
        .await;
    server
        .post(
            "api/comment",
            json!({"op": "add", "file_id": first_a, "side": "new",
                   "start_line": 1, "end_line": 1, "body": "残る"}),
        )
        .await;

    repo.write("c.txt", "c\n");
    let new_sha = repo.commit("feat: c");
    let refreshed = server.get_json("api/review?refresh=1&unit=commit").await;

    let groups = refreshed["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 3);
    assert_eq!(groups[2]["id"], new_sha.as_str());
    assert!(
        groups[2]["files"]
            .as_array()
            .unwrap()
            .iter()
            .all(|file| file["seen"] == false)
    );
    assert_eq!(file_in(&refreshed, 0, "a.txt")["id"], first_a);
    assert_eq!(file_in(&refreshed, 0, "a.txt")["seen"], true);
    assert_eq!(refreshed["comments"][0]["body"], "残る");
    let final_form = server.get_json("api/review?unit=file").await;
    assert!(
        files_of(&final_form)
            .iter()
            .any(|file| file["path"] == "c.txt")
    );
    server.stop();
}

#[tokio::test]
async fn range_startup_reads_no_content_including_background_build() {
    let (repo, base) = range_repo();
    let reads = Arc::new(AtomicUsize::new(0));
    let source = CountingSource {
        inner: Box::new(range_source(&repo, &base, "HEAD", GroupBy::File)),
        reads: reads.clone(),
        sides: Default::default(),
    };
    let server = TestServer::start_source(Arc::new(source)).await;

    server.get_json("api/review").await;
    server.wait_unit("ready").await;
    server.get_json("api/review?unit=commit").await;

    assert_eq!(reads.load(Ordering::SeqCst), 0);
    server.stop();
}

#[tokio::test]
async fn refresh_save_failure_keeps_published_generation_metadata_and_content_references() {
    let repo = TempRepo::new();
    repo.write("a.txt", "one\n");
    repo.commit("base");
    repo.write("a.txt", "two\n");
    let sink = Arc::new(RecordingSink::default());
    sink.copy_already_saved.store(true, Ordering::SeqCst);
    let source = Arc::new(GitSource::new(repo.path.clone(), GitMode::Worktree));
    let server = AgentServer::start_with_sink(source.clone(), sink.clone()).await;
    let first: Value = server.page.get("api/review").await.json().await.unwrap();
    repo.write("b.txt", "new\n");
    sink.fail.store(true, Ordering::SeqCst);
    let response = server.page.get("api/review?refresh=1").await;
    assert_eq!(response.status(), 500);
    let unchanged: Value = server.page.get("api/review").await.json().await.unwrap();
    assert_eq!(unchanged["groups"], first["groups"]);
    assert_eq!(
        unchanged["diff_display_version"],
        first["diff_display_version"]
    );
    assert_eq!(
        sink.accepted
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .display
            .as_ref()
            .unwrap()
            .current,
        first["diff_display_version"].as_str().unwrap()
    );
    let candidate = source.fork().unwrap().unwrap().review().unwrap();
    let b = candidate.groups[0]
        .files
        .iter()
        .find(|f| f.path == "b.txt")
        .unwrap();
    assert_eq!(
        server
            .page
            .get(&format!("api/file/{}", b.id))
            .await
            .status(),
        404
    );
    sink.fail.store(false, Ordering::SeqCst);
    let accepted: Value = server
        .page
        .get("api/review?refresh=1")
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(accepted["diff_display_version"], "01TESTREVIEW:2");
    assert_eq!(accepted["groups"][0]["files"].as_array().unwrap().len(), 2);
    server.page.task.abort();
}

#[tokio::test]
async fn manifest_refresh_save_failure_keeps_published_token_sides_lines_and_statistics() {
    let dir = TempRepo::new();
    dir.write("new.txt", "one\n");
    let manifest =
        json!({"groups":[{"id":"g","title":"G","diffs":[{"path":"a.txt","new_path":"new.txt"}]}]});
    let source = Arc::new(ManifestSource::from_json(&manifest.to_string(), &dir.path).unwrap());
    let sink = Arc::new(RecordingSink::default());
    sink.copy_already_saved.store(true, Ordering::SeqCst);
    let server = AgentServer::start_with_sink(source, sink.clone()).await;
    let first: Value = server.page.get("api/review").await.json().await.unwrap();
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(context["references"]["code"][0]["new_lines"], 1);
    assert_eq!(context["references"]["code"][0]["new_present"], true);
    assert_eq!(context["references"]["code"][0]["old_present"], false);
    dir.write("new.txt", "one\ntwo\nthree\n");
    sink.fail.store(true, Ordering::SeqCst);
    assert_eq!(server.page.get("api/review?refresh=1").await.status(), 500);
    let unchanged: Value = server.page.get("api/review").await.json().await.unwrap();
    let unchanged_context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(unchanged_context, context);
    assert_eq!(unchanged["groups"], first["groups"]);
    assert_eq!(
        unchanged["diff_display_version"],
        first["diff_display_version"]
    );
    sink.fail.store(false, Ordering::SeqCst);
    let accepted = server.page.get("api/review?refresh=1").await;
    assert_eq!(accepted.status(), 200);
    let accepted: Value = accepted.json().await.unwrap();
    let updated: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    assert_ne!(
        updated["diff_display_version"],
        context["diff_display_version"]
    );
    assert_eq!(
        updated["diff_display_version"],
        accepted["diff_display_version"]
    );
    assert_eq!(updated["references"]["code"][0]["new_lines"], 3);
    assert_eq!(accepted["groups"][0]["files"][0]["add"], 3);
    server.page.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_general_save_cannot_overwrite_a_later_published_display_generation() {
    let sink = Arc::new(SlowSink::new());
    let _release_on_drop = FirstSaveGuard(sink.clone());
    let source = Arc::new(ReviewCountingSource {
        inner: FakeSource::new(),
        reviews: AtomicUsize::new(0),
    });
    let server = TestServer::start_with_session(source.clone(), sink.clone()).await;
    let initial: Value = server.get("api/review").await.json().await.unwrap();
    let message_url = format!("{}api/message", server.url);
    let origin = server.origin.clone();
    let mut message = tokio::spawn(async move {
        http()
            .post(message_url)
            .header("Origin", origin)
            .json(&json!({"body":"new"}))
            .send()
            .await
            .unwrap()
    });
    until_reached(
        "the message entering the save",
        sink.entered.notified(),
        &mut message,
    )
    .await;
    let read_before_refresh = source.reviews.load(Ordering::SeqCst);
    let refresh_url = format!("{}api/review?refresh=1", server.url);
    let refreshed = tokio::spawn(async move {
        http()
            .get(refresh_url)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });
    // 取り直しは入力を保存の門（persist）の外で読む。読み終えるまで最初の保存を開けない。
    // 開けるのが先だと、保存が順に進むだけで、遅い保存が新しい世代を上書きしないことは
    // 確かめられない。残る隙間は、読み終えてから門に着くまでの I/O の無い区間だけで、
    // 決定的にするには門を待ち始めたことを知らせる観測点が製品に要る。
    eventually(
        "the refresh reading the review",
        async || source.reviews.load(Ordering::SeqCst),
        |reviews| *reviews > read_before_refresh,
    )
    .await;
    let before: Value = server.get("api/review").await.json().await.unwrap();
    assert_eq!(
        before["diff_display_version"],
        initial["diff_display_version"]
    );
    sink.open_first_save();
    assert_eq!(message.await.unwrap().status(), 200);
    let current = tokio::time::timeout(WAIT_LIMIT, refreshed)
        .await
        .unwrap()
        .unwrap();
    assert_ne!(
        current["diff_display_version"],
        initial["diff_display_version"]
    );
    let saved = sink.states.lock().unwrap().clone();
    let generations: Vec<_> = saved
        .iter()
        .filter_map(|s| s.display.as_ref())
        .map(|d| {
            d.current
                .rsplit_once(':')
                .unwrap()
                .1
                .parse::<u128>()
                .unwrap()
        })
        .collect();
    assert!(
        generations.windows(2).all(|pair| pair[0] <= pair[1]),
        "{generations:?}"
    );
    assert_eq!(
        saved.last().unwrap().display.as_ref().unwrap().current,
        current["diff_display_version"].as_str().unwrap()
    );
    server.task.abort();
}

/// 一覧の中の、id で指したファイル。
fn listed_file<'a>(review: &'a Value, id: &str) -> &'a Value {
    review["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["files"].as_array().unwrap())
        .find(|file| file["id"] == id)
        .unwrap_or_else(|| panic!("{id} is not listed"))
}

/// 取り直しを始め、その保存に入ったところで止める。
async fn refresh_held_in_its_save(
    server: &TestServer,
    sink: &RecordingSink,
) -> (JoinHandle<reqwest::Response>, std::sync::mpsc::Sender<()>) {
    let (gate, release) = sink.hold_next_issued_save();
    let refresh_url = format!("{}api/review?refresh=1", server.url);
    let mut refreshed = tokio::spawn(async move { http().get(refresh_url).send().await.unwrap() });
    until_reached(
        "the refresh entering its save",
        gate.entered.notified(),
        &mut refreshed,
    )
    .await;
    (refreshed, release)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_and_the_review_list_answer_while_a_refresh_is_saving() {
    let sink = Arc::new(RecordingSink::default());
    sink.copy_already_saved.store(true, Ordering::SeqCst);
    let server = TestServer::start_with_session(Arc::new(FakeSource::new()), sink.clone()).await;
    let initial = server.get_json("api/review").await;
    let (refreshed, release) = refresh_held_in_its_save(&server, &sink).await;

    let (status, _) = raw_get_json(server.port, "api/file/f1")
        .await
        .expect("api/file waited for the refresh save");
    assert_eq!(status, 200);
    let (status, during) = raw_get_json(server.port, "api/review")
        .await
        .expect("api/review waited for the refresh save");
    assert_eq!(status, 200);
    assert_eq!(
        during["diff_display_version"],
        initial["diff_display_version"]
    );

    release.send(()).unwrap();
    assert_eq!(refreshed.await.unwrap().status(), 200);
    let after = server.get_json("api/review").await;
    assert_ne!(
        after["diff_display_version"],
        initial["diff_display_version"]
    );
    server.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_state_change_made_while_a_refresh_is_saving_survives_the_refresh() {
    let sink = Arc::new(RecordingSink::default());
    sink.copy_already_saved.store(true, Ordering::SeqCst);
    let server = TestServer::start_with_session(Arc::new(FakeSource::new()), sink.clone()).await;
    let initial = server.get_json("api/review").await;
    assert_eq!(listed_file(&initial, "f1")["seen"], false);
    let (refreshed, release) = refresh_held_in_its_save(&server, &sink).await;

    // 状態の変更はメモリへ先に入り、その保存は取り直しが持つ門を待つ。保存の応答は待たない。
    let (url, origin) = (server.url.clone(), server.origin.clone());
    let marked = tokio::spawn(async move {
        post_json(
            &url,
            &origin,
            "api/state",
            json!({"file_id": "f1", "seen": true, "collapsed": true}),
        )
        .await
    });
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        let (status, during) = raw_get_json(server.port, "api/review")
            .await
            .expect("api/review waited for the refresh save");
        assert_eq!(status, 200);
        assert_eq!(
            during["diff_display_version"],
            initial["diff_display_version"]
        );
        if listed_file(&during, "f1")["seen"] == true {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the change did not reach the review list within {WAIT_LIMIT:?}"
        );
        tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_millis(10)))
            .await
            .unwrap();
    }

    release.send(()).unwrap();
    assert_eq!(refreshed.await.unwrap().status(), 200);
    assert_eq!(marked.await.unwrap().status(), 200);
    let after = server.get_json("api/review").await;
    assert_ne!(
        after["diff_display_version"],
        initial["diff_display_version"]
    );
    assert_eq!(listed_file(&after, "f1")["seen"], true);
    assert_eq!(listed_file(&after, "f1")["collapsed"], true);
    let saved = sink.last_state();
    assert!(saved.seen.contains("f1"));
    assert_eq!(saved.collapsed.get("f1"), Some(&true));
    assert_eq!(
        saved.display.as_ref().unwrap().current,
        after["diff_display_version"].as_str().unwrap()
    );
    server.stop();
}
