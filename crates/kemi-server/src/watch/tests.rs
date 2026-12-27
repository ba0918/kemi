use super::*;
use kemi_core::source::work_tree::WATCH_DIRECTORY_LIMIT;

/// 知らせを捨てる。
struct SilentNotices;
impl NoticeSink for SilentNotices {
    fn notify(&self, _: Notice) {}
}

#[test]
fn dropping_repeated_file_watchers_releases_their_threads_without_an_event() {
    let root = std::env::current_dir().expect("test directory exists");
    let mut receivers = Vec::new();
    for _ in 0..8 {
        let receiver = {
            let (events, receiver) = broadcast::channel(1);
            let _watch = start(
                vec![root.join("unwritten-watch-target")],
                None,
                events,
                Arc::new(SilentNotices),
                Watchers::new(crate::os_watcher()),
            );
            receiver
        };
        receivers.push(receiver);
    }
    let retained = receivers
        .iter()
        .filter(|receiver| !receiver.is_closed())
        .count();
    assert_eq!(
        retained, 0,
        "watcher threads still retain {retained} event senders"
    );
}

#[test]
fn dropping_repeated_served_watchers_releases_their_threads_without_an_event() {
    let root = std::env::current_dir().expect("test directory exists");
    let mut receivers = Vec::new();
    for _ in 0..8 {
        let receiver = {
            let (reload, receiver) = broadcast::channel(1);
            let _watch = start_served(
                root.clone(),
                reload,
                Arc::new(SilentNotices),
                Watchers::new(crate::os_watcher()),
            );
            receiver
        };
        receivers.push(receiver);
    }
    let retained = receivers
        .iter()
        .filter(|receiver| !receiver.is_closed())
        .count();
    assert_eq!(
        retained, 0,
        "watcher threads still retain {retained} reload senders"
    );
}

const WINDOW: Duration = Duration::from_millis(500);

fn at(base: Instant, millis: u64) -> Instant {
    base + Duration::from_millis(millis)
}

fn event(kind: EventKind, path: &str) -> notify::Event {
    notify::Event::new(kind).add_path(PathBuf::from(path))
}

/// 足した見張りと外した見張り、いま効いている見張りを覚える偽の見張り。`refuse` なら
/// 足すのを断る。`refuse_missing` なら、OS の見張りと同じく無いパスを見張るのを断る。
#[derive(Default)]
struct Recorder {
    watched: Vec<(PathBuf, RecursiveMode)>,
    unwatched: Vec<PathBuf>,
    live: HashSet<PathBuf>,
    refuse: bool,
    refuse_missing: bool,
}

impl Watcher for Recorder {
    fn new<F: notify::EventHandler>(_: F, _: notify::Config) -> notify::Result<Self> {
        Ok(Recorder::default())
    }

    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
        if self.refuse || (self.refuse_missing && !path.exists()) {
            return Err(notify::Error::generic("refused"));
        }
        self.watched.push((path.to_path_buf(), mode));
        self.live.insert(path.to_path_buf());
        Ok(())
    }

    fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
        self.unwatched.push(path.to_path_buf());
        self.live.remove(path);
        Ok(())
    }

    fn kind() -> notify::WatcherKind {
        notify::WatcherKind::NullWatcher
    }
}

/// git の作業ツリーではない場所。見張りの登録だけを試す（git に聞く処理は失敗する）。
fn missing_root() -> PathBuf {
    std::env::temp_dir().join(format!("kemi-watch-missing-{}", std::process::id()))
}

#[test]
fn the_recursive_strategy_watches_only_the_root_recursively_and_unwatches_it_on_stop() {
    let root = missing_root();
    let mut watcher = Recorder::default();

    let mut tree = TreeWatch::start(
        &mut watcher,
        WorkTree::new(root.clone()),
        Strategy::RecursiveRoot,
        HashSet::new(),
    )
    .expect("the root is watched");

    assert_eq!(
        watcher.watched,
        vec![(root.clone(), RecursiveMode::Recursive)]
    );
    tree.stop(&mut watcher);
    assert_eq!(watcher.unwatched, vec![root]);
}

#[test]
fn the_recursive_strategy_falls_back_when_the_root_cannot_be_watched() {
    let mut watcher = Recorder {
        refuse: true,
        ..Recorder::default()
    };

    let started = TreeWatch::start(
        &mut watcher,
        WorkTree::new(missing_root()),
        Strategy::RecursiveRoot,
        HashSet::new(),
    );

    assert!(matches!(started, Err(WatchFallback::Refused(_))));
}

