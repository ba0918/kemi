//! 掃除と一覧の並び（R-SESSION）。上限、ロック中の数え方、孤児の片付け。

use std::collections::BTreeSet;
use std::time::{Duration, SystemTime};

use super::super::*;
use super::fixtures::*;
use crate::session::cleanup::{
    Chosen, FilesSignature, ORPHAN_LOCK_MIN_AGE, choose_beyond_limits, classify, cleanup_at,
    for_each_stopped_review, remove_orphans, remove_sessions, session_updated,
};
use crate::session::files::SnapshotKind;

#[test]
fn a_session_removed_by_the_cleanup_loses_its_files_directory() {
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    for (id, updated) in [
        ("01HF7YAT00AAAAAAAAAAAAAAAA", 100),
        ("01HF7YAT00BBBBBBBBBBBBBBBB", 200),
    ] {
        let mut open = store.create(live_info(id, updated)).unwrap();
        open.save_state_at(state_with_comment(), updated).unwrap();
        saved_path(&open.save_image("c1", b"png", &no_comments()));
        drop(open);
    }

    cleanup(&scratch.dir(), &scratch.dir(), 1, u64::MAX);

    assert!(!files_dir(&scratch, "01HF7YAT00AAAAAAAAAAAAAAAA").exists());
    assert!(files_dir(&scratch, "01HF7YAT00BBBBBBBBBBBBBBBB").exists());
}

#[test]
fn session_cleanup_keeps_the_newest_sessions() {
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    for (id, updated) in [
        ("01HF7YAT00AAAAAAAAAAAAAAAA", 100),
        ("01HF7YAT00BBBBBBBBBBBBBBBB", 200),
        ("01HF7YAT00CCCCCCCCCCCCCCCC", 300),
    ] {
        let mut open = store.create(info(id, updated)).unwrap();
        open.save_state_at(state_with_comment(), updated).unwrap();
        drop(open);
    }

    cleanup(&scratch.dir(), &scratch.dir(), 2, u64::MAX);

    assert!(matches!(
        store.read("01HF7YAT00AAAAAAAAAAAAAAAA"),
        Err(SessionError::NotFound { .. })
    ));
    assert!(store.read("01HF7YAT00BBBBBBBBBBBBBBBB").is_ok());
    assert!(store.read("01HF7YAT00CCCCCCCCCCCCCCCC").is_ok());
}

#[test]
fn session_cleanup_keeps_the_total_size() {
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    // 古い方が大きく、新しい方が小さい。合計の上限で古い方だけが消える。
    let mut old = store
        .create(info("01HF7YAT00AAAAAAAAAAAAAAAA", 100))
        .unwrap();
    let mut large = copy();
    large.contents.insert(
        "big".to_string(),
        content(None, Some(&incompressible(20_000))),
    );
    old.save_frozen_copy(prepared(large), SessionState::default())
        .unwrap();
    drop(old);
    let mut newest = store
        .create(info("01HF7YAT00BBBBBBBBBBBBBBBB", 200))
        .unwrap();
    newest.save_state_at(state_with_comment(), 200).unwrap();
    drop(newest);
    let size_of = |name: &str| std::fs::metadata(scratch.dir().join(name)).unwrap().len();
    // `<id>.session` だけを数えるなら 2 件とも収まる上限。古い方の
    // `<id>.payload` を足して初めて超える（R-SESSION: 合計は 2 ファイルの合算）。
    let limit = size_of("01HF7YAT00AAAAAAAAAAAAAAAA.session")
        + size_of("01HF7YAT00BBBBBBBBBBBBBBBB.session")
        + 10;

    cleanup(&scratch.dir(), &scratch.dir(), KEEP_SESSIONS, limit);

    assert!(matches!(
        store.read("01HF7YAT00AAAAAAAAAAAAAAAA"),
        Err(SessionError::NotFound { .. })
    ));
    assert!(store.read("01HF7YAT00BBBBBBBBBBBBBBBB").is_ok());
}

#[test]
fn session_cleanup_keeps_a_locked_session_out_of_the_count() {
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    for (id, updated) in [
        ("01HF7YAT00AAAAAAAAAAAAAAAA", 100),
        ("01HF7YAT00BBBBBBBBBBBBBBBB", 200),
    ] {
        let mut held = store.create(info(id, updated)).unwrap();
        held.save_frozen_copy(prepared(copy()), SessionState::default())
            .unwrap();
    }
    let mut locked = store
        .create(info("01HF7YAT00CCCCCCCCCCCCCCCC", 300))
        .unwrap();
    locked
        .save_frozen_copy(prepared(copy()), SessionState::default())
        .unwrap();

    // 最新を開いたまま 2 件だけ残す。ロック中は消えず、件数にも数えないので、
    // 保留した古い 2 件も残る。
    cleanup(&scratch.dir(), &scratch.dir(), 2, u64::MAX);

    assert!(store.read("01HF7YAT00AAAAAAAAAAAAAAAA").is_ok());
    assert!(store.read("01HF7YAT00BBBBBBBBBBBBBBBB").is_ok());
    assert!(store.read("01HF7YAT00CCCCCCCCCCCCCCCC").is_ok());
}

