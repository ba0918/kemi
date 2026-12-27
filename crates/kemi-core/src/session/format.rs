//! 保存形式の DTO と旧版の読み替え、写しの符号化（R-SESSION）。ドメイン型に serde を付けず、保存形式の変更をここに閉じ込める。

mod channel;
mod legacy;
mod payload;

pub(super) use payload::{decode_copy, encode_copy};

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{CopyStatus, SessionInfo, SessionMode, SessionState, validate_additional};
use crate::domain::agent::{AgentEvent, HandedComment};
use crate::domain::conversation_content::ConversationContent;
use crate::domain::display_version::{DisplayVersions, known_generation};
use crate::domain::explanation::{ExplanationHistory, canonical_size, nullable, validate_version};
use crate::domain::live::LivePage;
use crate::domain::parts::Part;
use crate::domain::parts_validation::validate_parts;
use crate::domain::review::{
    Author, Comment, CommentTarget, ExplanationTarget, FileTarget, Message, PageTarget, Place,
    PlaceElement, PlaceKind, Point, Rect, Reply, Side, Suggestion,
};
use crate::domain::saved_lines::{SavedLineStore, saved_references};
use channel::{ChannelDto, EventDto};

pub fn additional_saved_size(state: &SessionState) -> usize {
    fn saved_bytes(value: impl Serialize) -> usize {
        canonical_size(&value)
    }
    fn new_comment(comment: &Comment) -> bool {
        matches!(comment.target, CommentTarget::Explanation(_))
            || comment
                .replies
                .iter()
                .any(|reply| reply.body.parts().is_some())
    }
    fn comment_bytes(comment: &Comment) -> usize {
        if matches!(comment.target, CommentTarget::Explanation(_)) {
            saved_bytes(CommentDto::from(comment))
        } else {
            comment
                .replies
                .iter()
                .filter(|reply| reply.body.parts().is_some())
                .map(|reply| saved_bytes(PostDto::from(reply)))
                .sum()
        }
    }
    // 容量と保存形式がずれないよう、null と省略項目を保存 DTO に任せる。
    let mut bytes = state.explanation.as_ref().map_or(0, saved_bytes);
    for comment in &state.comments {
        bytes = bytes.saturating_add(comment_bytes(comment));
    }
    for message in state
        .messages
        .iter()
        .filter(|message| message.body.parts().is_some())
    {
        bytes = bytes.saturating_add(saved_bytes(PostDto::from(message)));
    }
    for lines in state.saved_lines.explanation.values() {
        bytes = bytes.saturating_add(saved_bytes(lines));
    }
    for lines in state.saved_lines.posts.values() {
        bytes = bytes.saturating_add(saved_bytes(lines));
    }
    for event in &state.channel.events {
        let AgentEvent::Handed(handed) = event;
        let new = handed.comments.iter().any(|change| match change {
            HandedComment::Added(comment) | HandedComment::Edited(comment) => new_comment(comment),
            HandedComment::Deleted(_) => false,
        }) || handed
            .replies
            .iter()
            .any(|reply| reply.reply.body.parts().is_some())
            || handed
                .messages
                .iter()
                .any(|message| message.body.parts().is_some());
        if new {
            bytes = bytes.saturating_add(saved_bytes(EventDto::from(event)));
        }
    }
    bytes
}

// ---- 保存形式の DTO。ドメイン型に serde を付けず、形式の変更をここに閉じる。 ----

/// `<id>.session` の中身。セッションの情報と状態だけを持ち、凍結したレビューの
/// メタデータは `<id>.payload` にある（R-SESSION）。
#[derive(Serialize, Deserialize)]
pub(super) struct MetaDto<'a> {
    info: InfoDto,
    state: StateDto<'a>,
    copy: CopyMetaDto,
}

#[derive(Serialize, Deserialize, Clone)]
struct InfoDto {
    id: String,
    created: u128,
    updated: u128,
    workspace: String,
    workspace_key: String,
    mode: ModeDto,
    title: String,
    total_files: u64,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ModeDto {
    Worktree,
    Staged,
    Manifest,
    Range {
        from: String,
        to: String,
        from_sha: String,
        to_sha: String,
    },
    Live {
        page: PageDto,
        root: String,
    },
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "snake_case")]
enum PageDto {
    Url(String),
    File(String),
}

