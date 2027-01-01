//! レビュー画面と `--live` の中継の待ち受け（R-SERVE、R-PAGE-PROXY）。

use std::io::ErrorKind;
use std::net::Ipv4Addr;

use tokio::net::TcpListener;

use crate::serving::{PortChoice, Serving};

/// 待ち受け済みのリスナー。
pub(super) struct Listeners {
    pub(super) review: TcpListener,
    /// `--live` でなければ無い。
    pub(super) relay: Option<TcpListener>,
}

impl Listeners {
    /// 番号の決まったものから順に待ち受ける。範囲や OS の選ぶ番号を先に取ると、後で待ち受ける
    /// 指定の番号や、範囲の残りを自分でふさぐことがある。
    pub(super) async fn bind(serving: &Serving, live: bool) -> Result<Self, String> {
        let review = listen(serving.bind, serving.review_port);
        if !live {
            return Ok(Listeners {
                review: review.await?,
                relay: None,
            });
        }
        let relay = listen(serving.bind, serving.relay_port);
        let (review, relay) = if freedom(serving.relay_port) < freedom(serving.review_port) {
            let relay = relay.await?;
            (review.await?, relay)
        } else {
            (review.await?, relay.await?)
        };
        Ok(Listeners {
            review,
            relay: Some(relay),
        })
    }
}

/// ポートの選び方の自由さ。小さいものほど先に待ち受ける。
fn freedom(choice: PortChoice) -> u8 {
    match choice {
        PortChoice::Fixed(_) => 0,
        PortChoice::Range(_) => 1,
        PortChoice::Free => 2,
    }
}

async fn listen(bind: Ipv4Addr, choice: PortChoice) -> Result<TcpListener, String> {
    let cannot_listen =
        |port: u16, error: std::io::Error| format!("cannot listen on {bind}:{port}: {error}");
    let range = match choice {
        PortChoice::Fixed(port) => {
            return TcpListener::bind((bind, port))
                .await
                .map_err(|error| cannot_listen(port, error));
        }
        PortChoice::Free => {
            return TcpListener::bind((bind, 0))
                .await
                .map_err(|error| cannot_listen(0, error));
        }
        PortChoice::Range(range) => range,
    };
    for port in range.first..=range.last {
        match TcpListener::bind((bind, port)).await {
            Ok(listener) => return Ok(listener),
            Err(error) if error.kind() == ErrorKind::AddrInUse => {}
            Err(error) => return Err(cannot_listen(port, error)),
        }
    }
    Err(format!(
        "no free port in KEMI_PORT_RANGE {range} on {bind}; `kemi ps` lists kemi's reviews, and \
         other programs may hold the rest"
    ))
}
