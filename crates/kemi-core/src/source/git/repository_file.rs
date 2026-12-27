//! リポジトリの中のファイルの読み取り（R-RENDER の相対パス画像）と、経路の安全。

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::command::{git_raw_os, object_size, show};
use super::git_spec;
use super::parse::path_bytes;
use crate::source::SourceError;
use crate::source::entry::{OpenedEntry, open_entry};

/// `a/b/c.png` の形か。空・`.`・`..`・`\` か `:` を含む区切り（Windows のドライブ接頭辞
/// `C:` はパスの基準を置き換える）と、先頭や末尾の `/` は認めない。
pub(super) fn is_plain_repository_path(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && !segment.contains(['\\', ':'])
        })
}

/// 作業ツリーのファイルを読む。パスのどの部分も symlink なら読まない（辿らない）。
/// 組み立てたパスがリポジトリの外に出たら（絶対パスやドライブ接頭辞の push は基準を
/// 置き換える）、受け口の検査と二重に、読まない。
pub(super) fn read_worktree_file(
    repo: &Path,
    path: &Path,
    limit: u64,
) -> Result<Option<Vec<u8>>, SourceError> {
    let mut full = repo.to_path_buf();
    for component in path.components() {
        full.push(component);
        if !full.starts_with(repo) {
            return Ok(None);
        }
        let Ok(metadata) = std::fs::symlink_metadata(&full) else {
            return Ok(None);
        };
        if metadata.file_type().is_symlink() {
            return Ok(None);
        }
    }
    // 最後の部分は、確かめた後に差し替わっても辿らないよう、開いたハンドルで種類と大きさを見る。
    let Ok(OpenedEntry::File(mut file)) = open_entry(&full) else {
        return Ok(None);
    };
    let Ok(metadata) = file.metadata() else {
        return Ok(None);
    };
    if metadata.len() > limit {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map(|_| Some(bytes))
        .map_err(|source| SourceError::Io { path: full, source })
}

/// 木（コミットかインデックス）の中のファイルを読む。パスのどの部分も symlink（mode
/// 120000）なら読まない。無いものと上限を超えるものは None。
pub(super) fn read_tree_file(
    repo: &Path,
    revision: &str,
    path: &Path,
    limit: u64,
) -> Result<Option<Vec<u8>>, SourceError> {
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component);
        let Some(mode) = tree_entry_mode(repo, revision, &prefix)? else {
            return Ok(None);
        };
        if mode == "120000" {
            return Ok(None);
        }
    }
    let spec = git_spec(&format!("{revision}:"), path);
    let Ok(size) = object_size(repo, &spec) else {
        return Ok(None);
    };
    let size = size.unwrap_or(u64::MAX);
    if size > limit {
        return Ok(None);
    }
    show(repo, &spec).map(Some)
}

/// 木の中のエントリの mode（`100644`、`120000` など）。無ければ None。インデックス
/// （空の revision）は `ls-files -s`、コミットは `ls-tree` で引く。
fn tree_entry_mode(
    repo: &Path,
    revision: &str,
    path: &Path,
) -> Result<Option<String>, SourceError> {
    if revision.is_empty() {
        let output = git_raw_os(
            repo,
            &[
                OsStr::new("ls-files"),
                OsStr::new("-s"),
                OsStr::new("-z"),
                OsStr::new("--"),
                path.as_os_str(),
            ],
        )?;
        return Ok(index_entry_mode(&output, &git_path_bytes(path)));
    }
    let output = git_raw_os(
        repo,
        &[
            OsStr::new("ls-tree"),
            OsStr::new("-z"),
            OsStr::new(revision),
            OsStr::new("--"),
            path.as_os_str(),
        ],
    )?;
    // ls-tree はディレクトリを渡すとその木のエントリ自身を 1 行で返す。先頭の欄が mode。
    Ok(output
        .split(|byte| *byte == 0)
        .next()
        .filter(|record| !record.is_empty())
        .and_then(|record| record.split(|byte| *byte == b' ').next())
        .map(|mode| String::from_utf8_lossy(mode).into_owned()))
}

/// ディレクトリの mode。インデックスにはディレクトリのレコードが無いので、配下のレコードから決める。
const DIRECTORY_MODE: &str = "040000";

/// `ls-files -s -z` の出力（`<mode> <object> <stage>\t<path>` の並び）から、`path` と完全に
/// 一致する stage 0 のレコードの mode を読む。一致するレコードが無く配下のレコードがあれば
/// ディレクトリ。配下で最初に並ぶものの mode は、ディレクトリ自体の mode ではない。
fn index_entry_mode(output: &[u8], path: &[u8]) -> Option<String> {
    let records = output
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty());
    let mut has_children = false;
    for record in records {
        let Some(tab) = record.iter().position(|byte| *byte == b'\t') else {
            continue;
        };
        let (fields, listed) = (&record[..tab], &record[tab + 1..]);
        if listed == path {
            let mut fields = fields.split(|byte| *byte == b' ');
            let mode = fields.next();
            if fields.nth(1) == Some(b"0") {
                return mode.map(|mode| String::from_utf8_lossy(mode).into_owned());
            }
        } else if listed.starts_with(path) && listed.get(path.len()) == Some(&b'/') {
            has_children = true;
        }
    }
    has_children.then(|| DIRECTORY_MODE.to_string())
}

/// git が出力するときの形（区切りは `/`）のパス。
fn git_path_bytes(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    for component in path.components() {
        if !bytes.is_empty() {
            bytes.push(b'/');
        }
        bytes.extend(path_bytes(Path::new(component.as_os_str())));
    }
    bytes
}