/// 版 2 に無い項目は `default` で空として読む。
#[derive(Serialize, Deserialize)]
struct StateDto<'a> {
    #[serde(default)]
    diff_display_version: Option<String>,
    #[serde(default)]
    frozen_display_version: Option<String>,
    #[serde(default)]
    issued_display_generation: Option<String>,
    #[serde(default)]
    explanation: Option<Cow<'a, ExplanationHistory>>,
    comments: Vec<CommentDto>,
    seen: Cow<'a, BTreeSet<String>>,
    collapsed: Cow<'a, BTreeMap<String, bool>>,
    #[serde(default)]
    last_comment: u32,
    #[serde(default)]
    messages: Vec<PostDto>,
    #[serde(default)]
    last_reply: u32,
    #[serde(default)]
    last_message: u32,
    #[serde(default)]
    last_seq: u32,
    #[serde(default)]
    channel: ChannelDto,
    /// 割り当てが無ければ書かない（`--live` の前からある形のまま）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    mocks: Cow<'a, BTreeMap<String, String>>,
    /// 立っていなければ書かない（印を足す前の形のまま）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    page_comment_saved: bool,
    /// 版 5 から。抜粋と図の要素の参照が無ければ書かない。
    #[serde(default, skip_serializing_if = "SavedLineStore::is_empty")]
    saved_lines: Cow<'a, SavedLineStore>,
}

/// 返信と発言の保存形式。ドメインでは別の型（スレッドの中か全体か）だが、保存の規則は同じ。
#[derive(Serialize, Deserialize)]
struct PostDto {
    id: String,
    /// 版 2 と、通し番号を足す前の版 3 には無い。
    #[serde(default)]
    seq: Option<u32>,
    author: String,
    #[serde(deserialize_with = "nullable")]
    body: Option<String>,
    #[serde(deserialize_with = "nullable")]
    parts: Option<Vec<Part>>,
}

/// 写しの状態だけ。「使える」写しの中身は `<id>.payload` にある。
#[derive(Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum CopyMetaDto {
    Pending,
    Unusable { reason: String },
    Ready,
}

/// ファイルへのコメントはファイルの位置の項目を持ち、ページへのコメントはそれらを持たずに
/// `page` を持つ（ファイルへのコメントの形は今までと同じ）。
#[derive(Serialize, Deserialize)]
struct CommentDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    explanation: Option<ExplanationTarget>,
    id: String,
    #[serde(default)]
    seq: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file_id: Option<String>,
    group_id: String,
    group_title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    side: Option<String>,
    #[serde(default)]
    start_line: Option<u32>,
    #[serde(default)]
    end_line: Option<u32>,
    #[serde(default)]
    quote: Vec<String>,
    body: String,
    replies: Vec<PostDto>,
    resolved: bool,
    outdated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content_hash: Option<String>,
    #[serde(default)]
    suggestion: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    page: Option<CommentPageDto>,
}

#[derive(Serialize, Deserialize)]
struct CommentPageDto {
    url: String,
    width: u32,
    places: Vec<PlaceDto>,
    image: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct PlaceDto {
    n: u32,
    kind: String,
    points: Vec<PointDto>,
    elements: Vec<PlaceElementDto>,
}

#[derive(Serialize, Deserialize)]
struct PointDto {
    x: f64,
    y: f64,
}

#[derive(Serialize, Deserialize)]
struct PlaceElementDto {
    selector: String,
    text: String,
    rect: RectDto,
}

#[derive(Serialize, Deserialize)]
struct RectDto {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl<'a> MetaDto<'a> {
    pub(super) fn from_parts(
        info: &SessionInfo,
        state: &'a SessionState,
        copy: &CopyStatus,
    ) -> Self {
        let copy = match copy {
            CopyStatus::Pending => CopyMetaDto::Pending,
            CopyStatus::Unusable(reason) => CopyMetaDto::Unusable {
                reason: reason.clone(),
            },
            CopyStatus::Ready => CopyMetaDto::Ready,
        };
        MetaDto {
            info: InfoDto {
                id: info.id.clone(),
                created: info.created,
                updated: info.updated,
                workspace: info.workspace.to_string_lossy().into_owned(),
                workspace_key: info.workspace_key.clone(),
                mode: ModeDto::from(&info.mode),
                title: info.title.clone(),
                total_files: info.total_files as u64,
            },
            state: StateDto::from(state),
            copy,
        }
    }

