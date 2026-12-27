use super::*;
use crate::testutil::TempRepo;

#[test]
fn worktree_watch_paths_lists_new_side_files() {
    let repo = TempRepo::new();
    repo.write("a.txt", "one\n");
    repo.add_and_commit("base");
    repo.write("a.txt", "two\n");
    let source = GitSource::new(repo.path.clone(), GitMode::Worktree);
    source.review().unwrap();

    assert_eq!(source.watch_paths(), vec![repo.path.join("a.txt")]);
}

#[test]
fn only_the_worktree_mode_watches_its_work_tree() {
    let repo = TempRepo::new();
    repo.write("a.txt", "one\n");
    repo.add_and_commit("base");

    let worktree = GitSource::new(repo.path.clone(), GitMode::Worktree);
    let staged = GitSource::new(repo.path.clone(), GitMode::Staged);

    assert_eq!(worktree.work_tree(), Some(WorkTree::new(repo.path.clone())));
    assert_eq!(staged.work_tree(), None);
}

#[test]
fn ref_watch_paths_point_at_ref_files_not_their_directories() {
    let repo = TempRepo::new();
    repo.write("a.txt", "one\n");
    repo.add_and_commit("base");
    let branch = repo.git(&["symbolic-ref", "--short", "HEAD"]);

    let paths = ref_watch_paths(&repo.path, "HEAD").unwrap();

    assert!(
        paths.iter().all(|path| !path.is_dir()),
        "watch paths must be files only: {paths:?}"
    );
    assert!(paths.iter().any(|path| path.ends_with("HEAD")));
    assert!(
        paths
            .iter()
            .any(|path| path.ends_with(format!("refs/heads/{branch}"))),
        "the resolved branch ref must be watched: {paths:?}"
    );
}

#[test]
fn ref_watch_paths_in_a_linked_worktree_point_at_the_shared_branch_ref() {
    // linked worktree の git-dir はワークツリーごとのディレクトリで、ブランチの参照は共通の
    // git ディレクトリにある。git-dir に参照の名前を足すと、無いパスを見張ることになる。
    let repo = TempRepo::new();
    repo.write("a.txt", "one\n");
    repo.add_and_commit("base");
    let scratch = crate::testutil::Scratch::new("linked-worktree");
    let linked = scratch.0.join("linked");
    repo.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "feature",
        linked.to_str().unwrap(),
    ]);
    let git_dir_of = |dir: &Path, flag: &str| {
        PathBuf::from(
            git_text(dir, &["rev-parse", "--path-format=absolute", flag])
                .unwrap()
                .trim(),
        )
    };
    // 見張るファイルはどれもあるので、表記の違い（Windows の短い名前など）をそろえて比べる。
    let canonical = |paths: Vec<PathBuf>| -> Vec<PathBuf> {
        paths
            .iter()
            .map(|path| std::fs::canonicalize(path).unwrap())
            .collect()
    };

    let paths = ref_watch_paths(&linked, "HEAD").unwrap();

    assert!(
        paths.iter().all(|path| path.is_absolute() && path.exists()),
        "{paths:?}"
    );
    assert_eq!(
        canonical(paths),
        canonical(vec![
            git_dir_of(&linked, "--git-dir").join("HEAD"),
            git_dir_of(&linked, "--git-common-dir").join("refs/heads/feature"),
        ])
    );
}
