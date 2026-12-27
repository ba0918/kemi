//! セッションのディレクトリの掃除（R-SESSION）。上限を超えたセッションと、強制終了で
//! 残った孤児のロック・写し・`<id>.files/`・つなぎ先・起動中の記録を片付ける。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, SystemTime};

use super::is_valid_id;
use super::lock::{SessionLock, is_locked, with_free_lock, with_free_or_missing_lock};
use super::storage_io::{list_files, remove_dir_if_present};
use super::store::{files_path, payload_path, read_meta, remove_session_and_copy, session_path};

/// セッションのファイルが無いロックを孤児として片付けるまでの猶予。始まったばかりの
/// セッションは、ロックを取ってから最初の `<id>.session` を書くまでこの形になる。
pub(super) const ORPHAN_LOCK_MIN_AGE: Duration = Duration::from_secs(60);

/// 上限を超えた分を最終更新の古い順に消す。ロック中のセッションは消さず、件数とバイト数にも
/// 数えない。復元できないセッションも数える。1 セッションの大きさは `<id>.session` と
/// `<id>.payload` と `<id>.files/` の中のファイルの合算（R-SESSION）。
///
/// `endpoint_dir` は `<id>.endpoint` と起動中の記録の置き場所で、`dir` と同じことも違うこともある。
pub(crate) fn cleanup(dir: &Path, endpoint_dir: &Path, keep_count: usize, keep_bytes: u64) {
    cleanup_at(dir, endpoint_dir, keep_count, keep_bytes, SystemTime::now());
}

/// [`cleanup`] の本体。孤児のロックの古さを `now` から測る。
pub(crate) fn cleanup_at(
    dir: &Path,
    endpoint_dir: &Path,
    keep_count: usize,
    keep_bytes: u64,
    now: SystemTime,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let contents = classify(entries.flatten());
    let records = if endpoint_dir == dir {
        contents.records.clone()
    } else {
        // 読めなければ記録の片付けだけを飛ばし、孤児と上限の片付けは続ける。
        std::fs::read_dir(endpoint_dir)
            .map(|entries| classify(entries.flatten()).records)
            .unwrap_or_default()
    };
    // 孤児のロックを片付けるより前に行う。先に消すと、ロックのファイルだけを残した id の記録が
    // この置き場所のものと分からなくなり、二度と消えない。
    let own = records
        .into_iter()
        .filter(|id| contents.is_own(id))
        .collect();
    remove_records_of_stopped_reviews(dir, endpoint_dir, &own);
    remove_orphans(dir, &contents, now);
    remove_beyond_limits(dir, &contents, keep_count, keep_bytes);
}

/// セッションの置き場所のファイルを、id ごとに種類で振り分けたもの。
#[derive(Default)]
pub(super) struct DirContents {
    /// id と `<id>.session` の大きさ。
    sessions: BTreeMap<String, u64>,
    /// id と `<id>.payload` の大きさ。
    payloads: BTreeMap<String, u64>,
    /// id と `<id>.files/` の中のファイルの大きさの合計。
    files: BTreeMap<String, u64>,
    /// `<id>.endpoint` か `<id>.running` のある id。
    records: BTreeSet<String>,
    /// id と `<id>.lock` の更新時刻。
    locks: Vec<(String, Option<SystemTime>)>,
}

impl DirContents {
    /// この置き場所のレビューの id か。起動中のレビューにも、強制終了で残ったレビューにも、
    /// `<id>.session` かロックのファイルのどちらかが必ずある。つなぎ先と記録の置き場所は、
    /// 別の置き場所のレビューと共有されることがある（R-SESSION）。
    fn is_own(&self, id: &str) -> bool {
        self.sessions.contains_key(id) || self.locks.iter().any(|(locked, _)| locked == id)
    }

    /// 1 セッションの大きさ（R-SESSION）。`session` は `<id>.session` の大きさ。
    fn size_of(&self, id: &str, session: u64) -> u64 {
        session
            + self.payloads.get(id).copied().unwrap_or(0)
            + self.files.get(id).copied().unwrap_or(0)
    }
}

