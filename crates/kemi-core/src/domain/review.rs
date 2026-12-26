//! レビューのドメイン型。入力モード（manifest / コミット範囲 / worktree / staged）に
//! よらず共通で使う。

use super::conversation_content::ConversationContent;
use super::explanation::{ExplanationQuote, ExplanationSelection};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Add,
    Delete,
    Rename,
    Modify,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Add => "add",
            Status::Delete => "delete",
            Status::Rename => "rename",
            Status::Modify => "modify",
        }
    }

    pub fn parse(status: &str) -> Option<Self> {
        match status {
            "add" => Some(Status::Add),
            "delete" => Some(Status::Delete),
            "rename" => Some(Status::Rename),
            "modify" => Some(Status::Modify),
            _ => None,
        }
    }
}

/// コミット範囲のグループ単位（R-UNIT）。最終形（`file`）とコミットごと（`commit`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GroupBy {
    Commit,
    File,
}

impl GroupBy {
    pub fn as_str(self) -> &'static str {
        match self {
            GroupBy::Commit => "commit",
            GroupBy::File => "file",
        }
    }

    pub fn parse(unit: &str) -> Option<Self> {
        match unit {
            "commit" => Some(GroupBy::Commit),
            "file" => Some(GroupBy::File),
            _ => None,
        }
    }

    /// コミット範囲の、もう片方の単位。
    pub fn other(self) -> GroupBy {
        match self {
            GroupBy::Commit => GroupBy::File,
            GroupBy::File => GroupBy::Commit,
        }
    }
}

/// コメントや suggestion が指す側。行番号はこの側のファイルのもの。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Old,
    New,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Old => "old",
            Side::New => "new",
        }
    }

    pub fn parse(side: &str) -> Option<Self> {
        match side {
            "old" => Some(Side::Old),
            "new" => Some(Side::New),
            _ => None,
        }
    }
}

/// 1 始まり、両端を含む行レンジ。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineRange {
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub replacement: String,
}

/// ページへのコメントの場所の種類（live.md の R-PAGE-COMMENT）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceKind {
    Element,
    Arrow,
    Pen,
}

impl PlaceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PlaceKind::Element => "element",
            PlaceKind::Arrow => "arrow",
            PlaceKind::Pen => "pen",
        }
    }

    pub fn parse(kind: &str) -> Option<Self> {
        match kind {
            "element" => Some(PlaceKind::Element),
            "arrow" => Some(PlaceKind::Arrow),
            "pen" => Some(PlaceKind::Pen),
            _ => None,
        }
    }
}

/// ページの CSS ピクセルの点。スクロールに依存しない文書の座標。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// ページの CSS ピクセルの矩形。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 場所が指す要素。エージェントに渡す情報（セレクタ・文字・位置と大きさ）。
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceElement {
    pub selector: String,
    pub text: String,
    pub rect: Rect,
}

/// ページへのコメントの場所 1 つ。番号はそのコメントの中で 1 からの連番で、場所を消すと画面が詰め直す（R-SUBMIT の `places`）。
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub n: u32,
    pub kind: PlaceKind,
    /// 矢印とペンの点。要素では空。
    pub points: Vec<Point>,
    pub elements: Vec<PlaceElement>,
}

/// 返信と発言を書いた人。人間の中は区別しない（P5）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Author {
    Reviewer,
    Agent,
}

impl Author {
    pub fn as_str(self) -> &'static str {
        match self {
            Author::Reviewer => "reviewer",
            Author::Agent => "agent",
        }
    }

    pub fn parse(author: &str) -> Option<Self> {
        match author {
            "reviewer" => Some(Author::Reviewer),
            "agent" => Some(Author::Agent),
            _ => None,
        }
    }
}

/// スレッドの中の書き込み。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub id: String,
    /// 書いた順をレビュー全体で比べる通し番号（R-SESSION）。
    pub seq: u32,
    pub author: Author,
    pub body: ConversationContent,
}

/// どのコメントにも属さない、レビュー全体への書き込み。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    /// 書いた順をレビュー全体で比べる通し番号（R-SESSION）。
    pub seq: u32,
    pub author: Author,
    pub body: ConversationContent,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    pub id: String,
    /// 書いた順をレビュー全体で比べる通し番号（R-SESSION）。作成のときにだけ振る。
    pub seq: u32,
    pub group_id: String,
    pub group_title: String,
    pub body: String,
    /// 作成順。
    pub replies: Vec<Reply>,
    pub resolved: bool,
    pub outdated: bool,
    /// コメントが指すところ。保存した後は変えない（R-COMMENT）。
    pub target: CommentTarget,
}

impl Comment {
    /// ファイルへのコメントなら、その位置。
    pub fn file(&self) -> Option<&FileTarget> {
        match &self.target {
            CommentTarget::File(file) => Some(file),
            CommentTarget::Page(_) | CommentTarget::Explanation(_) => None,
        }
    }

    pub fn file_mut(&mut self) -> Option<&mut FileTarget> {
        match &mut self.target {
            CommentTarget::File(file) => Some(file),
            CommentTarget::Page(_) | CommentTarget::Explanation(_) => None,
        }
    }
}

/// コメントが指すところ。ファイル（行レンジかファイル全体）か、`--live` のページの場所か。
#[derive(Clone, Debug, PartialEq)]
pub enum CommentTarget {
    File(FileTarget),
    Page(PageTarget),
    Explanation(ExplanationTarget),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExplanationTarget {
    pub revision: u64,
    pub block_id: String,
    pub quote: ExplanationQuote,
    /// 選択なしのコメントでも `null` を書き出す。キーの無い保存値は選択なしとして読む。
    #[serde(default)]
    pub selection: Option<ExplanationSelection>,
}

/// ファイルへのコメントの位置（R-COMMENT）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileTarget {
    pub file_id: String,
    pub path: String,
    pub side: Side,
    /// ファイル全体のコメントでは None。
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
    pub quote: Vec<String>,
    /// 作成時の内容ハッシュ。現在のハッシュと違えば outdated。
    pub content_hash: String,
    pub suggestion: Option<Suggestion>,
}

/// ページへのコメントの位置（live.md の R-PAGE-COMMENT）。
#[derive(Clone, Debug, PartialEq)]
pub struct PageTarget {
    /// パスとクエリ（`#` から後ろを除く）。
    pub url: String,
    /// 付けたときの表示幅。
    pub width: u32,
    /// 1 つ以上で、番号の順。
    pub places: Vec<Place>,
    /// 描き込みを重ねた画像の絶対パス。作れなかった・書けなかったときは None。
    pub image: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub id: String,
    pub group_id: String,
    pub path: String,
    pub old_path: Option<String>,
    pub status: Status,
    pub add: u32,
    pub del: u32,
    pub binary: bool,
    pub old_size: u64,
    pub new_size: u64,
    pub focus: bool,
    pub note: String,
    pub noise: bool,
    /// 上限を超えて内容を読まなかった untracked（R-INPUT-3）。内容が無いので、
    /// 描画表示の対象にしない（R-RENDER）。worktree 以外の入力では常に false。
    pub content_skipped: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub id: String,
    pub title: String,
    pub why: String,
    pub watch: String,
    pub files: Vec<FileEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approval {
    pub path: String,
    pub identity: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReviewMeta {
    pub title: String,
    pub subtitle: String,
    pub meta: Value,
    pub groups: Vec<Group>,
    pub approval: Vec<Approval>,
}
