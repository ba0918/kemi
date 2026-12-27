//! プロセスの終了時にも OS が解放するセッションロック。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::SessionError;
use super::storage_io::{create_private_dir, open_lock_file};

pub(crate) struct SessionLock {
    file: Option<std::fs::File>,
    path: PathBuf,
}

/// 起動中かを確かめる側（ps、`--resume` の一覧、掃除）は一瞬ロックを取るので、新しいレビューと
/// 復元はこの間だけ取り直す（R-SESSION）。
pub(super) const ACQUIRE_PATIENCE: Duration = Duration::from_secs(1);

/// 取り直しの間隔。確かめる側が持つのは開いて閉じるまでの一瞬なので、短くてよい。
const RETRY_INTERVAL: Duration = Duration::from_millis(20);

impl SessionLock {
    /// 一度だけ取りに行く。取られていれば `Locked`。
    pub(super) fn acquire(dir: &Path, id: &str) -> Result<Self, SessionError> {
        Self::try_acquire(dir, id)?.ok_or_else(|| SessionError::Locked { id: id.to_string() })
    }

    /// 取れるまで `patience` の間だけ取り直す。過ぎても取れなければ `Locked`。
    pub(super) fn acquire_within(
        dir: &Path,
        id: &str,
        patience: Duration,
    ) -> Result<Self, SessionError> {
        let deadline = Instant::now() + patience;
        loop {
            if let Some(lock) = Self::try_acquire(dir, id)? {
                return Ok(lock);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(SessionError::Locked { id: id.to_string() });
            }
            std::thread::sleep(RETRY_INTERVAL.min(deadline - now));
        }
    }

    /// 開き直してから取りに行く。持ち主が手放すときは名前を外すので、前に開いたファイルで
    /// 取り直すと、誰も見ない古いファイルのロックを取ってしまう。
    fn try_acquire(dir: &Path, id: &str) -> Result<Option<Self>, SessionError> {
        create_private_dir(dir)?;
        Ok(try_lock_file(dir, id)?.map(|(file, path)| SessionLock {
            file: Some(file),
            path,
        }))
    }
}

/// ロックが外れていれば取り、持ったまま `action` を行ってから閉じる。取られていれば何もしない。
/// [`SessionLock`] と違い、放すときにロックのファイルの名前を外さない。外してから閉じると、
/// その前に同じパスを開いた `--resume` が名前の外れた古いファイルのロックを取り、次の
/// `--resume` も新しいファイルで取れて、二重に復元されうる（R-SESSION）。unix では取る側が
/// ファイルの同一性を確かめて防ぐが、Windows では確かめられない。掃除が一覧を読めた
/// `dir` で使うので、ディレクトリは作らない（無ければ取れず、何もしない）。
/// 行ったときは `action` の結果を返す。
pub(super) fn with_free_lock<R>(dir: &Path, id: &str, action: impl FnOnce() -> R) -> Option<R> {
    let (file, _) = try_lock_file(dir, id).ok()??;
    let result = action();
    drop(file);
    Some(result)
}

/// ロックのファイルを作らずに [`with_free_lock`] と同じことをする。ロックのファイルが無ければ、
/// その id を持つレビューは無いので、ロックを持たずに `action` を行う。あれば外れているときだけ
/// 取り、持ったまま行う（放すときに名前を外さないのも同じ理由）。取られていれば何もしない。
/// セッションの無い id の片付けに使う。掃除がロックのファイルを作ってよいのは、`<id>.session`
/// のある id だけなので（R-SESSION）。
pub(super) fn with_free_or_missing_lock(dir: &Path, id: &str, action: impl FnOnce()) {
    let path = dir.join(format!("{id}.lock"));
    for _ in 0..REOPEN_ATTEMPTS {
        let file = match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                action();
                return;
            }
            Err(_) => return,
        };
        match lock_opened(file, &path) {
            Ok(Opened::Taken(file)) => {
                action();
                drop(file);
                return;
            }
            Ok(Opened::Held) | Err(_) => return,
            Ok(Opened::Replaced) => {}
        }
    }
}

