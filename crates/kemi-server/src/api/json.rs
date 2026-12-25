//! 契約の JSON（R-SUBMIT の結果・`kemi wait` の起きたこと）と、画面に返すコメントと発言の形。

use kemi_core::domain::agent::{AgentEvent, HandedComment};
use kemi_core::domain::review::{Comment, CommentTarget, Message, PageTarget, Reply};
use kemi_core::domain::saved_lines::SavedLineStore;
use serde_json::{Value, json};

/// R-SUBMIT の契約に合わせたコメントの JSON。`content_hash` は出さない。ページへのコメントの
/// 画像のパスは出さない（submit と画面への応答では `null`）。
pub(super) fn comment_json(comment: &Comment) -> serde_json::Value {
    comment_json_with(comment, false)
}

/// `kemi wait` に返すコメントの JSON。ページへのコメントの画像は絶対パスで渡す（R-AGENT-EVENTS）。
fn agent_comment_json(comment: &Comment) -> serde_json::Value {
    comment_json_with(comment, true)
}

fn comment_json_with(comment: &Comment, with_image: bool) -> serde_json::Value {
    let mut value = json!({
        "id": comment.id,
        "group_id": comment.group_id,
        "group_title": comment.group_title,
        "path": null,
        "side": null,
        "start_line": null,
        "end_line": null,
        "quote": [],
        "body": comment.body,
        "page": null,
        "explanation": null,
        "replies": comment.replies.iter().map(reply_json).collect::<Vec<_>>(),
        "resolved": comment.resolved,
        "outdated": comment.outdated,
        "suggestion": null,
    });
    match &comment.target {
        CommentTarget::Page(page) => {
            value["target_type"] = json!("page");
            value["page"] = page_json(page);
            if with_image {
                value["page"]["image"] = json!(page.image);
            }
        }
        CommentTarget::Explanation(target) => {
            value["target_type"] = json!("explanation");
            value["group_id"] = Value::Null;
            value["group_title"] = Value::Null;
            value["explanation"] = json!(target);
        }
        CommentTarget::File(file) => {
            value["target_type"] = json!("file");
            value["path"] = json!(file.path);
            value["side"] = json!(file.side.as_str());
            value["start_line"] = json!(file.start_line);
            value["end_line"] = json!(file.end_line);
            value["quote"] = json!(file.quote);
            if let Some(suggestion) = &file.suggestion {
                value["suggestion"] = json!({ "replacement": suggestion.replacement });
            }
        }
    }
    value
}

