//! 通知の流れ（`api/events`）がつながっている画面。説明の更新に容量が要るとき、つながっていない
//! 画面の説明の版の保持を数えないために使う。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// 画面の識別子ごとの、開いている通知の流れの数。同じ画面が流れを 2 本以上持つこともある。
///
/// ロックはほかのロックの内側で最後に取り、持ったままほかのロックを取らない
/// （persist → session → この表の順）。流れを閉じたときの解除はこの表だけを取る。
#[derive(Default)]
pub(crate) struct ConnectedScreens {
    counts: Mutex<BTreeMap<String, usize>>,
}

impl ConnectedScreens {
    /// 画面の流れを 1 本数える。返した値を捨てると、その 1 本を数えなくなる。
    pub(crate) fn connect(self: &Arc<Self>, screen: String) -> ScreenConnection {
        *self
            .counts
            .lock()
            .expect("screens poisoned")
            .entry(screen.clone())
            .or_default() += 1;
        ScreenConnection {
            screens: Arc::clone(self),
            screen,
        }
    }

    /// 流れを 1 本以上開いている画面か。
    pub(crate) fn is_connected(&self, screen: &str) -> bool {
        self.counts
            .lock()
            .expect("screens poisoned")
            .contains_key(screen)
    }
}

/// 開いている通知の流れ 1 本。流れが捨てられると一緒に捨てられ、数から外れる。
pub(crate) struct ScreenConnection {
    screens: Arc<ConnectedScreens>,
    screen: String,
}

impl Drop for ScreenConnection {
    fn drop(&mut self) {
        let mut counts = self.screens.counts.lock().expect("screens poisoned");
        if let Some(count) = counts.get_mut(&self.screen) {
            *count -= 1;
            if *count == 0 {
                counts.remove(&self.screen);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_stays_connected_until_its_last_stream_closes() {
        let screens = Arc::new(ConnectedScreens::default());
        let first = screens.connect("reader".to_string());
        let second = screens.connect("reader".to_string());
        drop(first);
        assert!(screens.is_connected("reader"));
        drop(second);
        assert!(!screens.is_connected("reader"));
    }

    #[test]
    fn closing_one_screen_leaves_other_screens_connected() {
        let screens = Arc::new(ConnectedScreens::default());
        let reader = screens.connect("reader".to_string());
        let _other = screens.connect("other".to_string());
        drop(reader);
        assert!(!screens.is_connected("reader"));
        assert!(screens.is_connected("other"));
    }

    #[test]
    fn a_screen_that_never_opened_a_stream_is_not_connected() {
        let screens = ConnectedScreens::default();
        assert!(!screens.is_connected("reader"));
    }
}