    /// 情報・状態・写しのメタデータに分ける。
    pub(super) fn into_parts(self) -> Result<(SessionInfo, SessionState, CopyStatus), String> {
        let info = SessionInfo::from(self.info);
        let mut state = self.state.into_parts()?;
        if let Some(display) = &state.display {
            display.validate(&info.id).map_err(|e| e.to_string())?;
        }
        if let Some(history) = &state.explanation {
            if history.current().is_none() {
                return Err("explanation.current_revision: current version not retained".into());
            }
            let mut revisions = BTreeSet::new();
            for version in &history.versions {
                validate_version(version).map_err(|e| e.to_string())?;
                if !revisions.insert(version.revision) {
                    return Err("explanation.versions: duplicate revision".into());
                }
                if let Some(display) = &state.display {
                    known_generation(&version.base_display_version, &info.id, display.issued)
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        validate_saved_lines(&state)?;
        validate_additional(&state).map_err(|e| e.to_string())?;
        state.refresh_explanation_comments();
        let copy = match self.copy {
            CopyMetaDto::Pending => CopyStatus::Pending,
            CopyMetaDto::Unusable { reason } => CopyStatus::Unusable(reason),
            CopyMetaDto::Ready => CopyStatus::Ready,
        };
        Ok((info, state, copy))
    }
}

/// 抜粋と図の要素の参照のそれぞれに、保存した行があるか。保存した行は読み直せない
/// （受け取った時点の行なので、いまの内容で補うと別の行になる）ので、欠けていれば壊れたセッション。
fn validate_saved_lines(state: &SessionState) -> Result<(), String> {
    let lines = &state.saved_lines;
    for version in state.explanation.iter().flat_map(|h| &h.versions) {
        for block in version.sections.iter().flat_map(|s| &s.blocks) {
            if saved_references(&block.part).is_empty() {
                continue;
            }
            let covered = lines
                .explanation
                .get(&version.revision)
                .and_then(|blocks| blocks.get(&block.id))
                .is_some_and(|part| part.covers(&block.part));
            if !covered {
                return Err(format!(
                    "saved_lines.explanation.{}.{}: saved lines are missing",
                    version.revision, block.id
                ));
            }
        }
    }
    let posts = state
        .comments
        .iter()
        .flat_map(|c| &c.replies)
        .map(|reply| (&reply.id, &reply.body))
        .chain(state.messages.iter().map(|m| (&m.id, &m.body)));
    for (id, body) in posts {
        for (index, part) in body.parts().into_iter().flatten().enumerate() {
            if saved_references(part).is_empty() {
                continue;
            }
            let covered = lines
                .posts
                .get(id)
                .and_then(|parts| parts.get(&index))
                .is_some_and(|lines| lines.covers(part));
            if !covered {
                return Err(format!(
                    "saved_lines.posts.{id}.{index}: saved lines are missing"
                ));
            }
        }
    }
    Ok(())
}

impl From<InfoDto> for SessionInfo {
    fn from(info: InfoDto) -> Self {
        SessionInfo {
            id: info.id,
            created: info.created,
            updated: info.updated,
            workspace: PathBuf::from(info.workspace),
            workspace_key: info.workspace_key,
            mode: info.mode.into(),
            title: info.title,
            total_files: info.total_files as usize,
        }
    }
}

impl From<&SessionMode> for ModeDto {
    fn from(mode: &SessionMode) -> Self {
        match mode {
            SessionMode::Worktree => ModeDto::Worktree,
            SessionMode::Staged => ModeDto::Staged,
            SessionMode::Manifest => ModeDto::Manifest,
            SessionMode::Range {
                from,
                to,
                from_sha,
                to_sha,
            } => ModeDto::Range {
                from: from.clone(),
                to: to.clone(),
                from_sha: from_sha.clone(),
                to_sha: to_sha.clone(),
            },
            SessionMode::Live { page, root } => ModeDto::Live {
                page: match page {
                    LivePage::Url(url) => PageDto::Url(url.clone()),
                    LivePage::File(path) => PageDto::File(path.clone()),
                },
                root: root.to_string_lossy().into_owned(),
            },
        }
    }
}

impl From<ModeDto> for SessionMode {
    fn from(mode: ModeDto) -> Self {
        match mode {
            ModeDto::Worktree => SessionMode::Worktree,
            ModeDto::Staged => SessionMode::Staged,
            ModeDto::Manifest => SessionMode::Manifest,
            ModeDto::Range {
                from,
                to,
                from_sha,
                to_sha,
            } => SessionMode::Range {
                from,
                to,
                from_sha,
                to_sha,
            },
            ModeDto::Live { page, root } => SessionMode::Live {
                page: match page {
                    PageDto::Url(url) => LivePage::Url(url),
                    PageDto::File(path) => LivePage::File(path),
                },
                root: PathBuf::from(root),
            },
        }
    }
}

impl<'a> From<&'a SessionState> for StateDto<'a> {
    fn from(state: &'a SessionState) -> Self {
        StateDto {
            diff_display_version: state.display.as_ref().map(|d| d.current.clone()),
            frozen_display_version: state.display.as_ref().and_then(|d| d.frozen.clone()),
            issued_display_generation: state.display.as_ref().map(|d| d.issued.to_string()),
            explanation: state.explanation.as_ref().map(Cow::Borrowed),
            comments: state.comments.iter().map(CommentDto::from).collect(),
            seen: Cow::Borrowed(&state.seen),
            collapsed: Cow::Borrowed(&state.collapsed),
            last_comment: state.last_comment,
            messages: state.messages.iter().map(PostDto::from).collect(),
            last_reply: state.last_reply,
            last_message: state.last_message,
            last_seq: state.last_seq,
            channel: ChannelDto::from(&state.channel),
            mocks: Cow::Borrowed(&state.mocks),
            page_comment_saved: state.page_comment_saved,
            saved_lines: Cow::Borrowed(&state.saved_lines),
        }
    }
}

impl StateDto<'_> {
    fn into_parts(self) -> Result<SessionState, String> {
        let unnumbered = self.comments.iter().any(|comment| {
            comment.seq.is_none() || comment.replies.iter().any(|reply| reply.seq.is_none())
        }) || self.messages.iter().any(|message| message.seq.is_none());
        let mut state = SessionState {
            display: match (self.diff_display_version, self.issued_display_generation) {
                (Some(current), Some(issued)) => {
                    if issued.starts_with('0') || !issued.bytes().all(|b| b.is_ascii_digit()) {
                        return Err("issued_display_generation: invalid decimal generation".into());
                    }
                    Some(DisplayVersions {
                        current,
                        frozen: self.frozen_display_version,
                        issued: issued
                            .parse()
                            .map_err(|_| "issued_display_generation: outside u128")?,
                    })
                }
                (None, None) => None,
                _ => return Err("diff_display_version: incomplete generation state".into()),
            },
            explanation: self.explanation.map(Cow::into_owned),
            comments: self
                .comments
                .into_iter()
                .map(CommentDto::into_comment)
                .collect::<Result<Vec<_>, String>>()?,
            seen: self.seen.into_owned(),
            collapsed: self.collapsed.into_owned(),
            last_comment: self.last_comment,
            messages: self
                .messages
                .into_iter()
                .map(PostDto::into_message)
                .collect::<Result<Vec<_>, String>>()?,
            last_reply: self.last_reply,
            last_message: self.last_message,
            last_seq: self.last_seq,
            channel: self.channel.into_channel()?,
            mocks: self.mocks.into_owned(),
            page_comment_saved: self.page_comment_saved,
            saved_lines: self.saved_lines.into_owned(),
        };
        if unnumbered {
            number_in_creation_order(&mut state);
        }
        Ok(state)
    }
}

/// 通し番号の無い状態に、コメントを作成順に並べ、各コメントのすぐ後にその返信を作成順に
/// 置いた順で番号を振る（R-SESSION の版 2 の読み方）。版 2 には発言が無い。通し番号を
/// 足す前の版 3 の発言は、どこに挟まったかが分からないので、コメントと返信の後ろに置く。
fn number_in_creation_order(state: &mut SessionState) {
    let mut seq = 0;
    let mut next = || {
        seq += 1;
        seq
    };
    for comment in &mut state.comments {
        comment.seq = next();
        for reply in &mut comment.replies {
            reply.seq = next();
        }
    }
    for message in &mut state.messages {
        message.seq = next();
    }
    state.last_seq = seq;
}

fn author_dto(author: Author) -> String {
    author.as_str().to_string()
}

fn parse_author(author: &str) -> Result<Author, String> {
    Author::parse(author).ok_or_else(|| format!("unknown author: {author}"))
}

fn stored_content(
    body: Option<String>,
    parts: Option<Vec<Part>>,
) -> Result<ConversationContent, String> {
    match (body, parts) {
        (Some(body), None) => Ok(ConversationContent::Plain(body)),
        (None, Some(parts)) => {
            validate_parts(&parts).map_err(|e| e.to_string())?;
            Ok(ConversationContent::Parts(parts))
        }
        _ => Err("body/parts: stored content must contain exactly one non-null value".into()),
    }
}

impl From<&Reply> for PostDto {
    fn from(reply: &Reply) -> Self {
        PostDto::new(&reply.id, reply.seq, reply.author, &reply.body)
    }
}

impl From<&Message> for PostDto {
    fn from(message: &Message) -> Self {
        PostDto::new(&message.id, message.seq, message.author, &message.body)
    }
}

impl PostDto {
    fn new(id: &str, seq: u32, author: Author, body: &ConversationContent) -> Self {
        PostDto {
            id: id.to_owned(),
            seq: Some(seq),
            author: author_dto(author),
            body: body.plain().map(str::to_owned),
            parts: body.parts().map(<[Part]>::to_vec),
        }
    }