/// R-SUBMIT の `page`。画像のパスは `kemi wait` の応答でだけ渡すので、ここでは `null`
/// （submit の確定でファイルごと消える）。
fn page_json(page: &PageTarget) -> serde_json::Value {
    json!({
        "url": page.url,
        "width": page.width,
        "places": page.places.iter().map(|place| json!({
            "n": place.n,
            "kind": place.kind.as_str(),
            "points": place.points.iter().map(|point| json!({
                "x": coordinate_json(point.x),
                "y": coordinate_json(point.y),
            })).collect::<Vec<_>>(),
            "elements": place.elements.iter().map(|element| json!({
                "selector": element.selector,
                "text": element.text,
                "rect": {
                    "x": element.rect.x,
                    "y": element.rect.y,
                    "w": element.rect.w,
                    "h": element.rect.h,
                },
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "image": null,
    })
}

/// 点の座標 1 つ。結果 JSON の契約の版 4 の kemi で置いた点は整数で、`12.0` でなく `12` と書く
/// （R-PAGE-COMMENT）。それより前の kemi で保存した小数の点（`20.5`）は値を変えずに書く。点を整数の
/// 型にせず f64 のまま持つのは、その小数の点を復元で読むため。整数として書くのは `as i64` が
/// 値を変えない範囲（−2^63 以上 2^63 未満）に限る。その外では `as i64` が飽和して値が変わる。
fn coordinate_json(value: f64) -> serde_json::Value {
    /// 2^63。境の −2^63 と 2^63 はどちらも f64 で正確に表せるので、比べる境がずれない。
    const I64_END: f64 = 9_223_372_036_854_775_808.0;
    if value.fract() == 0.0 && (-I64_END..I64_END).contains(&value) {
        json!(value as i64)
    } else {
        json!(value)
    }
}

/// R-SUBMIT の契約に合わせた返信の JSON。案（`variants`・`chosen`・`applied`）は
/// `--live` のレビューでだけ持つので、ここでは常に空。
pub(super) fn reply_json(reply: &Reply) -> serde_json::Value {
    json!({
        "id": reply.id,
        "author": reply.author.as_str(),
        "body": reply.body.plain(),
        "parts":reply.body.parts(),
        "variants": [],
        "chosen": null,
        "applied": null,
    })
}

/// R-SUBMIT の契約に合わせた発言の JSON。
pub(super) fn message_json(message: &Message) -> serde_json::Value {
    json!({
        "id": message.id,
        "author": message.author.as_str(),
        "body": message.body.plain(),
        "parts":message.body.parts(),
    })
}

/// ページに返すコメントの JSON。R-SUBMIT の形に、会話パネルの並びに使う通し番号
/// （`seq`）をコメントと返信に足す。番号は結果 JSON と `kemi wait` には出さない（R-SESSION）。
/// 保存した行（R-EXPLANATION-LINES）も画面にだけ足す。返信の `lines` は parts の位置から
/// その行への表で、説明コメントの `quote_lines` はコメントの元の説明版のブロックの行。
pub(super) fn page_comment_json(comment: &Comment, lines: &SavedLineStore) -> serde_json::Value {
    let mut value = listed_comment_json(comment, lines);
    if let Some((revision, block_id)) = quote_place(comment) {
        value["quote_lines"] = quote_lines_json(lines, revision, block_id);
    }
    value
}

/// 説明コメントの引用の場所（コメントの元の説明版とブロックの ID）。説明へのコメントでなければ None。
pub(super) fn quote_place(comment: &Comment) -> Option<(u64, &str)> {
    match &comment.target {
        CommentTarget::Explanation(target) => Some((target.revision, &target.block_id)),
        CommentTarget::File(_) | CommentTarget::Page(_) => None,
    }
}

/// 引用の場所のブロックの保存した行。無ければ null。
pub(super) fn quote_lines_json(lines: &SavedLineStore, revision: u64, block_id: &str) -> Value {
    json!(
        lines
            .explanation
            .get(&revision)
            .and_then(|blocks| blocks.get(block_id))
    )
}

/// レビューの一覧に載せるコメントの JSON。説明コメントの引用の行は、同じブロックへの
/// コメントが何件あっても 1 回だけ送るよう、一覧の `quote_lines` に分けて載せる。
pub(super) fn listed_comment_json(comment: &Comment, lines: &SavedLineStore) -> serde_json::Value {
    let mut value = comment_json(comment);
    value["seq"] = json!(comment.seq);
    let replies = value["replies"]
        .as_array_mut()
        .expect("comment_json は replies を必ず配列として生成する");
    for (value, reply) in replies.iter_mut().zip(&comment.replies) {
        value["seq"] = json!(reply.seq);
        value["lines"] = json!(lines.posts.get(&reply.id));
    }
    value
}

/// ページに返す発言の JSON。R-SUBMIT の形に通し番号（`seq`）と保存した行（`lines`）を足す。
pub(super) fn page_message_json(message: &Message, lines: &SavedLineStore) -> serde_json::Value {
    let mut value = message_json(message);
    value["seq"] = json!(message.seq);
    value["lines"] = json!(lines.posts.get(&message.id));
    value
}

/// `kemi wait` が返す起きたこと 1 つ（R-AGENT-EVENTS）。コメント・返信・発言の形は
/// submit の結果と同じ。削除したコメントは id だけを持つ。
pub(super) fn agent_event_json(event: &AgentEvent) -> serde_json::Value {
    match event {
        AgentEvent::Handed(handed) => json!({
            "type": "handed",
            "comments": handed.comments.iter().map(|change| match change {
                HandedComment::Added(comment) => {
                    json!({ "change": "added", "comment": agent_comment_json(comment) })
                }
                HandedComment::Edited(comment) => {
                    json!({ "change": "edited", "comment": agent_comment_json(comment) })
                }
                HandedComment::Deleted(id) => json!({ "change": "deleted", "comment": { "id": id } }),
            }).collect::<Vec<_>>(),
            "replies": handed.replies.iter().map(|handed| json!({
                "comment_id": handed.comment_id,
                "reply": reply_json(&handed.reply),
            })).collect::<Vec<_>>(),
            "messages": handed.messages.iter().map(message_json).collect::<Vec<_>>(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::coordinate_json;

    /// 契約の版 4 の点は整数で `12.0` と書かない。それより前に保存した小数の点は値を変えずに書く。
    /// `as i64` で値が変わる大きさ（2^63 以上と −2^63 未満）は、整数にせずそのまま書く。境のすぐ内側
    /// （−2^63 と、2^63 未満で最大の f64 である 2^63 − 1024）は整数で書く。
    #[test]
    fn whole_coordinates_are_written_as_integers_and_others_keep_their_value() {
        for (value, written) in [
            (12.0, "12"),
            (-3.0, "-3"),
            (0.0, "0"),
            (20.5, "20.5"),
            (-0.25, "-0.25"),
            (9_007_199_254_740_992.0, "9007199254740992"),
            (-9_223_372_036_854_775_808.0, "-9223372036854775808"),
            (9_223_372_036_854_774_784.0, "9223372036854774784"),
            (9_223_372_036_854_775_808.0, "9.223372036854776e+18"),
            (-9_223_372_036_854_777_856.0, "-9.223372036854778e+18"),
        ] {
            assert_eq!(coordinate_json(value).to_string(), written, "{value}");
        }
    }
}
