//! レビューの待ち受け方と URL のホスト。引数と環境変数から決める（R-SERVE、R-INPUT-6）。

use std::ffi::OsString;
use std::fmt;
use std::net::Ipv4Addr;

use kemi_server::{InvalidPublicHost, PublicHost};

use crate::cli::Cli;

/// レビューのサーブの仕方。引数が環境変数より優先する。
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Serving {
    pub bind: Ipv4Addr,
    pub public_host: Option<PublicHost>,
    pub review_port: PortChoice,
    /// `--live` の中継のポート。
    pub relay_port: PortChoice,
    pub opens_browser: bool,
}

/// 待ち受けるポートの決め方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PortChoice {
    Fixed(u16),
    Range(PortRange),
    /// OS が選ぶ空きポート。
    Free,
}

/// `KEMI_PORT_RANGE` の範囲。両端を含む。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PortRange {
    pub first: u16,
    pub last: u16,
}

impl fmt::Display for PortRange {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}-{}", self.first, self.last)
    }
}

impl PortRange {
    fn parse(value: &str) -> Option<Self> {
        let (first, last) = value.split_once('-')?;
        let range = PortRange {
            first: port_number(first)?,
            last: port_number(last)?,
        };
        (range.first <= range.last).then_some(range)
    }
}

/// 1 以上のポート番号。`u16` の解釈は `+8000` も受けるので、先に数字だけであることを見る。
fn port_number(text: &str) -> Option<u16> {
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|port| *port > 0)
}

impl PortChoice {
    fn new(flag: Option<u16>, range: Option<PortRange>) -> Self {
        match (flag, range) {
            (Some(0), _) | (None, None) => PortChoice::Free,
            (Some(port), _) => PortChoice::Fixed(port),
            (None, Some(range)) => PortChoice::Range(range),
        }
    }
}

impl Serving {
    /// このプロセスの環境変数で決める。
    pub(crate) fn from_process(cli: &Cli) -> Result<Self, String> {
        Serving::resolve(cli, |name| std::env::var_os(name))
    }

    /// 環境変数は `variable` から読む。引数が優先して使わない環境変数も検査し、誤りはその名前と
    /// 値を述べる文で返す。
    fn resolve(cli: &Cli, variable: impl Fn(&str) -> Option<OsString>) -> Result<Self, String> {
        let bind = read(&variable, "KEMI_BIND", |value| {
            value
                .parse::<Ipv4Addr>()
                .map_err(|_| "an IPv4 address literal is required".to_string())
        })?;
        let public_host = read(&variable, "KEMI_PUBLIC_HOST", |value| {
            value
                .parse::<PublicHost>()
                .map_err(|error: InvalidPublicHost| error.to_string())
        })?;
        let range = read(&variable, "KEMI_PORT_RANGE", |value| {
            PortRange::parse(value)
                .ok_or_else(|| "a range <n>-<m> with 1 <= n <= m <= 65535 is required".to_string())
        })?;
        let no_open = read(&variable, "KEMI_NO_OPEN", |value| {
            (value == "1")
                .then_some(())
                .ok_or_else(|| "only 1 is accepted".to_string())
        })?;
        Ok(Serving {
            bind: cli.bind.or(bind).unwrap_or(Ipv4Addr::LOCALHOST),
            public_host,
            review_port: PortChoice::new(cli.port, range),
            relay_port: PortChoice::new(cli.live_port, range),
            opens_browser: !cli.no_open && no_open.is_none(),
        })
    }
}

