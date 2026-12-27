//! 作業ツリーの監視対象と git の無視規則の追跡（R-LIVE）。

use super::canonical;
use crate::WatchFallback;
use kemi_core::source::work_tree::{WATCH_DIRECTORY_LIMIT, WorkTree};
use notify::{EventKind, RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

/// 作業ツリー全体の見張り方（R-LIVE の worktree）。OS で分ける。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Strategy {
    /// ディレクトリごとに見張り、無視したディレクトリの下には潜らない（Linux）。
    PerDirectory,
    /// 作業ツリーの根に OS の再帰の見張りを 1 つだけ付け、無視するものへの変化は届いた後で
    /// 捨てる（macOS と Windows）。
    RecursiveRoot,
}

impl Strategy {
    pub(super) fn of_this_os() -> Self {
        if cfg!(any(target_os = "macos", target_os = "windows")) {
            Strategy::RecursiveRoot
        } else {
            Strategy::PerDirectory
        }
    }
}

/// 無視の判定を覚えておく数の上限。超えたら忘れて聞き直す。
const VERDICT_LIMIT: usize = 100_000;

/// 作業ツリー全体の見張り（R-LIVE の worktree）。`.git` と git が無視するものは見張らず、
/// そこへの変化は変更として数えない。
pub(super) struct TreeWatch {
    tree: WorkTree,
    strategy: Strategy,
    /// 作業ツリーの根の実体の場所。差分のファイルの見張りはこの表記でイベントを返す。
    canonical_root: PathBuf,
    /// 見張っている作業ツリーのディレクトリ（数を上限と比べる）。根の再帰の見張りでは空。
    directories: HashSet<PathBuf>,
    /// このうち、ここで足した見張り。落とすときに外すのはこれだけ。
    added: HashSet<PathBuf>,
    /// 差分のファイルのために見張っているディレクトリ（実体の場所）。落としても残す。
    kept: HashSet<PathBuf>,
    /// パスごとの「git が無視するか」。消えたディレクトリは git に聞いても無視と
    /// 分からないので、見えていたときの判定を使う。
    verdicts: HashMap<PathBuf, bool>,
    /// `info/exclude`（`.git` の中の無視の規則）の実体の場所。変化が届く場合だけ持つ。
    exclude: Option<PathBuf>,
    /// `info/exclude` のためにここで足した、その親のディレクトリの見張り。
    exclude_watch: Option<PathBuf>,
    /// 無視の規則が変わり、辿り直していない。
    rules_changed: bool,
}

impl TreeWatch {
    pub(super) fn start(
        watcher: &mut (impl Watcher + ?Sized),
        tree: WorkTree,
        strategy: Strategy,
        kept: HashSet<PathBuf>,
    ) -> Result<Self, WatchFallback> {
        if strategy == Strategy::RecursiveRoot {
            return Self::start_recursive(watcher, tree, kept);
        }
        let found = tree
            .directories(WATCH_DIRECTORY_LIMIT)
            .map_err(|error| WatchFallback::Refused(error.to_string()))?;
        if found.over_limit {
            return Err(WatchFallback::TooManyDirectories {
                limit: WATCH_DIRECTORY_LIMIT,
            });
        }
        let mut this = TreeWatch {
            canonical_root: canonical(tree.root().to_path_buf()),
            tree,
            strategy: Strategy::PerDirectory,
            directories: HashSet::new(),
            added: HashSet::new(),
            kept,
            verdicts: found.ignored.into_iter().map(|path| (path, true)).collect(),
            exclude: None,
            exclude_watch: None,
            rules_changed: false,
        };
        if let Err(fallback) = this.add(watcher, found.directories) {
            this.stop(watcher);
            return Err(fallback);
        }
        this.watch_exclude(watcher);
        Ok(this)
    }

