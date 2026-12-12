//! 凍結したレビューとファイル内容の保存形式（R-SESSION）。

use crate::domain::review::{Approval, FileEntry, Group, GroupBy, ReviewMeta, Status};
use crate::session::{FrozenUnit, SessionCopy, encoding};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `<id>.payload` の前半（JSON）。凍結したレビューのメタデータ。
#[derive(Serialize, Deserialize)]
struct CopyDto {
    startup_unit: Option<String>,
    units: Vec<UnitDto>,
}

#[derive(Serialize, Deserialize)]
struct UnitDto {
    unit: Option<String>,
    review: ReviewDto,
}

#[derive(Serialize, Deserialize)]
struct ReviewDto {
    title: String,
    subtitle: String,
    meta: Value,
    groups: Vec<GroupDto>,
    approval: Vec<ApprovalDto>,
}

#[derive(Serialize, Deserialize)]
struct GroupDto {
    id: String,
    title: String,
    why: String,
    watch: String,
    files: Vec<FileDto>,
}

#[derive(Serialize, Deserialize)]
struct FileDto {
    id: String,
    group_id: String,
    path: String,
    old_path: Option<String>,
    status: String,
    add: u32,
    del: u32,
    binary: bool,
    old_size: u64,
    new_size: u64,
    focus: bool,
    note: String,
    noise: bool,
    content_skipped: bool,
}

#[derive(Serialize, Deserialize)]
struct ApprovalDto {
    path: String,
    identity: String,
}

impl From<&ReviewMeta> for ReviewDto {
    fn from(review: &ReviewMeta) -> Self {
        ReviewDto {
            title: review.title.clone(),
            subtitle: review.subtitle.clone(),
            meta: review.meta.clone(),
            groups: review
                .groups
                .iter()
                .map(|group| GroupDto {
                    id: group.id.clone(),
                    title: group.title.clone(),
                    why: group.why.clone(),
                    watch: group.watch.clone(),
                    files: group
                        .files
                        .iter()
                        .map(|file| FileDto {
                            id: file.id.clone(),
                            group_id: file.group_id.clone(),
                            path: file.path.clone(),
                            old_path: file.old_path.clone(),
                            status: file.status.as_str().to_string(),
                            add: file.add,
                            del: file.del,
                            binary: file.binary,
                            old_size: file.old_size,
                            new_size: file.new_size,
                            focus: file.focus,
                            note: file.note.clone(),
                            noise: file.noise,
                            content_skipped: file.content_skipped,
                        })
                        .collect(),
                })
                .collect(),
            approval: review
                .approval
                .iter()
                .map(|approval| ApprovalDto {
                    path: approval.path.clone(),
                    identity: approval.identity.clone(),
                })
                .collect(),
        }
    }
}

impl ReviewDto {
    fn into_parts(self) -> Result<ReviewMeta, String> {
        Ok(ReviewMeta {
            title: self.title,
            subtitle: self.subtitle,
            meta: self.meta,
            groups: self
                .groups
                .into_iter()
                .map(|group| {
                    Ok(Group {
                        id: group.id,
                        title: group.title,
                        why: group.why,
                        watch: group.watch,
                        files: group
                            .files
                            .into_iter()
                            .map(FileDto::into_entry)
                            .collect::<Result<Vec<_>, String>>()?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?,
            approval: self
                .approval
                .into_iter()
                .map(|approval| Approval {
                    path: approval.path,
                    identity: approval.identity,
                })
                .collect(),
        })
    }
}

impl FileDto {
    fn into_entry(self) -> Result<FileEntry, String> {
        let status = Status::parse(&self.status)
            .ok_or_else(|| format!("unknown status: {}", self.status))?;
        Ok(FileEntry {
            id: self.id,
            group_id: self.group_id,
            path: self.path,
            old_path: self.old_path,
            status,
            add: self.add,
            del: self.del,
            binary: self.binary,
            old_size: self.old_size,
            new_size: self.new_size,
            focus: self.focus,
            note: self.note,
            noise: self.noise,
            content_skipped: self.content_skipped,
        })
    }
}

/// 写しを `<id>.payload` の中身（圧縮前）にする。
pub(in crate::session) fn encode_copy(copy: &SessionCopy) -> Result<Vec<u8>, String> {
    let meta = CopyDto {
        startup_unit: copy.startup_unit.map(GroupBy::as_str).map(str::to_string),
        units: copy
            .units
            .iter()
            .map(|frozen| UnitDto {
                unit: frozen.unit.map(GroupBy::as_str).map(str::to_string),
                review: ReviewDto::from(&frozen.review),
            })
            .collect(),
    };
    let meta = serde_json::to_vec(&meta).map_err(|error| error.to_string())?;
    let mut body = Vec::new();
    encoding::push_copy_meta(&mut body, &meta);
    encoding::encode_contents_into(&mut body, &copy.contents);
    Ok(body)
}

/// `encode_copy` の逆。
pub(in crate::session) fn decode_copy(bytes: &[u8]) -> Result<SessionCopy, String> {
    let (meta, contents) = encoding::decode_copy_body(bytes).map_err(|error| error.to_string())?;
    let meta: CopyDto = serde_json::from_slice(meta).map_err(|error| error.to_string())?;
    let contents = encoding::decode_contents(contents).map_err(|error| error.to_string())?;
    Ok(SessionCopy {
        startup_unit: parse_unit(meta.startup_unit)?,
        units: meta
            .units
            .into_iter()
            .map(|unit| {
                Ok(FrozenUnit {
                    unit: parse_unit(unit.unit)?,
                    review: unit.review.into_parts()?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?,
        contents,
    })
}

fn parse_unit(unit: Option<String>) -> Result<Option<GroupBy>, String> {
    unit.map(|unit| GroupBy::parse(&unit).ok_or_else(|| format!("unknown group unit: {unit}")))
        .transpose()
}