/// `.gitignore` に `build/` を書いた一時リポジトリ。落とすと消す。
struct IgnoringRepo(PathBuf);

impl IgnoringRepo {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("kemi-watch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let status = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .unwrap();
        assert!(status.success());
        std::fs::write(root.join(".gitignore"), "build/\n").unwrap();
        std::fs::create_dir_all(root.join("build/deep")).unwrap();
        IgnoringRepo(root)
    }
}

impl Drop for IgnoringRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_recursive_strategy_drops_changes_under_ignored_directories_and_dot_git() {
    use notify::event::{CreateKind, ModifyKind};
    let repo = IgnoringRepo::new("recursive-drops");
    let mut watcher = Recorder::default();
    let mut tree = TreeWatch::start(
        &mut watcher,
        WorkTree::new(repo.0.clone()),
        Strategy::RecursiveRoot,
        HashSet::new(),
    )
    .unwrap();
    let mut changes = |kind, relative: &str| {
        let path = repo.0.join(relative);
        tree.changes(
            &mut watcher,
            &[notify::Event::new(kind).add_path(path)],
            &HashSet::new(),
        )
        .unwrap()
    };

    assert!(!changes(
        EventKind::Create(CreateKind::File),
        "build/deep/x.o"
    ));
    assert!(!changes(
        EventKind::Create(CreateKind::File),
        "build/deep/y.o"
    ));
    assert!(!changes(EventKind::Modify(ModifyKind::Any), ".git/index"));
    assert!(changes(EventKind::Create(CreateKind::File), "src/new.rs"));
    assert!(changes(EventKind::Modify(ModifyKind::Any), "a.txt"));
}

/// `tree` に `relative` への `kind` のイベントを 1 つ渡し、変化として数えたか。
fn changes_by(
    tree: &mut TreeWatch,
    watcher: &mut Recorder,
    kind: EventKind,
    path: PathBuf,
) -> bool {
    tree.changes(
        watcher,
        &[notify::Event::new(kind).add_path(path)],
        &HashSet::new(),
    )
    .unwrap()
}

#[test]
fn removing_an_ignored_directory_is_not_a_change_even_before_anything_under_it_was_seen() {
    use notify::event::RemoveKind;
    let repo = IgnoringRepo::new("remove-ignored");
    let mut watcher = Recorder::default();
    let mut tree = TreeWatch::start(
        &mut watcher,
        WorkTree::new(repo.0.clone()),
        Strategy::RecursiveRoot,
        HashSet::new(),
    )
    .unwrap();
    std::fs::remove_dir_all(repo.0.join("build")).unwrap();

    assert!(!changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Remove(RemoveKind::Folder),
        repo.0.join("build/deep"),
    ));
    assert!(!changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Remove(RemoveKind::Folder),
        repo.0.join("build"),
    ));
}

#[test]
fn removing_an_ignored_directory_right_after_the_ignore_rules_change_is_not_a_change() {
    use notify::event::{ModifyKind, RemoveKind};
    let repo = IgnoringRepo::new("remove-after-rules");
    let mut watcher = Recorder::default();
    let mut tree = TreeWatch::start(
        &mut watcher,
        WorkTree::new(repo.0.clone()),
        Strategy::PerDirectory,
        HashSet::new(),
    )
    .unwrap();
    changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Modify(ModifyKind::Any),
        repo.0.join(".gitignore"),
    );
    std::fs::remove_dir_all(repo.0.join("build")).unwrap();

    assert!(!changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Remove(RemoveKind::Folder),
        repo.0.join("build"),
    ));
}

#[test]
fn a_file_that_replaces_an_ignored_directory_of_the_same_name_is_watched() {
    use notify::event::{CreateKind, ModifyKind, RemoveKind};
    let repo = IgnoringRepo::new("directory-to-file");
    let mut watcher = Recorder::default();
    let mut tree = TreeWatch::start(
        &mut watcher,
        WorkTree::new(repo.0.clone()),
        Strategy::PerDirectory,
        HashSet::new(),
    )
    .unwrap();
    std::fs::remove_dir_all(repo.0.join("build")).unwrap();
    changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Remove(RemoveKind::Folder),
        repo.0.join("build"),
    );
    std::fs::write(repo.0.join("build"), "now a file\n").unwrap();

    assert!(changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Create(CreateKind::File),
        repo.0.join("build"),
    ));
    assert!(changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Modify(ModifyKind::Any),
        repo.0.join("build"),
    ));
}