    /// 根に再帰の見張りを 1 つだけ付ける。辿らないので上限も無い。
    fn start_recursive(
        watcher: &mut (impl Watcher + ?Sized),
        tree: WorkTree,
        kept: HashSet<PathBuf>,
    ) -> Result<Self, WatchFallback> {
        watcher
            .watch(tree.root(), RecursiveMode::Recursive)
            .map_err(|error| WatchFallback::Refused(error.to_string()))?;
        let mut this = TreeWatch {
            canonical_root: canonical(tree.root().to_path_buf()),
            tree,
            strategy: Strategy::RecursiveRoot,
            directories: HashSet::new(),
            added: HashSet::new(),
            kept,
            verdicts: HashMap::new(),
            exclude: None,
            exclude_watch: None,
            rules_changed: false,
        };
        this.watch_exclude(watcher);
        Ok(this)
    }

    /// `.git` の中は見張らないが、`info/exclude` が変わると無視するものが変わるので、その変化を
    /// 受け取る。根の再帰の見張りの下にあれば足さない。見張れなくても作業ツリーの見張りは
    /// 続ける（無いリポジトリもある）。
    fn watch_exclude(&mut self, watcher: &mut (impl Watcher + ?Sized)) {
        let Ok(exclude) = self.tree.exclude_file() else {
            return;
        };
        let exclude = canonical(exclude);
        let covered =
            self.strategy == Strategy::RecursiveRoot && exclude.starts_with(&self.canonical_root);
        if covered {
            self.exclude = Some(exclude);
        } else if let Some(parent) = exclude.parent()
            && watcher.watch(parent, RecursiveMode::NonRecursive).is_ok()
        {
            self.exclude_watch = Some(parent.to_path_buf());
            self.exclude = Some(exclude);
        }
    }

    /// イベントのパスが `info/exclude` か。
    fn is_exclude(&self, path: &Path) -> bool {
        self.exclude.as_ref().is_some_and(|exclude| {
            path.file_name() == exclude.file_name() && canonical(path.to_path_buf()) == *exclude
        })
    }

    /// 無視の規則が変わったか。読むと戻す。
    pub(super) fn take_rules_changed(&mut self) -> bool {
        std::mem::take(&mut self.rules_changed)
    }

    /// 作業ツリーを辿り直し、無視されなくなったディレクトリを見張りに足し、無視される
    /// ようになったディレクトリの見張りを外す。上限を超えるか OS が断ったら Err。
    /// 根の再帰の見張りは無視したものの下も見張っているので、何もしない（覚えた判定は
    /// 規則が変わったときに忘れている）。
    pub(super) fn rewalk(
        &mut self,
        watcher: &mut (impl Watcher + ?Sized),
    ) -> Result<(), WatchFallback> {
        if self.strategy == Strategy::RecursiveRoot {
            return Ok(());
        }
        let found = self
            .tree
            .directories(WATCH_DIRECTORY_LIMIT)
            .map_err(|error| WatchFallback::Refused(error.to_string()))?;
        if found.over_limit {
            return Err(WatchFallback::TooManyDirectories {
                limit: WATCH_DIRECTORY_LIMIT,
            });
        }
        let listed: HashSet<&PathBuf> = found.directories.iter().collect();
        let dropped: Vec<PathBuf> = self
            .directories
            .iter()
            .filter(|directory| !listed.contains(directory))
            .cloned()
            .collect();
        let mut paths = watcher.paths_mut();
        for directory in dropped {
            self.directories.remove(&directory);
            if self.added.remove(&directory) {
                let _ = paths.remove(&directory);
            }
        }
        paths
            .commit()
            .map_err(|error| WatchFallback::Refused(error.to_string()))?;
        for ignored in found.ignored {
            self.verdicts.insert(ignored, true);
        }
        self.add(watcher, found.directories)
    }

