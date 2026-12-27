//! 新側の供給元の監視（R-LIVE）。変更を debounce して SSE の更新通知にする。
//!
//! worktree では作業ツリー全体を見張る（`.git` と git が無視するものを除く）。Linux は
//! ディレクトリごとに、macOS と Windows は根の再帰の見張り 1 つで見張る。ほかの供給元と、
//! 作業ツリー全体を見張れないときは、
//! 監視は対象ファイルの親ディレクトリごとに行い、イベントは対象ファイルの
//! パスに完全一致する場合だけ採用する。読み取り（Access）は変更ではないので
//! 通知しない。ref の親ディレクトリを渡しても、その下の別ブランチの更新や
//! kemi 自身・他ツールの書き込みではバッジは出ない。
//!
//! packed refs のように対象ファイルがまだ無い場合は、存在しないパスを登録して
//! 親ディレクトリを監視し、パスの照合で loose ref の作成を検知する。

mod tree;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};
use tree::{Strategy, TreeWatch};

use kemi_core::source::work_tree::WorkTree;
use notify::{EventKind, RecursiveMode, Watcher};
use tokio::sync::broadcast;

use crate::{
    CreateWatcher, Event, Notice, NoticeSink, WatchFallback, WatchedView, WatcherUnavailable,
};

/// 短期間の複数書き込みを 1 回の通知にまとめる debounce 値（D6）。
const DEBOUNCE: Duration = Duration::from_millis(500);

enum WatchMessage {
    Changed(notify::Result<notify::Event>),
    Served(PathBuf),
    Stop,
}