#[test]
fn session_cleanup_keeps_a_locked_session_out_of_the_total_size() {
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    for (id, updated) in [
        ("01HF7YAT00AAAAAAAAAAAAAAAA", 100),
        ("01HF7YAT00BBBBBBBBBBBBBBBB", 200),
        ("01HF7YAT00CCCCCCCCCCCCCCCC", 250),
    ] {
        let mut held = store.create(info(id, updated)).unwrap();
        held.save_state_at(state_with_comment(), updated).unwrap();
    }
    // 最新のレビューは動いていて、写しが大きい。
    let mut locked = store
        .create(info("01HF7YAT00DDDDDDDDDDDDDDDD", 300))
        .unwrap();
    let mut large = copy();
    large.contents.insert(
        "big".to_string(),
        content(None, Some(&incompressible(20_000))),
    );
    locked
        .save_frozen_copy(prepared(large), SessionState::default())
        .unwrap();
    let size_of = |name: &str| std::fs::metadata(scratch.dir().join(name)).unwrap().len();
    // 保留した新しい 2 件だけが収まる上限。ロック中の大きさを数えると、その 2 件も
    // 収まらなくなる。
    let limit = size_of("01HF7YAT00BBBBBBBBBBBBBBBB.session")
        + size_of("01HF7YAT00CCCCCCCCCCCCCCCC.session")
        + 10;

    cleanup(&scratch.dir(), &scratch.dir(), KEEP_SESSIONS, limit);

    assert!(matches!(
        store.read("01HF7YAT00AAAAAAAAAAAAAAAA"),
        Err(SessionError::NotFound { .. })
    ));
    assert!(store.read("01HF7YAT00BBBBBBBBBBBBBBBB").is_ok());
    assert!(store.read("01HF7YAT00CCCCCCCCCCCCCCCC").is_ok());
    assert!(store.read("01HF7YAT00DDDDDDDDDDDDDDDD").is_ok());
}

#[test]
fn sessions_updated_at_the_same_time_are_ordered_by_the_larger_id() {
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    for id in ["01HF7YAT00AAAAAAAAAAAAAAAA", "01HF7YAT00BBBBBBBBBBBBBBBB"] {
        let mut held = store.create(info(id, 100)).unwrap();
        held.save_frozen_copy(prepared(copy()), state_with_comment())
            .unwrap();
    }

    assert_eq!(
        store
            .list()
            .unwrap()
            .iter()
            .map(|summary| summary.id.as_str())
            .collect::<Vec<_>>(),
        vec!["01HF7YAT00BBBBBBBBBBBBBBBB", "01HF7YAT00AAAAAAAAAAAAAAAA"]
    );

    cleanup(&scratch.dir(), &scratch.dir(), 1, u64::MAX);

    assert!(matches!(
        store.read("01HF7YAT00AAAAAAAAAAAAAAAA"),
        Err(SessionError::NotFound { .. })
    ));
    assert!(store.read("01HF7YAT00BBBBBBBBBBBBBBBB").is_ok());
}

#[test]
fn session_cleanup_removes_a_payload_without_its_session() {
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    let held = store
        .create(info("01HF7YAT00DDDDDDDDDDDDDDDD", 100))
        .unwrap();
    std::fs::write(
        scratch.dir().join("01HF7YAT00CCCCCCCCCCCCCCCC.payload"),
        b"orphan",
    )
    .unwrap();
    // 起動中のレビューは `<id>.payload` を書いてから `<id>.session` を書くので、
    // その間だけ同じ形になる。ロックを持っているものは消さない（R-SESSION）。
    let held_payload = scratch.dir().join("01HF7YAT00DDDDDDDDDDDDDDDD.payload");
    std::fs::write(&held_payload, b"being written").unwrap();

    let mut open = store
        .create(info("01HF7YAT00AAAAAAAAAAAAAAAA", 200))
        .unwrap();
    open.save_state_at(state_with_comment(), 200).unwrap();

    assert!(
        !scratch
            .dir()
            .join("01HF7YAT00CCCCCCCCCCCCCCCC.payload")
            .exists()
    );
    assert!(held_payload.exists());
    drop(held);
}