    fn into_reply(self) -> Result<Reply, String> {
        Ok(Reply {
            id: self.id,
            seq: self.seq.unwrap_or_default(),
            author: parse_author(&self.author)?,
            body: stored_content(self.body, self.parts)?,
        })
    }

    fn into_message(self) -> Result<Message, String> {
        Ok(Message {
            id: self.id,
            seq: self.seq.unwrap_or_default(),
            author: parse_author(&self.author)?,
            body: stored_content(self.body, self.parts)?,
        })
    }
}

impl From<&Comment> for CommentDto {
    fn from(comment: &Comment) -> Self {
        let mut dto = CommentDto {
            explanation: None,
            id: comment.id.clone(),
            seq: Some(comment.seq),
            file_id: None,
            group_id: comment.group_id.clone(),
            group_title: comment.group_title.clone(),
            path: None,
            side: None,
            start_line: None,
            end_line: None,
            quote: Vec::new(),
            body: comment.body.clone(),
            replies: comment.replies.iter().map(PostDto::from).collect(),
            resolved: comment.resolved,
            outdated: comment.outdated,
            content_hash: None,
            suggestion: None,
            page: None,
        };
        match &comment.target {
            CommentTarget::File(file) => {
                dto.file_id = Some(file.file_id.clone());
                dto.path = Some(file.path.clone());
                dto.side = Some(file.side.as_str().to_string());
                dto.start_line = file.start_line;
                dto.end_line = file.end_line;
                dto.quote = file.quote.clone();
                dto.content_hash = Some(file.content_hash.clone());
                dto.suggestion = file
                    .suggestion
                    .as_ref()
                    .map(|suggestion| suggestion.replacement.clone());
            }
            CommentTarget::Page(page) => dto.page = Some(CommentPageDto::from(page)),
            CommentTarget::Explanation(target) => dto.explanation = Some(target.clone()),
        }
        dto
    }
}

impl CommentDto {
    fn into_comment(self) -> Result<Comment, String> {
        let target = if let Some(target) = self.explanation {
            crate::domain::explanation::validate_target(&target).map_err(|e| e.to_string())?;
            CommentTarget::Explanation(target)
        } else {
            match self.page {
                Some(page) => CommentTarget::Page(page.into_target()?),
                None => {
                    let side = match self.side.as_deref() {
                        Some(side) => {
                            Side::parse(side).ok_or_else(|| format!("unknown side: {side}"))?
                        }
                        None => return Err("a comment has neither a file nor a page".to_string()),
                    };
                    CommentTarget::File(FileTarget {
                        file_id: self.file_id.unwrap_or_default(),
                        path: self.path.unwrap_or_default(),
                        side,
                        start_line: self.start_line,
                        end_line: self.end_line,
                        quote: self.quote,
                        content_hash: self.content_hash.unwrap_or_default(),
                        suggestion: self
                            .suggestion
                            .map(|replacement| Suggestion { replacement }),
                    })
                }
            }
        };
        Ok(Comment {
            id: self.id,
            seq: self.seq.unwrap_or_default(),
            group_id: self.group_id,
            group_title: self.group_title,
            body: self.body,
            replies: self
                .replies
                .into_iter()
                .map(PostDto::into_reply)
                .collect::<Result<Vec<_>, String>>()?,
            resolved: self.resolved,
            outdated: self.outdated,
            target,
        })
    }
}

impl From<&PageTarget> for CommentPageDto {
    fn from(page: &PageTarget) -> Self {
        CommentPageDto {
            url: page.url.clone(),
            width: page.width,
            places: page
                .places
                .iter()
                .map(|place| PlaceDto {
                    n: place.n,
                    kind: place.kind.as_str().to_string(),
                    points: place
                        .points
                        .iter()
                        .map(|point| PointDto {
                            x: point.x,
                            y: point.y,
                        })
                        .collect(),
                    elements: place
                        .elements
                        .iter()
                        .map(|element| PlaceElementDto {
                            selector: element.selector.clone(),
                            text: element.text.clone(),
                            rect: RectDto {
                                x: element.rect.x,
                                y: element.rect.y,
                                w: element.rect.w,
                                h: element.rect.h,
                            },
                        })
                        .collect(),
                })
                .collect(),
            image: page.image.clone(),
        }
    }
}

impl CommentPageDto {
    fn into_target(self) -> Result<PageTarget, String> {
        let places = self
            .places
            .into_iter()
            .map(|place| {
                let kind = PlaceKind::parse(&place.kind)
                    .ok_or_else(|| format!("unknown place kind: {}", place.kind))?;
                Ok(Place {
                    n: place.n,
                    kind,
                    points: place
                        .points
                        .into_iter()
                        .map(|point| Point {
                            x: point.x,
                            y: point.y,
                        })
                        .collect(),
                    elements: place
                        .elements
                        .into_iter()
                        .map(|element| PlaceElement {
                            selector: element.selector,
                            text: element.text,
                            rect: Rect {
                                x: element.rect.x,
                                y: element.rect.y,
                                w: element.rect.w,
                                h: element.rect.h,
                            },
                        })
                        .collect(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(PageTarget {
            url: self.url,
            width: self.width,
            places,
            image: self.image,
        })
    }
}

impl MetaDto<'_> {
    /// `<id>.session` の meta を、セッション形式の版に合わせて読む。読み手のある版は
    /// `encoding::is_readable` が決め、ここに来るのはその版だけ。
    pub(super) fn decode(version: u8, meta: &[u8]) -> Result<Self, String> {
        if version <= 4 {
            let mut value: Value =
                serde_json::from_slice(meta).map_err(|error| error.to_string())?;
            if version <= 3 {
                legacy::upgrade(version, &mut value)?;
            }
            // 版 4 までの契約に保存した行は無い。同じ名前の項目は、知らない項目として読み飛ばす。
            if let Some(state) = value.get_mut("state").and_then(Value::as_object_mut) {
                state.remove("saved_lines");
            }
            return serde_json::from_value(value).map_err(|error| error.to_string());
        }
        serde_json::from_slice(meta).map_err(|error| error.to_string())
    }

    /// info と状態だけを取り出す（一覧のための軽い読み）。
    pub(super) fn summary(&self) -> (SessionInfo, usize) {
        (SessionInfo::from(self.info.clone()), self.state.seen.len())
    }

    /// 記録された id。
    pub(super) fn id(&self) -> &str {
        &self.info.id
    }

    pub(super) fn is_resumable(&self) -> bool {
        matches!(self.info.mode, ModeDto::Live { .. }) || matches!(self.copy, CopyMetaDto::Ready)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::store::tests::fixtures::{comment, state_with_comment};

    #[test]
    fn saved_history_and_view_state_outlive_the_json_input_after_restoration() {
        let id = "01HF7YAT00AAAAAAAAAAAAAAAA";
        let info = SessionInfo {
            id: id.into(),
            created: 1,
            updated: 1,
            workspace: PathBuf::from("."),
            workspace_key: "workspace".into(),
            mode: SessionMode::Worktree,
            title: "review".into(),
            total_files: 2,
        };
        let state = SessionState {
            explanation: Some(ExplanationHistory {
                current_revision: 1,
                versions: vec![crate::domain::explanation::ExplanationVersion {
                    revision: 1,
                    base_display_version: format!("{id}:1"),
                    sections: vec![crate::domain::explanation::ExplanationSection {
                        id: "section".into(),
                        title: "説明".into(),
                        blocks: vec![crate::domain::explanation::ExplanationBlock {
                            id: "block".into(),
                            part: Part::Text {
                                body: "日本語\n\"quoted\"".into(),
                            },
                            references: vec![],
                        }],
                    }],
                }],
            }),
            seen: BTreeSet::from(["f1".into(), "f2".into()]),
            collapsed: BTreeMap::from([("f1".into(), true)]),
            mocks: BTreeMap::from([("/preview".into(), "mock.html".into())]),
            ..SessionState::default()
        };
        let bytes = serde_json::to_vec(&MetaDto::from_parts(&info, &state, &CopyStatus::Pending))
            .expect("serializable session");
        let saved: MetaDto<'static> =
            MetaDto::decode(crate::session::encoding::VERSION, &bytes).expect("read saved session");
        drop(bytes);
        let (restored_info, restored_state, _) = saved.into_parts().expect("restore saved session");
        assert_eq!(restored_info, info);
        assert_eq!(restored_state, state);
    }

    #[test]
    fn old_plain_file_conversations_are_not_retroactively_counted_as_new_saved_content() {
        let mut state = state_with_comment();
        state.comments = (0..257)
            .map(|i| {
                let mut c = comment();
                c.id = format!("c{i}");
                c.body = "x".repeat(65_536);
                c
            })
            .collect();
        assert_eq!(super::super::additional_saved_size(&state), 0);
        assert!(super::super::validate_additional(&state).is_ok());
    }

    #[test]
    fn saved_lines_count_toward_the_additional_saved_total_and_not_the_history_total() {
        use crate::domain::saved_lines::{PartLines, SavedLine, SavedLineKind};
        let lines = PartLines {
            excerpt: Some(vec![SavedLine {
                kind: SavedLineKind::Add,
                old_line: None,
                new_line: Some(1),
                text: "x".repeat(1000),
            }]),
            ..PartLines::default()
        };
        let base = state_with_comment();
        let mut with_lines = base.clone();
        let explanation: BTreeMap<String, PartLines> =
            [("b".to_string(), lines.clone())].into_iter().collect();
        let post: BTreeMap<usize, PartLines> = [(0, lines)].into_iter().collect();
        with_lines.saved_lines.explanation = [(1, explanation.clone())].into_iter().collect();
        with_lines.saved_lines.posts = [("m1".to_string(), post.clone())].into_iter().collect();
        assert_eq!(
            super::super::additional_saved_size(&with_lines),
            super::super::additional_saved_size(&base)
                + canonical_size(&explanation)
                + canonical_size(&post)
        );
        // 説明本文の履歴の合計は版の正準 JSON だけから数え、保存した行を持たない状態と同じ値になる。
        assert_eq!(
            with_lines
                .explanation
                .iter()
                .flat_map(|h| &h.versions)
                .map(canonical_size)
                .sum::<usize>(),
            base.explanation
                .iter()
                .flat_map(|h| &h.versions)
                .map(canonical_size)
                .sum::<usize>()
        );
    }
}