/// 開き直して取る回数の上限。開いてから取るまでの間に名前が差し替わったときだけ開き直す。
/// 差し替わるのは持ち主が手放すときだけなので、続けて起きることはほとんど無い。
const REOPEN_ATTEMPTS: usize = 8;

fn try_lock_file(dir: &Path, id: &str) -> Result<Option<(std::fs::File, PathBuf)>, SessionError> {
    let path = dir.join(format!("{id}.lock"));
    for _ in 0..REOPEN_ATTEMPTS {
        let file = open_lock_file(&path).map_err(|source| SessionError::Io {
            path: path.clone(),
            source,
        })?;
        match lock_opened(file, &path)? {
            Opened::Taken(file) => return Ok(Some((file, path))),
            Opened::Held => return Ok(None),
            Opened::Replaced => {}
        }
    }
    Ok(None)
}

/// 開いておいたロックのファイルを取りに行った結果。
enum Opened {
    Taken(std::fs::File),
    /// ほかが持っている。
    Held,
    /// 取れたが、`path` はもう別のファイルを指している（または無い）。持ち主が手放すときに
    /// 名前を外したので、このファイルのロックは誰も見ない。開き直す。
    Replaced,
}

/// 開いておいた `path` のロックのファイルを取りに行く。
fn lock_opened(file: std::fs::File, path: &Path) -> Result<Opened, SessionError> {
    let io = |source| SessionError::Io {
        path: path.to_path_buf(),
        source,
    };
    match file.try_lock() {
        Ok(()) => {
            if is_at_path(&file, path).map_err(io)? {
                Ok(Opened::Taken(file))
            } else {
                Ok(Opened::Replaced)
            }
        }
        Err(std::fs::TryLockError::WouldBlock) => Ok(Opened::Held),
        Err(std::fs::TryLockError::Error(source)) => Err(io(source)),
    }
}

/// `file` が今も `path` の指すファイルか。unix では手放すときに名前を外すので、開いてから
/// 取るまでの間に外されていれば違うファイルになる。
#[cfg(unix)]
fn is_at_path(file: &std::fs::File, path: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let opened = file.metadata()?;
    match std::fs::metadata(path) {
        Ok(current) => Ok(opened.dev() == current.dev() && opened.ino() == current.ino()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Windows では、ファイルの同一性を安定版の標準ライブラリで比べられないので確かめない。
#[cfg(not(unix))]
fn is_at_path(_file: &std::fs::File, _path: &Path) -> std::io::Result<bool> {
    Ok(true)
}

impl Drop for SessionLock {
    fn drop(&mut self) {
        // 閉じてから名前を外すと、別プロセスが古いファイルを掴める。Windows では
        // 開いたファイルを消せないので、閉じてから試す。
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.path);
        drop(self.file.take());
        #[cfg(not(unix))]
        let _ = std::fs::remove_file(&self.path);
    }
}

pub(super) fn is_locked(dir: &Path, id: &str) -> bool {
    let path = dir.join(format!("{id}.lock"));
    let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
    else {
        return false;
    };
    match file.try_lock() {
        Ok(()) => false,
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(std::fs::TryLockError::Error(_)) => false,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testutil::Scratch;

    /// 開いてからロックを取るまでの間に持ち主が手放し、別の誰かが同じパスで取り直しても、
    /// 名前の外れた古いファイルのロックは取れたことにしない。取れたことにすると、同じ
    /// セッションの持ち主が 2 つになる（R-SESSION: 1 つのセッションを動かすのは 1 プロセス）。
    #[test]
    fn a_lock_file_unlinked_after_it_was_opened_is_not_taken() {
        let scratch = Scratch::new("session-lock");
        let dir = scratch.0.join("sessions");
        let id = "01HF7YAT00AAAAAAAAAAAAAAAA";
        let first = SessionLock::acquire(&dir, id).unwrap();
        let path = dir.join(format!("{id}.lock"));
        let opened_before_release = open_lock_file(&path).unwrap();

        drop(first);
        let current = SessionLock::acquire(&dir, id).unwrap();
        let stale = lock_opened(opened_before_release, &path).unwrap();

        assert!(!matches!(stale, Opened::Taken(_)));
        drop(current);
    }
}
