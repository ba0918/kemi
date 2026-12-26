//! 説明と返信・発言が指すコードとページの参照（R-EXPLANATION-DOCUMENT）。
//! パーツ（抜粋と図の要素の参照）と説明のブロックの両方が使う。

use serde::{Deserialize, Serialize};

use super::review::GroupBy;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceUnit {
    File,
    Commit,
}

impl From<ReferenceUnit> for GroupBy {
    fn from(unit: ReferenceUnit) -> Self {
        match unit {
            ReferenceUnit::File => GroupBy::File,
            ReferenceUnit::Commit => GroupBy::Commit,
        }
    }
}

impl From<GroupBy> for ReferenceUnit {
    fn from(unit: GroupBy) -> Self {
        match unit {
            GroupBy::File => ReferenceUnit::File,
            GroupBy::Commit => ReferenceUnit::Commit,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceSide {
    Old,
    New,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ExplanationReference {
    Code {
        #[serde(deserialize_with = "nullable")]
        unit: Option<ReferenceUnit>,
        group_id: String,
        path: String,
        side: ReferenceSide,
        #[serde(deserialize_with = "nullable")]
        start_line: Option<u32>,
        #[serde(deserialize_with = "nullable")]
        end_line: Option<u32>,
    },
    Page {
        url: String,
    },
}
/// キーの省略は拒み、null は None として受ける（deserialize_with を付けた項目は、
/// serde が省略を None で埋めない）。
pub(crate) fn nullable<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(d)
}