#[test]
fn a_file_that_replaces_an_ignored_directory_in_the_same_batch_of_events_is_a_change() {
    use notify::event::{CreateKind, RemoveKind};
    let repo = IgnoringRepo::new("directory-to-file-batch");
    let mut watcher = Recorder::default();
    let mut tree = TreeWatch::start(
        &mut watcher,
        WorkTree::new(repo.0.clone()),
        Strategy::PerDirectory,
        HashSet::new(),
    )
    .unwrap();
    std::fs::remove_dir_all(repo.0.join("build")).unwrap();
    std::fs::write(repo.0.join("build"), "now a file\n").unwrap();

    let changed = tree
        .changes(
            &mut watcher,
            &[
                notify::Event::new(EventKind::Remove(RemoveKind::Folder))
                    .add_path(repo.0.join("build")),
                notify::Event::new(EventKind::Create(CreateKind::File))
                    .add_path(repo.0.join("build")),
            ],
            &HashSet::new(),
        )
        .unwrap();

    assert!(changed);
}

#[test]
fn an_ignored_directory_that_replaces_a_file_of_the_same_name_is_not_watched() {
    use notify::event::{CreateKind, ModifyKind, RemoveKind};
    let repo = IgnoringRepo::new("file-to-directory");
    std::fs::remove_dir_all(repo.0.join("build")).unwrap();
    std::fs::write(repo.0.join("build"), "a file\n").unwrap();
    let mut watcher = Recorder::default();
    let mut tree = TreeWatch::start(
        &mut watcher,
        WorkTree::new(repo.0.clone()),
        Strategy::PerDirectory,
        HashSet::new(),
    )
    .unwrap();
    changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Modify(ModifyKind::Any),
        repo.0.join("build"),
    );
    std::fs::remove_file(repo.0.join("build")).unwrap();
    changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Remove(RemoveKind::File),
        repo.0.join("build"),
    );
    std::fs::create_dir(repo.0.join("build")).unwrap();

    assert!(!changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Create(CreateKind::Folder),
        repo.0.join("build"),
    ));
    assert!(
        !watcher
            .watched
            .iter()
            .any(|(path, _)| path == &repo.0.join("build"))
    );
}

#[test]
fn a_recreated_directory_that_holds_a_diff_file_is_watched_again() {
    use notify::event::{CreateKind, RemoveKind};
    let repo = IgnoringRepo::new("recreated-diff-directory");
    let src = repo.0.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let mut watcher = Recorder::default();
    let mut tree = TreeWatch::start(
        &mut watcher,
        WorkTree::new(repo.0.clone()),
        Strategy::PerDirectory,
        HashSet::from([canonical(src.clone())]),
    )
    .unwrap();
    std::fs::remove_dir_all(&src).unwrap();
    changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Remove(RemoveKind::Folder),
        src.clone(),
    );
    std::fs::create_dir(&src).unwrap();

    changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Create(CreateKind::Folder),
        src.clone(),
    );

    assert!(watcher.live.contains(&src), "{:?}", watcher.live);
}

#[test]
fn a_recreated_diff_directory_stays_watched_after_falling_back() {
    use notify::event::{CreateKind, RemoveKind};
    let repo = IgnoringRepo::new("fall-back-recreated");
    let src = repo.0.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let mut diff = DiffWatch::default();
    diff.directories.insert(canonical(src.clone()));
    let mut watcher = Recorder::default();
    diff.ensure(&mut watcher);
    let mut tree = TreeWatch::start(
        &mut watcher,
        WorkTree::new(repo.0.clone()),
        Strategy::PerDirectory,
        diff.directories.clone(),
    )
    .unwrap();
    std::fs::remove_dir_all(&src).unwrap();
    changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Remove(RemoveKind::Folder),
        src.clone(),
    );
    std::fs::create_dir(&src).unwrap();
    changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Create(CreateKind::Folder),
        src.clone(),
    );

    fall_back(
        &mut Some(tree),
        &mut diff,
        &mut watcher,
        &SilentNotices,
        WatchFallback::TooManyDirectories {
            limit: WATCH_DIRECTORY_LIMIT,
        },
    );

    assert!(
        watcher
            .live
            .iter()
            .any(|path| canonical(path.clone()) == canonical(src.clone())),
        "{:?}",
        watcher.live
    );
}