/// 振り分けは名前の接尾辞だけで行う。どのファイルが孤児かを決めるのに `<id>.session` の
/// 中身は読まない（R-SESSION）。
pub(super) fn classify(entries: impl IntoIterator<Item = std::fs::DirEntry>) -> DirContents {
    let mut contents = DirContents::default();
    for entry in entries {
        let name = entry.file_name();
        let Some((id, kind)) = name.to_str().and_then(|name| name.rsplit_once('.')) else {
            continue;
        };
        // id でない名前は kemi のファイルではないので、数えも消しもしない。
        if !is_valid_id(id) {
            continue;
        }
        let metadata = entry.metadata().ok();
        let size = metadata.as_ref().map_or(0, std::fs::Metadata::len);
        match kind {
            "files" => {
                // `<id>.files/` は 1 段なので、中の一覧と大きさだけを読む。
                let size = list_files(&entry.path())
                    .map(|listed| listed.iter().map(|(_, size)| size).sum())
                    .unwrap_or(0);
                contents.files.insert(id.to_string(), size);
            }
            "session" => {
                contents.sessions.insert(id.to_string(), size);
            }
            "payload" => {
                contents.payloads.insert(id.to_string(), size);
            }
            "endpoint" | "running" => {
                contents.records.insert(id.to_string());
            }
            "lock" => {
                let modified = metadata.and_then(|meta| meta.modified().ok());
                contents.locks.push((id.to_string(), modified));
            }
            _ => {}
        }
    }
    contents
}

/// 動いていないレビューのつなぎ先と起動中の記録は、強制終了で残ったもの。消したセッションの
/// ものも含め、ロックの生死だけで片付ける（R-AGENT-LINK、R-PS-RECORD）。`ids` は、この
/// セッションの置き場所のレビューの id に絞って渡す。ロックは `dir` で確かめ、つなぎ先と記録は
/// `endpoint_dir` から消す。残ったロックのファイルは、セッションの無いものを孤児のロックとして
/// 後で片付ける。
fn remove_records_of_stopped_reviews(dir: &Path, endpoint_dir: &Path, ids: &BTreeSet<String>) {
    for_each_stopped_review(dir, ids, |id| {
        let _ = std::fs::remove_file(super::endpoint_path(endpoint_dir, id));
        let _ = std::fs::remove_file(super::running_path(endpoint_dir, id));
    });
}

/// ロックの外れた id ごとに、そのロックを持ったまま `tidy` を行う。確かめてから消すまでの間に
/// 同じ id の `--resume` がロックを取ると、書き直したばかりのものを消してしまうので。復元は
/// 1 秒まで取り直すので断られない。
pub(super) fn for_each_stopped_review(
    dir: &Path,
    ids: &BTreeSet<String>,
    mut tidy: impl FnMut(&str),
) {
    for id in ids {
        with_free_lock(dir, id, || tidy(id));
    }
}

/// 孤児のロックと写しと `<id>.files/` は、セッションを消すかどうかと関係なく毎回片付ける。
pub(super) fn remove_orphans(dir: &Path, contents: &DirContents, now: SystemTime) {
    let without_session = |id: &&String| !contents.sessions.contains_key(*id);
    let orphan_locks = contents
        .locks
        .iter()
        .filter(|(id, _)| without_session(&id))
        .map(|(id, modified)| (id.as_str(), *modified));
    prune_orphan_locks(dir, orphan_locks, now, ORPHAN_LOCK_MIN_AGE);
    // 起動中のレビューは `<id>.payload` を書いてから `<id>.session` を書くので、その間だけ
    // この形になる。ロックを持っているものは消さない（R-SESSION）。強制終了で残った
    // `<id>.files/` も同じ形で回収する。起動中の `--live` のレビューは会話が無い間も書くが、
    // ロックを持っているので消さない（R-PAGE-SESSION）。
    let ids: BTreeSet<&String> = contents
        .payloads
        .keys()
        .chain(contents.files.keys())
        .filter(without_session)
        .collect();
    for id in ids {
        // セッションの無い id なので、ロックのファイルは作らない（R-SESSION）。
        with_free_or_missing_lock(dir, id, || {
            // 一覧を読んだ後に別のプロセスが `<id>.session` を書いて手放していれば、写しは
            // そのセッションのもの。無いと分かったときだけ消す。
            if !session_is_absent(dir, id) {
                return;
            }
            if contents.payloads.contains_key(id) {
                let _ = std::fs::remove_file(payload_path(dir, id));
            }
            if contents.files.contains_key(id) {
                let _ = std::fs::remove_dir_all(files_path(dir, id));
            }
        });
    }
}

