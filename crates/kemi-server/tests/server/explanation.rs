use super::*;

fn explanation_sections() -> Value {
    json!([{"id":"overview","title":"Overview","blocks":[{"id":"intent","part":{"type":"text","body":"**Intent**"},"references":[]}]}])
}

#[tokio::test]
async fn new_result_without_explanation_has_version_five_and_explicit_content_keys() {
    let server = TestServer::start().await;
    let review: Value = server.get("api/review").await.json().await.unwrap();
    assert!(review["diff_display_version"].as_str().is_some());
    let response = server
        .post("api/message", json!({"body":"**plain**"}))
        .await;
    assert!(response.status().is_success());
    let response = server
        .post("api/submit", json!({"verdict":"approved"}))
        .await;
    assert!(response.status().is_success());
    let result = server.finish().await;
    assert_eq!(result["kemi"], 5);
    assert_eq!(
        result["diff_display_version"],
        review["diff_display_version"]
    );
    assert!(result.get("explanation").unwrap().is_null());
    assert_eq!(result["messages"][0]["body"], "**plain**");
    assert!(result["messages"][0].get("parts").unwrap().is_null());
}

#[tokio::test]
async fn restored_explanation_target_keeps_its_complete_quote_and_parts_in_wait_and_result() {
    use kemi_core::domain::conversation_content::ConversationContent;
    use kemi_core::domain::explanation::{
        ExplanationDocument, ExplanationHistory, ExplanationSelection, ExplanationVersion,
        quote_block,
    };
    use kemi_core::domain::review::{
        Author, Comment, CommentTarget, ExplanationTarget, Message, Reply,
    };
    let document:ExplanationDocument=serde_json::from_value(json!({"sections":[{"id":"s","title":"Original","blocks":[{"id":"b","part":{"type":"code","body":"literal\r\n","language":"pseudocode","role":"example"},"references":[]}]}]})).unwrap();
    let quote = quote_block(&document, "b").unwrap();
    let mut changed = document.clone();
    changed.sections[0].blocks[0].part =
        serde_json::from_value(json!({"type":"text","body":"changed"})).unwrap();
    let sink = Arc::new(RecordingSink::default());
    sink.copy_already_saved.store(true, Ordering::SeqCst);
    let mut state = SessionState {
        explanation: Some(ExplanationHistory {
            current_revision: 2,
            versions: vec![
                ExplanationVersion {
                    revision: 1,
                    base_display_version: "01TESTREVIEW:1".into(),
                    sections: document.sections,
                },
                ExplanationVersion {
                    revision: 2,
                    base_display_version: "01TESTREVIEW:1".into(),
                    sections: changed.sections,
                },
            ],
        }),
        ..SessionState::default()
    };
    state.comments.push(Comment {
        id: "c1".into(),
        seq: 1,
        group_id: String::new(),
        group_title: String::new(),
        body: "question".into(),
        replies: vec![Reply {
            id: "r1".into(),
            seq: 2,
            author: Author::Agent,
            body: ConversationContent::Parts(
                serde_json::from_value(json!([{"type":"text","body":"**parts**"}])).unwrap(),
            ),
        }],
        resolved: false,
        outdated: false,
        target: CommentTarget::Explanation(ExplanationTarget {
            revision: 1,
            block_id: "b".into(),
            quote: quote.clone(),
            selection: Some(ExplanationSelection {
                text: "literal".into(),
                occurrence: 0,
            }),
        }),
    });
    state.messages.push(Message {
        id: "m1".into(),
        seq: 3,
        author: Author::Reviewer,
        body: "**plain**".into(),
    });
    state.channel.note_comment("c1");
    state.channel.note_message("m1");
    state.explanation.as_mut().unwrap().versions.reverse();
    *sink.initial.lock().unwrap() = Some(state);
    let server = AgentServer::start_with_sink(Arc::new(FakeSource::new()), sink).await;
    let review: Value = server.page.get("api/review").await.json().await.unwrap();
    assert_eq!(review["comments"][0]["outdated"], true);
    assert!(
        server
            .page
            .post("api/hand", json!({}))
            .await
            .status()
            .is_success()
    );
    let (status, answer) = server.wait(Some(1000)).await;
    assert_eq!(status, 200);
    let handed = &handed_events(&answer)[0]["comments"][0]["comment"];
    assert_eq!(handed["explanation"]["quote"], json!(quote));
    assert_eq!(
        handed["explanation"]["selection"],
        json!({"text":"literal","occurrence":0})
    );
    assert_eq!(handed["replies"][0]["body"], Value::Null);
    assert_eq!(handed["replies"][0]["parts"][0]["body"], "**parts**");
    assert!(
        server
            .page
            .post("api/submit", json!({"verdict":"approved"}))
            .await
            .status()
            .is_success()
    );
    let result = server.page.finish().await;
    assert_eq!(result["kemi"], 5);
    assert_eq!(
        result["explanation"]["versions"].as_array().unwrap().len(),
        2
    );
    assert_eq!(result["explanation"]["versions"][0]["revision"], 1);
    assert_eq!(result["explanation"]["versions"][1]["revision"], 2);
    let comment = &result["comments"][0];
    assert_eq!(comment["target_type"], "explanation");
    for key in [
        "group_id",
        "group_title",
        "path",
        "side",
        "start_line",
        "end_line",
        "page",
        "suggestion",
    ] {
        assert!(comment.get(key).unwrap().is_null(), "{key}");
    }
    assert_eq!(comment["quote"], json!([]));
    assert_eq!(comment["explanation"]["quote"], json!(quote));
    assert_eq!(
        comment["explanation"]["selection"],
        json!({"text":"literal","occurrence":0})
    );
    assert_eq!(result["messages"][0]["body"], "**plain**");
    assert!(result["messages"][0].get("parts").unwrap().is_null());
}

#[tokio::test]
async fn agent_context_waits_for_the_request_body_before_answering() {
    let server = AgentServer::start().await;
    assert_eq!(server.page.get("api/review").await.status(), 200);

    let (status, context) =
        agent_response_after_delayed_body(&server, &server.agent_token, "context", "").await;

    assert_eq!(status, 200);
    assert_eq!(context["kemi"], 4);
    assert_eq!(context["review"], "01TESTREVIEW");
    assert_eq!(context["explanation_revision"], 0);
    assert!(context["explanation"].is_null());
    assert!(context["references"]["code"].is_array());
}

#[tokio::test]
async fn initial_explanation_is_saved_before_the_first_response_without_a_conversation_event() {
    let sink = Arc::new(RecordingSink::default());
    let server = AgentServer::launch(
        Launch {
            initial_explanation: Some(
                serde_json::from_value(json!({"sections":explanation_sections()})).unwrap(),
            ),
            ..Launch::new(Arc::new(FakeSource::new()))
        },
        sink.clone(),
    )
    .await;
    let review: Value = server.page.get("api/review").await.json().await.unwrap();
    assert_eq!(review["explanation"]["current_revision"], 1);
    let saved = sink.accepted.lock().unwrap().first().unwrap().clone();
    assert_eq!(saved.explanation.unwrap().current_revision, 1);
    assert!(saved.channel.events.is_empty());
}

#[tokio::test]
async fn explanation_context_and_updates_are_separate_from_conversation_and_reject_conflicts() {
    let server = AgentServer::start().await;
    let context = server.agent_post("context", json!({})).await;
    assert_eq!(context.status(), 200);
    let context: Value = context.json().await.unwrap();
    assert_eq!(context["kemi"], 4);
    assert_eq!(context["explanation_revision"], 0);
    assert!(context["explanation"].is_null());
    let update = json!({"expected_revision":0,"base_display_version":context["diff_display_version"],"sections":explanation_sections()});
    let first = server.agent_post("explain", update.clone()).await;
    assert_eq!(first.status(), 200);
    assert_eq!(first.json::<Value>().await.unwrap()["revision"], 1);
    assert_eq!(server.agent_post("explain", update).await.status(), 409);
    let after: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(after["explanation_revision"], 1);
    assert_eq!(after["explanation"]["sections"], explanation_sections());
    assert_eq!(server.agent_status().await, "not-connected");
    let saved = server.sink.states.lock().unwrap().last().unwrap().clone();
    assert!(
        saved.comments.is_empty() && saved.messages.is_empty() && saved.channel.events.is_empty()
    );
}

#[tokio::test]
async fn the_review_carries_only_the_current_explanation_version_and_old_ones_are_fetched_apart() {
    let server = AgentServer::start().await;
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let mut update = json!({"expected_revision":0,"base_display_version":context["diff_display_version"],"sections":explanation_sections()});
    assert_eq!(
        server.agent_post("explain", update.clone()).await.status(),
        200
    );
    update["expected_revision"] = json!(1);
    update["sections"][0]["blocks"][0]["part"]["body"] = json!("changed");
    assert_eq!(
        server.agent_post("explain", update.clone()).await.status(),
        200
    );

    let review: Value = server.page.get("api/review").await.json().await.unwrap();

    assert_eq!(review["explanation"]["current_revision"], 2);
    let versions = review["explanation"]["versions"].as_array().unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0]["revision"], 2);
    assert_eq!(versions[0]["sections"], update["sections"]);
    let old: Value = server
        .page
        .get("api/explanation?revision=1")
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(old["sections"], explanation_sections());
}

