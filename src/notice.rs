//! サーバからの知らせを stderr の 1 行にする。ライブラリは出力せず、書き方はここで決める。

use std::sync::Mutex;

use kemi_server::{Notice, NoticeSink, WatchFallback, WatchedView, WatcherUnavailable};

/// 知らせを stderr に書く。起動の行（`kemi: <url>` から `kemi: live <url>` まで）を出し終えるまでは
/// 溜め、[`StderrNotices::release`] でまとめて書く（R-LIVE）。起動時の説明があると URL の行は
/// サーバが動き出した後に出るので、その間の知らせが URL の行より前に出ないようにする。
pub struct StderrNotices(HeldLines);

impl StderrNotices {
    /// 起動の行を出すまで溜める。
    pub fn holding() -> Self {
        StderrNotices(HeldLines::holding(Box::new(|line| eprintln!("{line}"))))
    }

    /// 溜めた知らせを書き、以後はすぐ書く。2 回目からは何もしない。
    pub fn release(&self) {
        self.0.release();
    }
}

impl NoticeSink for StderrNotices {
    fn notify(&self, notice: Notice) {
        self.0.write(notice_line(&notice));
    }
}

/// 放すまで行を溜め、放した後はすぐ書く。
struct HeldLines {
    write: Box<dyn Fn(&str) + Send + Sync>,
    /// 放すまでの行。放したら None。書くのもこのロックの中で行い、溜めた行より後の行が先に出ない
    /// ようにする。ほかのロックを取らない末端のロック。
    held: Mutex<Option<Vec<String>>>,
}

impl HeldLines {
    fn holding(write: Box<dyn Fn(&str) + Send + Sync>) -> Self {
        HeldLines {
            write,
            held: Mutex::new(Some(Vec::new())),
        }
    }

    fn write(&self, line: String) {
        let mut held = self
            .held
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match held.as_mut() {
            Some(lines) => lines.push(line),
            None => (self.write)(&line),
        }
    }

    fn release(&self) {
        let mut held = self
            .held
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for line in held.take().into_iter().flatten() {
            (self.write)(&line);
        }
    }
}

