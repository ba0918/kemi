//! LAN 公開の共有アドレス特定と警告文（R-SERVE）。

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

use crate::PublicHost;

/// 既定経路のローカルアドレス＝共有アドレス（R-SERVE）。宛先へはパケットを送らず、
/// 経路の選択だけをさせる。特定できなければ None。
pub fn detect_share_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // TEST-NET-1（RFC 5737）。送信しないので、宛先の到達性は要らない。
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 80)).ok()?;
    match socket.local_addr().ok()? {
        SocketAddr::V4(address) if !address.ip().is_unspecified() => Some(*address.ip()),
        SocketAddr::V4(_) | SocketAddr::V6(_) => None,
    }
}

/// URL のホストが決まったとき（共有アドレスか公開用のホスト名がある）の固定の 1 文（R-SERVE）。
const FIXED_WARNING: &str =
    "kemi: exposed on the LAN; anyone with the URL can read the diff and submit over plain HTTP.";

/// wildcard で共有アドレスを特定できず、公開用のホスト名も無いときの警告行（R-SERVE）。取得できなかった
/// ことと `--bind` の案内、公開のリスクを述べる。
const FALLBACK_WARNING: &str = "kemi: exposed on the LAN; could not determine this machine's \
    address, so the URL uses 127.0.0.1. Anyone who can reach this port can read the diff and \
    submit over plain HTTP; pass --bind <your-ip> to print a reachable URL.";

/// 非ループバックで待つときの警告行（R-SERVE）。ループバックなら None。
pub fn exposure_warning(
    bind: Ipv4Addr,
    share_address: Option<Ipv4Addr>,
    public_host: Option<&PublicHost>,
) -> Option<String> {
    if bind.is_loopback() {
        return None;
    }
    let text = if bind.is_unspecified() && share_address.is_none() && public_host.is_none() {
        FALLBACK_WARNING
    } else {
        FIXED_WARNING
    };
    Some(text.to_string())
}

/// `--live` で非ループバックに待つときの警告行（live.md の R-PAGE-PROXY）。URL を知る人は
/// 開発中のページも見られることを足す。ループバックなら None。
pub fn live_exposure_warning(
    bind: Ipv4Addr,
    share_address: Option<Ipv4Addr>,
    public_host: Option<&PublicHost>,
) -> Option<String> {
    exposure_warning(bind, share_address, public_host).map(|warning| {
        format!("{warning} Anyone with the URL can also see the page under development.")
    })
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    const FIXED: &str = "kemi: exposed on the LAN; anyone with the URL can read the diff and submit over plain HTTP.";

    #[test]
    fn exposure_warning_is_none_for_loopback() {
        assert_eq!(exposure_warning(Ipv4Addr::LOCALHOST, None, None), None);
        assert_eq!(
            exposure_warning(
                Ipv4Addr::new(127, 1, 2, 3),
                Some(Ipv4Addr::new(192, 168, 1, 5)),
                None
            ),
            None
        );
    }

    #[test]
    fn exposure_warning_is_fixed_for_a_concrete_address() {
        assert_eq!(
            exposure_warning(Ipv4Addr::new(192, 168, 1, 5), None, None).as_deref(),
            Some(FIXED)
        );
    }

    #[test]
    fn exposure_warning_is_fixed_for_a_wildcard_with_a_share_address() {
        assert_eq!(
            exposure_warning(
                Ipv4Addr::UNSPECIFIED,
                Some(Ipv4Addr::new(192, 168, 1, 5)),
                None
            )
            .as_deref(),
            Some(FIXED)
        );
    }

    #[test]
    fn exposure_warning_falls_back_when_a_wildcard_has_no_share_address() {
        let warning =
            exposure_warning(Ipv4Addr::UNSPECIFIED, None, None).expect("a wildcard must warn");

        assert!(
            warning.starts_with("kemi: exposed on the LAN;"),
            "{warning}"
        );
        assert!(warning.contains("--bind"), "{warning}");
        assert!(warning.contains("read the diff"), "{warning}");
        assert!(warning.contains("submit"), "{warning}");
        assert!(warning.contains("plain HTTP"), "{warning}");
    }

    /// URL は公開用のホスト名なので、127.0.0.1 を使うと述べる文は事実と合わない。
    #[test]
    fn exposure_warning_is_fixed_for_a_wildcard_with_only_a_public_host() {
        let public_host: PublicHost = "myhost".parse().expect("a valid name");

        assert_eq!(
            exposure_warning(Ipv4Addr::UNSPECIFIED, None, Some(&public_host)).as_deref(),
            Some(FIXED)
        );
        assert_eq!(
            exposure_warning(Ipv4Addr::LOCALHOST, None, Some(&public_host)),
            None
        );
    }

    #[test]
    fn live_exposure_warning_adds_that_the_page_under_development_is_visible() {
        for (bind, share) in [
            (Ipv4Addr::new(192, 168, 1, 5), None),
            (Ipv4Addr::UNSPECIFIED, None),
        ] {
            let warning = live_exposure_warning(bind, share, None).expect("must warn");
            let plain = exposure_warning(bind, share, None).expect("must warn");

            assert!(warning.starts_with(&plain), "{warning}");
            assert_ne!(warning, plain);
        }
        assert_eq!(live_exposure_warning(Ipv4Addr::LOCALHOST, None, None), None);
    }
}
