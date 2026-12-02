//! The one owner of a message node's `children_ids_json` / `active_child_id`
//! pair and of the conversation `updated_at` touch. Every store write that
//! changes a node's branches loads them here, edits them through the methods
//! below, and writes them back in the same transaction.

use rusqlite::{params, OptionalExtension, Transaction};

use crate::DbResultExt;
use kernel::{AppError, AppResult};

/// A node's branches as stored: ordered children plus the selected one.
pub(crate) struct Branches {
    pub(crate) conversation_id: String,
    children: Vec<String>,
    active: Option<String>,
}

impl Branches {
    pub(crate) fn contains(&self, child_id: &str) -> bool {
        self.children.iter().any(|c| c == child_id)
    }

    /// Appends `child_id` if absent and selects it.
    pub(crate) fn attach(&mut self, child_id: &str) {
        if !self.contains(child_id) {
            self.children.push(child_id.to_string());
        }
        self.active = Some(child_id.to_string());
    }

    /// Removes `child_id`; if it was selected, the last remaining child becomes selected.
    pub(crate) fn detach(&mut self, child_id: &str) {
        self.children.retain(|c| c != child_id);
        if self.active.as_deref() == Some(child_id) {
            self.active = self.children.last().cloned();
        }
    }

    /// Selects an existing child; `parent_id` only names the node in the error.
    pub(crate) fn select(&mut self, parent_id: &str, child_id: &str) -> AppResult<()> {
        if !self.contains(child_id) {
            return Err(AppError::InvalidInput(format!(
                "Child message {child_id} is not a child of {parent_id}"
            )));
        }
        self.active = Some(child_id.to_string());
        Ok(())
    }

    /// Puts `new_id` in `old_id`'s slot, keeping it selected if `old_id` was.
    pub(crate) fn replace(&mut self, old_id: &str, new_id: &str) {
        if let Some(slot) = self.children.iter_mut().find(|c| c.as_str() == old_id) {
            *slot = new_id.to_string();
        }
        if self.active.as_deref() == Some(old_id) {
            self.active = Some(new_id.to_string());
        }
    }
}

/// Reads a node's branches; `None` when the node does not exist.
pub(crate) fn load_branches(tx: &Transaction<'_>, node_id: &str) -> AppResult<Option<Branches>> {
    let row: Option<(String, String, Option<String>)> = tx
        .query_row(
            "SELECT conversation_id, children_ids_json, active_child_id FROM message_nodes WHERE id = ?1",
            params![node_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .db()?;
    let Some((conversation_id, children_json, active)) = row else {
        return Ok(None);
    };
    Ok(Some(Branches {
        conversation_id,
        children: serde_json::from_str(&children_json)?,
        active,
    }))
}

pub(crate) fn write_branches(
    tx: &Transaction<'_>,
    node_id: &str,
    branches: &Branches,
) -> AppResult<()> {
    tx.execute(
        "UPDATE message_nodes SET children_ids_json = ?1, active_child_id = ?2 WHERE id = ?3",
        params![
            serde_json::to_string(&branches.children)?,
            branches.active,
            node_id
        ],
    )
    .db()?;
    Ok(())
}

/// Marks the conversation as changed at `now`.
pub(crate) fn touch_conversation(
    tx: &Transaction<'_>,
    conversation_id: &str,
    now: &str,
) -> AppResult<()> {
    tx.execute(
        "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
        params![now, conversation_id],
    )
    .db()?;
    Ok(())
}