#[test]
fn session_cleanup_counts_the_files_directory_in_the_total_size() {
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    let mut old = store
        .create(live_info("01HF7YAT00AAAAAAAAAAAAAAAA", 100))
        .unwrap();
    old.save_state_at(state_with_comment(), 100).unwrap();
    saved_path(&old.save_image("c1", &incompressible(20_000), &no_comments()));
    drop(old);
    let mut newest = store
        .create(live_info("01HF7YAT00BBBBBBBBBBBBBBBB", 200))
        .unwrap();
    newest.save_state_at(state_with_comment(), 200).unwrap();
    drop(newest);
    let size_of = |name: &str| std::fs::metadata(scratch.dir().join(name)).unwrap().len();
    // `<id>.session` だけなら 2 件とも収まる上限。古い方の `<id>.files/` を足して
    // 初めて超える（R-SESSION: 合計には `<id>.files/` も数える）。
    let limit = size_of("01HF7YAT00AAAAAAAAAAAAAAAA.session")
        + size_of("01HF7YAT00BBBBBBBBBBBBBBBB.session")
        + 10;

    cleanup(&scratch.dir(), &scratch.dir(), KEEP_SESSIONS, limit);

    assert!(matches!(
        store.read("01HF7YAT00AAAAAAAAAAAAAAAA"),
        Err(SessionError::NotFound { .. })
    ));
    assert!(!files_dir(&scratch, "01HF7YAT00AAAAAAAAAAAAAAAA").exists());
    assert!(store.read("01HF7YAT00BBBBBBBBBBBBBBBB").is_ok());
}

#[test]
fn session_cleanup_removes_a_files_directory_without_its_session() {
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    let held = store
        .create(live_info("01HF7YAT00DDDDDDDDDDDDDDDD", 100))
        .unwrap();
    // 起動中のレビューは会話が無い間も `<id>.files/` にスナップショットを書く。
    // ロックを持っているものは消さない。
    let held_snapshot = saved_path(&held.save_snapshot(
        &page_snapshot(1, SnapshotKind::Start, "<p></p>"),
        &no_comments(),
    ));
    let left = files_dir(&scratch, "01HF7YAT00CCCCCCCCCCCCCCCC");
    std::fs::create_dir_all(&left).unwrap();
    std::fs::write(left.join("c1.png"), b"left by a killed review").unwrap();

    let mut open = store
        .create(live_info("01HF7YAT00AAAAAAAAAAAAAAAA", 200))
        .unwrap();
    open.save_state_at(state_with_comment(), 200).unwrap();

    assert!(!left.exists());
    assert!(held_snapshot.exists());
    drop(held);
}

#[test]
fn session_cleanup_evicts_a_stale_pair_by_the_limits() {
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    let id = "01HF7YAT00AAAAAAAAAAAAAAAA";
    let mut stale = store.create(info(id, 100)).unwrap();
    stale.save_state_at(state_with_comment(), 100).unwrap();
    stale
        .save_frozen_copy(prepared(copy()), state_with_comment())
        .unwrap();
    let session = scratch.dir().join(format!("{id}.session"));
    let payload = scratch.dir().join(format!("{id}.payload"));
    // 強制終了で残りうる形。「使える」でない `<id>.session` と `<id>.payload` が
    // 揃っている（公開 API だけでは作れないので、写しを置き直して作る）。
    let written = std::fs::read(&payload).unwrap();
    stale.mark_unresumable_at("interrupted", 100).unwrap();
    std::fs::write(&payload, &written).unwrap();
    drop(stale);
    let mut newest = store
        .create(info("01HF7YAT00BBBBBBBBBBBBBBBB", 200))
        .unwrap();
    newest.save_state_at(state_with_comment(), 200).unwrap();
    drop(newest);

    cleanup(&scratch.dir(), &scratch.dir(), 1, u64::MAX);

    assert!(!session.exists());
    assert!(!payload.exists());
}

#[test]
fn session_list_orders_by_updated_and_skips_unusable() {
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    // 新しい方の id を小さくして、id の順に並べても通らないようにする。
    let mut older = store
        .create(info("01HF7YAT00BBBBBBBBBBBBBBBB", 100))
        .unwrap();
    older.save_state_at(state_with_comment(), 100).unwrap();
    older
        .save_frozen_copy(prepared(copy()), state_with_comment())
        .unwrap();
    let mut newer = store
        .create(info("01HF7YAT00AAAAAAAAAAAAAAAA", 200))
        .unwrap();
    newer.save_state_at(state_with_comment(), 200).unwrap();
    newer
        .save_frozen_copy(prepared(copy()), state_with_comment())
        .unwrap();
    let mut unusable = SessionStore::new(scratch.dir())
        .with_copy_limit(1)
        .create(info("01HF7YAT00CCCCCCCCCCCCCCCC", 300))
        .unwrap();
    unusable.save_state_at(state_with_comment(), 300).unwrap();
    unusable
        .save_frozen_copy(prepared(copy()), state_with_comment())
        .unwrap();

    let listed = store.list().unwrap();

    assert_eq!(
        listed.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        vec!["01HF7YAT00AAAAAAAAAAAAAAAA", "01HF7YAT00BBBBBBBBBBBBBBBB"]
    );
    assert_eq!(listed[0].seen, 1);
    assert_eq!(listed[0].total_files, 2);
}