/// 知らせ 1 つを表す stderr の行。
pub fn notice_line(notice: &Notice) -> String {
    match notice {
        Notice::CommentAdded { path, side, lines } => {
            let location = match lines {
                Some((start, end)) => format!("{start}-{end}"),
                None => "file-wide".to_string(),
            };
            format!("kemi: comment {path} {} {location}", side.as_str())
        }
        Notice::PageCommentAdded { url, width, places } => {
            format!("kemi: comment page {url} {width} {places} places")
        }
        Notice::CommentImageNotSaved(error) => {
            format!("kemi: could not save the comment image: {error}")
        }
        Notice::SnapshotNotSaved(error) => {
            format!("kemi: could not save the snapshot: {error}")
        }
        Notice::ResultNotSaved(error) => format!("kemi: could not save the result file: {error}"),
        Notice::SessionNotSaved(error) => format!("kemi: could not save the session: {error}"),
        Notice::SessionNotDeleted(error) => format!("kemi: could not delete the session: {error}"),
        Notice::OriginUnknown { path, reason } => {
            format!("kemi: cannot compute the origin of {path}: {reason}")
        }
        Notice::ServedNotWatched { directory, reason } => format!(
            "kemi: cannot watch {} for page reloads: {reason}",
            directory.display()
        ),
        Notice::WorkTreeNotWatched(fallback) => {
            let reason = match fallback {
                WatchFallback::TooManyDirectories { limit } => {
                    format!("more than {limit} directories to watch")
                }
                WatchFallback::Refused(reason) => reason.clone(),
            };
            format!("kemi: watching only the files in the starting diff for updates: {reason}")
        }
        Notice::ChangesNotWatched { view, reason } => {
            let reason = match reason {
                #[cfg(target_os = "linux")]
                WatcherUnavailable::InotifyInstances => "no inotify instance is left \
                     (fs.inotify.max_user_instances or user.max_inotify_instances, \
                     or the open file limit)"
                    .to_string(),
                WatcherUnavailable::Failed(reason) => reason.clone(),
            };
            let missed = match view {
                WatchedView::Code => {
                    "changes made during the review are not detected automatically; \
                     press Check for changes on the page to load them"
                }
                WatchedView::Page => "the page view will not reload when a file is saved",
            };
            format!("kemi: cannot watch for changes, so {missed}: {reason}")
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use kemi_core::session::SessionError;
    use kemi_server::ResultSaveError;

    use kemi_core::domain::review::Side;

    use super::*;

    fn disk_full() -> SessionError {
        SessionError::Io {
            path: PathBuf::from("sessions/x.session"),
            source: std::io::Error::other("disk is full"),
        }
    }

    #[test]
    fn a_line_comment_names_the_path_side_and_range() {
        let notice = Notice::CommentAdded {
            path: "src/a.rs".to_string(),
            side: Side::New,
            lines: Some((2, 3)),
        };
        assert_eq!(notice_line(&notice), "kemi: comment src/a.rs new 2-3");
    }

    #[test]
    fn a_file_wide_comment_is_marked_file_wide() {
        let notice = Notice::CommentAdded {
            path: "src/a.rs".to_string(),
            side: Side::Old,
            lines: None,
        };
        assert_eq!(notice_line(&notice), "kemi: comment src/a.rs old file-wide");
    }

    // e2e の監視の検査は、見張りを作れなかったことをこの行の頭で見分ける。
    #[test]
    fn an_unwatched_code_view_is_reported_with_how_to_load_changes() {
        let notice = Notice::ChangesNotWatched {
            view: WatchedView::Code,
            reason: WatcherUnavailable::Failed("refused".to_string()),
        };
        assert_eq!(
            notice_line(&notice),
            "kemi: cannot watch for changes, so changes made during the review are not detected automatically; press Check for changes on the page to load them: refused"
        );
    }

    #[test]
    fn an_unwatched_page_view_alone_is_reported_without_the_button() {
        let notice = Notice::ChangesNotWatched {
            view: WatchedView::Page,
            reason: WatcherUnavailable::Failed("refused".to_string()),
        };
        assert_eq!(
            notice_line(&notice),
            "kemi: cannot watch for changes, so the page view will not reload when a file is saved: refused"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_inotify_instance_limit_is_named_by_its_settings() {
        let notice = Notice::ChangesNotWatched {
            view: WatchedView::Code,
            reason: WatcherUnavailable::InotifyInstances,
        };
        assert_eq!(
            notice_line(&notice),
            "kemi: cannot watch for changes, so changes made during the review are not detected automatically; press Check for changes on the page to load them: \
             no inotify instance is left (fs.inotify.max_user_instances or user.max_inotify_instances, or the open file limit)"
        );
    }

    /// 書いた行を覚える `HeldLines`。
    fn recording() -> (Arc<Mutex<Vec<String>>>, HeldLines) {
        let written = Arc::new(Mutex::new(Vec::new()));
        let sink = written.clone();
        let lines = HeldLines::holding(Box::new(move |line: &str| {
            sink.lock().unwrap().push(line.to_string());
        }));
        (written, lines)
    }

    #[test]
    fn lines_before_the_release_wait_and_are_written_in_order_on_release() {
        let (written, lines) = recording();
        lines.write("first".to_string());
        lines.write("second".to_string());
        assert!(written.lock().unwrap().is_empty());

        lines.release();
        assert_eq!(*written.lock().unwrap(), ["first", "second"]);
    }

    #[test]
    fn lines_after_the_release_are_written_at_once_and_a_second_release_writes_nothing() {
        let (written, lines) = recording();
        lines.write("held".to_string());
        lines.release();
        lines.write("after".to_string());
        assert_eq!(*written.lock().unwrap(), ["held", "after"]);

        lines.release();
        assert_eq!(*written.lock().unwrap(), ["held", "after"]);
    }

    #[test]
    fn the_fallback_to_the_starting_diff_keeps_its_line() {
        let notice =
            Notice::WorkTreeNotWatched(WatchFallback::TooManyDirectories { limit: 10_000 });
        assert_eq!(
            notice_line(&notice),
            "kemi: watching only the files in the starting diff for updates: more than 10000 directories to watch"
        );
    }

    #[test]
    fn failures_are_warnings_that_carry_the_reason() {
        let result = Notice::ResultNotSaved(ResultSaveError::Unlocated("no home".to_string()));
        assert_eq!(
            notice_line(&result),
            "kemi: could not save the result file: cannot determine where to store results (no home)"
        );
        let saved = notice_line(&Notice::SessionNotSaved(disk_full()));
        assert!(saved.starts_with("kemi: could not save the session: "));
        assert!(saved.contains("disk is full"));
        let deleted = notice_line(&Notice::SessionNotDeleted(disk_full()));
        assert!(deleted.starts_with("kemi: could not delete the session: "));
        let origin = Notice::OriginUnknown {
            path: "a.txt".to_string(),
            reason: "bad object".to_string(),
        };
        assert_eq!(
            notice_line(&origin),
            "kemi: cannot compute the origin of a.txt: bad object"
        );
    }
}