/// `<id>.session` が無いと分かったか。読めないなど、有無が分からないときは無いと見なさない。
fn session_is_absent(dir: &Path, id: &str) -> bool {
    matches!(
        std::fs::symlink_metadata(session_path(dir, id)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound
    )
}

/// 上限を超えた分のセッションを消す。
fn remove_beyond_limits(dir: &Path, contents: &DirContents, keep_count: usize, keep_bytes: u64) {
    remove_sessions(
        dir,
        &choose_beyond_limits(dir, contents, keep_count, keep_bytes),
    );
}

/// 上限を超えて消すと決めたセッション 1 つと、並べるのに使った最終更新と、選んだときの
/// `<id>.files/` の中身の印。
pub(super) struct Chosen {
    pub(super) id: String,
    pub(super) updated: u128,
    pub(super) files: FilesSignature,
}

/// `<id>.files/` の中身が変わったかを見分けるための印。ファイルの名前と大きさと更新時刻
/// （unix ではファイルの番号も）の一覧で、ファイルを足す、差し替える、消すと変わる。中身は
/// 読まない（1 セッション 20 MB まであるので）。スナップショットと画像の保存は最終更新を
/// 進めないので、選んだ後に保存されたことは最終更新では分からない（R-PAGE-SESSION）。
#[derive(Debug, PartialEq, Eq)]
pub(super) enum FilesSignature {
    Absent,
    Listed(Vec<FileStamp>),
    /// 一覧か、どれかのファイルの情報を読めなかった。変わっていないとは言えない。
    Unreadable,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct FileStamp {
    name: std::ffi::OsString,
    size: u64,
    modified: Option<SystemTime>,
    /// unix のファイルの番号。書き直しは名前を変えて差し替えるので、大きさと更新時刻が
    /// 同じでも変わる。ほかでは 0。
    file_id: u64,
}

impl FilesSignature {
    /// 今の `<id>.files/` の印。
    pub(super) fn of(dir: &Path, id: &str) -> Self {
        let entries = match std::fs::read_dir(files_path(dir, id)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::Absent,
            Err(_) => return Self::Unreadable,
        };
        let stamps: Option<Vec<FileStamp>> = entries
            .map(|entry| {
                let entry = entry.ok()?;
                let metadata = entry.metadata().ok()?;
                Some(FileStamp {
                    name: entry.file_name(),
                    size: metadata.len(),
                    modified: metadata.modified().ok(),
                    file_id: file_id(&metadata),
                })
            })
            .collect();
        match stamps {
            Some(mut stamps) => {
                stamps.sort();
                Self::Listed(stamps)
            }
            None => Self::Unreadable,
        }
    }

    /// 選んだときから変わっていないと言えるか。読めなかったときは言えない。
    fn is_unchanged_from(&self, chosen: &Self) -> bool {
        self != &Self::Unreadable && self == chosen
    }
}

#[cfg(unix)]
fn file_id(metadata: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    metadata.ino()
}

/// 安定版の標準ライブラリでは読めないので、名前と大きさと更新時刻だけで見分ける。
#[cfg(not(unix))]
fn file_id(_metadata: &std::fs::Metadata) -> u64 {
    0
}

/// 上限を超えて消すセッションを、消す順（古い順）に選ぶ。
pub(super) fn choose_beyond_limits(
    dir: &Path,
    contents: &DirContents,
    keep_count: usize,
    keep_bytes: u64,
) -> Vec<Chosen> {
    let total: u64 = contents
        .sessions
        .iter()
        .map(|(id, size)| contents.size_of(id, *size))
        .sum();
    // ロックを確かめる前の安い判定。ロック中を含めて上限に収まるなら、除いても収まる。
    if contents.sessions.len() <= keep_count && total <= keep_bytes {
        return Vec::new();
    }
    let entries = contents
        .sessions
        .iter()
        .map(|(id, size)| CleanupEntry {
            id: id.clone(),
            size: contents.size_of(id, *size),
            locked: is_locked(dir, id),
        })
        .collect();
    // `<id>.files/` の印は、消すと決めたものだけ読む。
    sessions_to_remove(entries, keep_count, keep_bytes, |id| {
        session_updated(dir, id)
    })
    .into_iter()
    .map(|(id, updated)| Chosen {
        files: FilesSignature::of(dir, &id),
        id,
        updated,
    })
    .collect()
}

/// 掃除が並べるのに使う最終更新。読めない版のセッションなどで最終更新を読めないときは、
/// ファイルの更新時刻で並べる。0 にすると、最も古いものとして真っ先に消える。
pub(super) fn session_updated(dir: &Path, id: &str) -> u128 {
    let path = session_path(dir, id);
    read_updated(&path)
        .or_else(|| modified_millis(&path))
        .unwrap_or(0)
}

/// 上限を超えて消すと決めたセッションを、そのロックを持ったまま消す。ロック中かを確かめて
/// から消すまでの間に `--resume` がロックを取ったものと、その間に保存し直されて最終更新か
/// `<id>.files/` が選んだときと違うものは消さない（R-SESSION、R-PAGE-SESSION）。
///
/// `chosen` は消す順（古い順）。`<id>.session` を消せなかったら、それより新しいものは消さずに
/// 止める。古いものを残して新しいものを消すと、古い順に消す規則と逆になる。次の掃除で
/// 消し直す。
pub(super) fn remove_sessions(dir: &Path, chosen: &[Chosen]) {
    for Chosen { id, updated, files } in chosen {
        let session_left = with_free_lock(dir, id, || {
            // 選んでからロックを取るまでの間に、復元したレビューが保存して手放したものは、
            // 今の状態なので消さない。次の掃除で選び直す。スナップショットだけを保存した
            // 復元は最終更新を進めないので、`<id>.files/` でも見る。
            if session_updated(dir, id) != *updated
                || !FilesSignature::of(dir, id).is_unchanged_from(files)
            {
                return false;
            }
            // 通常の削除と同じく、最初の失敗で止める。
            if remove_session_and_copy(dir, id).is_ok() {
                let _ = remove_dir_if_present(&files_path(dir, id));
            }
            !session_is_absent(dir, id)
        });
        if session_left == Some(true) {
            break;
        }
    }
}

/// 掃除で見るセッション 1 つ。大きさは `<id>.session` と `<id>.payload` と `<id>.files/` の合算。
struct CleanupEntry {
    id: String,
    size: u64,
    locked: bool,
}

/// 上限を超えて消すセッションの id と最終更新を、消す順（古い順）に返す。最終更新の新しい順（同時刻は
/// id の大きい順）に、件数とバイト数の上限まで残す。ロック中のセッションは消さず、件数と
/// バイト数にも数えない。
/// `updated_of` は最終更新を読む（`<id>.session` の中身を読む）。並べ替えにしか使わないので、
/// ロック中を除いて上限に収まるときは読まない（R-SESSION）。
fn sessions_to_remove(
    entries: Vec<CleanupEntry>,
    keep_count: usize,
    keep_bytes: u64,
    mut updated_of: impl FnMut(&str) -> u128,
) -> Vec<(String, u128)> {
    let unlocked: Vec<CleanupEntry> = entries.into_iter().filter(|entry| !entry.locked).collect();
    let total: u64 = unlocked.iter().map(|entry| entry.size).sum();
    if unlocked.len() <= keep_count && total <= keep_bytes {
        return Vec::new();
    }
    let mut sorted: Vec<(u128, CleanupEntry)> = unlocked
        .into_iter()
        .map(|entry| (updated_of(&entry.id), entry))
        .collect();
    sorted.sort_by(|left, right| (right.0, &right.1.id).cmp(&(left.0, &left.1.id)));
    // 新しい方から収まるだけ残し、最初に収まらなかったものから後ろを、古い順に消す。
    let mut bytes = 0u64;
    let kept = sorted
        .iter()
        .take(keep_count)
        .take_while(|(_, entry)| {
            bytes = bytes.saturating_add(entry.size);
            bytes <= keep_bytes
        })
        .count();
    sorted
        .into_iter()
        .skip(kept)
        .rev()
        .map(|(updated, entry)| (entry.id, updated))
        .collect()
}

/// セッションのファイルが無いまま残ったロックファイル（id と更新時刻）を片付ける。始まった
/// ばかりのセッションと競合しないよう、`min_age` より新しいものは触らない。ロック中のものは
/// 他プロセスが使っているので残す。
fn prune_orphan_locks<'a>(
    dir: &Path,
    locks: impl IntoIterator<Item = (&'a str, Option<SystemTime>)>,
    now: SystemTime,
    min_age: Duration,
) {
    for (id, modified) in locks {
        let old_enough = modified
            .and_then(|modified| now.duration_since(modified).ok())
            .is_none_or(|age| age >= min_age);
        if !old_enough {
            continue;
        }
        // acquire は既にあるファイルを開き直す。取れたら手放し、Drop が名前を外す。
        if let Ok(lock) = SessionLock::acquire(dir, id) {
            drop(lock);
        }
    }
}

fn read_updated(path: &Path) -> Option<u128> {
    Some(read_meta(path).ok()?.summary().0.updated)
}

/// ファイルの更新時刻（UNIX 時刻のミリ秒。記録した最終更新と同じ単位）。
fn modified_millis(path: &Path) -> Option<u128> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(
        modified
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()?
            .as_millis(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_reads_no_session_when_the_unlocked_ones_are_within_the_limits() {
        // 保留したセッションが上限ちょうどと、起動中のレビューが 1 件。ロック中は数えないので
        // 上限の内側で、消すものは無い。最終更新を読むと、状態を書くたびに全セッションの
        // 中身を読み直すことになる（R-SESSION の反例）。
        let mut entries: Vec<CleanupEntry> = (0..3)
            .map(|index| CleanupEntry {
                id: format!("held-{index}"),
                size: 10,
                locked: false,
            })
            .collect();
        entries.push(CleanupEntry {
            id: "running".to_string(),
            size: 1_000,
            locked: true,
        });

        let removed = sessions_to_remove(entries, 3, 30, |id| {
            panic!("the updated time of {id} must not be read")
        });

        assert!(removed.is_empty());
    }

    #[test]
    fn cleanup_removes_every_session_older_than_the_first_that_does_not_fit() {
        // 新しい順に 6、5、4 で上限 10。5 が収まらないので、5 と 4 を古い順に消す。4 だけなら
        // 収まるが、新しい方からの並びの途中を抜くと「古い順に消す」にならない（R-SESSION）。
        let entries = [("newest", 6), ("middle", 5), ("oldest", 4)]
            .map(|(id, size)| CleanupEntry {
                id: id.to_string(),
                size,
                locked: false,
            })
            .into();

        let removed = sessions_to_remove(entries, 3, 10, |id| match id {
            "newest" => 300,
            "middle" => 200,
            _ => 100,
        });

        let ids: Vec<_> = removed.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["oldest", "middle"]);
    }
}