pub(crate) struct WatchTask {
    sender: std::sync::mpsc::Sender<WatchMessage>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for WatchTask {
    fn drop(&mut self) {
        // watcher 自身が通知用 sender を持つので、所有者の sender を捨てるだけでは
        // recv は終わらない。停止を送り、OS の見張りが解放されるまで回収する。
        let _ = self.sender.send(WatchMessage::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// 見張りの作り方と、作れなかったことを 1 回だけ知らせる門。コードの見方の見張りと配れる範囲の
/// 見張りで分け合い、どちらも作れなくても知らせは 1 回にする（R-LIVE）。
#[derive(Clone)]
pub(crate) struct Watchers {
    create: CreateWatcher,
    told: Arc<AtomicBool>,
}

impl Watchers {
    pub(crate) fn new(create: CreateWatcher) -> Self {
        Watchers {
            create,
            told: Arc::default(),
        }
    }

    /// `view` の見張りを作る。作れなければ、まだ知らせていなければ知らせて None を返す。
    fn create(
        &self,
        view: WatchedView,
        handler: crate::WatchHandler,
        notices: &dyn NoticeSink,
    ) -> Option<Box<dyn Watcher + Send>> {
        match (self.create)(handler) {
            Ok(watcher) => Some(watcher),
            Err(error) => {
                if !self.told.swap(true, Ordering::SeqCst) {
                    notices.notify(Notice::ChangesNotWatched {
                        view,
                        reason: unavailable(&error),
                    });
                }
                None
            }
        }
    }
}

/// Linux の EMFILE。値はどのアーキテクチャでも同じで、この 1 つのために libc は足さない。
#[cfg(target_os = "linux")]
const EMFILE: i32 = 24;

/// 見張りを作れなかった誤りを、知らせの理由にする。
fn unavailable(error: &notify::Error) -> WatcherUnavailable {
    #[cfg(target_os = "linux")]
    if let notify::ErrorKind::Io(io) = &error.kind
        && io.raw_os_error() == Some(EMFILE)
    {
        return WatcherUnavailable::InotifyInstances;
    }
    WatcherUnavailable::Failed(error.to_string())
}

/// コードの見方の見張り（R-LIVE）。
pub(crate) enum CodeWatch {
    /// 見張るものが無い（復元したレビューなど）。
    Nothing,
    /// 見張っている。落とすと見張りをやめる。
    Watching(#[expect(dead_code, reason = "落とすまで見張りを続けるために持つだけ")] WatchTask),
    /// OS の見張りを作れなかった。ページは更新バッジを出し続ける。
    Unavailable,
}

impl CodeWatch {
    pub(crate) fn unavailable(&self) -> bool {
        match self {
            CodeWatch::Unavailable => true,
            CodeWatch::Nothing | CodeWatch::Watching(_) => false,
        }
    }
}

/// 新側の供給元を見張り、変われば `Event::Update` を送る。`tree` があれば作業ツリー全体を
/// 見張り、見張れなければ `paths`（起動時の差分のファイル）だけに落として `notices` に 1 回
/// 知らせる。見張りそのものを作れなければ何も見張らない（知らせは `watchers` が出す）。
/// 見張りはここで作り、作れたかを返す。登録は別スレッドで行い、起動の応答を待たせない。
pub(crate) fn start(
    paths: Vec<PathBuf>,
    tree: Option<WorkTree>,
    events: broadcast::Sender<Event>,
    notices: Arc<dyn NoticeSink>,
    watchers: Watchers,
) -> CodeWatch {
    if paths.is_empty() && tree.is_none() {
        return CodeWatch::Nothing;
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let events_sender = sender.clone();
    let handler = Box::new(move |event| {
        let _ = events_sender.send(WatchMessage::Changed(event));
    });
    // 作れたかは最初の `api/review` の応答に載せるので、登録と違ってスレッドの外で待つ。
    let Some(mut watcher) = watchers.create(WatchedView::Code, handler, notices.as_ref()) else {
        return CodeWatch::Unavailable;
    };
    let thread = std::thread::spawn(move || {
        let mut files: HashSet<PathBuf> = HashSet::new();
        let mut diff = DiffWatch::default();
        for path in paths {
            let canonical = canonical(path);
            if let Some(parent) = canonical.parent() {
                diff.directories.insert(parent.to_path_buf());
            }
            files.insert(canonical);
        }
        let mut whole = watch_tree_and_diff(
            watcher.as_mut(),
            tree,
            Strategy::of_this_os(),
            &mut diff,
            notices.as_ref(),
        );

        let mut debounce = Debounce::new(DEBOUNCE);
        // 無視の規則が変わったら辿り直す。保存やブランチの切り替えは規則のファイルを
        // 続けて書くので、書き込みが静まってから 1 回だけ辿る。
        let mut rules = Debounce::new(DEBOUNCE);
        loop {
            let now = Instant::now();
            let wait = [debounce.remaining(now), rules.remaining(now)]
                .into_iter()
                .flatten()
                .min();
            let received = match wait {
                None => receiver.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(wait) => receiver.recv_timeout(wait),
            };
            match received {
                Ok(WatchMessage::Changed(Ok(event))) => {
                    // 溜まっているイベントをまとめて判定し、git を呼ぶのを 1 回にする。
                    // ブランチの切り替えやコード生成は数千のイベントを一度に出す。
                    let mut batch = vec![event];
                    while let Ok(next) = receiver.try_recv() {
                        match next {
                            WatchMessage::Changed(event) => batch.extend(event.ok()),
                            WatchMessage::Stop => return,
                            WatchMessage::Served(_) => {}
                        }
                    }
                    let mut changed = batch
                        .iter()
                        .any(|event| changes_a_watched_file(event, &files));
                    if let Some(tree) = whole.as_mut() {
                        match tree.changes(watcher.as_mut(), &batch, &files) {
                            Ok(tree_changed) => changed |= tree_changed,
                            Err(fallback) => fall_back(
                                &mut whole,
                                &mut diff,
                                watcher.as_mut(),
                                notices.as_ref(),
                                fallback,
                            ),
                        }
                    }
                    if whole.as_mut().is_some_and(TreeWatch::take_rules_changed) {
                        rules.note(Instant::now());
                    }
                    if changed {
                        debounce.note(Instant::now());
                    }
                }
                Ok(WatchMessage::Changed(Err(_)) | WatchMessage::Served(_))
                | Err(RecvTimeoutError::Timeout) => {}
                Ok(WatchMessage::Stop) => return,
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if rules.take_due(Instant::now())
                && let Some(tree) = whole.as_mut()
                && let Err(fallback) = tree.rewalk(watcher.as_mut())
            {
                fall_back(
                    &mut whole,
                    &mut diff,
                    watcher.as_mut(),
                    notices.as_ref(),
                    fallback,
                );
            }
            if debounce.take_due(Instant::now()) {
                let _ = events.send(Event::Update);
            }
        }
    });
    CodeWatch::Watching(WatchTask {
        sender,
        thread: Some(thread),
    })
}

/// 差分のファイルの親ディレクトリと、`tree` があれば作業ツリー全体を見張る。作業ツリー全体を
/// 見張れなければ `notices` に知らせ、差分のファイルの見張りだけにする。
fn watch_tree_and_diff(
    watcher: &mut (impl Watcher + ?Sized),
    tree: Option<WorkTree>,
    strategy: Strategy,
    diff: &mut DiffWatch,
    notices: &dyn NoticeSink,
) -> Option<TreeWatch> {
    // ディレクトリごとに見張るときは、差分のファイルの見張りを先に足す。作業ツリー全体の
    // 登録に時間がかかっても、その間の差分のファイルの変更は取りこぼさない。根の再帰の
    // 見張りはその下を全部含むので、見張れなかったときだけ足す（Windows ではディレクトリの
    // 見張りがそのディレクトリの改名や削除を妨げる）。
    if strategy == Strategy::PerDirectory || tree.is_none() {
        diff.ensure(watcher);
    }
    let whole = tree.and_then(|tree| {
        // 作業ツリー全体の見張りが省くのは、ここで見張れたディレクトリだけ。見張れなかった
        // ものまで渡すと、後で作られても見張らない。
        TreeWatch::start(watcher, tree, strategy, diff.registered.clone())
            .map_err(|fallback| notices.notify(Notice::WorkTreeNotWatched(fallback)))
            .ok()
    });
    if whole.is_none() {
        diff.ensure(watcher);
    }
    whole
}

/// 作業ツリー全体の見張りをやめ、差分のファイルの見張りだけにして知らせる。
fn fall_back(
    whole: &mut Option<TreeWatch>,
    diff: &mut DiffWatch,
    watcher: &mut (impl Watcher + ?Sized),
    notices: &dyn NoticeSink,
    fallback: WatchFallback,
) {
    if let Some(mut tree) = whole.take() {
        tree.stop(watcher);
        diff.watch_again(watcher);
        notices.notify(Notice::WorkTreeNotWatched(fallback));
    }
}

/// 起動時の差分のファイルの親ディレクトリの見張り。
#[derive(Default)]
struct DiffWatch {
    /// 見張るディレクトリ（実体の場所）。
    directories: HashSet<PathBuf>,
    /// このうち、見張りの登録に成功したもの。起動時に無かったディレクトリは含まない。
    registered: HashSet<PathBuf>,
    watched: bool,
}

impl DiffWatch {
    /// まだ見張っていなければ見張る。
    fn ensure(&mut self, watcher: &mut (impl Watcher + ?Sized)) {
        if std::mem::replace(&mut self.watched, true) {
            return;
        }
        for directory in &self.directories {
            if watcher
                .watch(directory, RecursiveMode::NonRecursive)
                .is_ok()
            {
                self.registered.insert(directory.clone());
            }
        }
    }

    /// 見張っていても、もう一度見張る。消えて作り直されたディレクトリは作業ツリー全体の
    /// 見張りが足し直していて、それを外すとこちらの見張りも無くなっている。
    fn watch_again(&mut self, watcher: &mut (impl Watcher + ?Sized)) {
        self.watched = false;
        self.registered.clear();
        self.ensure(watcher);
    }
}

/// 配れる範囲を見張る（R-PAGE-MODE の `--live <ファイル>`）。範囲の中のファイルが保存・作成
/// されたら知らせる。範囲を再帰で見張れないとき（Linux の inotify の見張りの数の上限など）は、
/// 配ったファイルの親ディレクトリだけを見張り、配ったファイルの変更だけを知らせる。
pub(crate) struct ServedWatch {
    task: WatchTask,
}

impl ServedWatch {
    /// 配ったファイル（実体の場所）を知らせる。範囲を再帰で見張れないときに見張りへ足す。
    pub(crate) fn served(&self, file: PathBuf) {
        let _ = self.task.sender.send(WatchMessage::Served(file));
    }
}

/// 範囲の中のファイルが変わったら `reload` に知らせる。配ったファイルのディレクトリを
/// 見張れなかったときは `notices` に知らせる。見張りそのものを作れなければ何も見張らない
/// （知らせは `watchers` が出し、コードの見方の見張りと合わせて 1 回）。
pub(crate) fn start_served(
    root: PathBuf,
    reload: broadcast::Sender<()>,
    notices: Arc<dyn NoticeSink>,
    watchers: Watchers,
) -> ServedWatch {
    let (sender, receiver) = std::sync::mpsc::channel();
    let events = sender.clone();
    let thread = std::thread::spawn(move || {
        let handler = Box::new(move |event| {
            let _ = events.send(WatchMessage::Changed(event));
        });
        let Some(mut watcher) = watchers.create(WatchedView::Page, handler, notices.as_ref())
        else {
            return;
        };
        let root = canonical(root);
        let whole = watcher.watch(&root, RecursiveMode::Recursive).is_ok();
        if !whole {
            // 再帰の見張りは途中で失敗しても、それまでに足した見張りを残す。残すと上限を
            // 使い切ったまま、配ったファイルの見張りもコードの見方の監視も足せない。
            let _ = watcher.unwatch(&root);
        }
        let mut files: HashSet<PathBuf> = HashSet::new();
        let mut directories: HashSet<PathBuf> = HashSet::new();
        let mut debounce = Debounce::new(DEBOUNCE);
        loop {
            let received = match debounce.remaining(Instant::now()) {
                None => receiver.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(wait) => receiver.recv_timeout(wait),
            };
            match received {
                Ok(WatchMessage::Served(_)) if whole => {}
                Ok(WatchMessage::Served(file)) => {
                    let file = canonical(file);
                    if let Some(parent) = file.parent()
                        && directories.insert(parent.to_path_buf())
                        && let Err(error) = watcher.watch(parent, RecursiveMode::NonRecursive)
                    {
                        notices.notify(Notice::ServedNotWatched {
                            directory: parent.to_path_buf(),
                            reason: error.to_string(),
                        });
                    }
                    files.insert(file);
                }
                Ok(WatchMessage::Changed(Ok(event)))
                    if (whole && changes_the_range(&event, &root))
                        || changes_a_watched_file(&event, &files) =>
                {
                    debounce.note(Instant::now());
                }
                Ok(WatchMessage::Changed(_)) | Err(RecvTimeoutError::Timeout) => {}
                Ok(WatchMessage::Stop) => return,
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if debounce.take_due(Instant::now()) {
                let _ = reload.send(());
            }
        }
    });
    ServedWatch {
        task: WatchTask {
            sender,
            thread: Some(thread),
        },
    }
}

/// 範囲（`root` の下、`.git` の中を除く）のファイルを変えるイベントか。
fn changes_the_range(event: &notify::Event, root: &Path) -> bool {
    if matches!(event.kind, EventKind::Access(_) | EventKind::Other) {
        return false;
    }
    event.paths.iter().any(|path| {
        path.strip_prefix(root).is_ok_and(|inside| {
            !inside
                .components()
                .any(|component| component == Component::Normal(".git".as_ref()))
        })
    })
}

fn changes_a_watched_file(event: &notify::Event, files: &HashSet<PathBuf>) -> bool {
    if matches!(event.kind, EventKind::Access(_) | EventKind::Other) {
        return false;
    }
    event
        .paths
        .iter()
        .any(|path| files.contains(&canonical(path.clone())))
}

/// 最後の変更から window のあいだ次の変更が無ければ、1 回だけ通知する。
///
/// notify-debouncer-full などの既製の debouncer は時計を内部に持ち、まとめ方を
/// 固定の時刻で試せない。実時間で試すと共有の CI ランナーで通知の数がぶれるので、
/// 時刻を引数で受け取る形で自前に持つ。
struct Debounce {
    window: Duration,
    due: Option<Instant>,
}

impl Debounce {
    fn new(window: Duration) -> Self {
        Debounce { window, due: None }
    }

    fn note(&mut self, now: Instant) {
        self.due = Some(now + self.window);
    }

    fn take_due(&mut self, now: Instant) -> bool {
        match self.due {
            Some(due) if now >= due => {
                self.due = None;
                true
            }
            _ => false,
        }
    }

    fn remaining(&self, now: Instant) -> Option<Duration> {
        self.due.map(|due| due.saturating_duration_since(now))
    }
}

/// ファイルがまだ無い場合でも、実在する親まで解決してファイル名を足す。
/// こうしないと、symlink を含むパス（macOS の /tmp など）で、登録時と
/// イベント時の canonical 表記が食い違って一致しない。
fn canonical(path: PathBuf) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(&path) {
        return canonical;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => canonical(parent.to_path_buf()).join(name),
        _ => path,
    }
}

#[cfg(test)]
mod tests;
