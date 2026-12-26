//! 作業ツリーのエントリを開く。種類は開いた後のハンドルで決め、読むものと種類を決めた
//! ものを同じにする。先に種類を確かめてから開くと、その間に通常のファイルが symlink や
//! FIFO に差し替わったとき、リンクの先を読んだり、書き手を待って止まったりするため。

use std::fs::File;
use std::io;
use std::path::Path;

/// 開いたエントリの種類。
#[derive(Debug)]
pub(crate) enum OpenedEntry {
    /// 通常のファイル。このハンドルから読む。
    File(File),
    /// symlink。リンクの先は開いていない。
    Link,
    /// それ以外（ディレクトリ、FIFO、デバイス）。中身は読まない。
    Other,
}

/// `path` を symlink を辿らずに開く。消えていれば `NotFound` の誤りを返す。
#[cfg(unix)]
pub(crate) fn open_entry(path: &Path) -> io::Result<OpenedEntry> {
    use std::os::unix::fs::OpenOptionsExt;

    // O_NONBLOCK は FIFO を開くときに書き手を待たないため。通常のファイルの読み取りには
    // 効かない。
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path);
    match opened {
        Ok(file) => {
            let kind = file.metadata()?.file_type();
            Ok(if kind.is_file() {
                OpenedEntry::File(file)
            } else {
                OpenedEntry::Other
            })
        }
        // O_NOFOLLOW が symlink を断ったときの errno は OS で違う（Linux と macOS は ELOOP、
        // FreeBSD は EMLINK）ので、誤りの種類ではなくエントリ自体で確認する。開けない
        // socket や読めないディレクトリは、開く前に種類を確認していたときと同じく中身を
        // 読まないものにし、通常のファイルを開けなかったときだけ誤りにする。
        Err(open_error) => match std::fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_symlink() => Ok(OpenedEntry::Link),
            Ok(metadata) if metadata.is_file() => Err(open_error),
            Ok(_) => Ok(OpenedEntry::Other),
            Err(lstat_error) => Err(lstat_error),
        },
    }
}

/// `path` を開く。種類は開く前に symlink を辿らずに確かめる。
///
/// Why not: Windows では、確かめてから開く読み方のままにしている。開くときにリンクを辿らない
/// 指定（`FILE_FLAG_OPEN_REPARSE_POINT`）は、symlink 以外の reparse point（クラウドの同期の
/// プレースホルダなど）も辿らずに開くので、通常のファイルとして読めていたものが読めなくなる。
/// そのため、確かめてから開くまでの間の差し替えは、Windows では防いでいない。
#[cfg(not(unix))]
pub(crate) fn open_entry(path: &Path) -> io::Result<OpenedEntry> {
    let metadata = std::fs::symlink_metadata(path)?;
    if metadata.is_symlink() {
        return Ok(OpenedEntry::Link);
    }
    if !metadata.is_file() {
        return Ok(OpenedEntry::Other);
    }
    File::open(path).map(OpenedEntry::File)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testutil::Scratch;

    #[test]
    fn a_symlink_opens_as_the_link_and_never_as_the_file_it_points_to() {
        let scratch = Scratch::new("entry-link");
        std::fs::create_dir_all(&scratch.0).unwrap();
        let target = scratch.0.join("outside.txt");
        std::fs::write(&target, "OUTSIDE-MARKER\n").unwrap();
        let link = scratch.0.join("link.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let opened = open_entry(&link).unwrap();

        assert!(matches!(opened, OpenedEntry::Link), "{opened:?}");
    }

    #[test]
    fn a_fifo_opens_without_waiting_for_a_writer_and_is_not_a_file() {
        let scratch = Scratch::new("entry-fifo");
        std::fs::create_dir_all(&scratch.0).unwrap();
        let fifo = scratch.0.join("pipe");
        let status = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(status.success());

        let opened = open_entry(&fifo).unwrap();

        assert!(matches!(opened, OpenedEntry::Other), "{opened:?}");
    }

    #[test]
    fn a_socket_that_cannot_be_opened_is_not_a_file_rather_than_an_error() {
        let scratch = Scratch::new("entry-socket");
        std::fs::create_dir_all(&scratch.0).unwrap();
        let socket = scratch.0.join("server.sock");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();

        let opened = open_entry(&socket).unwrap();

        assert!(matches!(opened, OpenedEntry::Other), "{opened:?}");
    }

    #[test]
    fn a_regular_file_opens_as_a_file_whose_content_can_be_read() {
        let scratch = Scratch::new("entry-file");
        std::fs::create_dir_all(&scratch.0).unwrap();
        let path = scratch.0.join("a.txt");
        std::fs::write(&path, "inside\n").unwrap();

        let OpenedEntry::File(mut file) = open_entry(&path).unwrap() else {
            panic!("a regular file must open as a file");
        };
        let mut content = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut content).unwrap();

        assert_eq!(content, b"inside\n");
    }

    #[test]
    fn a_missing_entry_is_not_found() {
        let scratch = Scratch::new("entry-missing");
        std::fs::create_dir_all(&scratch.0).unwrap();

        let error = open_entry(&scratch.0.join("gone.txt")).unwrap_err();

        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    }
}