#[test]
fn session_cleanup_removes_orphan_lock_files() {
    let scratch = Scratch::new("session");
    std::fs::create_dir_all(scratch.dir()).unwrap();
    let lock_path = scratch.dir().join("01HF7YAT00AAAAAAAAAAAAAAAA.lock");
    std::fs::write(&lock_path, b"").unwrap();
    let written = modified(&lock_path);

    let clean_at = |now| {
        cleanup_at(
            &scratch.dir(),
            &scratch.dir(),
            KEEP_SESSIONS,
            KEEP_BYTES,
            now,
        )
    };

    // 新しすぎるロックは、始まったばかりのセッションと競合しないよう残す。
    clean_at(written + ORPHAN_LOCK_MIN_AGE - Duration::from_secs(1));
    assert!(lock_path.exists());

    // ロック中のものは他のプロセスのものなので残す。
    let held = SessionLock::acquire(&scratch.dir(), "01HF7YAT00AAAAAAAAAAAAAAAA").unwrap();
    clean_at(written + ORPHAN_LOCK_MIN_AGE);
    assert!(lock_path.exists());
    drop(held);

    // 使われていない古いロックは、猶予ちょうどで消える。
    std::fs::write(&lock_path, b"").unwrap();
    let written = modified(&lock_path);
    clean_at(written + ORPHAN_LOCK_MIN_AGE);
    assert!(!lock_path.exists());
}

#[test]
fn session_cleanup_removes_an_orphan_lock_even_within_the_limits() {
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    let id = "01HF7YAT00AAAAAAAAAAAAAAAA";
    let mut open = store.create(info(id, 100)).unwrap();
    open.save_state_at(state_with_comment(), 200).unwrap();
    drop(open);
    // 強制終了したレビューが残したロック。セッションは上限の内側なので、
    // 消すセッションが無くても毎回片付ける。
    let orphan = scratch.dir().join("01HF7YAT00BBBBBBBBBBBBBBBB.lock");
    std::fs::write(&orphan, b"").unwrap();

    cleanup_at(
        &scratch.dir(),
        &scratch.dir(),
        KEEP_SESSIONS,
        KEEP_BYTES,
        modified(&orphan) + ORPHAN_LOCK_MIN_AGE,
    );

    assert!(!orphan.exists());
    assert!(store.read(id).is_ok());
}

fn modified(path: &Path) -> SystemTime {
    std::fs::metadata(path).unwrap().modified().unwrap()
}

#[test]
fn cleanup_removes_the_endpoints_and_running_records_whose_lock_is_released() {
    use crate::session::{
        Endpoint, endpoint_path, running_path, write_endpoint, write_running_record,
    };
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    let endpoint = Endpoint {
        port: 1,
        token: "t".to_string(),
    };
    let record = running_record();
    let publish_endpoint = |id: &str| write_endpoint(&scratch.dir(), id, &endpoint).unwrap();
    let publish_record = |id: &str| write_running_record(&scratch.dir(), id, &record).unwrap();
    // 強制終了したレビューは、セッションを書く前ならロックのファイルだけを残す。
    let leave_lock =
        |id: &str| std::fs::write(scratch.dir().join(format!("{id}.lock")), b"").unwrap();
    // 強制終了で残ったつなぎ先と記録。片方だけ残る id もある（つなぎ先が書けなかったレビューは
    // 記録だけを、記録が書けなかったレビューや ps より前の kemi はつなぎ先だけを残す）ので、
    // どちらのファイルも、それだけで id を片付けの対象にする。
    let killed_with_session = "01HF7YAT00BBBBBBBBBBBBBBBB";
    let mut suspended = store.create(info(killed_with_session, 100)).unwrap();
    suspended.save_state_at(state_with_comment(), 100).unwrap();
    drop(suspended);
    publish_record(killed_with_session);
    let killed_endpoint_only = "01HF7YAT00CCCCCCCCCCCCCCCC";
    leave_lock(killed_endpoint_only);
    publish_endpoint(killed_endpoint_only);
    let killed_record_only = "01HF7YAT00DDDDDDDDDDDDDDDD";
    leave_lock(killed_record_only);
    publish_record(killed_record_only);
    // セッションもロックのファイルも無い id のものは、このセッションの置き場所のレビューのものと
    // 言えないので残す。
    let unknown = "01HF7YAT00EEEEEEEEEEEEEEEE";
    publish_endpoint(unknown);
    let mut running = store
        .create(info("01HF7YAT00AAAAAAAAAAAAAAAA", 100))
        .unwrap();
    publish_endpoint(running.id());
    publish_record(running.id());

    running.save_state_at(state_with_comment(), 200).unwrap();

    for killed in [
        killed_with_session,
        killed_endpoint_only,
        killed_record_only,
    ] {
        assert!(!endpoint_path(&scratch.dir(), killed).exists(), "{killed}");
        assert!(!running_path(&scratch.dir(), killed).exists(), "{killed}");
    }
    assert!(endpoint_path(&scratch.dir(), running.id()).exists());
    assert!(running_path(&scratch.dir(), running.id()).exists());
    assert!(endpoint_path(&scratch.dir(), unknown).exists());
}

