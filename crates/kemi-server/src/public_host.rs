//! 公開用のホスト名（R-SERVE）。利用者に見せる URL と、POST の `Host` の検証に使う。

use std::fmt;
use std::str::FromStr;

/// 公開用のホスト名。URL のホストに置けて、`Host` と比べられる文字だけを持つ。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicHost(String);

/// 公開用のホスト名にできない値。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidPublicHost;

impl fmt::Display for InvalidPublicHost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(
            "a host name takes only letters, digits, '.' and '-', starts and ends with a letter \
             or digit, and has at most 253 characters",
        )
    }
}

impl std::error::Error for InvalidPublicHost {}

/// 名前の長さの上限（R-INPUT-6）。
const MAX_LENGTH: usize = 253;

impl FromStr for PublicHost {
    type Err = InvalidPublicHost;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let bytes = value.as_bytes();
        let ends_are_alphanumeric = [bytes.first(), bytes.last()]
            .into_iter()
            .all(|end| end.is_some_and(u8::is_ascii_alphanumeric));
        let allowed = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-');
        if ends_are_alphanumeric && bytes.len() <= MAX_LENGTH && bytes.iter().all(allowed) {
            Ok(PublicHost(value.to_string()))
        } else {
            Err(InvalidPublicHost)
        }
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
