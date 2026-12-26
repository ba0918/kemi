//! 作業ツリーと HEAD の差分統計。未追跡ファイルは呼び出し元が別に扱う。

use super::parse::{Numstat, parse_name_status_z, parse_numstat};
use super::{
    DiffEntry, NO_ORDER_FILE, SourceError, Status, git_raw, git_raw_os, path_from_bytes, split_z,
};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// worktree の統計を求める。変更が多いときはパスで分けて並列に diff する。
/// 状態は安いコマンドとファイルの有無から決める。
pub(super) fn diff_entries(repo: &Path) -> Result<Vec<DiffEntry>, SourceError> {
    let numstat = numstat(repo)?;
    let head_paths: std::collections::HashSet<PathBuf> = split_z(&git_raw(
        repo,
        &["ls-tree", "-r", "--name-only", "-z", "HEAD"],
    )?)
    .into_iter()
    .map(path_from_bytes)
    .collect();

    Ok(numstat
        .into_iter()
        .map(|stat| {
            let status = if stat.old_path.is_some() {
                Status::Rename
            } else if !head_paths.contains(&stat.new_path) {
                Status::Add
            } else if std::fs::symlink_metadata(repo.join(&stat.new_path)).is_err() {
                // symlink は辿らない。壊れたリンクも、リンクとしては残っている。
                Status::Delete
            } else {
                Status::Modify
            };
            DiffEntry {
                new_lines: None,
                path: stat.new_path,
                old_path: stat.old_path,
                status,
                add: stat.add,
                del: stat.del,
                binary: stat.binary,
                content_skipped: false,
            }
        })
        .collect())
}

/// worktree の numstat。ファイル数が多いときはパスを分割して並列に引く。
/// パス一覧は内容差分を伴わない plumbing から取る（`diff --name-only HEAD` は
/// 全ファイルの差分判定をやり直すため、1 万ファイルでは約 0.5 秒かかる）。
fn numstat(repo: &Path) -> Result<Vec<Numstat>, SourceError> {
    let mut paths: Vec<PathBuf> = Vec::new();
    // 未追跡のファイルは `git diff HEAD` に出ないので、ここでは数えない（一覧には
    // review_worktree が足す）。数えると、変更の少ない作業ツリーまで並列の経路に入る。
    // 改名は削除と追加の組で検出される。組の片方だけを pathspec に渡すと改名が
    // 割れるため、削除・追加になり得るパスは 1 つの呼び出しに束ねる。
    let mut rename_candidates: Vec<PathBuf> = Vec::new();
    for listing in [
        git_raw(repo, &["diff-files", "--name-status", "-z", "--no-renames"])?,
        git_raw(
            repo,
            &[
                "diff",
                NO_ORDER_FILE,
                "--name-status",
                "-z",
                "--no-renames",
                "--cached",
            ],
        )?,
    ] {
        for (status, path) in parse_name_status_z(&listing) {
            if matches!(status, b'A' | b'D') {
                rename_candidates.push(path.clone());
            }
            paths.push(path);
        }
    }
    paths.sort();
    paths.dedup();
    if paths.len() < 256 {
        return Ok(parse_numstat(&git_raw(
            repo,
            &["diff", NO_ORDER_FILE, "--numstat", "-z", "-M", "HEAD"],
        )?));
    }

    rename_candidates.sort();
    rename_candidates.dedup();
    paths.retain(|path| rename_candidates.binary_search(path).is_err());
    let mut entries = parallel_numstat(repo, &rename_candidates, &paths)?;
    // 1 回の git diff と同じ、パスのバイト列の順に戻す。Path の比較は構成要素ごとなので、
    // `a.rs` と `a/b.rs` の前後が git と逆になる。
    entries.sort_by(|left, right| {
        left.new_path
            .as_os_str()
            .as_encoded_bytes()
            .cmp(right.new_path.as_os_str().as_encoded_bytes())
    });
    Ok(entries)
}

fn parallel_numstat(
    repo: &Path,
    renames: &[PathBuf],
    regular: &[PathBuf],
) -> Result<Vec<Numstat>, SourceError> {
    let workers = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(4)
        .clamp(2, 16);
    let chunk = regular.len().div_ceil(workers).max(1);
    let shards = std::iter::once(renames)
        .filter(|paths| !paths.is_empty())
        .chain(regular.chunks(chunk));
    std::thread::scope(|scope| {
        let handles: Vec<_> = shards
            .map(|paths| scope.spawn(move || shard_numstat(repo, paths)))
            .collect();
        let mut entries = Vec::new();
        let mut failure = None;
        for handle in handles {
            match handle
                .join()
                .unwrap_or_else(|_| Err(SourceError::Git("parallel numstat failed".to_string())))
            {
                Ok(shard) => entries.extend(shard),
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        failure.map_or(Ok(entries), Err)
    })
}

fn shard_numstat(repo: &Path, paths: &[PathBuf]) -> Result<Vec<Numstat>, SourceError> {
    let mut args = ["diff", NO_ORDER_FILE, "--numstat", "-z", "-M", "HEAD", "--"]
        .map(OsStr::new)
        .to_vec();
    // グロブ文字を含むパスが別のシャードのパスに一致しないよう literal で渡す。
    let specs: Vec<_> = paths.iter().map(|path| literal_pathspec(path)).collect();
    args.extend(specs.iter().map(OsString::as_os_str));
    Ok(parse_numstat(&git_raw_os(repo, &args)?))
}

/// `-- <pathspec>` に渡す literal な pathspec。生のバイトのまま組み立てる。
fn literal_pathspec(path: &Path) -> OsString {
    let mut spec = OsString::from(":(literal)");
    spec.push(path.as_os_str());
    spec
}