    /// ディレクトリの見張りを足す。上限を超えるか OS が断ったら Err で、呼び出し側が `stop` する。
    fn add(
        &mut self,
        watcher: &mut (impl Watcher + ?Sized),
        directories: Vec<PathBuf>,
    ) -> Result<(), WatchFallback> {
        let mut paths = watcher.paths_mut();
        for directory in directories {
            if !self.directories.insert(directory.clone()) {
                continue;
            }
            if self.directories.len() > WATCH_DIRECTORY_LIMIT {
                return Err(WatchFallback::TooManyDirectories {
                    limit: WATCH_DIRECTORY_LIMIT,
                });
            }
            // 差分のファイルのために見張っている場所は、二重に足さない（外すと両方消える）。
            if self.kept.contains(&canonical(directory.clone())) {
                continue;
            }
            paths
                .add(&directory, RecursiveMode::NonRecursive)
                .map_err(|error| WatchFallback::Refused(error.to_string()))?;
            self.added.insert(directory);
        }
        paths
            .commit()
            .map_err(|error| WatchFallback::Refused(error.to_string()))
    }

    /// ここで足した見張りをすべて外し、差分のファイルの見張りだけを残す。
    pub(super) fn stop(&mut self, watcher: &mut (impl Watcher + ?Sized)) {
        let mut paths = watcher.paths_mut();
        if self.strategy == Strategy::RecursiveRoot {
            let _ = paths.remove(self.tree.root());
        }
        for directory in self.added.drain() {
            let _ = paths.remove(&directory);
        }
        self.exclude = None;
        if let Some(parent) = self.exclude_watch.take() {
            let _ = paths.remove(&parent);
        }
        let _ = paths.commit();
        self.directories.clear();
    }

    /// 作業ツリーを変えるイベントがあるか。作られたディレクトリ（無視されないもの）は見張りに
    /// 足す。git に聞くのは、まとめて 1 回だけ。`files`（起動時の差分のファイル、実体の場所）
    /// は無視されないと分かっているので聞かない。
    pub(super) fn changes(
        &mut self,
        watcher: &mut (impl Watcher + ?Sized),
        events: &[notify::Event],
        files: &HashSet<PathBuf>,
    ) -> Result<bool, WatchFallback> {
        let (mut occurrences, gone) = self.collect_occurrences(events);
        self.settle_verdicts(&mut occurrences);
        let known = self.diff_paths(&occurrences, files);
        self.ask_unknown(&occurrences, &known);
        self.apply_changes(watcher, occurrences, &gone, &known)
    }

    /// イベントを、パスごとの起きたことの列と、消えたパスにまとめる。
    fn collect_occurrences(
        &mut self,
        events: &[notify::Event],
    ) -> (Vec<Occurrence>, HashSet<PathBuf>) {
        // 消えたかどうかはイベントで決める。続けて同じ名前に戻されると、処理する時点では
        // ディレクトリがあるように見える。
        let mut occurrences: Vec<Occurrence> = Vec::new();
        let mut gone: HashSet<PathBuf> = HashSet::new();
        for event in events {
            if matches!(event.kind, EventKind::Access(_) | EventKind::Other) {
                continue;
            }
            for (position, path) in event.paths.iter().enumerate() {
                if self.is_exclude(path) {
                    self.rules_changed = true;
                }
                let Some(path) = self.inside(path) else {
                    continue;
                };
                let moved = if moves_away(&event.kind, position) {
                    gone.insert(path.clone());
                    Moved::Away
                } else if arrives(&event.kind, position) {
                    Moved::In
                } else {
                    Moved::Stayed
                };
                if path.file_name() == Some(".gitignore".as_ref()) {
                    self.rules_changed = true;
                }
                occurrences.push(Occurrence {
                    path,
                    moved,
                    settled: None,
                });
            }
        }
        (occurrences, gone)
    }

    /// 消えたパスと現れたパスの無視の判定を、イベントの順に決める。
    fn settle_verdicts(&mut self, occurrences: &mut [Occurrence]) {
        if self.rules_changed {
            self.verdicts.clear();
        }
        if self.verdicts.len() > VERDICT_LIMIT {
            self.verdicts.clear();
        }
        // 消えたパスは見えていたときの判定で決め、その判定は忘れる。現れたパスは判定を
        // 忘れて聞き直す。同じ名前でディレクトリとファイルが入れ替わると、判定も変わる。
        // 1 回のまとまりに消えたのと現れたのが続けて入るので、イベントの順に決める。
        for occurrence in occurrences {
            match occurrence.moved {
                Moved::Away => occurrence.settled = self.verdicts.remove(&occurrence.path),
                Moved::In => {
                    self.verdicts.remove(&occurrence.path);
                }
                Moved::Stayed => {}
            }
        }
    }

