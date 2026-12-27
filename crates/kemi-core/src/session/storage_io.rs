//! セッション保存領域のファイル操作と所有者だけのアクセス権限。

use std::path::Path;

use super::SessionError;
use crate::private_fs::{self, Existing};

pub(super) fn list_files(dir: &Path) -> Result<Vec<(String, u64)>, SessionError> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(SessionError::Io {
                path: dir.to_path_buf(),
                source,
            });
        }
    };
    Ok(entries
        .flatten()
        .filter_map(|entry| {
            let metadata = entry.metadata().ok().filter(std::fs::Metadata::is_file)?;
            Some((entry.file_name().into_string().ok()?, metadata.len()))
        })
        .collect())
}

/// 一時ファイルは掃除が見る `.session` と `.payload` の接尾辞にしない。一時ファイルの名前は
/// 書き先ごとに決まっているので、強制終了で残ったものは書き直す。
pub(super) fn write_atomic(dir: &Path, path: &Path, bytes: &[u8]) -> Result<(), SessionError> {
    create_private_dir(dir)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temporary = dir.join(format!(".{name}.tmp"));
    let written = private_fs::write_via_temporary(&temporary, path, bytes, Existing::Truncate);
    written.map_err(|source| SessionError::Io {
        path: temporary,
        source,
    })
}

/// `value` を JSON にして [`write_atomic`] で書く（`<id>.endpoint` と `<id>.running`）。
pub(super) fn write_json_atomic(
    dir: &Path,
    path: &Path,
    value: &impl serde::Serialize,
) -> Result<(), SessionError> {
    let bytes = serde_json::to_vec(value).map_err(|error| SessionError::Encode {
        reason: error.to_string(),
    })?;
    write_atomic(dir, path, &bytes)
}

/// JSON のファイルを読む。無ければ `None`、読み解けなければ `Corrupt`。
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "std::io::ErrorKind は non_exhaustive で、列挙しきれない"
)]
pub(super) fn read_json<T: serde::de::DeserializeOwned>(
    path: &Path,
) -> Result<Option<T>, SessionError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => match error.kind() {
            std::io::ErrorKind::NotFound => return Ok(None),
            _ => {
                return Err(SessionError::Io {
                    path: path.to_path_buf(),
                    source: error,
                });
            }
        },
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| SessionError::Corrupt {
            path: path.to_path_buf(),
            reason: error.to_string(),
        })
}

pub(super) fn remove_dir_if_present(path: &Path) -> Result<(), SessionError> {
    remove_if_present_with(path, |path| std::fs::remove_dir_all(path))
}

pub(super) fn remove_if_present(path: &Path) -> Result<(), SessionError> {
    remove_if_present_with(path, |path| std::fs::remove_file(path))
}

/// `remove` で消す。無いのは成功と同じ。
fn remove_if_present_with(
    path: &Path,
    remove: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<(), SessionError> {
    match remove(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(SessionError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

pub(super) fn create_private_dir(dir: &Path) -> Result<(), SessionError> {
    private_fs::create_private_dir(dir).map_err(|source| SessionError::Io {
        path: dir.to_path_buf(),
        source,
    })
}

/// ロックのファイルが無いときに作るか。
#[derive(Clone, Copy)]
pub(super) enum IfMissing {
    Create,
    /// 作らずに `NotFound` で失敗する（確認するだけの側）。
    Fail,
}

/// ロックのファイルを開く。ロックのファイルはどこから開くときもここを通す。
pub(super) fn open_lock_file(path: &Path, if_missing: IfMissing) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true);
    if matches!(if_missing, IfMissing::Create) {
        options.create(true).truncate(false);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    // 標準の共有モードは削除の共有を含み、ほかのプロセスが開いている間も名前を外せる。
    // 持ち主が手放すときに閉じてから名前を外すと、その間に開いて取った次の持ち主の
    // ファイルを消してしまう。削除を共有しなければ、誰かが開いている間は外せない。
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 0x1;
        const FILE_SHARE_WRITE: u32 = 0x2;
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    }
    options.open(path)
}

/// 開けなかった理由が、ほかのプロセスがロックのファイルの名前を外そうとしている最中だから
/// か。Windows では、手放す持ち主が名前を外す間だけ削除の権限で開いており、削除を共有しない
/// [`open_lock_file`] は共有違反で開けない。取られているのと同じく、取り直せば取れる。
#[cfg(windows)]
pub(super) fn is_being_removed(error: &std::io::Error) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    error.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
}

/// unix では名前を外すのにファイルを開かないので、開くのを妨げない。
#[cfg(not(windows))]
pub(super) fn is_being_removed(_error: &std::io::Error) -> bool {
    false
}