/// 置き場所のファイルとディレクトリの名前の集まり。
fn names_in(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[test]
fn cleanup_leaves_names_that_are_not_session_ids_alone() {
    let scratch = Scratch::new("session");
    std::fs::create_dir_all(scratch.dir()).unwrap();
    // 人や別の道具が置いたファイル。`<id>.session` の無い写しとつなぎ先の形をしている。
    std::fs::write(scratch.dir().join("foo.payload"), b"not kemi's").unwrap();
    std::fs::write(scratch.dir().join("foo.endpoint"), b"not kemi's").unwrap();
    let before = names_in(&scratch.dir());

    cleanup(&scratch.dir(), &scratch.dir(), KEEP_SESSIONS, KEEP_BYTES);

    assert_eq!(names_in(&scratch.dir()), before);
}

#[test]
fn while_the_cleanup_tidies_an_id_its_lock_cannot_be_taken_elsewhere() {
    let scratch = Scratch::new("session");
    std::fs::create_dir_all(scratch.dir()).unwrap();
    let id = "01HF7YAT00AAAAAAAAAAAAAAAA";
    let mut tidied = Vec::new();

    for_each_stopped_review(
        &scratch.dir(),
        &BTreeSet::from([id.to_string()]),
        |tidying| {
            // 復元も新しいセッションも同じ取りに行き方をするので、1 回で取れなければどちらも取れない。
            let taken = SessionLock::acquire(&scratch.dir(), tidying);
            assert!(matches!(taken, Err(SessionError::Locked { .. })));
            tidied.push(tidying.to_string());
        },
    );

    assert_eq!(tidied, [id]);
    assert!(SessionLock::acquire(&scratch.dir(), id).is_ok());
}

#[test]
fn cleanup_removes_only_the_records_of_stopped_reviews_of_its_own_sessions_place() {
    use crate::session::{
        Endpoint, endpoint_path, running_path, write_endpoint, write_running_record,
    };
    let scratch = Scratch::new("session");
    // Windows では、つなぎ先と起動中の記録をセッションと別の置き場所に置き、その置き場所は
    // セッションの置き場所の違うレビューどうしで共有される（R-SESSION）。
    let endpoints = scratch.0.join("endpoints");
    let store = SessionStore::new(scratch.dir()).with_endpoint_dir(endpoints.clone());
    let endpoint = Endpoint {
        port: 1,
        token: "t".to_string(),
    };
    let publish = |id: &str| {
        write_endpoint(&endpoints, id, &endpoint).unwrap();
        write_running_record(&endpoints, id, &running_record()).unwrap();
    };
    let suspended = "01HF7YAT00BBBBBBBBBBBBBBBB";
    let mut open = store.create(info(suspended, 100)).unwrap();
    open.save_state_at(state_with_comment(), 100).unwrap();
    drop(open);
    publish(suspended);
    // セッションを書く前に強制終了したレビュー。ロックのファイルだけが残る。
    let killed_before_writing = "01HF7YAT00CCCCCCCCCCCCCCCC";
    std::fs::write(
        scratch.dir().join(format!("{killed_before_writing}.lock")),
        b"",
    )
    .unwrap();
    publish(killed_before_writing);
    // 別のセッションの置き場所で動いている（か、そこで止まった）レビュー。
    let elsewhere = "01HF7YAT00DDDDDDDDDDDDDDDD";
    publish(elsewhere);
    let mut running = store
        .create(info("01HF7YAT00AAAAAAAAAAAAAAAA", 100))
        .unwrap();
    publish(running.id());
    let before = names_in(&scratch.dir());

    running.save_state_at(state_with_comment(), 200).unwrap();

    for removed in [suspended, killed_before_writing] {
        assert!(!endpoint_path(&endpoints, removed).exists(), "{removed}");
        assert!(!running_path(&endpoints, removed).exists(), "{removed}");
    }
    for kept in [running.id(), elsewhere] {
        assert!(endpoint_path(&endpoints, kept).exists(), "{kept}");
        assert!(running_path(&endpoints, kept).exists(), "{kept}");
    }
    let elsewhere_lock = format!("{elsewhere}.lock");
    assert!(!before.contains(&elsewhere_lock));
    assert!(!names_in(&scratch.dir()).contains(&elsewhere_lock));
}

#[test]
fn a_session_whose_lock_was_taken_after_it_was_chosen_for_removal_is_kept() {
    // 上限を超えて消すと決めた後、消すまでの間に `--resume` がそのセッションのロックを取った。
    // ロック中のセッションは掃除で消さない（R-SESSION）。
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    let id = "01HF7YAT00AAAAAAAAAAAAAAAA";
    let mut open = store.create(live_info(id, 100)).unwrap();
    open.save_frozen_copy(prepared(copy()), state_with_comment())
        .unwrap();
    saved_path(&open.save_image("c1", b"png", &no_comments()));
    drop(open);
    let resumed = SessionLock::acquire(&scratch.dir(), id).unwrap();

    remove_sessions(&scratch.dir(), &chosen(&scratch, &[id]));

    assert!(session_path(&scratch.dir(), id).exists());
    assert!(payload_path(&scratch.dir(), id).exists());
    assert!(files_dir(&scratch, id).exists());
    drop(resumed);
}

#[test]
fn a_copy_whose_session_was_written_after_the_listing_is_kept() {
    // 掃除が一覧を読んだ後、消すまでの間に別のプロセスが `<id>.session` を書いて保留した。
    // ロックは外れているが、写しと `<id>.files/` はそのセッションのものなので消さない（R-SESSION）。
    let scratch = Scratch::new("session");
    let id = "01HF7YAT00AAAAAAAAAAAAAAAA";
    let mut open = SessionStore::new(scratch.dir())
        .create(live_info(id, 100))
        .unwrap();
    open.save_frozen_copy(prepared(copy()), state_with_comment())
        .unwrap();
    saved_path(&open.save_image("c1", b"png", &no_comments()));
    let session = std::fs::read(session_path(&scratch.dir(), id)).unwrap();
    std::fs::remove_file(session_path(&scratch.dir(), id)).unwrap();
    drop(open);
    let listed = classify(std::fs::read_dir(scratch.dir()).unwrap().flatten());
    std::fs::write(session_path(&scratch.dir(), id), session).unwrap();

    remove_orphans(&scratch.dir(), &listed, SystemTime::now());

    assert!(payload_path(&scratch.dir(), id).exists());
    assert!(files_dir(&scratch, id).exists());
}

#[test]
fn cleaning_an_orphan_copy_without_a_lock_file_creates_no_lock_file() {
    // ロックのファイルは、それを持つレビューがある印としても読まれる。セッションの無い id に
    // 掃除が作ると、片付けた後に持ち主のいないロックのファイルだけが残る（R-SESSION）。
    let scratch = Scratch::new("session");
    let id = "01HF7YAT00CCCCCCCCCCCCCCCC";
    std::fs::create_dir_all(scratch.dir()).unwrap();
    std::fs::write(payload_path(&scratch.dir(), id), b"orphan").unwrap();
    let left = files_dir(&scratch, id);
    std::fs::create_dir_all(&left).unwrap();
    std::fs::write(left.join("c1.png"), b"left by a killed review").unwrap();

    cleanup(&scratch.dir(), &scratch.dir(), KEEP_SESSIONS, KEEP_BYTES);

    assert!(!payload_path(&scratch.dir(), id).exists());
    assert!(!left.exists());
    assert_eq!(names_in(&scratch.dir()), BTreeSet::new());
}

#[test]
fn a_session_whose_session_file_cannot_be_removed_keeps_its_copy_and_files() {
    // `<id>.session` を消せないまま写しを消すと、「使える」と記録したセッションだけが残る。
    // 通常の削除と同じく、最初の失敗で止める（R-SESSION の書く順序）。
    let scratch = Scratch::new("session");
    let id = "01HF7YAT00AAAAAAAAAAAAAAAA";
    let mut open = SessionStore::new(scratch.dir())
        .create(live_info(id, 100))
        .unwrap();
    open.save_frozen_copy(prepared(copy()), state_with_comment())
        .unwrap();
    saved_path(&open.save_image("c1", b"png", &no_comments()));
    drop(open);
    let session = session_path(&scratch.dir(), id);
    std::fs::remove_file(&session).unwrap();
    std::fs::create_dir(&session).unwrap();
    std::fs::write(session.join("blocker"), b"x").unwrap();

    remove_sessions(&scratch.dir(), &chosen(&scratch, &[id]));

    assert!(payload_path(&scratch.dir(), id).exists());
    assert!(files_dir(&scratch, id).exists());
}

#[test]
fn the_removal_stops_at_the_oldest_session_whose_session_file_cannot_be_removed() {
    // 古いセッションを消せないまま新しい方を消すと、古い順に消す規則と逆になる。次の掃除で
    // 古い方から消し直す（R-SESSION）。
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    let (oldest, middle) = ("01HF7YAT00AAAAAAAAAAAAAAAA", "01HF7YAT00BBBBBBBBBBBBBBBB");
    for (id, updated) in [(oldest, 100), (middle, 200)] {
        let mut open = store.create(live_info(id, updated)).unwrap();
        open.save_frozen_copy(prepared(copy()), state_with_comment())
            .unwrap();
        saved_path(&open.save_image("c1", b"png", &no_comments()));
        drop(open);
    }
    let blocked = session_path(&scratch.dir(), oldest);
    std::fs::remove_file(&blocked).unwrap();
    std::fs::create_dir(&blocked).unwrap();
    std::fs::write(blocked.join("blocker"), b"x").unwrap();

    remove_sessions(&scratch.dir(), &chosen(&scratch, &[oldest, middle]));

    assert!(session_path(&scratch.dir(), middle).exists());
    assert!(payload_path(&scratch.dir(), middle).exists());
    assert!(files_dir(&scratch, middle).exists());
}

#[test]
fn a_session_saved_again_after_it_was_chosen_for_removal_is_kept() {
    // 消すと決めた後、ロックを取るまでの間に別のプロセスがそのセッションを復元し、新しい
    // 最終更新で保存して手放した。選んだときの最終更新と違うので、今の状態を消さない。
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    let (oldest, resumed) = ("01HF7YAT00AAAAAAAAAAAAAAAA", "01HF7YAT00BBBBBBBBBBBBBBBB");
    for (id, updated) in [
        (oldest, 100),
        (resumed, 200),
        ("01HF7YAT00CCCCCCCCCCCCCCCC", 300),
    ] {
        let mut open = store.create(live_info(id, updated)).unwrap();
        open.save_frozen_copy(prepared(copy()), state_with_comment())
            .unwrap();
        open.save_state_at(state_with_comment(), updated).unwrap();
        drop(open);
    }
    let listed = classify(std::fs::read_dir(scratch.dir()).unwrap().flatten());
    let chosen = choose_beyond_limits(&scratch.dir(), &listed, 1, u64::MAX);
    let mut open = store.open(resumed).unwrap();
    open.save_state_at(state_with_comment(), 400).unwrap();
    drop(open);

    remove_sessions(&scratch.dir(), &chosen);

    assert!(store.read(resumed).is_ok());
    assert!(payload_path(&scratch.dir(), resumed).exists());
    assert!(!session_path(&scratch.dir(), oldest).exists());
}

/// 3 つの `--live` のセッションを保留して置き、新しい 1 つだけを残すとして消すものを選ぶ。
/// 選んだ古い 2 つの id（古い順）と、選んだ結果を返す。`prepare` は各セッションを保留する前に
/// 行う。
fn choose_two_of_three_live(
    scratch: &Scratch,
    store: &SessionStore,
    prepare: impl Fn(&OpenSession),
) -> ([&'static str; 2], Vec<Chosen>) {
    let (oldest, resumed) = ("01HF7YAT00AAAAAAAAAAAAAAAA", "01HF7YAT00BBBBBBBBBBBBBBBB");
    for (id, updated) in [
        (oldest, 100),
        (resumed, 200),
        ("01HF7YAT00CCCCCCCCCCCCCCCC", 300),
    ] {
        let mut open = store.create(live_info(id, updated)).unwrap();
        open.save_state_at(state_with_comment(), updated).unwrap();
        prepare(&open);
        drop(open);
    }
    let listed = classify(std::fs::read_dir(scratch.dir()).unwrap().flatten());
    let chosen = choose_beyond_limits(&scratch.dir(), &listed, 1, u64::MAX);
    let ids: Vec<_> = chosen.iter().map(|chosen| chosen.id.as_str()).collect();
    assert_eq!(ids, [oldest, resumed]);
    ([oldest, resumed], chosen)
}

#[test]
fn a_session_whose_snapshot_was_saved_after_it_was_chosen_for_removal_is_kept() {
    // 消すと決めた後、ロックを取るまでの間に別のプロセスがそのセッションを復元し、
    // スナップショットだけを保存して手放した。状態を変えない復元では最終更新が進まないが、
    // `<id>.files/` は選んだときと違うので、保存したばかりのスナップショットを消さない
    // （R-PAGE-SESSION）。
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    let ([oldest, resumed], chosen) = choose_two_of_three_live(&scratch, &store, |_| {});
    let mut open = store.open(resumed).unwrap();
    let snapshot = saved_path(&open.save_snapshot(
        &page_snapshot(1, SnapshotKind::Manual, "<p>after</p>"),
        &no_comments(),
    ));
    open.close_suspended().unwrap();
    drop(open);

    remove_sessions(&scratch.dir(), &chosen);

    assert!(snapshot.exists());
    assert!(store.read(resumed).is_ok());
    assert!(!session_path(&scratch.dir(), oldest).exists());
}

/// unix では、書き直したファイルは名前を変えて差し替えるので別のファイルになる。大きさと
/// 更新時刻が同じでも見分ける（更新時刻の刻みより短い間に書き直すと、更新時刻は変わらない）。
#[cfg(unix)]
#[test]
fn a_session_whose_image_was_replaced_with_the_same_size_after_it_was_chosen_is_kept() {
    let scratch = Scratch::new("session");
    let store = SessionStore::new(scratch.dir());
    let ([oldest, resumed], chosen) = choose_two_of_three_live(&scratch, &store, |open| {
        saved_path(&open.save_image("c1", b"before", &no_comments()));
    });
    let image = files_dir(&scratch, resumed).join(crate::session::files::image_name("c1"));
    let modified_before = modified(&image);
    let mut open = store.open(resumed).unwrap();
    saved_path(&open.save_image("c1", b"after!", &no_comments()));
    std::fs::File::options()
        .write(true)
        .open(&image)
        .unwrap()
        .set_modified(modified_before)
        .unwrap();
    open.close_suspended().unwrap();
    drop(open);

    remove_sessions(&scratch.dir(), &chosen);

    assert_eq!(std::fs::read(&image).unwrap(), b"after!");
    assert!(store.read(resumed).is_ok());
    assert!(!session_path(&scratch.dir(), oldest).exists());
}

/// 消すと決めたセッション。最終更新と `<id>.files/` は今のもの（選んだ後に書き直されていない）。
fn chosen(scratch: &Scratch, ids: &[&str]) -> Vec<Chosen> {
    ids.iter()
        .map(|id| Chosen {
            id: id.to_string(),
            updated: session_updated(&scratch.dir(), id),
            files: FilesSignature::of(&scratch.dir(), id),
        })
        .collect()
}

/// 読めない版の `<id>.session` を置き、更新時刻を `modified` にする。
fn place_unreadable_session(scratch: &Scratch, id: &str, modified: SystemTime) {
    let path = session_path(&scratch.dir(), id);
    write_atomic(&scratch.dir(), &path, &encoding::encode_session(1, b"{}")).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
}

#[test]
fn a_session_that_cannot_be_read_is_ordered_by_its_file_time_in_the_cleanup() {
    // 読めない版（新しい kemi が書いたものなど）のセッションは、最終更新を読めなくても
    // 最も古いものとして扱わない。ファイルの更新時刻で並べる。
    let now = SystemTime::now();
    let hours_ago = |hours: u64| now - Duration::from_secs(hours * 3600);
    let millis = |time: SystemTime| {
        time.duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    };
    for (unreadable_hours, removed) in [
        (2, "01HF7YAT00AAAAAAAAAAAAAAAA"),
        (4, "01HF7YAT00DDDDDDDDDDDDDDDD"),
    ] {
        let scratch = Scratch::new("session");
        let store = SessionStore::new(scratch.dir());
        for (id, hours) in [
            ("01HF7YAT00AAAAAAAAAAAAAAAA", 3),
            ("01HF7YAT00BBBBBBBBBBBBBBBB", 1),
        ] {
            let updated = millis(hours_ago(hours));
            let mut open = store.create(info(id, updated)).unwrap();
            open.save_state_at(state_with_comment(), updated).unwrap();
            drop(open);
        }
        place_unreadable_session(
            &scratch,
            "01HF7YAT00DDDDDDDDDDDDDDDD",
            hours_ago(unreadable_hours),
        );

        cleanup(&scratch.dir(), &scratch.dir(), 2, u64::MAX);

        let remaining: BTreeSet<String> = [
            "01HF7YAT00AAAAAAAAAAAAAAAA",
            "01HF7YAT00BBBBBBBBBBBBBBBB",
            "01HF7YAT00DDDDDDDDDDDDDDDD",
        ]
        .into_iter()
        .filter(|id| session_path(&scratch.dir(), id).exists())
        .map(str::to_string)
        .collect();
        let expected: BTreeSet<String> = [
            "01HF7YAT00AAAAAAAAAAAAAAAA",
            "01HF7YAT00BBBBBBBBBBBBBBBB",
            "01HF7YAT00DDDDDDDDDDDDDDDD",
        ]
        .into_iter()
        .filter(|id| *id != removed)
        .map(str::to_string)
        .collect();
        assert_eq!(
            remaining, expected,
            "unreadable {unreadable_hours} hours ago"
        );
    }
}
