//! ファイルの内容と、その正規化（CRLF/LF、最終行の改行）

/// 表示時に取り出す 1 ファイルの内容。None はその側が存在しない（追加・削除）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileContent {
    pub old: Option<Vec<u8>>,
    pub new: Option<Vec<u8>>,
}

impl FileContent {
    /// 片側だけを取り出す。
    pub fn into_side(self, side: crate::domain::review::Side) -> Option<Vec<u8>> {
        match side {
            crate::domain::review::Side::Old => self.old,
            crate::domain::review::Side::New => self.new,
        }
    }
}

/// CRLF と CR を LF に揃える。改行コードの変更だけを差分として見せないため。
pub fn normalize(content: &str) -> String {
    content.replace("\r\n", "\n").replace('\r', "\n")
}

/// 表示用の行に分割する。最終行の改行の有無は表示しない。
pub fn lines(content: &str) -> Vec<String> {
    let normalized = normalize(content);
    if normalized.is_empty() {
        return Vec::new();
    }
    normalized
        .strip_suffix('\n')
        .unwrap_or(&normalized)
        .split('\n')
        .map(str::to_string)
        .collect()
}

pub(crate) fn line_count(bytes: &[u8]) -> usize {
    let separators = bytes
        .iter()
        .enumerate()
        .filter(|(index, byte)| {
            **byte == b'\r' || (**byte == b'\n' && (*index == 0 || bytes[*index - 1] != b'\r'))
        })
        .count();
    let unterminated =
        usize::from(!bytes.is_empty() && !matches!(bytes.last(), Some(b'\r' | b'\n')));
    separators + unterminated
}

/// `lines` の各行が、git の数え方（LF だけで区切る）で何行目にあたるか（1 始まり）。
/// 単独の CR は表示では行を分けるが、git blame などは分けない。git が返す行番号を
/// 表示の行番号へ対応させるのに使う。
pub fn git_line_numbers(content: &str) -> Vec<u32> {
    if content.is_empty() {
        return Vec::new();
    }
    let bytes = content.as_bytes();
    let mut numbers = vec![1];
    let mut git_line = 1;
    for (index, byte) in bytes.iter().enumerate() {
        match byte {
            b'\n' => {
                git_line += 1;
                numbers.push(git_line);
            }
            // CRLF の CR は、続く LF と合わせて 1 つの改行にする。
            b'\r' if bytes.get(index + 1) != Some(&b'\n') => numbers.push(git_line),
            _ => {}
        }
    }
    // 最終行の改行の後には行を作らない（`lines` と同じ）。
    if matches!(bytes.last(), Some(b'\n' | b'\r')) {
        numbers.pop();
    }
    numbers
}

/// 片側がこの行数を超えたら、ハイライトと由来を自動では求めない（R-VIEW, R-ORIGIN）。
pub const AUTO_MAX_LINES: usize = 10_000;
/// 片側がこのバイト数を超えたら、ハイライトと由来を自動では求めない。
pub const AUTO_MAX_BYTES: usize = 1_048_576;

/// 自動で行ごとの計算（ハイライト・由来）をしてよい規模か。片側が行数かバイト数の
/// 上限を超えたら false。無い側は数えない。
pub fn within_auto_limit(old: Option<&str>, new: Option<&str>) -> bool {
    let within =
        |text: &str| text.len() <= AUTO_MAX_BYTES && line_count(text.as_bytes()) <= AUTO_MAX_LINES;
    old.is_none_or(within) && new.is_none_or(within)
}

/// バイナリらしさの判定（D6）。NUL を含むか、UTF-8 として読めなければバイナリ。
pub fn is_binary(bytes: &[u8]) -> bool {
    bytes.contains(&0) || std::str::from_utf8(bytes).is_err()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counting_lines_matches_display_splitting_without_normalizing_or_allocating() {
        for text in [
            "",
            "a",
            "\r",
            "\n",
            "\r\n",
            "a\rb\nc\r\nd",
            "\r\n\r\r\n\n",
            "日本語\r\n次\r",
        ] {
            assert_eq!(line_count(text.as_bytes()), lines(text).len(), "{text:?}");
        }
    }

    #[test]
    fn auto_limits_count_cr_lf_and_crlf_as_displayed_lines() {
        for newline in ["\r", "\n", "\r\n"] {
            let at_limit = format!("x{newline}").repeat(AUTO_MAX_LINES);
            let over_limit = format!("x{newline}").repeat(AUTO_MAX_LINES + 1);
            assert!(within_auto_limit(None, Some(&at_limit)));
            assert!(!within_auto_limit(None, Some(&over_limit)), "{newline:?}");
            assert!(!within_auto_limit(Some(&over_limit), None), "{newline:?}");
        }
    }

    #[test]
    fn normalize_converts_crlf_and_cr_to_lf() {
        assert_eq!(normalize("a\r\nb\rc\n"), "a\nb\nc\n");
    }

    #[test]
    fn normalize_keeps_lone_lf() {
        assert_eq!(normalize("a\nb"), "a\nb");
    }

    #[test]
    fn normalize_lines_drops_final_newline_marker() {
        assert_eq!(lines("a\nb\n"), vec!["a", "b"]);
        assert_eq!(lines("a\nb"), vec!["a", "b"]);
    }

    #[test]
    fn normalize_lines_treats_crlf_like_lf() {
        assert_eq!(lines("a\r\nb\r\n"), lines("a\nb\n"));
    }

    #[test]
    fn normalize_lines_of_empty_content_is_empty() {
        assert_eq!(lines(""), Vec::<String>::new());
    }

    #[test]
    fn normalize_lines_keeps_single_blank_line() {
        assert_eq!(lines("\n"), vec![""]);
    }
}