/// 環境変数 1 つを読む。空文字は設定なしとして扱う。
fn read<T>(
    variable: impl Fn(&str) -> Option<OsString>,
    name: &str,
    parse: impl Fn(&str) -> Result<T, String>,
) -> Result<Option<T>, String> {
    let Some(value) = variable(name).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    value
        .to_str()
        .ok_or_else(|| "the value is not valid Unicode".to_string())
        .and_then(parse)
        .map(Some)
        .map_err(|reason| format!("invalid {name}={}: {reason}", value.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::parse_args;

    fn resolve(args: &[&str], variables: &[(&str, &str)]) -> Result<Serving, String> {
        let cli =
            parse_args(args.iter().map(|arg| arg.to_string()).collect()).expect("valid arguments");
        Serving::resolve(&cli, |name| {
            variables
                .iter()
                .find(|(variable, _)| *variable == name)
                .map(|(_, value)| OsString::from(value))
        })
    }

    fn resolved(args: &[&str], variables: &[(&str, &str)]) -> Serving {
        resolve(args, variables).expect("valid variables")
    }

    const RANGE: PortRange = PortRange {
        first: 8000,
        last: 8009,
    };

    #[test]
    fn without_flags_or_variables_a_free_loopback_port_is_used_and_the_browser_opens() {
        let defaults = Serving {
            bind: Ipv4Addr::LOCALHOST,
            public_host: None,
            review_port: PortChoice::Free,
            relay_port: PortChoice::Free,
            opens_browser: true,
        };

        assert_eq!(resolved(&["--worktree"], &[]), defaults);
        let empty = [
            ("KEMI_BIND", ""),
            ("KEMI_PUBLIC_HOST", ""),
            ("KEMI_PORT_RANGE", ""),
            ("KEMI_NO_OPEN", ""),
        ];
        assert_eq!(resolved(&["--worktree"], &empty), defaults);
    }

    #[test]
    fn variables_decide_what_the_flags_leave_out() {
        let serving = resolved(
            &["--worktree"],
            &[
                ("KEMI_BIND", "192.0.2.10"),
                ("KEMI_PUBLIC_HOST", "myhost"),
                ("KEMI_PORT_RANGE", "8000-8009"),
                ("KEMI_NO_OPEN", "1"),
            ],
        );

        assert_eq!(
            serving,
            Serving {
                bind: Ipv4Addr::new(192, 0, 2, 10),
                public_host: Some("myhost".parse().expect("a valid name")),
                review_port: PortChoice::Range(RANGE),
                relay_port: PortChoice::Range(RANGE),
                opens_browser: false,
            }
        );
    }

    #[test]
    fn flags_win_over_variables_and_port_zero_means_a_free_port() {
        let variables = [
            ("KEMI_BIND", "192.0.2.10"),
            ("KEMI_PORT_RANGE", "8000-8009"),
        ];

        let fixed = resolved(
            &["--bind", "127.0.0.1", "--port", "3000", "--live-port", "0"],
            &variables,
        );
        let free = resolved(&["--port", "0", "--live-port", "3001"], &variables);

        assert_eq!(fixed.bind, Ipv4Addr::LOCALHOST);
        assert_eq!(fixed.review_port, PortChoice::Fixed(3000));
        assert_eq!(fixed.relay_port, PortChoice::Free);
        assert_eq!(free.review_port, PortChoice::Free);
        assert_eq!(free.relay_port, PortChoice::Fixed(3001));
    }

    #[test]
    fn the_browser_stays_closed_with_either_the_flag_or_the_variable() {
        assert!(!resolved(&["--no-open"], &[]).opens_browser);
        assert!(!resolved(&[], &[("KEMI_NO_OPEN", "1")]).opens_browser);
        assert!(resolved(&[], &[]).opens_browser);
    }

    #[test]
    fn a_range_takes_both_ends_of_the_port_numbers() {
        for (value, first, last) in [("1-65535", 1, 65535), ("8000-8000", 8000, 8000)] {
            assert_eq!(PortRange::parse(value), Some(PortRange { first, last }));
        }
    }

    #[test]
    fn values_of_another_shape_are_refused_with_the_name_and_the_value() {
        for (name, values) in [
            (
                "KEMI_BIND",
                &["localhost", "::1", "127.0.0.1:80", " 127.0.0.1"][..],
            ),
            (
                "KEMI_PUBLIC_HOST",
                &["http://myhost", "myhost:80", "myhost."],
            ),
            (
                "KEMI_PORT_RANGE",
                &[
                    "abc",
                    "8000",
                    "-",
                    "8000-",
                    "-8000",
                    "0-10",
                    "1-65536",
                    "8001-8000",
                    "8000-8009-8010",
                    "+8000-8009",
                    "8000 - 8009",
                    "8000-8009,9000",
                ],
            ),
            ("KEMI_NO_OPEN", &["true", "0", "yes", "11"]),
        ] {
            for value in values {
                let message = resolve(&["--worktree"], &[(name, value)])
                    .expect_err(&format!("{name}={value} must be refused"));
                assert!(
                    message.contains(name) && message.contains(value) && message.is_ascii(),
                    "{message}"
                );
            }
        }
    }

    #[test]
    fn a_variable_overridden_by_a_flag_is_still_checked() {
        for (args, name) in [
            (["--bind", "127.0.0.1"], "KEMI_BIND"),
            (["--port", "3000"], "KEMI_PORT_RANGE"),
        ] {
            assert!(resolve(&args, &[(name, "bad")]).is_err(), "{name}");
        }
        assert!(resolve(&["--no-open"], &[("KEMI_NO_OPEN", "bad")]).is_err());
    }
}