#[tokio::test]
async fn parts_reply_accepts_typed_content_and_refuses_an_entire_batch_with_a_bad_later_write() {
    let server = AgentServer::start().await;
    let comment = server.page.add_comment_with_body(11, "question").await;
    let parts = json!([{"type":"text","body":"**reply**"},{"type":"code","body":"literal","language":"pseudocode","role":"example"}]);
    let (status,_) = server.reply(json!([{"type":"reply","comment_id":comment["id"],"parts":parts},{"type":"message","parts":parts}])).await;
    assert_eq!(status, 200);
    let before: Value = server.page.get("api/review").await.json().await.unwrap();
    assert_eq!(before["comments"][0]["replies"][0]["parts"], parts);
    for invalid in [
        json!({"body":null,"parts":parts}),
        json!({"body":"plain","parts":parts}),
        json!({"parts":null}),
        json!({"parts":[]}),
        json!({"parts":[{"type":"code","body":"x","language":"rust","role":"wrong"}]}),
    ] {
        let mut bad = invalid;
        bad["type"] = json!("message");
        assert_eq!(
            server
                .reply(json!([{"type":"message","parts":parts},bad]))
                .await
                .0,
            400
        );
    }
    let after: Value = server.page.get("api/review").await.json().await.unwrap();
    assert_eq!(before["messages"], after["messages"]);
    assert_eq!(before["comments"], after["comments"]);
}

#[tokio::test]
async fn context_uses_known_source_lines_and_real_sides_without_reading_content_again() {
    let source = kemi_core::source::manifest::ManifestSource::from_json(&json!({"title":"Manifest","groups":[{"id":"g","title":"G","diffs":[{"path":"a.txt","status":"add","old":"one\ntwo\n","new":"ONE\ntwo\nthree\n"},{"path":"b.txt","status":"modify","new":"present\n"}]}]}).to_string(),std::path::Path::new(".")).unwrap();
    let server = AgentServer::start_with(Arc::new(source)).await;
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(context["references"]["code"][0]["old_present"], true);
    assert_eq!(context["references"]["code"][0]["old_lines"], 2);
    assert_eq!(context["references"]["code"][0]["new_lines"], 3);
    let review: Value = server.page.get("api/review").await.json().await.unwrap();
    assert_eq!(review["groups"][0]["files"][0]["old_present"], true);
    assert_eq!(review["groups"][0]["files"][0]["old_lines"], 2);
    assert_eq!(review["groups"][0]["files"][1]["old_present"], false);
    assert_eq!(review["groups"][0]["files"][1]["new_present"], true);
    assert!(review["groups"][0]["files"][1]["old_lines"].is_null());
    let mut sections = explanation_sections();
    sections[0]["blocks"][0]["references"] = json!([{"type":"code","unit":null,"group_id":"g","path":"a.txt","side":"old","start_line":1,"end_line":2}]);
    let update = json!({"expected_revision":0,"base_display_version":context["diff_display_version"],"sections":sections});
    assert_eq!(
        server.agent_post("explain", update.clone()).await.status(),
        200
    );
    let mut bad = update;
    bad["expected_revision"] = json!(1);
    bad["sections"][0]["blocks"][0]["references"][0]["end_line"] = json!(3);
    assert_eq!(server.agent_post("explain", bad).await.status(), 400);
}

async fn explanation_body_boundary(op: &str) {
    let server = AgentServer::start().await;
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(server.agent_post("explain", json!({"expected_revision":0,"base_display_version":context["diff_display_version"],"sections":explanation_sections()})).await.status(), 200);
    let comment: Value = server.page.post("api/comment", json!({"op":"add_explanation","explanation_revision":1,"block_id":"intent","body":"question"})).await.json().await.unwrap();
    let boundary = "あ".repeat(21_845) + "x";
    assert_eq!(boundary.len(), 65_536);
    assert_eq!(
        server
            .page
            .post(
                "api/comment",
                json!({"op":op,"id":comment["id"],"body":boundary})
            )
            .await
            .status(),
        200
    );
    let before: Value = server.page.get("api/review").await.json().await.unwrap();
    let saved = server.sink.last_state();
    let rejected = server
        .page
        .post(
            "api/comment",
            json!({"op":op,"id":comment["id"],"body":boundary.clone()+"x"}),
        )
        .await;
    assert_eq!(rejected.status(), 413);
    let reason: Value = rejected.json().await.unwrap();
    assert!(reason.to_string().contains("body"));
    let after: Value = server.page.get("api/review").await.json().await.unwrap();
    assert_eq!(before["comments"], after["comments"]);
    let after_saved = server.sink.last_state();
    assert_eq!(saved.comments, after_saved.comments);
    assert_eq!(saved.channel, after_saved.channel);
    assert_eq!(saved.last_comment, after_saved.last_comment);
    assert_eq!(saved.last_reply, after_saved.last_reply);
    assert_eq!(saved.last_seq, after_saved.last_seq);
    let _next: Value = server
        .page
        .post(
            "api/comment",
            json!({"op":"reply","id":comment["id"],"body":"next reply"}),
        )
        .await
        .json()
        .await
        .unwrap();
    let next_saved = server.sink.last_state();
    assert_eq!(next_saved.last_seq, saved.last_seq + 1);
    assert_eq!(
        next_saved.channel.unhanded.comments,
        saved.channel.unhanded.comments
    );
    assert_eq!(
        next_saved.channel.unhanded.replies.len(),
        saved.channel.unhanded.replies.len() + 1
    );
    assert_eq!(next_saved.channel.events, saved.channel.events);
}

#[tokio::test]
async fn explanation_comment_edits_accept_the_utf8_boundary_and_reject_overflow_without_changes() {
    explanation_body_boundary("edit").await;
}

#[tokio::test]
async fn explanation_comment_replies_accept_the_utf8_boundary_and_reject_overflow_without_changes()
{
    explanation_body_boundary("reply").await;
}

#[tokio::test]
async fn explanation_comments_keep_the_original_block_and_old_versions_can_be_held_and_released() {
    let server = AgentServer::start().await;
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let mut update = json!({"expected_revision":0,"base_display_version":context["diff_display_version"],"sections":explanation_sections()});
    assert_eq!(
        server.agent_post("explain", update.clone()).await.status(),
        200
    );
    assert_eq!(
        server
            .page
            .post(
                "api/explanation",
                json!({"op":"hold","screen":"reader","revision":1})
            )
            .await
            .status(),
        200
    );
    let response = server.page.post("api/comment",json!({"op":"add_explanation","explanation_revision":1,"block_id":"intent","body":"question"})).await;
    assert_eq!(response.status(), 200);
    let comment: Value = response.json().await.unwrap();
    assert_eq!(comment["target_type"], "explanation");
    assert!(comment["path"].is_null());
    update["expected_revision"] = json!(1);
    update["sections"][0]["blocks"][0]["part"]["body"] = json!("changed");
    assert_eq!(
        server.agent_post("explain", update.clone()).await.status(),
        200
    );
    let old: Value = server
        .page
        .get("api/explanation?revision=1")
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(old["sections"], explanation_sections());
    let review: Value = server.page.get("api/review").await.json().await.unwrap();
    assert_eq!(review["comments"][0]["explanation"], comment["explanation"]);
    assert_eq!(review["comments"][0]["outdated"], true);
    assert_eq!(
        server
            .page
            .post(
                "api/explanation",
                json!({"op":"release","screen":"reader","revision":1})
            )
            .await
            .status(),
        200
    );
    assert_eq!(server.page.post("api/comment",json!({"op":"add_explanation","explanation_revision":1,"block_id":"missing","body":"question"})).await.status(),404);
}

#[tokio::test]
async fn the_event_stream_accepts_a_screen_identity_and_refuses_an_empty_or_overlong_one() {
    let server = TestServer::start().await;
    assert_eq!(server.get("api/events").await.status(), 200);
    assert_eq!(server.get("api/events?screen=reader").await.status(), 200);
    assert_eq!(
        server
            .get(&format!("api/events?screen={}", "a".repeat(128)))
            .await
            .status(),
        200
    );
    assert_eq!(server.get("api/events?screen=").await.status(), 400);
    assert_eq!(
        server
            .get(&format!("api/events?screen={}", "a".repeat(129)))
            .await
            .status(),
        400
    );
}

#[tokio::test]
async fn pages_cannot_be_registered_outside_a_live_review() {
    let server = TestServer::start().await;

    let response = server
        .post(
            "api/explanation",
            json!({"op":"register_page","url":"/next?state=1"}),
        )
        .await;

    assert_eq!(response.status(), 400);
    let body: Value = response.json().await.unwrap();
    assert_eq!(
        body["error"],
        "pages can be registered only in a live review"
    );
}

/// text・code・図のブロックを一つずつ持つ説明を入れたサーバ。
async fn server_with_selectable_explanation() -> AgentServer {
    let server = AgentServer::start().await;
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let sections = json!([{"id":"overview","title":"Overview","blocks":[
        {"id":"intent","part":{"type":"text","body":"Read the intent, then the intent again."},"references":[]},
        {"id":"snippet","part":{"type":"code","body":"let a = 1;","language":"rust","role":"example"},"references":[]},
        {"id":"grid","part":{"type":"diagram","source":"a = A\n| a |","title":"Grid","role":"example"},"references":[]}
    ]}]);
    assert_eq!(server.agent_post("explain", json!({"expected_revision":0,"base_display_version":context["diff_display_version"],"sections":sections})).await.status(), 200);
    server
}

