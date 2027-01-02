//! レビュー画面と `--live` の中継の待ち受け（R-SERVE、R-PAGE-PROXY）。

use std::io::ErrorKind;
use std::net::Ipv4Addr;

use tokio::net::TcpListener;

use crate::serving::{PortChoice, PortRange, Serving};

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
    match choice {
        PortChoice::Fixed(port) => TcpListener::bind((bind, port))
            .await
            .map_err(|error| cannot_listen(port, error)),
        PortChoice::Free => TcpListener::bind((bind, 0))
            .await
            .map_err(|error| cannot_listen(0, error)),
        PortChoice::Range(range) => {
            first_free(bind, range, async |port| {
                TcpListener::bind((bind, port)).await
            })
            .await
        }
    }
}

/// 範囲の小さい番号から `try_listen` を試し、最初に待ち受けられたものを返す。待ち受けられない
/// 理由が何でも次の番号へ進む。
async fn first_free<L>(
    bind: Ipv4Addr,
    range: PortRange,
    try_listen: impl AsyncFn(u16) -> std::io::Result<L>,
) -> Result<L, String> {
    let mut last_error = None;
    for port in range.first..=range.last {
        match try_listen(port).await {
            Ok(listener) => return Ok(listener),
            Err(error) => last_error = Some(error),
        }
    }
    let reason = last_error
        .filter(|error| error.kind() != ErrorKind::AddrInUse)
        .map(|error| format!(" (port {}: {error})", range.last))
        .unwrap_or_default();
    Err(format!(
        "no free port in KEMI_PORT_RANGE {range} on {bind}; `kemi ps` lists kemi's reviews, and \
         other programs may hold the rest{reason}"
    ))
}

#[cfg(test)]
mod tests {
    use std::io::Error;

    use super::*;

    const RANGE: PortRange = PortRange {
        first: 8000,
        last: 8002,
    };
    const NO_FREE_PORT: &str = "no free port in KEMI_PORT_RANGE 8000-8002 on 192.0.2.10; \
         `kemi ps` lists kemi's reviews, and other programs may hold the rest";

    /// 番号ごとの失敗を `failures` に並べる。並べていない番号は待ち受けられる。
    async fn walk(failures: &[ErrorKind]) -> Result<u16, String> {
        first_free(
            Ipv4Addr::new(192, 0, 2, 10),
            RANGE,
            async |port| match failures.get(usize::from(port - RANGE.first)) {
                Some(kind) => Err(Error::new(*kind, format!("failure of {port}"))),
                None => Ok(port),
            },
        )
        .await
    }

    #[tokio::test]
    async fn a_port_that_cannot_be_used_for_any_reason_leads_to_the_next_one() {
        assert_eq!(walk(&[]).await, Ok(8000));
        assert_eq!(walk(&[ErrorKind::AddrInUse]).await, Ok(8001));
        assert_eq!(walk(&[ErrorKind::PermissionDenied]).await, Ok(8001));
        assert_eq!(
            walk(&[ErrorKind::PermissionDenied, ErrorKind::AddrNotAvailable]).await,
            Ok(8002)
        );
    }

    #[tokio::test]
    async fn a_range_that_runs_out_tells_the_error_of_its_last_port_unless_it_is_in_use() {
        let in_use = ErrorKind::AddrInUse;
        let denied = ErrorKind::PermissionDenied;

        for failures in [[in_use, in_use, in_use], [denied, denied, in_use]] {
            assert_eq!(walk(&failures).await, Err(NO_FREE_PORT.to_string()));
        }
        for failures in [[in_use, in_use, denied], [denied, denied, denied]] {
            assert_eq!(
                walk(&failures).await,
                Err(format!("{NO_FREE_PORT} (port 8002: failure of 8002)"))
            );
        }
    }
}