    /// 起きたことのうち、差分に載っているファイルのパス。
    fn diff_paths(&self, occurrences: &[Occurrence], files: &HashSet<PathBuf>) -> HashSet<PathBuf> {
        occurrences
            .iter()
            .map(|occurrence| &occurrence.path)
            .filter(|path| files.contains(&self.canonical_of(path)))
            .cloned()
            .collect()
    }

    /// 判定がまだ無いパスを、まとめて git に聞いて覚える。
    fn ask_unknown(&mut self, occurrences: &[Occurrence], known: &HashSet<PathBuf>) {
        // 無視したディレクトリの下のパスも無視されるので、聞かない。聞くときは祖先も
        // 一緒に聞いて覚え、その下で続く書き込み（ビルドの出力など）は git を呼ばずに捨てる。
        let mut unknown: Vec<PathBuf> = Vec::new();
        let mut asking: HashSet<PathBuf> = HashSet::new();
        for Occurrence { path, settled, .. } in occurrences {
            if known.contains(path) || settled.is_some() || self.under_ignored(path) {
                continue;
            }
            for asked in self.unjudged_ancestors(path).chain([path.clone()]) {
                if !self.verdicts.contains_key(&asked) && asking.insert(asked.clone()) {
                    unknown.push(asked);
                }
            }
        }
        if !unknown.is_empty() {
            // git に聞けないときは、無視しないものとして数える（変化を見落とさない側に倒す）。
            let ignored = self.tree.ignored(&unknown).unwrap_or_default();
            for path in unknown {
                let verdict = ignored.contains(&path);
                self.verdicts.insert(path, verdict);
            }
        }
    }