fn explanation_comment_request(block_id: &str, selection: Option<Value>) -> Value {
    let mut request = json!({"op":"add_explanation","explanation_revision":1,"block_id":block_id,"body":"question"});
    if let Some(selection) = selection {
        request["selection"] = selection;
    }
    request
}

#[tokio::test]
async fn explanation_selections_reach_the_review_the_handed_wait_and_the_result() {
    let server = server_with_selectable_explanation().await;
    let text_selection = json!({"text":"intent","occurrence":1});
    let code_selection = json!({"text":"a = 1","occurrence":0});
    for (block, selection) in [
        ("intent", Some(text_selection.clone())),
        ("snippet", Some(code_selection.clone())),
        ("grid", None),
        ("intent", Some(Value::Null)),
    ] {
        let response = server
            .page
            .post("api/comment", explanation_comment_request(block, selection))
            .await;
        assert_eq!(response.status(), 200);
    }
    let expected = [text_selection, code_selection, Value::Null, Value::Null];
    let review: Value = server.page.get("api/review").await.json().await.unwrap();
    for (comment, selection) in review["comments"].as_array().unwrap().iter().zip(&expected) {
        assert_eq!(comment["explanation"]["selection"], *selection);
    }
    assert!(
        server
            .page
            .post("api/hand", json!({}))
            .await
            .status()
            .is_success()
    );
    let (status, answer) = server.wait(Some(1000)).await;
    assert_eq!(status, 200);
    let handed = handed_events(&answer)[0]["comments"].as_array().unwrap();
    for (entry, selection) in handed.iter().zip(&expected) {
        let explanation = entry["comment"]["explanation"].as_object().unwrap();
        assert_eq!(explanation["selection"], *selection);
    }
    assert!(
        server
            .page
            .post("api/submit", json!({"verdict":"changes_requested"}))
            .await
            .status()
            .is_success()
    );
    let result = server.page.finish().await;
    for (comment, selection) in result["comments"].as_array().unwrap().iter().zip(&expected) {
        let explanation = comment["explanation"].as_object().unwrap();
        assert_eq!(explanation["selection"], *selection);
    }
}

#[tokio::test]
async fn explanation_selections_accept_the_byte_and_occurrence_boundaries() {
    let server = server_with_selectable_explanation().await;
    let boundary = "あ".repeat(21_845) + "x";
    assert_eq!(boundary.len(), 65_536);
    for selection in [
        json!({"text":"x","occurrence":0}),
        json!({"text":boundary,"occurrence":9_007_199_254_740_991_u64}),
    ] {
        let response = server
            .page
            .post(
                "api/comment",
                explanation_comment_request("intent", Some(selection.clone())),
            )
            .await;
        assert_eq!(response.status(), 200, "{selection}");
        let comment: Value = response.json().await.unwrap();
        assert_eq!(comment["explanation"]["selection"], selection);
    }
}

