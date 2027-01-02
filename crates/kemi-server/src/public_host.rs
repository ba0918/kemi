//! 公開用のホスト名（R-SERVE）。利用者に見せる URL と、POST の `Host` の検証に使う。

use std::fmt;
use std::net::Ipv4Addr;
use std::str::FromStr;

/// 公開用のホスト名。ブラウザが URL のホストとして、書いたとおりの相手に読む値だけを持つ。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicHost(String);

/// 公開用のホスト名にできない値。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidPublicHost;

impl fmt::Display for InvalidPublicHost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(
            "an IPv4 address other than 0.0.0.0, or a host name of at most 253 characters is \
             required, whose dot-separated labels have 1 to 63 letters, digits and '-', neither \
             start nor end with '-', and do not end in a label that browsers read as a number \
             (such as 123 or 0x7f)",
        )
    }
}

impl std::error::Error for InvalidPublicHost {}

/// ホスト名全体の長さの上限（R-INPUT-6）。
const MAX_LENGTH: usize = 253;
/// ラベル 1 つの長さの上限（R-INPUT-6）。
const MAX_LABEL_LENGTH: usize = 63;

impl FromStr for PublicHost {
    type Err = InvalidPublicHost;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let accepted = match value.parse::<Ipv4Addr>() {
            Ok(address) => !address.is_unspecified(),
            Err(_) => is_host_name(value),
        };
        accepted
            .then(|| PublicHost(value.to_string()))
            .ok_or(InvalidPublicHost)
    }
}

fn is_host_name(value: &str) -> bool {
    value.len() <= MAX_LENGTH
        && value.split('.').all(is_label)
        && !value.rsplit('.').next().is_some_and(is_number)
}

fn is_label(label: &str) -> bool {
    (1..=MAX_LABEL_LENGTH).contains(&label.len())
        && label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && !label.starts_with('-')
        && !label.ends_with('-')
}

/// ブラウザが数値として読むラベルか。最後のラベルがこれだと、ホスト全体が IPv4 アドレスとして
/// 読まれる。`0x` だけでも 0 として読まれる。
fn is_number(label: &str) -> bool {
    let hex = label
        .strip_prefix("0x")
        .or_else(|| label.strip_prefix("0X"));
    match hex {
        Some(digits) => digits.bytes().all(|byte| byte.is_ascii_hexdigit()),
        None => label.bytes().all(|byte| byte.is_ascii_digit()),
    }
}

impl fmt::Display for PublicHost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl PublicHost {
    /// `Host` のホスト部と同じ名前か。大文字と小文字は区別しない。
    pub(crate) fn matches(&self, name: &str) -> bool {
        self.0.eq_ignore_ascii_case(name)
    }
}
