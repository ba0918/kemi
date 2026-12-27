//! worktree の監視の範囲（R-LIVE）。作業ツリーのうち見張るディレクトリと、あるパスを
//! git が無視するかを git に聞く。無視したディレクトリの下には潜らない。

use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use super::SourceError;
use super::git::{git_raw, git_with_stdin, path_bytes, path_from_bytes, split_z};

/// `repo` の git の中の `name`（`HEAD`、`index`、`refs/heads/main` など）の実際のパス
/// （`git rev-parse --git-path`）。linked worktree では、ワークツリーごとのものと共通の git
/// ディレクトリのものとで置き場所が違う。
pub(crate) fn git_dir_path(repo: &Path, name: &str) -> Result<PathBuf, SourceError> {
    let output = git_raw(repo, &["rev-parse", "--git-path", name])?;
    let path = path_from_bytes(output.trim_ascii_end());
    Ok(repo.join(path))
}

/// 1 レビューで見張るディレクトリの数の上限（R-LIVE）。
pub const WATCH_DIRECTORY_LIMIT: usize = 10_000;

const DIRECTORY_BATCH: usize = 1024;

/// 見張る作業ツリー。根は git の作業ツリーの根。
///
/// 追跡しているファイルの一覧は、索引のファイルが変わるまで覚えておく。
#[derive(Clone, Debug)]
pub struct WorkTree {
    root: PathBuf,
    /// 索引のファイル（`git rev-parse --git-path index`）。初めて要るときに聞く。
    index: OnceCell<Option<PathBuf>>,
    tracked: RefCell<Option<TrackedFiles>>,
}

impl PartialEq for WorkTree {
    fn eq(&self, other: &Self) -> bool {
        self.root == other.root
    }
}

impl Eq for WorkTree {}

/// 追跡しているファイルとそれを持つディレクトリ（根からの相対、`/` 区切り）と、それを
/// 読んだときの索引のファイルの印。
#[derive(Clone, Debug)]
struct TrackedFiles {
    stamp: Option<IndexStamp>,
    paths: Arc<HashSet<Vec<u8>>>,
}

/// 索引のファイルが書き換わったかを見分ける印。git は索引を別のファイルに書いてから
/// 置き換えるので、書き換わると inode か時刻か大きさが変わる。
#[derive(Clone, Debug, PartialEq, Eq)]
struct IndexStamp {
    len: u64,
    modified: Option<SystemTime>,
    inode: u64,
}

impl IndexStamp {
    fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        #[cfg(unix)]
        let inode = std::os::unix::fs::MetadataExt::ino(&meta);
        #[cfg(not(unix))]
        let inode = 0;
        Some(IndexStamp {
            len: meta.len(),
            modified: meta.modified().ok(),
            inode,
        })
    }
}

/// 見張るディレクトリの一覧。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WatchDirectories {
    /// 見張るディレクトリ。`.git` と git が無視するディレクトリとその下を含まない。
    pub directories: Vec<PathBuf>,
    /// 辿る途中で見つけた、git が無視するか判定を断ったディレクトリ（その下は辿っていない）。
    pub ignored: Vec<PathBuf>,
    /// 上限を超えた。超えた時点で辿るのをやめるので、`directories` は全部ではない。
    pub over_limit: bool,
}

