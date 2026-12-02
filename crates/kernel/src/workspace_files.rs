use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceEntryOp {
    CreateFile,
    CreateDir,
    Rename,
    Delete,
}

/// One entry of a workspace folder listing; the `WorkspaceHost` port returns it for committed snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceFileEntry {
    pub name: String,
    pub rel_path: String,
    pub is_dir: bool,
    #[ts(type = "number")]
    pub size_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub git_status: Option<String>,
}