    /// 変化があったかを数え、消えたディレクトリを外し、新しいディレクトリを見張りに足す。
    fn apply_changes(
        &mut self,
        watcher: &mut (impl Watcher + ?Sized),
        occurrences: Vec<Occurrence>,
        gone: &HashSet<PathBuf>,
        known: &HashSet<PathBuf>,
    ) -> Result<bool, WatchFallback> {
        let mut changed = false;
        let mut created: Vec<PathBuf> = Vec::new();
        let mut seen_created: HashSet<PathBuf> = HashSet::new();
        for Occurrence { path, settled, .. } in occurrences {
            if known.contains(&path) {
                changed = true;
                continue;
            }
            let ignored = settled
                .or_else(|| self.verdicts.get(&path).copied())
                .is_some_and(|verdict| verdict);
            if ignored || self.under_ignored(&path) {
                continue;
            }
            changed = true;
            if self.strategy == Strategy::RecursiveRoot {
                continue;
            }
            let is_directory = std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir());
            if (gone.contains(&path) || !is_directory) && self.directories.contains(&path) {
                // 消えた・改名したディレクトリの見張りは、その下の分も含めて notify が外している。
                // 下の分を覚えたままだと、同じ名前に戻ったときに見張り直さない。
                self.directories
                    .retain(|directory| !directory.starts_with(&path));
                self.added.retain(|directory| !directory.starts_with(&path));
                // 差分のファイルのための見張りも消えている。残すと、戻ったときに足さない。
                let canonical = self.canonical_of(&path);
                self.kept
                    .retain(|directory| !directory.starts_with(&canonical));
            }
            if is_directory
                && !self.directories.contains(&path)
                && seen_created.insert(path.clone())
            {
                created.push(path);
            }
        }
        if !created.is_empty() {
            self.watch_new_directories(watcher, &created)?;
        }
        Ok(changed)
    }

    /// 作業ツリーの根からの表記の `path` を、実体の場所の表記にする。もう無いパスも変えられる
    /// よう、ファイルシステムには聞かずに根の表記だけを付け替える。
    fn canonical_of(&self, path: &Path) -> PathBuf {
        path.strip_prefix(self.tree.root()).map_or_else(
            |_| path.to_path_buf(),
            |relative| self.canonical_root.join(relative),
        )
    }

    /// `path` の祖先（根を除く）に、git が無視すると覚えたディレクトリがあるか。
    fn under_ignored(&self, path: &Path) -> bool {
        self.ancestors(path)
            .any(|ancestor| self.verdicts.get(ancestor) == Some(&true))
    }

    /// `path` の祖先（根を除く）のうち、判定を覚えていないもの。
    fn unjudged_ancestors<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = PathBuf> + 'a {
        self.ancestors(path)
            .filter(|ancestor| !self.verdicts.contains_key(*ancestor))
            .map(Path::to_path_buf)
    }

    /// 作業ツリーの根からの表記の `path` の祖先（`path` 自身と根を除く）。
    fn ancestors<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = &'a Path> + 'a {
        path.ancestors()
            .skip(1)
            .take_while(|ancestor| *ancestor != self.tree.root())
    }

    fn watch_new_directories(
        &mut self,
        watcher: &mut (impl Watcher + ?Sized),
        directories: &[PathBuf],
    ) -> Result<(), WatchFallback> {
        let room = WATCH_DIRECTORY_LIMIT.saturating_sub(self.directories.len());
        let found = self
            .tree
            .directories_under(directories, room)
            .map_err(|error| WatchFallback::Refused(error.to_string()))?;
        for ignored in found.ignored {
            self.verdicts.insert(ignored, true);
        }
        if found.over_limit {
            return Err(WatchFallback::TooManyDirectories {
                limit: WATCH_DIRECTORY_LIMIT,
            });
        }
        self.add(watcher, found.directories)
    }

    /// 作業ツリーの中で `.git` の外のパスを、作業ツリーの根からの表記にして返す。
    /// 根そのもの・作業ツリーの外・`.git` の中は None。
    fn inside(&self, path: &Path) -> Option<PathBuf> {
        let relative = path
            .strip_prefix(self.tree.root())
            .or_else(|_| path.strip_prefix(&self.canonical_root))
            .ok()?;
        if relative.as_os_str().is_empty()
            || relative
                .components()
                .any(|component| component == Component::Normal(".git".as_ref()))
        {
            return None;
        }
        Some(self.tree.root().join(relative))
    }
}

/// イベントの `position` 番目のパスが、その場所から無くなったか（削除と改名の元）。
fn moves_away(kind: &EventKind, position: usize) -> bool {
    use notify::event::{ModifyKind, RenameMode};
    matches!(
        kind,
        EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From))
    ) || (matches!(kind, EventKind::Modify(ModifyKind::Name(RenameMode::Both))) && position == 0)
}

/// 1 回のまとまりのイベントに出てきたパス 1 つ。
struct Occurrence {
    /// 作業ツリーの根からの表記。
    path: PathBuf,
    moved: Moved,
    /// 消えたパスの、見えていたときの判定（無視するなら true）。
    settled: Option<bool>,
}

/// イベントでパスがその場所から無くなったか、現れたか。
#[derive(Clone, Copy)]
enum Moved {
    /// 削除と改名の元。
    Away,
    /// 作成と改名の先。
    In,
    /// 書き込みなど、その場所のまま。
    Stayed,
}

/// イベントの `position` 番目のパスが、その場所に現れたか（作成と改名の先）。macOS の
/// 改名はどちら向きか分からないので、現れたものとして判定を聞き直す。
fn arrives(kind: &EventKind, position: usize) -> bool {
    use notify::event::{ModifyKind, RenameMode};
    matches!(
        kind,
        EventKind::Create(_)
            | EventKind::Modify(ModifyKind::Name(RenameMode::To | RenameMode::Any))
    ) || (matches!(kind, EventKind::Modify(ModifyKind::Name(RenameMode::Both))) && position == 1)
}