impl WorkTree {
    pub fn new(root: PathBuf) -> Self {
        WorkTree {
            root,
            index: OnceCell::new(),
            tracked: RefCell::new(None),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 作業ツリーの根から辿った、見張るディレクトリ（根を含む）。
    pub fn directories(&self, limit: usize) -> Result<WatchDirectories, SourceError> {
        self.walk(vec![self.root.clone()], limit)
    }

    /// このリポジトリの `info/exclude`（無視の規則のうち `.git` の中にあるもの）。linked
    /// worktree では `.git` がファイルで、`info/exclude` は共通の git ディレクトリにある。
    pub fn exclude_file(&self) -> Result<PathBuf, SourceError> {
        self.git_path("info/exclude")
    }

    fn git_path(&self, name: &str) -> Result<PathBuf, SourceError> {
        git_dir_path(&self.root, name)
    }

    /// `starts` とその下の、見張るディレクトリ。作業ツリーの外・`.git` の中・git が無視する
    /// もの・ディレクトリでないものは辿らない（無視するものは `ignored` に入る）。監視中に
    /// 作られたディレクトリを足すのに使う。
    pub fn directories_under(
        &self,
        starts: &[PathBuf],
        limit: usize,
    ) -> Result<WatchDirectories, SourceError> {
        // symlink は辿らない（辿った先は作業ツリーの外かもしれず、git もその下を判定しない）。
        let candidates: Vec<PathBuf> = starts
            .iter()
            .filter(|start| self.inside(start))
            .filter(|start| std::fs::symlink_metadata(start).is_ok_and(|meta| meta.is_dir()))
            .filter(|start| {
                !starts
                    .iter()
                    .any(|other| other != *start && start.starts_with(other))
            })
            .cloned()
            .collect();
        let ignored = self.ignored(&candidates)?;
        let (ignored, walked): (Vec<PathBuf>, Vec<PathBuf>) = candidates
            .into_iter()
            .partition(|start| ignored.contains(start));
        let mut found = if walked.is_empty() {
            WatchDirectories::default()
        } else {
            self.walk(walked, limit)?
        };
        found.ignored.extend(ignored);
        Ok(found)
    }

    /// `paths`（作業ツリーの中の絶対パス）のうち、git が無視するもの。追跡している
    /// ファイルは無視されない。作業ツリーの外と `.git` の中のパスは聞かずに外す。
    ///
    /// もう無いパスは、ディレクトリとしても聞く。消えた後では、git は `build/` のような
    /// ディレクトリだけに効く規則をそのパスに当てはめない（消えたのがファイルだったか
    /// までは分からないので、その規則に合う名前のファイルを消しても無視したものと見る）。
    ///
    /// 索引を読む `check-ignore` は使わない。1 パスごとに索引を舐めるので、追跡ファイル 1 万個・
    /// ディレクトリ 5 万個で 5 秒かかった（読まなければ 0.3 秒）。また submodule の中のパスを
    /// 「submodule の中」と断る。索引を読まないと追跡しているものも無視と答えるので、それは
    /// `ls-files` から求めて外す（索引を読むときの git の答えと同じになる）。
    pub fn ignored(&self, paths: &[PathBuf]) -> Result<HashSet<PathBuf>, SourceError> {
        let matched = self.ask(paths)?;
        if matched.is_empty() {
            return Ok(matched);
        }
        let tracked = self.tracked()?;
        Ok(matched
            .into_iter()
            .filter(|path| {
                path.strip_prefix(&self.root)
                    .is_ok_and(|relative| !tracked.contains(&git_path(relative)))
            })
            .collect())
    }

    /// `paths` を `git check-ignore` に聞き、無視されるものを返す。git が判定を断ったパス
    /// （symlink の先など）も見張らないので、無視されるものに含める。
    fn ask(&self, paths: &[PathBuf]) -> Result<HashSet<PathBuf>, SourceError> {
        let asked: Vec<(&PathBuf, Vec<u8>)> = paths
            .iter()
            .filter(|path| self.inside(path))
            .filter_map(|path| {
                let relative = path.strip_prefix(&self.root).ok()?;
                Some((path, git_path(relative)))
            })
            // 根そのものは無視されない（空のパスは git が受け付けない）。
            .filter(|(_, relative)| !relative.is_empty())
            .collect();
        if asked.is_empty() {
            return Ok(HashSet::new());
        }
        let mut relatives: Vec<Vec<u8>> = Vec::new();
        for (path, relative) in &asked {
            relatives.push(relative.clone());
            if std::fs::symlink_metadata(path).is_err() {
                relatives.push(as_directory(relative));
            }
        }
        let relatives: Vec<&[u8]> = relatives.iter().map(Vec::as_slice).collect();
        let matched = match check_ignore(&self.root, &relatives)? {
            Answer::Matched(matched) => matched,
            Answer::Refused(reason) => {
                // 何も渡さなくても断るなら、パスではなく git かリポジトリの問題。
                if let Answer::Refused(_) = check_ignore(&self.root, &[])? {
                    return Err(SourceError::Git(format!(
                        "git check-ignore failed: {reason}"
                    )));
                }
                self.ask_each_half(&relatives)?
            }
        };
        Ok(asked
            .into_iter()
            .filter(|(_, relative)| {
                matched.contains(relative.as_slice()) || matched.contains(&as_directory(relative))
            })
            .map(|(path, _)| path.clone())
            .collect())
    }

    /// git が 1 つのパスを断ると、まとめて渡した全部が答えをもらえない。半分ずつ聞き直し、
    /// 断られたパスだけを無視されるもの（見張らない）にする。
    fn ask_each_half(&self, relatives: &[&[u8]]) -> Result<HashSet<Vec<u8>>, SourceError> {
        match check_ignore(&self.root, relatives)? {
            Answer::Matched(matched) => Ok(matched),
            Answer::Refused(_) if relatives.len() == 1 => {
                Ok(HashSet::from([relatives[0].to_vec()]))
            }
            Answer::Refused(_) => {
                let (left, right) = relatives.split_at(relatives.len() / 2);
                let mut matched = self.ask_each_half(left)?;
                matched.extend(self.ask_each_half(right)?);
                Ok(matched)
            }
        }
    }

    /// 追跡しているファイルと、それを持つディレクトリ（根からの相対、`/` 区切り）。
    /// submodule の中で追跡しているものも含める。索引のファイルが前に読んだときのままなら、
    /// git を呼ばずに覚えたものを返す。
    fn tracked(&self) -> Result<Arc<HashSet<Vec<u8>>>, SourceError> {
        let index = self
            .index
            .get_or_init(|| self.git_path("index").ok())
            .as_deref();
        let stamp = index.and_then(IndexStamp::of);
        if let Some(cached) = self.tracked.borrow().as_ref()
            && stamp.is_some()
            && cached.stamp == stamp
        {
            return Ok(Arc::clone(&cached.paths));
        }
        let listed = git_raw(&self.root, &["ls-files", "-z", "--recurse-submodules"])?;
        let mut tracked = HashSet::new();
        for file in split_z(&listed) {
            for (position, byte) in file.iter().enumerate() {
                if *byte == b'/' {
                    tracked.insert(file[..position].to_vec());
                }
            }
            tracked.insert(file.to_vec());
        }
        let paths = Arc::new(tracked);
        *self.tracked.borrow_mut() = Some(TrackedFiles {
            stamp,
            paths: Arc::clone(&paths),
        });
        Ok(paths)
    }

    /// 作業ツリーの中で、`.git` の中でないパスか。
    fn inside(&self, path: &Path) -> bool {
        path.strip_prefix(&self.root).is_ok_and(|relative| {
            !relative
                .components()
                .any(|component| component.as_os_str() == ".git")
        })
    }

    /// 子を一定数ずつ git に聞き、無視されるものの下には潜らない。
    fn walk(&self, starts: Vec<PathBuf>, limit: usize) -> Result<WatchDirectories, SourceError> {
        let mut found = WatchDirectories::default();
        let mut level = starts;
        if level.len() > limit {
            level.truncate(limit.saturating_add(1));
            found.directories = level;
            found.over_limit = true;
            return Ok(found);
        }
        found.directories.extend(level.iter().cloned());
        while !level.is_empty() {
            level = {
                let mut children = level.iter().flat_map(|parent| subdirectories(parent));
                let mut next = Vec::new();
                loop {
                    // 残りの枠だけで区切ると、枠を使い切った後の無視ディレクトリを
                    // 一個ずつ Git に聞くことになる。入力の上限は枠とは独立させる。
                    let batch: Vec<_> = children.by_ref().take(DIRECTORY_BATCH).collect();
                    if batch.is_empty() {
                        break;
                    }
                    let ignored = self.ignored(&batch)?;
                    for child in batch {
                        if ignored.contains(&child) {
                            found.ignored.push(child);
                        } else {
                            found.directories.push(child.clone());
                            if found.directories.len() > limit {
                                found.over_limit = true;
                                return Ok(found);
                            }
                            next.push(child);
                        }
                    }
                }
                next
            };
        }
        Ok(found)
    }
}

/// ディレクトリとして git に聞くときの表記（末尾に `/`）。
fn as_directory(relative: &[u8]) -> Vec<u8> {
    let mut directory = relative.to_vec();
    directory.push(b'/');
    directory
}

/// git に渡す作業ツリーの中の相対パス。Windows でも区切りは `/` にし、git が返す表記と揃える。
fn git_path(relative: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    for component in relative.components() {
        if !bytes.is_empty() {
            bytes.push(b'/');
        }
        bytes.extend(path_bytes(Path::new(component.as_os_str())));
    }
    bytes
}

/// `parent` の直下のディレクトリ（`.git` を除く）。symlink は辿らない。読めないものは飛ばす。
fn subdirectories(parent: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(parent)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| entry.file_name() != ".git")
        .map(|entry| entry.path())
}

/// `git check-ignore` の答え。
enum Answer {
    /// 無視されるパス（作業ツリーの根からの相対）。
    Matched(HashSet<Vec<u8>>),
    /// git が判定を断った（終了コード 128）。理由は git の stderr。
    Refused(String),
}

/// `git check-ignore -z --stdin` に NUL 区切りのパスを渡し、無視されるパスを返す。
/// 1 つも無視されないとき git は終了コード 1 を返すので、それは空の結果として扱う。
///
/// パスは `./` を付けて渡す。付けないと `:(glob)x` のような名前を pathspec の指定として読む。
fn check_ignore(root: &Path, relatives: &[&[u8]]) -> Result<Answer, SourceError> {
    let mut input = Vec::new();
    for relative in relatives {
        input.extend_from_slice(b"./");
        input.extend_from_slice(relative);
        input.push(0);
    }
    let (output, written) = git_with_stdin(
        root,
        &["check-ignore", "-z", "--stdin", "--no-index"],
        &input,
    )
    .map_err(|source| SourceError::Io {
        path: root.to_path_buf(),
        source,
    })?;
    ignore_answer(root, output, written)
}

/// `git check-ignore` の終わり方から答えを読む。git の拒否と失敗を先に返す。git が答えても、
/// 入力を書き終えられなかったなら答えは欠けているので、I/O の失敗にする。
fn ignore_answer(
    root: &Path,
    output: std::process::Output,
    written: std::io::Result<()>,
) -> Result<Answer, SourceError> {
    let answered = |written: std::io::Result<()>| {
        written.map_err(|source| SourceError::Io {
            path: root.to_path_buf(),
            source,
        })
    };
    match output.status.code() {
        Some(0) => {
            answered(written)?;
            Ok(Answer::Matched(
                split_z(&output.stdout)
                    .into_iter()
                    .map(|path| path.strip_prefix(b"./").unwrap_or(path).to_vec())
                    .collect(),
            ))
        }
        Some(1) => {
            answered(written)?;
            Ok(Answer::Matched(HashSet::new()))
        }
        Some(128) => Ok(Answer::Refused(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        )),
        _ => Err(SourceError::Git(format!(
            "git check-ignore failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempRepo;

    /// 実際の `git check-ignore` を `dir` で `./x` について呼んだ終わり方。
    fn check_ignore_finished(dir: &Path) -> std::process::Output {
        git_with_stdin(
            dir,
            &["check-ignore", "-z", "--stdin", "--no-index"],
            b"./x\0",
        )
        .unwrap()
        .0
    }

    fn broken_pipe() -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
    }

    #[test]
    fn an_ignore_answer_without_the_whole_input_is_an_error() {
        // 入力を書き終えられないまま git が答えると、答えは渡しきれなかったパスを含まない。
        let repo = TempRepo::new();
        let not_ignored = check_ignore_finished(&repo.path);
        repo.write(".gitignore", "x\n");
        let ignored = check_ignore_finished(&repo.path);

        for output in [not_ignored, ignored] {
            let code = output.status.code();
            let answer = ignore_answer(&repo.path, output, broken_pipe());
            assert!(
                matches!(answer, Err(SourceError::Io { .. })),
                "exit code {code:?}"
            );
        }
    }

    #[test]
    fn a_refused_ignore_check_stays_refused_without_the_whole_input() {
        // 終了コード 128 は git の判定の拒否で、呼び出し側が分けて問い直す。
        let scratch = crate::testutil::Scratch::new("check-ignore");
        std::fs::create_dir_all(&scratch.0).unwrap();
        let refused = git_with_stdin(
            &scratch.0.join("missing"),
            &["check-ignore", "-z", "--stdin", "--no-index"],
            b"./x\0",
        )
        .unwrap()
        .0;
        assert_eq!(refused.status.code(), Some(128));

        let answer = ignore_answer(&scratch.0, refused, broken_pipe());

        assert!(matches!(answer, Ok(Answer::Refused(_))));
    }

    #[test]
    fn wide_directory_overflow_retains_only_the_limit_and_one_extra_directory() {
        let repo = TempRepo::new();
        for i in 0..128 {
            std::fs::create_dir(repo.path.join(format!("dir-{i}"))).unwrap();
        }
        let tree = WorkTree::new(repo.path.clone());
        let found = tree.directories(3).unwrap();
        assert!(found.over_limit);
        assert_eq!(found.directories.len(), 4);
        let starts: Vec<_> = (0..128)
            .map(|i| repo.path.join(format!("dir-{i}")))
            .collect();
        let found = tree.directories_under(&starts, 3).unwrap();
        assert!(found.over_limit);
        assert_eq!(found.directories.len(), 4);
    }

    #[test]
    fn ignored_siblings_do_not_consume_the_directory_limit_even_across_batches() {
        let repo = TempRepo::new();
        repo.write(".gitignore", "ignored-*/\n");
        for i in 0..1100 {
            std::fs::create_dir(repo.path.join(format!("ignored-{i}"))).unwrap();
        }
        std::fs::create_dir(repo.path.join("visible")).unwrap();
        let tree = WorkTree::new(repo.path.clone());
        let found = tree.directories(2).unwrap();
        assert!(!found.over_limit);
        assert_eq!(
            sorted(found.directories),
            sorted(vec![repo.path.clone(), repo.path.join("visible")])
        );
        assert_eq!(found.ignored.len(), 1100);
    }

    fn repo_with_ignored_build() -> TempRepo {
        let repo = TempRepo::new();
        repo.write(".gitignore", "build/\n*.log\n");
        repo.write("src/a.rs", "fn a() {}\n");
        repo.add_and_commit("base");
        repo.write("build/out/x.o", "x\n");
        std::fs::create_dir_all(repo.path.join("notes/draft")).unwrap();
        repo
    }

    fn sorted(mut paths: Vec<PathBuf>) -> Vec<PathBuf> {
        paths.sort();
        paths
    }

    #[test]
    fn directories_skip_dot_git_and_ignored_directories_and_what_is_under_them() {
        let repo = repo_with_ignored_build();
        let tree = WorkTree::new(repo.path.clone());

        let found = tree.directories(WATCH_DIRECTORY_LIMIT).unwrap();

        assert!(
            found.directories.iter().all(|directory| {
                !directory.starts_with(repo.path.join(".git"))
                    && !directory.starts_with(repo.path.join("build"))
            }),
            "{:?}",
            found.directories
        );
        assert_eq!(found.ignored, vec![repo.path.join("build")]);
        assert!(!found.over_limit);
    }

    #[test]
    fn directories_list_the_root_tracked_and_untracked_directories() {
        let repo = repo_with_ignored_build();
        let tree = WorkTree::new(repo.path.clone());

        let found = tree.directories(WATCH_DIRECTORY_LIMIT).unwrap();

        assert_eq!(
            sorted(found.directories),
            sorted(vec![
                repo.path.clone(),
                repo.path.join("src"),
                repo.path.join("notes"),
                repo.path.join("notes/draft"),
            ])
        );
    }

    #[test]
    fn an_ignored_directory_that_holds_a_tracked_file_is_watched_but_its_other_children_are_not() {
        let repo = TempRepo::new();
        repo.write(".gitignore", "vendor/\n");
        repo.write("vendor/kept/a.txt", "a\n");
        repo.git(&["add", "-f", ".gitignore", "vendor/kept/a.txt"]);
        repo.git(&["commit", "-q", "-m", "base"]);
        repo.write("vendor/other/b.txt", "b\n");
        let tree = WorkTree::new(repo.path.clone());

        let found = tree.directories(WATCH_DIRECTORY_LIMIT).unwrap();

        assert_eq!(
            sorted(found.directories),
            vec![
                repo.path.clone(),
                repo.path.join("vendor"),
                repo.path.join("vendor/kept"),
            ]
        );
        assert_eq!(found.ignored, vec![repo.path.join("vendor/other")]);
    }

    #[test]
    fn directories_tell_when_they_exceed_the_limit() {
        let repo = repo_with_ignored_build();
        let tree = WorkTree::new(repo.path.clone());

        assert!(tree.directories(3).unwrap().over_limit);
        assert!(!tree.directories(4).unwrap().over_limit);
    }

    #[test]
    fn directories_under_a_new_directory_list_it_and_its_children() {
        let repo = repo_with_ignored_build();
        std::fs::create_dir_all(repo.path.join("new/inner")).unwrap();
        let tree = WorkTree::new(repo.path.clone());

        let found = tree
            .directories_under(&[repo.path.join("new")], WATCH_DIRECTORY_LIMIT)
            .unwrap();

        assert_eq!(
            sorted(found.directories),
            vec![repo.path.join("new"), repo.path.join("new/inner")]
        );
    }

    #[test]
    fn directories_under_an_ignored_or_dot_git_directory_are_empty() {
        let repo = repo_with_ignored_build();
        let tree = WorkTree::new(repo.path.clone());

        let ignored = tree
            .directories_under(&[repo.path.join("build")], WATCH_DIRECTORY_LIMIT)
            .unwrap();
        let git = tree
            .directories_under(&[repo.path.join(".git/refs")], WATCH_DIRECTORY_LIMIT)
            .unwrap();

        assert!(ignored.directories.is_empty());
        assert!(git.directories.is_empty());
    }

    // Windows はパスに `:` を使えない。
    #[cfg(unix)]
    #[test]
    fn a_directory_named_like_pathspec_magic_is_judged_by_its_plain_name() {
        let repo = repo_with_ignored_build();
        repo.write(".gitignore", "build/\n*.log\n:(glob)ignored\n");
        std::fs::create_dir_all(repo.path.join(":(glob)x/inner")).unwrap();
        std::fs::create_dir_all(repo.path.join(":(glob)ignored")).unwrap();
        let tree = WorkTree::new(repo.path.clone());

        let found = tree.directories(WATCH_DIRECTORY_LIMIT).unwrap();

        assert!(
            found
                .directories
                .contains(&repo.path.join(":(glob)x/inner"))
        );
        assert!(found.ignored.contains(&repo.path.join(":(glob)ignored")));
    }

    #[cfg(unix)]
    #[test]
    fn directories_under_a_symlink_to_a_directory_are_empty() {
        let repo = repo_with_ignored_build();
        let outside = TempRepo::new();
        std::fs::create_dir_all(outside.path.join("deep")).unwrap();
        std::os::unix::fs::symlink(&outside.path, repo.path.join("link")).unwrap();
        let tree = WorkTree::new(repo.path.clone());

        let found = tree
            .directories_under(&[repo.path.join("link")], WATCH_DIRECTORY_LIMIT)
            .unwrap();

        assert_eq!(found, WatchDirectories::default());
    }

    #[cfg(unix)]
    #[test]
    fn a_path_git_refuses_is_not_watched_and_the_others_are_still_judged() {
        let repo = repo_with_ignored_build();
        let outside = TempRepo::new();
        std::os::unix::fs::symlink(&outside.path, repo.path.join("link")).unwrap();
        let tree = WorkTree::new(repo.path.clone());

        let ignored = tree
            .ignored(&[
                repo.path.join("link/x"),
                repo.path.join("debug.log"),
                repo.path.join("src/a.rs"),
            ])
            .unwrap();

        assert_eq!(
            ignored,
            HashSet::from([repo.path.join("link/x"), repo.path.join("debug.log")])
        );
    }

    /// `sub` に submodule を持つリポジトリ。submodule は `gen/` を無視し、`lib/a` を追跡する。
    fn repo_with_submodule() -> (TempRepo, TempRepo) {
        let module = TempRepo::new();
        module.write(".gitignore", "gen/\n");
        module.write("lib/a", "a\n");
        module.add_and_commit("module");
        let repo = repo_with_ignored_build();
        let source = module.path.to_string_lossy().into_owned();
        repo.git(&[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            &source,
            "sub",
        ]);
        (repo, module)
    }

    #[test]
    fn ignored_inside_a_submodule_follows_the_submodule_rules() {
        let (repo, _module) = repo_with_submodule();
        repo.write("sub/gen/f", "f\n");
        repo.write("sub/new.txt", "n\n");
        let tree = WorkTree::new(repo.path.clone());

        let ignored = tree
            .ignored(&[
                repo.path.join("sub/gen/f"),
                repo.path.join("sub/new.txt"),
                repo.path.join("sub/lib/a"),
            ])
            .unwrap();

        assert_eq!(ignored, HashSet::from([repo.path.join("sub/gen/f")]));
    }

    #[test]
    fn directories_under_a_new_directory_in_a_submodule_list_it() {
        let (repo, _module) = repo_with_submodule();
        std::fs::create_dir_all(repo.path.join("sub/fresh")).unwrap();
        let tree = WorkTree::new(repo.path.clone());

        let found = tree
            .directories_under(&[repo.path.join("sub/fresh")], WATCH_DIRECTORY_LIMIT)
            .unwrap();

        assert_eq!(found.directories, vec![repo.path.join("sub/fresh")]);
    }

    #[test]
    fn the_exclude_file_of_a_linked_worktree_is_in_the_common_git_directory() {
        let repo = repo_with_ignored_build();
        let linked = repo.path.with_extension("linked");
        let linked_arg = linked.to_string_lossy().into_owned();
        repo.git(&["worktree", "add", "-q", &linked_arg]);
        let tree = WorkTree::new(linked.clone());

        let exclude = tree.exclude_file();

        std::fs::remove_dir_all(&linked).unwrap();
        assert_eq!(
            canonical(exclude.unwrap()),
            canonical(repo.path.join(".git/info/exclude"))
        );
    }

    fn canonical(path: PathBuf) -> PathBuf {
        let parent = std::fs::canonicalize(path.parent().unwrap()).unwrap();
        parent.join(path.file_name().unwrap())
    }

    #[test]
    fn ignored_reports_the_paths_git_ignores_but_not_tracked_files() {
        let repo = repo_with_ignored_build();
        repo.write("src/debug.log", "x\n");
        repo.write("kept.log", "tracked\n");
        repo.git(&["add", "-f", "kept.log"]);
        let tree = WorkTree::new(repo.path.clone());

        let ignored = tree
            .ignored(&[
                repo.path.join("src/debug.log"),
                repo.path.join("build/out/x.o"),
                repo.path.join("src/a.rs"),
                repo.path.join("kept.log"),
                repo.path.join("src/new.rs"),
            ])
            .unwrap();

        assert_eq!(
            ignored,
            HashSet::from([
                repo.path.join("src/debug.log"),
                repo.path.join("build/out/x.o"),
            ])
        );
    }

    /// 追跡しているファイルの一覧は、索引のファイルの印が変わるまで覚えておく。レビューの
    /// 途中で無視されるファイルを `git add -f` で追跡に加えたら、同じ作業ツリーでも無視される
    /// ものから外れる（外れないと、その変更で更新バッジが出ない）。
    #[test]
    fn a_file_force_added_after_the_first_question_is_no_longer_ignored() {
        let repo = repo_with_ignored_build();
        repo.write("build/keep.txt", "keep\n");
        let keep = repo.path.join("build/keep.txt");
        let tree = WorkTree::new(repo.path.clone());
        assert_eq!(
            tree.ignored(std::slice::from_ref(&keep)).unwrap(),
            HashSet::from([keep.clone()])
        );

        repo.git(&["add", "-f", "build/keep.txt"]);

        assert_eq!(
            tree.ignored(std::slice::from_ref(&keep)).unwrap(),
            HashSet::new()
        );
    }
}