#[tokio::test]
async fn invalid_explanation_selections_are_refused_with_a_reason_and_change_nothing() {
    let server = server_with_selectable_explanation().await;
    assert_eq!(
        server
            .page
            .post(
                "api/comment",
                explanation_comment_request(
                    "intent",
                    Some(json!({"text":"intent","occurrence":0}))
                ),
            )
            .await
            .status(),
        200
    );
    let cases = [
        ("grid", json!({"text":"A","occurrence":0})),
        ("intent", json!({"text":"","occurrence":0})),
        ("intent", json!({"text":"あ".repeat(21_846),"occurrence":0})),
        ("intent", json!({"text":"x","occurrence":-1})),
        (
            "intent",
            serde_json::from_str(r#"{"text":"x","occurrence":1.0}"#).unwrap(),
        ),
        (
            "intent",
            json!({"text":"x","occurrence":9_007_199_254_740_992_u64}),
        ),
        ("intent", json!({"text":"x","occurrence":"0"})),
        ("intent", json!({"text":1,"occurrence":0})),
        ("intent", json!({"text":"x"})),
        ("intent", json!({"occurrence":0})),
        ("intent", json!({"text":"x","occurrence":0,"extra":true})),
        ("intent", json!("intent")),
        ("intent", json!([])),
    ];
    for (block, selection) in cases {
        let before: Value = server.page.get("api/review").await.json().await.unwrap();
        let saved = server.sink.last_state();
        let response = server
            .page
            .post(
                "api/comment",
                explanation_comment_request(block, Some(selection.clone())),
            )
            .await;
        assert_eq!(response.status(), 400, "{selection}");
        let reason: Value = response.json().await.unwrap();
        assert!(reason.to_string().contains("selection"), "{reason}");
        let after: Value = server.page.get("api/review").await.json().await.unwrap();
        assert_eq!(before["comments"], after["comments"], "{selection}");
        let after_saved = server.sink.last_state();
        assert_eq!(saved.comments, after_saved.comments);
        assert_eq!(saved.channel, after_saved.channel);
        assert_eq!(saved.last_comment, after_saved.last_comment);
        assert_eq!(saved.last_seq, after_saved.last_seq);
    }
}

#[tokio::test]
async fn editing_an_explanation_comment_keeps_its_selection() {
    let server = server_with_selectable_explanation().await;
    let selection = json!({"text":"intent","occurrence":1});
    let comment: Value = server
        .page
        .post(
            "api/comment",
            explanation_comment_request("intent", Some(selection.clone())),
        )
        .await
        .json()
        .await
        .unwrap();
    let edited = server
        .page
        .post(
            "api/comment",
            json!({"op":"edit","id":comment["id"],"body":"changed"}),
        )
        .await;
    assert_eq!(edited.status(), 200);
    let review: Value = server.page.get("api/review").await.json().await.unwrap();
    assert_eq!(review["comments"][0]["body"], "changed");
    assert_eq!(review["comments"][0]["explanation"]["selection"], selection);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn initial_explanation_accepts_opposite_units_while_the_full_build_is_gated() {
    for startup in [GroupBy::File, GroupBy::Commit] {
        let (repo, base) = range_repo();
        let group = if startup == GroupBy::File {
            repo.git(&["rev-parse", "HEAD~1"]).trim().to_string()
        } else {
            "all".into()
        };
        let unit = if startup == GroupBy::File {
            "commit"
        } else {
            "file"
        };
        let mut sections = explanation_sections();
        sections[0]["blocks"][0]["references"] = json!([{"type":"code","unit":unit,"group_id":group,"path":"b.txt","side":"new","start_line":null,"end_line":null}]);
        let sink = Arc::new(RecordingSink::default());
        let explanation = serde_json::from_value(json!({"sections":sections})).unwrap();
        let reads = Arc::new(AtomicUsize::new(0));
        let (release, gate) = std::sync::mpsc::channel();
        let source = Arc::new(GatedSource {
            inner: Box::new(CountingSource {
                inner: Box::new(range_source(&repo, &base, "HEAD", startup)),
                reads: reads.clone(),
                sides: Default::default(),
            }),
            gated: startup.other(),
            gate: Mutex::new(gate),
        });
        let server = AgentServer::launch(
            Launch {
                initial_explanation: Some(explanation),
                ..Launch::new(source)
            },
            sink,
        )
        .await;
        let first = tokio::time::timeout(WAIT_LIMIT, server.page.get("api/review"))
            .await
            .expect("initial response waited for all opposite metadata");
        assert_eq!(first.status(), 200);
        let first: Value = first.json().await.unwrap();
        assert_eq!(first["explanation"]["current_revision"], 1);
        assert_eq!(first["units"][1]["state"], "building");
        assert_eq!(reads.load(Ordering::SeqCst), 0);
        assert_eq!(server.agent_post("context", json!({})).await.status(), 409);
        let update = json!({"expected_revision":1,"base_display_version":first["diff_display_version"],"sections":sections});
        assert_eq!(server.agent_post("explain", update).await.status(), 200);
        release.send(()).unwrap();
        server.page.task.abort();
    }
}

#[tokio::test]
async fn explanation_update_keeps_hand_receipts_agent_lines_and_unreceived_events() {
    let server = AgentServer::start().await;
    server.wait(Some(0)).await;
    server.page.add_comment_with_body(11, "first").await;
    assert_eq!(server.page.post("api/hand", json!({})).await.status(), 200);
    let (_, first) = server.wait(Some(0)).await;
    let through = first["through"].clone();
    let before: Value = server.page.get("api/review").await.json().await.unwrap();
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(server.agent_post("explain",json!({"expected_revision":0,"base_display_version":context["diff_display_version"],"sections":explanation_sections()})).await.status(),200);
    let after: Value = server.page.get("api/review").await.json().await.unwrap();
    assert_eq!(before["agent"], after["agent"]);
    server.page.add_comment_with_body(12, "second").await;
    assert_eq!(server.page.post("api/hand", json!({})).await.status(), 200);
    assert_eq!(
        server
            .agent_post("received", json!({"through":through}))
            .await
            .status(),
        200
    );
    let (_, pending) = server.wait(Some(0)).await;
    assert_eq!(
        handed_events(&pending)[0]["comments"][0]["comment"]["body"],
        "second"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn explanation_updates_are_atomic_under_concurrency_and_storage_failure() {
    let server = AgentServer::start().await;
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let update = json!({"expected_revision":0,"base_display_version":context["diff_display_version"],"sections":explanation_sections()});
    let (a, b) = tokio::join!(
        server.agent_post("explain", update.clone()),
        server.agent_post("explain", update)
    );
    let mut status = [a.status().as_u16(), b.status().as_u16()];
    status.sort();
    assert_eq!(status, [200, 409]);
    let before: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let accepted_before = server.sink.accepted.lock().unwrap().last().unwrap().clone();
    server.sink.fail.store(true, Ordering::SeqCst);
    assert_eq!(server.agent_post("explain",json!({"expected_revision":1,"base_display_version":context["diff_display_version"],"sections":explanation_sections()})).await.status(),500);
    let after: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(before, after);
    assert_eq!(
        server.sink.accepted.lock().unwrap().last().unwrap(),
        &accepted_before
    );
}

#[tokio::test]
async fn the_page_explanation_api_needs_the_page_token() {
    let server = AgentServer::start().await;
    let wrong_page = http()
        .post(format!(
            "{}api/explanation",
            server.page.url.replace("test-token", "wrong")
        ))
        .header("Origin", &server.page.origin)
        .json(&json!({"op":"hold","screen":"reader","revision":1}))
        .send()
        .await
        .unwrap();
    assert_eq!(wrong_page.status(), 404);
}

#[tokio::test]
async fn explanation_accepts_known_old_code_bases_but_not_unknown_tokens_or_current_unknown_targets()
 {
    let server = AgentServer::start().await;
    let before: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let current: Value = server
        .page
        .get("api/review?refresh=1")
        .await
        .json()
        .await
        .unwrap();
    let mut sections = explanation_sections();
    sections[0]["blocks"][0]["references"] = json!([{"type":"code","unit":null,"group_id":"missing","path":"not-present.txt","side":"new","start_line":null,"end_line":null}]);
    let mut update = json!({"expected_revision":0,"base_display_version":before["diff_display_version"],"sections":sections});
    assert_eq!(
        server.agent_post("explain", update.clone()).await.status(),
        200
    );
    update["expected_revision"] = json!(1);
    update["base_display_version"] = current["diff_display_version"].clone();
    assert_eq!(
        server.agent_post("explain", update.clone()).await.status(),
        400
    );
    for token in ["another-review:1", "01TESTREVIEW:999", "01TESTREVIEW:0"] {
        update["base_display_version"] = json!(token);
        assert_eq!(
            server.agent_post("explain", update.clone()).await.status(),
            400
        );
    }
    assert_eq!(
        server
            .agent_post("context", json!({}))
            .await
            .json::<Value>()
            .await
            .unwrap()["explanation_revision"],
        1
    );
}

/// 説明を版 1 から 128 まで更新し、`held` が選んだ版を `screen` の画面に保持させる。版の数の上限
/// （128）に達しているので、次の更新は古い版を 1 つ外さないと入らない。返すのはその次の更新。
async fn fill_explanation_history(
    server: &AgentServer,
    screen: &str,
    held: impl Fn(u64) -> bool,
) -> Value {
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let update = |expected: u64| json!({"expected_revision":expected,"base_display_version":context["diff_display_version"],"sections":explanation_sections()});
    for revision in 1..=128 {
        assert_eq!(
            server
                .agent_post("explain", update(revision - 1))
                .await
                .status(),
            200
        );
        if held(revision) {
            assert_eq!(
                server
                    .page
                    .post(
                        "api/explanation",
                        json!({"op":"hold","screen":screen,"revision":revision})
                    )
                    .await
                    .status(),
                200
            );
        }
    }
    update(128)
}

/// 画面の通知の流れを開く。応答のヘッダが届いた時点で、サーバはその画面をつながっているとみなす。
async fn open_screen_stream(server: &AgentServer, screen: &str) -> reqwest::Response {
    let stream = server
        .page
        .get(&format!("api/events?screen={screen}"))
        .await;
    assert_eq!(stream.status(), 200);
    stream
}

#[tokio::test]
async fn versions_held_by_a_connected_screen_are_not_discarded_to_accept_an_over_capacity_update() {
    let server = AgentServer::start().await;
    let _stream = open_screen_stream(&server, "reader").await;
    let update = fill_explanation_history(&server, "reader", |_| true).await;
    let before = server.sink.last_state();
    assert_eq!(
        server.agent_post("explain", update.clone()).await.status(),
        413
    );
    assert_eq!(server.sink.last_state(), before);
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let refreshed: Value = server
        .page
        .get("api/review?refresh=1")
        .await
        .json()
        .await
        .unwrap();
    assert_ne!(
        refreshed["diff_display_version"],
        context["diff_display_version"]
    );
    assert_eq!(server.sink.last_state().explanation, before.explanation);
    assert_eq!(
        server.page.get("api/explanation?revision=1").await.status(),
        200
    );
    assert_eq!(
        server
            .page
            .post(
                "api/explanation",
                json!({"op":"release","screen":"reader","revision":1})
            )
            .await
            .status(),
        200
    );
    assert_eq!(server.agent_post("explain", update).await.status(), 200);
    assert_eq!(
        server.page.get("api/explanation?revision=1").await.status(),
        404
    );
}

#[tokio::test]
async fn versions_held_by_a_screen_without_an_event_stream_are_discarded_when_room_is_needed() {
    let server = AgentServer::start().await;
    let update = fill_explanation_history(&server, "closed", |_| true).await;
    assert_eq!(server.agent_post("explain", update).await.status(), 200);
    assert_eq!(
        server.page.get("api/explanation?revision=1").await.status(),
        404
    );
    assert_eq!(
        server.page.get("api/explanation?revision=2").await.status(),
        200
    );
    assert_eq!(
        server
            .page
            .post(
                "api/explanation",
                json!({"op":"hold","screen":"closed","revision":1})
            )
            .await
            .status(),
        404
    );
}

#[tokio::test]
async fn a_version_held_by_a_screen_without_an_event_stream_stays_while_other_versions_make_room() {
    let server = AgentServer::start().await;
    let update = fill_explanation_history(&server, "closed", |revision| revision == 1).await;
    assert_eq!(server.agent_post("explain", update).await.status(), 200);
    assert_eq!(
        server.page.get("api/explanation?revision=1").await.status(),
        200
    );
    assert_eq!(
        server.page.get("api/explanation?revision=2").await.status(),
        404
    );
}

#[tokio::test]
async fn holds_stop_counting_when_the_room_is_needed_after_the_screen_stream_closes() {
    let server = AgentServer::start().await;
    let stream = open_screen_stream(&server, "reader").await;
    let update = fill_explanation_history(&server, "reader", |_| true).await;
    assert_eq!(
        server.agent_post("explain", update.clone()).await.status(),
        413
    );

    drop(stream);

    eventually(
        "the update being accepted after the stream closed",
        async || server.agent_post("explain", update.clone()).await.status(),
        |status| *status == 200,
    )
    .await;
    assert_eq!(
        server.page.get("api/explanation?revision=1").await.status(),
        404
    );
}

#[tokio::test]
async fn code_imports_without_explanation_continue_past_4096_generations() {
    let server = AgentServer::start().await;
    for generation in 2..=4098 {
        let response = server.page.get("api/review?refresh=1").await;
        assert_eq!(response.status(), 200);
        let review: Value = response.json().await.unwrap();
        assert_eq!(
            review["diff_display_version"],
            format!("01TESTREVIEW:{generation}")
        );
        assert!(review["explanation"].is_null());
    }
    let saved = server.sink.last_state();
    assert_eq!(saved.display.unwrap().issued, 4098);
    assert!(saved.explanation.is_none());
}

#[tokio::test]
async fn explanation_and_parts_inputs_refuse_duplicate_keys_before_mutating_state() {
    let server = AgentServer::start().await;
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let explanation = format!(
        "{{\"expected_revision\":0,\"expected_revision\":0,\"base_display_version\":{},\"sections\":{}}}",
        context["diff_display_version"],
        explanation_sections()
    );
    for (action, body) in [
        ("explain", explanation.as_str()),
        (
            "reply",
            r#"{"writes":[{"type":"message","body":"first","body":"second"}]}"#,
        ),
        (
            "reply",
            r#"{"writes":[{"type":"message","parts":[{"type":"text","body":"one","body":"two"}]}]}"#,
        ),
    ] {
        let response = http()
            .post(server.agent_url(&server.agent_token, action))
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
    }
    let review: Value = server.page.get("api/review").await.json().await.unwrap();
    assert!(review["explanation"].is_null());
    assert!(review["messages"].as_array().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn submit_claiming_first_refuses_the_explanation_while_result_content_is_gated() {
    let (release, wait) = std::sync::mpsc::channel();
    let gate = Arc::new(GenerationGate {
        entered: tokio::sync::Notify::new(),
        release: Mutex::new(wait),
    });
    let source = Arc::new(GatedContentSource {
        inner: Arc::new(FakeSource::new()),
        gate: gate.clone(),
        blocked: AtomicBool::new(false),
    });
    let server = AgentServer::start_with(source.clone()).await;
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    server.page.add_comment_with_body(11, "question").await;
    source.blocked.store(true, Ordering::SeqCst);
    let url = server.page.url.clone();
    let origin = server.page.origin.clone();
    let mut submit = tokio::spawn(async move {
        post_json(&url, &origin, "api/submit", json!({"verdict":"approved"})).await
    });
    until_reached(
        "the submit reading the gated content",
        gate.entered.notified(),
        &mut submit,
    )
    .await;
    assert_eq!(server.agent_post("explain",json!({"expected_revision":0,"base_display_version":context["diff_display_version"],"sections":explanation_sections()})).await.status(),409);
    release.send(()).unwrap();
    let response = submit.await.unwrap();
    assert_eq!(response.status(), 200);
    assert!(response.json::<Value>().await.unwrap()["result"]["explanation"].is_null());
    server.page.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn submit_started_after_the_explanation_save_began_includes_the_explanation() {
    let sink = Arc::new(RecordingSink::default());
    let server = AgentServer::start_with_sink(Arc::new(FakeSource::new()), sink.clone()).await;
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let (release, wait) = std::sync::mpsc::channel();
    let gate = Arc::new(GenerationGate {
        entered: tokio::sync::Notify::new(),
        release: Mutex::new(wait),
    });
    *sink.explanation_gate.lock().unwrap() = Some(gate.clone());
    let url = server.agent_url(&server.agent_token, "explain");
    let update = json!({"expected_revision":0,"base_display_version":context["diff_display_version"],"sections":explanation_sections()});
    let mut explain =
        tokio::spawn(async move { http().post(url).json(&update).send().await.unwrap() });
    until_reached(
        "the explanation save starting",
        gate.entered.notified(),
        &mut explain,
    )
    .await;
    // 説明の保存が始まってから submit を出す。submit が保存の門に着いて待っていることは外から
    // 観測できず、門はすぐ開けるので、ほとんどの実行で submit は保存が終わった後に届く。保存と
    // submit の競合の検査ではない。逆の順（submit が先に請求する）は
    // submit_claiming_first_refuses_the_explanation_while_result_content_is_gated が確かめる。
    let url = server.page.url.clone();
    let origin = server.page.origin.clone();
    let submit = tokio::spawn(async move {
        post_json(&url, &origin, "api/submit", json!({"verdict":"approved"})).await
    });
    release.send(()).unwrap();
    assert_eq!(explain.await.unwrap().status(), 200);
    let result: Value = submit.await.unwrap().json().await.unwrap();
    assert_eq!(result["result"]["explanation"]["current_revision"], 1);
    server.page.finish().await;
}

#[tokio::test]
async fn explanation_notifications_do_not_emit_code_updates_or_conversation_events() {
    let server = AgentServer::start().await;
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let mut sse = server.page.events().await;
    assert_eq!(server.agent_post("explain",json!({"expected_revision":0,"base_display_version":context["diff_display_version"],"sections":explanation_sections()})).await.status(),200);
    let notification = sse.expect_next("explanation").await;
    assert_eq!(notification["revision"], 1);
    assert_eq!(
        notification["base_display_version"],
        context["diff_display_version"]
    );
    // 次の更新を区切りにして、間に別の通知が混ざらないことを確認する。
    explain_revision(&server, 2, "second").await;
    assert_eq!(sse.expect_next("explanation").await["revision"], 2);
    assert!(server.sink.last_state().channel.events.is_empty());
}

#[tokio::test]
async fn old_code_bases_still_require_the_reference_unit_shape_of_this_review() {
    let server = AgentServer::start().await;
    let old: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    server.page.get("api/review?refresh=1").await;
    let mut sections = explanation_sections();
    sections[0]["blocks"][0]["references"] = json!([{"type":"code","unit":"file","group_id":"all","path":"old.txt","side":"new","start_line":null,"end_line":null}]);
    assert_eq!(server.agent_post("explain",json!({"expected_revision":0,"base_display_version":old["diff_display_version"],"sections":sections})).await.status(),400);
}

/// 説明を版 `revision` に差し替える。本文はブロックの文字だけを変え、その節の並びを返す。
async fn explain_revision(server: &AgentServer, revision: u64, body: &str) -> Value {
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let mut sections = explanation_sections();
    sections[0]["blocks"][0]["part"]["body"] = json!(body);
    let update = json!({"expected_revision":revision - 1,"base_display_version":context["diff_display_version"],"sections":sections});
    assert_eq!(server.agent_post("explain", update).await.status(), 200);
    sections
}

/// 説明（今の版 2）があっても、説明へのコメントが無い結果は説明の版を載せない。submit の結果と
/// `kemi wait` の `submitted.result` は同じ文書（R-EXPLANATION-RESULT）。
#[tokio::test]
async fn a_result_without_explanation_comments_carries_the_current_revision_but_no_versions() {
    let server = AgentServer::start().await;
    explain_revision(&server, 1, "first").await;
    explain_revision(&server, 2, "second").await;
    server.page.add_comment_with_body(11, "question").await;
    let waiting = {
        let url = server.agent_url(&server.agent_token, "wait");
        tokio::spawn(async move {
            http()
                .post(url)
                .json(&json!({ "timeout_ms": null }))
                .send()
                .await
                .unwrap()
                .json::<Value>()
                .await
                .unwrap()
        })
    };
    server.wait_until_status("waiting").await;

    let response = server
        .page
        .post("api/submit", json!({"verdict": "changes_requested"}))
        .await;

    assert_eq!(response.status(), 200);
    let answer = tokio::time::timeout(WAIT_LIMIT, waiting)
        .await
        .unwrap()
        .unwrap();
    let submitted = answer["events"].as_array().unwrap().last().unwrap().clone();
    let expected = json!({"current_revision": 2, "versions": []});
    assert_eq!(submitted["type"], "submitted");
    assert_eq!(submitted["result"]["kemi"], 5);
    assert_eq!(submitted["result"]["explanation"], expected);
    let result = server.page.finish().await;
    assert_eq!(result["comments"][0]["target_type"], "file");
    assert_eq!(result["explanation"], expected);
}

/// 版 1 のブロックへの説明コメントがあれば、保持中の版を昇順で全部載せる。submit の前に
/// そのコメントを消せば、説明へのコメントが無い結果として版を載せない。
#[tokio::test]
async fn an_explanation_comment_carries_every_retained_version_until_it_is_deleted() {
    for delete in [false, true] {
        let server = AgentServer::start().await;
        let first = explain_revision(&server, 1, "first").await;
        let comment: Value = server
            .page
            .post(
                "api/comment",
                json!({"op":"add_explanation","explanation_revision":1,"block_id":"intent","body":"question"}),
            )
            .await
            .json()
            .await
            .unwrap();
        let second = explain_revision(&server, 2, "second").await;
        if delete {
            let deleted = server
                .page
                .post("api/comment", json!({"op":"delete","id":comment["id"]}))
                .await;
            assert_eq!(deleted.status(), 200);
        }

        let response = server
            .page
            .post("api/submit", json!({"verdict": "changes_requested"}))
            .await;

        assert_eq!(response.status(), 200);
        let result = server.page.finish().await;
        assert_eq!(result["explanation"]["current_revision"], 2, "{delete}");
        let versions = result["explanation"]["versions"].as_array().unwrap();
        if delete {
            assert!(versions.is_empty(), "{versions:?}");
        } else {
            assert_eq!(versions.len(), 2);
            assert_eq!(versions[0]["revision"], 1);
            assert_eq!(versions[0]["sections"], first);
            assert_eq!(versions[1]["revision"], 2);
            assert_eq!(versions[1]["sections"], second);
        }
    }
}

// ---- 抜粋と図の要素の参照の受け取り（R-EXPLANATION-LINES） ----

fn line_reference(path: &str, side: &str, start: u32, end: u32) -> Value {
    json!({"type":"code","unit":null,"group_id":"g1","path":path,"side":side,"start_line":start,"end_line":end})
}

fn excerpt(path: &str, start: u32, end: u32) -> Value {
    json!({"type":"excerpt","reference":line_reference(path, "new", start, end)})
}

/// 1 つの節に、各パーツを 1 つずつ持つブロックを並べた説明。
fn sections_with(parts: Vec<Value>, references: Value) -> Value {
    let blocks: Vec<Value> = parts
        .into_iter()
        .enumerate()
        .map(|(i, part)| json!({"id":format!("b{i}"),"part":part,"references":if i == 0 { references.clone() } else { json!([]) }}))
        .collect();
    json!([{"id":"overview","title":"Overview","blocks":blocks}])
}

async fn agent_context(server: &AgentServer) -> Value {
    server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap()
}

async fn explain_at(
    server: &AgentServer,
    expected: u64,
    base: &Value,
    sections: Value,
) -> (u16, String) {
    let response = server
        .agent_post(
            "explain",
            json!({"expected_revision":expected,"base_display_version":base,"sections":sections}),
        )
        .await;
    let status = response.status().as_u16();
    (status, response.text().await.unwrap())
}

fn counted(source: FakeSource) -> (Arc<CountingSource>, SideReads) {
    let sides = Arc::new(Mutex::new(Vec::new()));
    let source = Arc::new(CountingSource {
        inner: Box::new(source),
        reads: Arc::default(),
        sides: sides.clone(),
    });
    (source, sides)
}

fn with_text_file(source: FakeSource, id: &str, path: &str, old: &str, new: &str) -> FakeSource {
    source.with_file(
        file_entry(id, path),
        FileContent {
            old: Some(old.as_bytes().to_vec()),
            new: Some(new.as_bytes().to_vec()),
        },
    )
}

#[tokio::test]
async fn line_references_on_entries_without_line_counts_are_confirmed_by_reading_only_the_pointed_entries()
 {
    let source = with_text_file(
        FakeSource::new(),
        "f20",
        "src/b.rs",
        "b1\nb2\n",
        "b1\nB2\nb3\n",
    );
    let source = with_text_file(source, "f21", "src/c.rs", "c\n", "C\n");
    let (source, sides) = counted(source);
    let server = AgentServer::start_with(source).await;
    let context = agent_context(&server).await;
    let sections = sections_with(
        vec![
            json!({"type":"text","body":"see"}),
            excerpt("src/b.rs", 2, 3),
        ],
        json!([line_reference("src/a.rs", "new", 11, 11)]),
    );
    let (status, body) = explain_at(&server, 0, &context["diff_display_version"], sections).await;
    assert_eq!(status, 200, "{body}");
    let mut read = sides.lock().unwrap().clone();
    read.sort_by(|a, b| (a.0.as_str(), a.1 as u8).cmp(&(b.0.as_str(), b.1 as u8)));
    assert_eq!(
        read,
        [
            ("f1".to_string(), Side::New),
            ("f20".to_string(), Side::Old),
            ("f20".to_string(), Side::New),
        ]
    );
}

#[tokio::test]
async fn context_line_counts_stay_null_after_an_excerpt_was_read() {
    let server = AgentServer::start().await;
    let context = agent_context(&server).await;
    let sections = sections_with(vec![excerpt("src/a.rs", 1, 2)], json!([]));
    let (status, body) = explain_at(&server, 0, &context["diff_display_version"], sections).await;
    assert_eq!(status, 200, "{body}");
    let after = agent_context(&server).await;
    assert_eq!(after["references"]["code"][0]["path"], "src/a.rs");
    assert!(after["references"]["code"][0]["new_lines"].is_null());
    assert!(after["references"]["code"][0]["old_lines"].is_null());
}

#[tokio::test]
async fn excerpts_and_element_references_are_confirmed_against_current_metadata_even_for_an_old_base()
 {
    let server = AgentServer::start().await;
    let old = agent_context(&server).await["diff_display_version"].clone();
    let current: Value = server
        .page
        .get("api/review?refresh=1")
        .await
        .json()
        .await
        .unwrap();
    assert_ne!(old, current["diff_display_version"]);
    let flow = |reference: Value| json!({"type":"flow","title":"F","role":"example","nodes":[{"id":"work","kind":"process","label":"W"}],"edges":[],"element_references":{"work":[reference]}});
    let missing_block = json!([{"type":"code","unit":null,"group_id":"missing","path":"not-present.txt","side":"new","start_line":1,"end_line":1}]);
    let accepted = sections_with(
        vec![
            excerpt("src/a.rs", 11, 11),
            flow(line_reference("src/a.rs", "old", 1, 21)),
        ],
        missing_block.clone(),
    );
    let (status, body) = explain_at(&server, 0, &old, accepted).await;
    assert_eq!(status, 200, "{body}");
    for (part, reason) in [
        (
            excerpt("src/a.rs", 21, 22),
            "blocks[0].part.reference: line range is outside this display version",
        ),
        (
            excerpt("missing.rs", 1, 1),
            "blocks[0].part.reference: reference target is missing or ambiguous",
        ),
        (
            flow(line_reference("src/a.rs", "old", 1, 22)),
            "blocks[0].part.element_references.work[0]: line range is outside",
        ),
    ] {
        let (status, body) = explain_at(
            &server,
            1,
            &old,
            sections_with(vec![part], missing_block.clone()),
        )
        .await;
        assert_eq!(status, 400);
        assert!(body.contains(reason), "{body}");
    }
    assert_eq!(agent_context(&server).await["explanation_revision"], 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_excerpt_on_a_binary_or_skipped_entry_or_an_unready_unit_is_refused_with_its_reason() {
    let mut skipped = file_entry("f22", "src/skipped.rs");
    skipped.content_skipped = true;
    let source = FakeSource::new()
        .with_file(
            skipped,
            FileContent {
                old: Some(b"a\n".to_vec()),
                new: Some(b"a\n".to_vec()),
            },
        )
        .with_file(
            file_entry("f23", "src/gone.rs"),
            FileContent {
                old: None,
                new: None,
            },
        );
    let mut source = source;
    source.contents.remove("f23");
    let server = AgentServer::start_with(Arc::new(source)).await;
    let base = agent_context(&server).await["diff_display_version"].clone();
    for (path, reason) in [
        (
            "assets/logo.png",
            "line count is unknown for this display version",
        ),
        (
            "src/skipped.rs",
            "line count is unknown for this display version",
        ),
        ("src/gone.rs", "referenced content cannot be read"),
    ] {
        let (status, body) = explain_at(
            &server,
            0,
            &base,
            sections_with(vec![excerpt(path, 1, 1)], json!([])),
        )
        .await;
        assert_eq!(status, 400, "{path}");
        assert!(
            body.contains(&format!("blocks[0].part.reference: {reason}")),
            "{body}"
        );
    }

    let (repo, base) = range_repo();
    let (release, gate) = std::sync::mpsc::channel();
    let source = Arc::new(GatedSource {
        inner: Box::new(range_source(&repo, &base, "HEAD", GroupBy::File)),
        gated: GroupBy::Commit,
        gate: Mutex::new(gate),
    });
    let server = AgentServer::start_with(source).await;
    let review: Value = server.page.get("api/review").await.json().await.unwrap();
    let commit = repo.git(&["rev-parse", "HEAD~1"]).trim().to_string();
    let part = json!({"type":"excerpt","reference":{"type":"code","unit":"commit","group_id":commit,"path":"b.txt","side":"new","start_line":1,"end_line":1}});
    let (status, body) = explain_at(
        &server,
        0,
        &review["diff_display_version"],
        sections_with(vec![part], json!([])),
    )
    .await;
    assert_eq!(status, 400);
    assert!(
        body.contains(
            "blocks[0].part.reference: reference list is not ready for this display version"
        ),
        "{body}"
    );
    release.send(()).unwrap();
    server.page.task.abort();
}

#[tokio::test]
async fn saved_lines_that_push_an_explanation_or_a_reply_one_byte_over_the_string_total_are_refused_with_the_reference_path()
 {
    const LIMIT: usize = 524_288;
    let titled = |title: &str| json!({"type":"excerpt","reference":line_reference("src/long.rs", "new", 1, 1),"title":title});
    // 本文 1 行のファイル。長さは、説明の文字列値の合計がちょうど上限になるように後で決める。
    let probe = AgentServer::start().await;
    let base = agent_context(&probe).await["diff_display_version"].clone();
    let sections = sections_with(vec![titled("a")], json!([]));
    let without_lines = kemi_core::domain::parts_validation::string_bytes(
        &json!({"revision":1,"base_display_version":base,"sections":sections}),
    );
    let reply_excerpt = |title: &str| json!({"type":"excerpt","reference":line_reference("src/reply.rs", "new", 1, 1),"title":title});
    let reply_without_lines =
        kemi_core::domain::parts_validation::string_bytes(&json!([reply_excerpt("a")]));
    let line = |length: usize| format!("{}\n", "x".repeat(length));
    let source = with_text_file(
        FakeSource::new(),
        "f24",
        "src/long.rs",
        "",
        &line(LIMIT - without_lines),
    );
    let source = with_text_file(
        source,
        "f25",
        "src/reply.rs",
        "",
        &line(LIMIT - reply_without_lines),
    );
    let server = AgentServer::start_with(Arc::new(source)).await;
    let base = agent_context(&server).await["diff_display_version"].clone();
    assert_eq!(base, json!(base.as_str().unwrap()));
    let (status, body) = explain_at(
        &server,
        0,
        &base,
        sections_with(vec![titled("a")], json!([])),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = explain_at(
        &server,
        1,
        &base,
        sections_with(vec![titled("ab")], json!([])),
    )
    .await;
    assert_eq!(status, 400);
    assert!(
        body.contains("blocks[0].part.reference: saved lines"),
        "{body}"
    );
    assert_eq!(agent_context(&server).await["explanation_revision"], 1);

    let (status, body) = server
        .reply(json!([{"type":"message","parts":[reply_excerpt("a")]}]))
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = server
        .reply(json!([{"type":"message","parts":[reply_excerpt("ab")]}]))
        .await;
    assert_eq!(status, 400);
    assert!(
        body.to_string().contains("parts[0].reference: saved lines"),
        "{body}"
    );
    let review: Value = server.page.get("api/review").await.json().await.unwrap();
    assert_eq!(review["messages"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn line_references_are_read_one_side_under_a_focus_source() {
    let sides = Arc::new(Mutex::new(Vec::new()));
    let focused = FocusSource::new(
        Box::new(CountingSource {
            inner: Box::new(FakeSource::new()),
            reads: Arc::default(),
            sides: sides.clone(),
        }),
        serde_json::from_value(json!({})).unwrap(),
    );
    let server = AgentServer::start_with(Arc::new(focused)).await;
    let base = agent_context(&server).await["diff_display_version"].clone();
    let sections = sections_with(
        vec![json!({"type":"text","body":"see"})],
        json!([line_reference("src/a.rs", "old", 1, 2)]),
    );
    let (status, body) = explain_at(&server, 0, &base, sections).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(*sides.lock().unwrap(), [("f1".to_string(), Side::Old)]);
}

// ---- 保存した行の保存と画面への応答（R-EXPLANATION-LINES） ----

/// 差し替えられるソース。取り込み直し（`api/review?refresh=1`）でコードが変わったことにする。
struct SwapSource {
    current: Mutex<Arc<FakeSource>>,
}

impl SwapSource {
    fn new(source: FakeSource) -> Arc<Self> {
        Arc::new(SwapSource {
            current: Mutex::new(Arc::new(source)),
        })
    }

    fn swap(&self, source: FakeSource) {
        *self.current.lock().unwrap() = Arc::new(source);
    }

    fn now(&self) -> Arc<FakeSource> {
        self.current.lock().unwrap().clone()
    }
}

impl ReviewSource for SwapSource {
    fn review(&self) -> Result<ReviewMeta, SourceError> {
        self.now().review()
    }

    fn content(&self, file_id: &str) -> Result<FileContent, SourceError> {
        self.now().content(file_id)
    }

    fn content_side(&self, file_id: &str, side: Side) -> Result<Option<Vec<u8>>, SourceError> {
        self.now().content_side(file_id, side)
    }
}

/// 保存した行の本文だけを、並びのまま取り出す。
fn line_texts(lines: &Value) -> Vec<String> {
    lines
        .as_array()
        .unwrap_or_else(|| panic!("saved lines: {lines}"))
        .iter()
        .map(|line| line["text"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn saved_lines_are_absent_from_result_wait_context_and_the_comment_quote() {
    let source = with_text_file(
        FakeSource::new(),
        "f20",
        "src/s.rs",
        "keep\nSAVED_OLD_TEXT\n",
        "keep\nSAVED_NEW_TEXT\n",
    );
    let server = AgentServer::start_with(Arc::new(source)).await;
    let context = agent_context(&server).await;
    let sections = sections_with(vec![excerpt("src/s.rs", 1, 2)], json!([]));
    let (status, body) = explain_at(&server, 0, &context["diff_display_version"], sections).await;
    assert_eq!(status, 200, "{body}");
    let comment: Value = server
        .page
        .post(
            "api/comment",
            json!({"op":"add_explanation","explanation_revision":1,"block_id":"b0","body":"question"}),
        )
        .await
        .json()
        .await
        .unwrap();
    let reply = server
        .agent_post(
            "reply",
            json!({"writes":[{"type":"reply","comment_id":comment["id"],"parts":[excerpt("src/s.rs", 2, 2)]},{"type":"message","parts":[excerpt("src/s.rs", 1, 1)]}]}),
        )
        .await;
    assert_eq!(reply.status(), 200, "{}", reply.text().await.unwrap());
    // 画面には出る。
    let review = server.page.get_json("api/review").await;
    assert_eq!(
        line_texts(&review["explanation"]["lines"]["b0"]["excerpt"]),
        ["keep", "SAVED_OLD_TEXT", "SAVED_NEW_TEXT"]
    );
    // 引用の行は、同じ版の同じブロックへのコメントが何件あっても一覧に 1 回だけ載る。
    assert!(
        review["comments"][0].get("quote_lines").is_none(),
        "{review}"
    );
    assert_eq!(
        line_texts(&review["quote_lines"]["1"]["b0"]["excerpt"]),
        ["keep", "SAVED_OLD_TEXT", "SAVED_NEW_TEXT"]
    );
    assert_eq!(
        line_texts(&comment["quote_lines"]["excerpt"]),
        ["keep", "SAVED_OLD_TEXT", "SAVED_NEW_TEXT"]
    );
    assert_eq!(
        line_texts(&review["comments"][0]["replies"][0]["lines"]["0"]["excerpt"]),
        ["SAVED_NEW_TEXT"]
    );
    assert_eq!(
        line_texts(&review["messages"][0]["lines"]["0"]["excerpt"]),
        ["keep"]
    );
    let after = agent_context(&server).await.to_string();
    let waiting = {
        let url = server.agent_url(&server.agent_token, "wait");
        tokio::spawn(async move {
            http()
                .post(url)
                .json(&json!({ "timeout_ms": null }))
                .send()
                .await
                .unwrap()
                .json::<Value>()
                .await
                .unwrap()
        })
    };
    server.wait_until_status("waiting").await;
    let response = server
        .page
        .post("api/submit", json!({"verdict": "changes_requested"}))
        .await;
    assert_eq!(response.status(), 200);
    let wait = tokio::time::timeout(WAIT_LIMIT, waiting)
        .await
        .unwrap()
        .unwrap();
    let result = server.page.finish().await;
    assert_eq!(
        result["comments"][0]["explanation"]["quote"]["block"]["part"],
        excerpt("src/s.rs", 1, 2)
    );
    for (name, json) in [
        ("context", after),
        ("wait", wait.to_string()),
        ("result", result.to_string()),
    ] {
        assert!(!json.contains("SAVED_"), "{name}: {json}");
        assert!(!json.contains("\"lines\""), "{name}: {json}");
        assert!(!json.contains("quote_lines"), "{name}: {json}");
    }
}

#[tokio::test]
async fn a_comment_on_a_revision_one_excerpt_keeps_revision_one_lines_after_revision_two_reads_new_ones()
 {
    let first = || {
        with_text_file(
            FakeSource::new(),
            "f20",
            "src/s.rs",
            "a\nb\nc\n",
            "a\nb\nc\n",
        )
    };
    let source = SwapSource::new(first());
    let server = AgentServer::start_with(source.clone()).await;
    let sections = sections_with(vec![excerpt("src/s.rs", 1, 2)], json!([]));
    let context = agent_context(&server).await;
    let (status, body) = explain_at(
        &server,
        0,
        &context["diff_display_version"],
        sections.clone(),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let comment = server
        .page
        .post(
            "api/comment",
            json!({"op":"add_explanation","explanation_revision":1,"block_id":"b0","body":"question"}),
        )
        .await;
    assert_eq!(comment.status(), 200);
    source.swap(with_text_file(
        FakeSource::new(),
        "f20",
        "src/s.rs",
        "a\nb\nc\n",
        "x\nb\nc\n",
    ));
    assert_eq!(server.page.get("api/review?refresh=1").await.status(), 200);
    let context = agent_context(&server).await;
    let (status, body) = explain_at(&server, 1, &context["diff_display_version"], sections).await;
    assert_eq!(status, 200, "{body}");

    let second = server.page.get_json("api/explanation?revision=2").await;
    assert_eq!(line_texts(&second["lines"]["b0"]["excerpt"]), ["x", "b"]);
    let first = server.page.get_json("api/explanation?revision=1").await;
    assert_eq!(line_texts(&first["lines"]["b0"]["excerpt"]), ["a", "b"]);
    let review = server.page.get_json("api/review").await;
    assert_eq!(
        line_texts(&review["explanation"]["lines"]["b0"]["excerpt"]),
        ["x", "b"]
    );
    assert_eq!(
        line_texts(&review["quote_lines"]["1"]["b0"]["excerpt"]),
        ["a", "b"]
    );
    assert!(review["quote_lines"].get("2").is_none(), "{review}");
}

#[tokio::test]
async fn the_current_lines_of_a_reference_are_read_by_file_id_and_refused_with_a_reason_otherwise()
{
    let server = TestServer::start().await;
    let lines = server
        .get_json("api/lines/f1?side=new&start=10&end=11")
        .await;
    assert_eq!(
        lines["lines"],
        json!([
            {"kind":"unchanged","old_line":10,"new_line":10,"text":"top9"},
            {"kind":"delete","old_line":11,"new_line":null,"text":"old"},
            {"kind":"add","old_line":null,"new_line":11,"text":"new"},
        ])
    );
    for (query, status, reason) in [
        (
            "f1?side=new&start=21&end=22",
            422,
            "line range is outside this display version",
        ),
        (
            "f2?side=new&start=1&end=1",
            422,
            "referenced content cannot be read",
        ),
        ("missing?side=new&start=1&end=1", 404, "file not found"),
    ] {
        let response = server.get(&format!("api/lines/{query}")).await;
        assert_eq!(response.status(), status, "{query}");
        assert!(response.text().await.unwrap().contains(reason), "{query}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_current_lines_follow_a_file_edited_on_disk_before_refresh() {
    let repo = TempRepo::new();
    repo.write("c.txt", "1\n2\n3\n");
    repo.commit("base");
    repo.write("c.txt", "1\ntwo\n3\n");
    let source = Arc::new(GitSource::new(repo.path.clone(), GitMode::Worktree));
    let server = AgentServer::start_with(source).await;
    let review = server.page.get_json("api/review").await;
    let id = review["groups"][0]["files"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let query = format!("api/lines/{id}?side=new&start=2&end=3");
    let texts = |lines: &Value| -> Vec<String> {
        lines["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| {
                format!(
                    "{} {}",
                    line["kind"].as_str().unwrap(),
                    line["text"].as_str().unwrap()
                )
            })
            .collect()
    };
    assert_eq!(
        texts(&server.page.get_json(&query).await),
        ["add two", "unchanged 3"]
    );
    repo.write("c.txt", "1\nzwei\ndrei\n");
    assert_eq!(
        texts(&server.page.get_json(&query).await),
        ["add zwei", "add drei"]
    );
    repo.write("c.txt", "1\ntwo\n3\n");
    assert_eq!(
        texts(&server.page.get_json(&query).await),
        ["add two", "unchanged 3"]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_untracked_file_edited_on_disk_before_refresh_is_judged_by_the_bytes_read_at_receipt() {
    let repo = TempRepo::new();
    repo.write("a.txt", "one\n");
    repo.commit("base");
    repo.write("u.txt", "1\n2\n3\n4\n5\n");
    let source = Arc::new(GitSource::new(repo.path.clone(), GitMode::Worktree));
    let server = AgentServer::start_with(source).await;
    let context = agent_context(&server).await;
    let entry = context["references"]["code"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["path"] == "u.txt")
        .unwrap()
        .clone();
    assert_eq!(entry["new_lines"], 5, "{entry}");
    let part = json!({"type":"excerpt","reference":{"type":"code","unit":null,"group_id":entry["group_id"],"path":"u.txt","side":"new","start_line":1,"end_line":5}});
    let comment = server.page.add_comment_with_body(1, "question").await;
    for (bytes, reason) in [
        (
            b"1\n2\n".to_vec(),
            "line range is outside this display version",
        ),
        (
            b"\0\x01binary".to_vec(),
            "line count is unknown for this display version",
        ),
    ] {
        std::fs::write(repo.path.join("u.txt"), bytes).unwrap();
        let (status, body) = explain_at(
            &server,
            0,
            &context["diff_display_version"],
            sections_with(vec![part.clone()], json!([])),
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert!(
            body.contains(&format!("blocks[0].part.reference: {reason}")),
            "{body}"
        );
        let (status, body) = server
            .reply(json!([{"type":"reply","comment_id":comment["id"],"parts":[part.clone()]}]))
            .await;
        assert_eq!(status, 400, "{body}");
        assert!(
            body.to_string()
                .contains(&format!("parts[0].reference: {reason}")),
            "{body}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_excerpt_is_refused_when_the_side_it_does_not_point_at_turns_binary_on_disk_before_refresh()
 {
    let repo = TempRepo::new();
    repo.write("c.txt", "1\n2\n3\n");
    repo.commit("base");
    repo.write("c.txt", "1\n2\nthree\n");
    let source = Arc::new(GitSource::new(repo.path.clone(), GitMode::Worktree));
    let server = AgentServer::start_with(source).await;
    let context = agent_context(&server).await;
    let entry = context["references"]["code"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["path"] == "c.txt")
        .unwrap()
        .clone();
    let part = json!({"type":"excerpt","reference":{"type":"code","unit":null,"group_id":entry["group_id"],"path":"c.txt","side":"old","start_line":1,"end_line":1}});
    let comment = server.page.add_comment_with_body(1, "question").await;
    std::fs::write(repo.path.join("c.txt"), b"\0\x01binary").unwrap();
    let reason = "line count is unknown for this display version";
    let (status, body) = explain_at(
        &server,
        0,
        &context["diff_display_version"],
        sections_with(vec![part.clone()], json!([])),
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body.contains(&format!("blocks[0].part.reference: {reason}")),
        "{body}"
    );
    let (status, body) = server
        .reply(json!([{"type":"reply","comment_id":comment["id"],"parts":[part]}]))
        .await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body.to_string()
            .contains(&format!("parts[0].reference: {reason}")),
        "{body}"
    );
}

#[tokio::test]
async fn saved_lines_are_coloured_when_shown_by_their_side_and_stay_plain_for_an_unknown_language()
{
    let server = TestServer::start().await;
    let rows = json!([
        {"kind":"unchanged","old_line":1,"new_line":1,"text":"let a = 0;"},
        {"kind":"delete","old_line":2,"new_line":null,"text":"/* old comment"},
        {"kind":"add","old_line":null,"new_line":2,"text":"let b = 1;"},
        {"kind":"unchanged","old_line":3,"new_line":3,"text":"let c = 2; */"},
        {"kind":"unchanged","old_line":4,"new_line":4,"text":"let s = \"<script>\";"},
    ]);
    let colour = |path: &str| {
        let server = &server;
        let rows = rows.clone();
        let path = path.to_string();
        async move {
            let response = server
                .post("api/highlight", json!({"path": path, "lines": rows}))
                .await;
            assert_eq!(response.status(), 200);
            response.json::<Value>().await.unwrap()
        }
    };
    let coloured = colour("src/a.rs").await;
    let html: Vec<&str> = coloured["html"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap())
        .collect();
    assert_eq!(html.len(), 5, "{coloured}");
    // 消した行で始まるコメントは旧側の並びにだけあり、足した行と変わらない行は新側の並びで
    // 色付けするので、コメントの外のコードになる。
    assert!(html[1].contains("tok-comment"), "{}", html[1]);
    assert!(!html[2].contains("tok-comment"), "{}", html[2]);
    assert!(html[2].contains("style=\"color:"), "{}", html[2]);
    assert!(
        !html[3].starts_with("<span class=\"tok-comment\""),
        "{}",
        html[3]
    );
    assert!(
        html.iter().all(|line| !line.contains("<script")),
        "{coloured}"
    );
    assert!(html[4].contains("&lt;script&gt;"), "{}", html[4]);
    assert_eq!(colour("notes.unknownext").await["html"], Value::Null);
    server.stop();
}

/// 止めた保存の間に送るページの取得の数。1 回は約 1 ms で、要求がサーバに着くのに足りる。
const PAGE_PROBES: usize = 50;

/// 写しの凍結を動かさないサーバ。凍結の保存も門とセッションのロックを取るので、止めた保存が
/// 説明の保存だけになるようにする。
async fn server_without_freezing() -> AgentServer {
    let sink = Arc::new(RecordingSink::default());
    sink.copy_already_saved.store(true, Ordering::SeqCst);
    AgentServer::start_with_sink(Arc::new(FakeSource::new()), sink).await
}

/// 説明の 2 版目の保存を止め（保存の門とセッションのロックを持ったまま）、その間に `request` を
/// 送って、ロックを取らないページの取得が答えることを確認する。止めた保存を進めた後の `request`
/// の応答を返す。ワーカーが 1 つのサーバで使うと、`request` がワーカーの上でロックを待てば
/// ページの取得は答えない。
async fn page_answers_while_an_explanation_save_is_held(
    server: &AgentServer,
    request: impl Future<Output = reqwest::Response> + Send + 'static,
) -> reqwest::Response {
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let first = json!({"expected_revision":0,"base_display_version":context["diff_display_version"],"sections":explanation_sections()});
    assert_eq!(server.agent_post("explain", first).await.status(), 200);
    let (release, wait) = std::sync::mpsc::channel();
    let gate = Arc::new(GenerationGate {
        entered: tokio::sync::Notify::new(),
        release: Mutex::new(wait),
    });
    *server.sink.explanation_gate.lock().unwrap() = Some(gate.clone());
    let url = server.agent_url(&server.agent_token, "explain");
    let second = json!({"expected_revision":1,"base_display_version":context["diff_display_version"],"sections":explanation_sections()});
    let mut explain =
        tokio::spawn(async move { http().post(url).json(&second).send().await.unwrap() });
    until_reached(
        "the explanation save starting",
        gate.entered.notified(),
        &mut explain,
    )
    .await;
    let requested = tokio::spawn(request);
    // 要求が門かロックに着いたことは外から観測できないので、ページの取得を続けて送る。要求が
    // ワーカーをふさげば、その後の取得は答えない。どの取得よりも要求が遅く着くと退行を見逃すが、
    // ふさがなければ何度送っても答えるので、偽に落ちることは無い。
    for _ in 0..PAGE_PROBES {
        let (status, _) = raw_get_json(server.page.port, "")
            .await
            .expect("the page waited for the held explanation save");
        assert_eq!(status, 200);
    }
    release.send(()).unwrap();
    assert_eq!(explain.await.unwrap().status(), 200);
    requested.await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_page_answers_while_an_explanation_version_waits_for_an_explanation_save() {
    let server = server_without_freezing().await;
    let url = format!("{}api/explanation", server.page.url);
    let response = page_answers_while_an_explanation_save_is_held(&server, async move {
        http().get(url).send().await.unwrap()
    })
    .await;
    assert_eq!(response.status(), 200);
    server.page.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_page_answers_while_an_explanation_update_waits_for_another_save() {
    let server = server_without_freezing().await;
    let context: Value = server
        .agent_post("context", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let url = server.agent_url(&server.agent_token, "explain");
    let late = json!({"expected_revision":1,"base_display_version":context["diff_display_version"],"sections":explanation_sections()});
    let response = page_answers_while_an_explanation_save_is_held(&server, async move {
        http().post(url).json(&late).send().await.unwrap()
    })
    .await;
    // 止めていた保存が 2 版目を書いたので、同じ版を基準にした更新は衝突として断られる。
    assert_eq!(response.status(), 409);
    server.page.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_page_answers_while_a_file_state_change_waits_for_an_explanation_save() {
    let server = server_without_freezing().await;
    let (url, origin) = (server.page.url.clone(), server.page.origin.clone());
    let response = page_answers_while_an_explanation_save_is_held(&server, async move {
        post_json(
            &url,
            &origin,
            "api/state",
            json!({"file_id": "f1", "seen": true}),
        )
        .await
    })
    .await;
    assert_eq!(response.status(), 200);
    assert!(server.sink.last_state().seen.contains("f1"));
    server.page.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_page_answers_while_an_agent_wait_waits_for_an_explanation_save() {
    let server = server_without_freezing().await;
    let url = server.agent_url(&server.agent_token, "wait");
    let response = page_answers_while_an_explanation_save_is_held(&server, async move {
        http()
            .post(url)
            .json(&json!({"timeout_ms": 0}))
            .send()
            .await
            .unwrap()
    })
    .await;
    assert_eq!(response.status(), 200);
    assert!(server.sink.last_state().channel.called);
    server.page.task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_page_answers_while_a_receipt_waits_for_an_explanation_save() {
    let server = server_without_freezing().await;
    let url = server.agent_url(&server.agent_token, "received");
    let response = page_answers_while_an_explanation_save_is_held(&server, async move {
        http()
            .post(url)
            .json(&json!({"through": 0}))
            .send()
            .await
            .unwrap()
    })
    .await;
    assert_eq!(response.status(), 200);
    server.page.task.abort();
}
