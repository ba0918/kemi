//! 更新通知の検査は、kemi がファイルの監視を作れることを前提にする。作れなかったと kemi が
//! 知らせたら、通知を待って時間切れになる前に、その理由で落とす。

/// 監視を作れなかったことを、検査の環境の問題として説明して落とす。`detail` は kemi の知らせ。
pub fn fail_unavailable(detail: &str) -> ! {
    #[cfg(target_os = "linux")]
    let hint = "On Linux this usually means other processes of the same user hold most of the \
                inotify instances (fs.inotify.max_user_instances)";
    #[cfg(not(target_os = "linux"))]
    let hint = "The operating system refused to create a file watcher";
    panic!(
        "this environment could not create a file watcher, so update notifications cannot be \
         tested. {hint}. kemi reported: {detail}"
    );
}