/// 起動時に無かった差分のファイルの親ディレクトリは、後で作られたら作業ツリー全体の見張りが足す。
/// 見張れなかったものを見張っている扱いにすると、作業ツリー全体の見張りが足すのを省く。
#[test]
fn a_diff_directory_missing_at_start_is_watched_once_it_is_created() {
    use notify::event::CreateKind;
    let repo = IgnoringRepo::new("missing-diff-directory");
    let src = repo.0.join("src");
    let mut diff = DiffWatch::default();
    diff.directories.insert(canonical(src.clone()));
    let mut watcher = Recorder {
        refuse_missing: true,
        ..Recorder::default()
    };
    let mut tree = watch_tree_and_diff(
        &mut watcher,
        Some(WorkTree::new(repo.0.clone())),
        Strategy::PerDirectory,
        &mut diff,
        &SilentNotices,
    )
    .expect("the work tree is watched");
    std::fs::create_dir(&src).unwrap();

    changes_by(
        &mut tree,
        &mut watcher,
        EventKind::Create(CreateKind::Folder),
        src.clone(),
    );

    assert!(watcher.live.contains(&src), "{:?}", watcher.live);
}

#[test]
fn a_file_created_or_saved_anywhere_in_the_range_outside_dot_git_reloads() {
    use notify::event::{AccessKind, CreateKind, ModifyKind};
    let root = Path::new("/range");

    assert!(changes_the_range(
        &event(EventKind::Create(CreateKind::File), "/range/img/new.png"),
        root
    ));
    assert!(changes_the_range(
        &event(EventKind::Modify(ModifyKind::Any), "/range/other/page.css"),
        root
    ));
    assert!(!changes_the_range(
        &event(EventKind::Modify(ModifyKind::Any), "/range/.git/index"),
        root
    ));
    assert!(!changes_the_range(
        &event(EventKind::Modify(ModifyKind::Any), "/elsewhere/a.css"),
        root
    ));
    assert!(!changes_the_range(
        &event(EventKind::Access(AccessKind::Any), "/range/page.html"),
        root
    ));
}

#[test]
fn rapid_changes_within_the_window_notify_once_after_the_last_one() {
    let base = Instant::now();
    let mut debounce = Debounce::new(WINDOW);
    for millis in [0, 20, 40, 60, 80] {
        debounce.note(at(base, millis));
    }

    assert!(!debounce.take_due(at(base, 579)));
    assert!(debounce.take_due(at(base, 580)));
    assert!(!debounce.take_due(at(base, 2_000)));
}

#[test]
fn a_change_after_a_quiet_window_notifies_again() {
    let base = Instant::now();
    let mut debounce = Debounce::new(WINDOW);
    debounce.note(at(base, 0));
    assert!(debounce.take_due(at(base, 500)));

    debounce.note(at(base, 700));
    assert!(debounce.take_due(at(base, 1_200)));
}

#[test]
fn remaining_wait_counts_down_only_while_a_change_is_pending() {
    let base = Instant::now();
    let mut debounce = Debounce::new(WINDOW);
    assert_eq!(debounce.remaining(at(base, 0)), None);

    debounce.note(at(base, 0));
    assert_eq!(
        debounce.remaining(at(base, 100)),
        Some(Duration::from_millis(400))
    );
    assert_eq!(debounce.remaining(at(base, 600)), Some(Duration::ZERO));

    assert!(debounce.take_due(at(base, 600)));
    assert_eq!(debounce.remaining(at(base, 600)), None);
}

#[cfg(target_os = "linux")]
#[test]
fn running_out_of_inotify_instances_is_told_apart_from_other_failures() {
    let exhausted = notify::Error::io(std::io::Error::from_raw_os_error(EMFILE));
    assert!(matches!(
        unavailable(&exhausted),
        WatcherUnavailable::InotifyInstances
    ));

    let other = notify::Error::io(std::io::Error::from_raw_os_error(EMFILE + 1));
    assert!(matches!(unavailable(&other), WatcherUnavailable::Failed(_)));
}

#[test]
fn a_failure_to_create_the_watcher_carries_its_reason() {
    let refused = notify::Error::generic("refused");
    match unavailable(&refused) {
        WatcherUnavailable::Failed(reason) => assert_eq!(reason, "refused"),
        #[cfg(target_os = "linux")]
        WatcherUnavailable::InotifyInstances => panic!("a generic error is not the instance limit"),
    }
}
