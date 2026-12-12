//! 未送信の変更と、エージェントが未受信のイベントの保存形式。

use super::{CommentDto, PostDto};
use crate::domain::agent::{
    AgentEvent, Channel, Handed, HandedComment, HandedReply, ReplyRef, Unhanded,
};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default)]
pub(super) struct ChannelDto {
    called: bool,
    handed_comments: Vec<String>,
    unhanded: UnhandedDto,
    events: Vec<EventDto>,
}

#[derive(Serialize, Deserialize, Default)]
struct UnhandedDto {
    comments: Vec<String>,
    replies: Vec<ReplyRefDto>,
    messages: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct ReplyRefDto {
    comment_id: String,
    reply_id: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum EventDto {
    Handed {
        comments: Vec<HandedCommentDto>,
        replies: Vec<HandedReplyDto>,
        messages: Vec<PostDto>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case")]
pub(super) enum HandedCommentDto {
    Added { comment: CommentDto },
    Edited { comment: CommentDto },
    Deleted { id: String },
}

#[derive(Serialize, Deserialize)]
pub(super) struct HandedReplyDto {
    comment_id: String,
    reply: PostDto,
}

impl From<&Channel> for ChannelDto {
    fn from(channel: &Channel) -> Self {
        ChannelDto {
            called: channel.called,
            handed_comments: channel.handed_comments.clone(),
            unhanded: UnhandedDto {
                comments: channel.unhanded.comments.clone(),
                replies: channel
                    .unhanded
                    .replies
                    .iter()
                    .map(|reference| ReplyRefDto {
                        comment_id: reference.comment_id.clone(),
                        reply_id: reference.reply_id.clone(),
                    })
                    .collect(),
                messages: channel.unhanded.messages.clone(),
            },
            events: channel.events.iter().map(EventDto::from).collect(),
        }
    }
}

impl ChannelDto {
    pub(super) fn into_channel(self) -> Result<Channel, String> {
        Ok(Channel {
            called: self.called,
            handed_comments: self.handed_comments,
            unhanded: Unhanded {
                comments: self.unhanded.comments,
                replies: self
                    .unhanded
                    .replies
                    .into_iter()
                    .map(|reference| ReplyRef {
                        comment_id: reference.comment_id,
                        reply_id: reference.reply_id,
                    })
                    .collect(),
                messages: self.unhanded.messages,
            },
            events: self
                .events
                .into_iter()
                .map(EventDto::into_event)
                .collect::<Result<Vec<_>, String>>()?,
        })
    }
}

impl From<&AgentEvent> for EventDto {
    fn from(event: &AgentEvent) -> Self {
        match event {
            AgentEvent::Handed(handed) => EventDto::Handed {
                comments: handed
                    .comments
                    .iter()
                    .map(|change| match change {
                        HandedComment::Added(comment) => HandedCommentDto::Added {
                            comment: CommentDto::from(comment),
                        },
                        HandedComment::Edited(comment) => HandedCommentDto::Edited {
                            comment: CommentDto::from(comment),
                        },
                        HandedComment::Deleted(id) => HandedCommentDto::Deleted { id: id.clone() },
                    })
                    .collect(),
                replies: handed
                    .replies
                    .iter()
                    .map(|handed| HandedReplyDto {
                        comment_id: handed.comment_id.clone(),
                        reply: PostDto::from(&handed.reply),
                    })
                    .collect(),
                messages: handed.messages.iter().map(PostDto::from).collect(),
            },
        }
    }
}

impl EventDto {
    fn into_event(self) -> Result<AgentEvent, String> {
        match self {
            EventDto::Handed {
                comments,
                replies,
                messages,
            } => Ok(AgentEvent::Handed(Handed {
                comments: comments
                    .into_iter()
                    .map(|change| {
                        Ok(match change {
                            HandedCommentDto::Added { comment } => {
                                HandedComment::Added(comment.into_comment()?)
                            }
                            HandedCommentDto::Edited { comment } => {
                                HandedComment::Edited(comment.into_comment()?)
                            }
                            HandedCommentDto::Deleted { id } => HandedComment::Deleted(id),
                        })
                    })
                    .collect::<Result<Vec<_>, String>>()?,
                replies: replies
                    .into_iter()
                    .map(|handed| {
                        Ok(HandedReply {
                            comment_id: handed.comment_id,
                            reply: handed.reply.into_reply()?,
                        })
                    })
                    .collect::<Result<Vec<_>, String>>()?,
                messages: messages
                    .into_iter()
                    .map(PostDto::into_message)
                    .collect::<Result<Vec<_>, String>>()?,
            })),
        }
    }
}
