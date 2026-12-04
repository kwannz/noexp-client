//! 职责：提供无障碍界面树增量差异计算（`treeDiff`）与动作后浮层表面提取（`opened_surfaces`）。
//! 边界与依赖：位于 `crates/drivers/src/computer`，仅依赖 `crates/kernel` 与 `serde_json`。
//! 核心不变量/约束：比较节点语义时忽略每次快照重新签发的 `element_token`（`s<hex8>:<idx>`），单次内联变更上限严格不超过 `MAX_TREE_DIFF_ENTRIES`。

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use kernel::{ComputerTreeDiff, ComputerTreeDiffEntry, ComputerTreeDiffKind};

/// Hard ceiling on detailed diff entries returned inline so LLM context cannot blow up.
pub const MAX_TREE_DIFF_ENTRIES: usize = 64;

/// Cached baseline snapshot retained per target scope (`app + window_id + surface + root_ref`).
#[derive(Debug, Clone)]
pub struct CachedSnapshot {
    pub snapshot_id: String,
    pub tree: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NodeSignature {
    role: String,
    name: Option<String>,
    value: Option<String>,
    states: Vec<String>,
    available_actions: Vec<String>,
    children_count: Option<u64>,
    ref_id: Option<String>,
}

impl NodeSignature {
    /// Semantic equality intentionally ignores ephemeral `ref_id` because every fresh snapshot
    /// mints a new `@<snapshot_id>:eN` identifier even when the underlying UI did not change.
    fn semantically_equal(&self, other: &Self) -> bool {
        self.role == other.role
            && self.name == other.name
            && self.value == other.value
            && self.states == other.states
            && self.available_actions == other.available_actions
            && self.children_count == other.children_count
    }

    fn describe_state(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(ref val) = self.value {
            if !val.is_empty() {
                parts.push(format!("value={val}"));
            }
        }
        if !self.states.is_empty() {
            parts.push(format!("states=[{}]", self.states.join(",")));
        }
        if let Some(cc) = self.children_count {
            parts.push(format!("children={cc}"));
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join("; "))
        }
    }
}

fn value_as_opt_string(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        _ => None,
    }
}

fn extract_sorted_string_array(obj: &serde_json::Map<String, Value>, key: &str) -> Vec<String> {
    let mut items: Vec<String> = match obj.get(key).and_then(Value::as_array) {
        Some(arr) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(ToString::to_string)
            .collect(),
        None => Vec::new(),
    };
    items.sort();
    items.dedup();
    items
}

fn sanitize_segment(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() <= 48 {
        trimmed.replace(['/', '[', ']'], "_")
    } else {
        let clipped: String = trimmed.chars().take(48).collect();
        clipped.replace(['/', '[', ']'], "_")
    }
}

fn flatten_node(
    node: &Value,
    parent_path: &str,
    sibling_label: &str,
    out: &mut BTreeMap<String, NodeSignature>,
) {
    let Some(obj) = node.as_object() else {
        return;
    };
    let role = obj
        .get("role")
        .and_then(Value::as_str)
        .unwrap_or("node")
        .to_string();
    let name = value_as_opt_string(obj.get("name").or_else(|| obj.get("title")))
        .filter(|s| !s.trim().is_empty());
    let value = value_as_opt_string(obj.get("value"));
    let states = extract_sorted_string_array(obj, "states");
    let available_actions = extract_sorted_string_array(obj, "available_actions");
    let children_count = obj.get("children_count").and_then(Value::as_u64);
    let ref_id = obj
        .get("ref_id")
        .or_else(|| obj.get("ref"))
        .and_then(Value::as_str)
        .map(ToString::to_string);

    let path = if parent_path.is_empty() {
        sibling_label.to_string()
    } else {
        format!("{parent_path}/{sibling_label}")
    };

    out.insert(
        path.clone(),
        NodeSignature {
            role,
            name,
            value,
            states,
            available_actions,
            children_count,
            ref_id,
        },
    );

    if let Some(children) = obj.get("children").and_then(Value::as_array) {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for child in children {
            let base = child_base_label(child);
            let idx = counts.entry(base.clone()).or_insert(0);
            let label = if *idx == 0 {
                base
            } else {
                format!("{base}#{}", *idx)
            };
            *idx = idx.saturating_add(1);
            flatten_node(child, &path, &label, out);
        }
    }
}

fn child_base_label(node: &Value) -> String {
    let Some(obj) = node.as_object() else {
        return "node".to_string();
    };
    let role = obj.get("role").and_then(Value::as_str).unwrap_or("node");
    let name = value_as_opt_string(obj.get("name").or_else(|| obj.get("title")))
        .filter(|s| !s.trim().is_empty());
    match name {
        Some(n) => format!("{role}[{}]", sanitize_segment(&n)),
        None => role.to_string(),
    }
}

fn flatten_tree(tree: &Value) -> BTreeMap<String, NodeSignature> {
    let mut map = BTreeMap::new();
    if tree.is_null() {
        return map;
    }
    let root_label = child_base_label(tree);
    flatten_node(tree, "", &root_label, &mut map);
    map
}

/// Computes an incremental accessibility tree diff between `baseline` and `current`.
pub fn compute_tree_diff(
    baseline_snapshot_id: &str,
    baseline_tree: &Value,
    current_snapshot_id: &str,
    current_tree: &Value,
) -> ComputerTreeDiff {
    let before = flatten_tree(baseline_tree);
    let after = flatten_tree(current_tree);

    let mut added_count: u32 = 0;
    let mut removed_count: u32 = 0;
    let mut modified_count: u32 = 0;
    let mut unchanged_count: u32 = 0;
    let mut changes: Vec<ComputerTreeDiffEntry> = Vec::new();
    let mut truncated = false;

    for (path, cur) in &after {
        match before.get(path) {
            None => {
                added_count = added_count.saturating_add(1);
                if changes.len() < MAX_TREE_DIFF_ENTRIES {
                    changes.push(ComputerTreeDiffEntry {
                        kind: ComputerTreeDiffKind::Added,
                        path: path.clone(),
                        role: cur.role.clone(),
                        name: cur.name.clone(),
                        ref_id: cur.ref_id.clone(),
                        old_value: None,
                        new_value: cur.describe_state(),
                    });
                } else {
                    truncated = true;
                }
            }
            Some(prev) => {
                if prev.semantically_equal(cur) {
                    unchanged_count = unchanged_count.saturating_add(1);
                } else {
                    modified_count = modified_count.saturating_add(1);
                    if changes.len() < MAX_TREE_DIFF_ENTRIES {
                        changes.push(ComputerTreeDiffEntry {
                            kind: ComputerTreeDiffKind::Modified,
                            path: path.clone(),
                            role: cur.role.clone(),
                            name: cur.name.clone(),
                            ref_id: cur.ref_id.clone(),
                            old_value: prev.describe_state(),
                            new_value: cur.describe_state(),
                        });
                    } else {
                        truncated = true;
                    }
                }
            }
        }
    }

    for (path, prev) in &before {
        if !after.contains_key(path) {
            removed_count = removed_count.saturating_add(1);
            if changes.len() < MAX_TREE_DIFF_ENTRIES {
                changes.push(ComputerTreeDiffEntry {
                    kind: ComputerTreeDiffKind::Removed,
                    path: path.clone(),
                    role: prev.role.clone(),
                    name: prev.name.clone(),
                    ref_id: None,
                    old_value: prev.describe_state(),
                    new_value: None,
                });
            } else {
                truncated = true;
            }
        }
    }

    let changed = added_count > 0 || removed_count > 0 || modified_count > 0;
    let summary = if !changed {
        format!("no change ({unchanged_count} nodes)")
    } else if truncated {
        format!(
            "+{added_count} ~{modified_count} -{removed_count} ({unchanged_count} unchanged; truncated to {MAX_TREE_DIFF_ENTRIES} entries)"
        )
    } else {
        format!("+{added_count} ~{modified_count} -{removed_count} ({unchanged_count} unchanged)")
    };

    ComputerTreeDiff {
        baseline_snapshot_id: baseline_snapshot_id.to_string(),
        current_snapshot_id: current_snapshot_id.to_string(),
        changed,
        added_count,
        removed_count,
        modified_count,
        unchanged_count,
        truncated,
        summary,
        changes,
    }
}

/// Extracts overlay surface names reported in `cua-driver` action `evidence` (`window_change`)
/// or `surfaces` metadata (e.g., `menu`, `sheet`, `alert`, `popover`, `dialog`).
pub fn extract_opened_surfaces(data: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(surfaces) = data.get("surfaces").and_then(Value::as_array) {
        for item in surfaces {
            if let Some(s) = item.as_str() {
                if !s.trim().is_empty() {
                    out.push(s.trim().to_string());
                }
            } else if let Some(obj) = item.as_object() {
                let label = obj
                    .get("surface")
                    .or_else(|| obj.get("kind"))
                    .or_else(|| obj.get("type"))
                    .or_else(|| obj.get("name"))
                    .and_then(Value::as_str);
                if let Some(s) = label.filter(|v| !v.trim().is_empty()) {
                    out.push(s.trim().to_string());
                }
            }
        }
    }
    if let Some(evidence) = data.get("evidence").and_then(Value::as_array) {
        for item in evidence {
            if item.get("kind").and_then(Value::as_str) == Some("window_change") {
                let detail = item
                    .get("detail")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("window_change");
                out.push(detail.to_string());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn diff_ignores_ephemeral_snapshot_ref_ids_when_ui_is_unchanged() {
        let t1 = json!({
            "role": "window",
            "name": "Calculator",
            "children": [
                { "role": "button", "name": "1", "ref_id": "@s111:e1", "states": ["enabled"] },
                { "role": "statictext", "name": "Display", "value": "0" }
            ]
        });
        let t2 = json!({
            "role": "window",
            "name": "Calculator",
            "children": [
                { "role": "button", "name": "1", "ref_id": "@s222:e9", "states": ["enabled"] },
                { "role": "statictext", "name": "Display", "value": "0" }
            ]
        });

        let diff = compute_tree_diff("s111", &t1, "s222", &t2);
        assert!(
            !diff.changed,
            "different ref_ids on identical UI must not count as change"
        );
        assert_eq!(diff.added_count, 0);
        assert_eq!(diff.removed_count, 0);
        assert_eq!(diff.modified_count, 0);
        assert_eq!(diff.unchanged_count, 3);
        assert!(diff.changes.is_empty());
    }

    #[test]
    fn diff_detects_added_modified_and_removed_nodes_with_fresh_refs() {
        let before = json!({
            "role": "window",
            "name": "Notes",
            "children": [
                { "role": "textfield", "name": "Body", "value": "Hello", "ref_id": "@s1:e1" },
                { "role": "button", "name": "OldAction", "ref_id": "@s1:e2" }
            ]
        });
        let after = json!({
            "role": "window",
            "name": "Notes",
            "children": [
                { "role": "textfield", "name": "Body", "value": "Hello world", "ref_id": "@s2:e1" },
                { "role": "button", "name": "SavedBadge", "ref_id": "@s2:e3" }
            ]
        });

        let diff = compute_tree_diff("s1", &before, "s2", &after);
        assert!(diff.changed);
        assert_eq!(diff.added_count, 1);
        assert_eq!(diff.modified_count, 1);
        assert_eq!(diff.removed_count, 1);
        assert_eq!(diff.unchanged_count, 1);
        assert!(diff.changes.iter().any(|c| {
            c.kind == ComputerTreeDiffKind::Modified
                && c.ref_id.as_deref() == Some("@s2:e1")
                && c.old_value.as_deref() == Some("value=Hello")
                && c.new_value.as_deref() == Some("value=Hello world")
        }));
        assert!(diff.changes.iter().any(|c| {
            c.kind == ComputerTreeDiffKind::Added && c.ref_id.as_deref() == Some("@s2:e3")
        }));
        assert!(diff.changes.iter().any(|c| {
            c.kind == ComputerTreeDiffKind::Removed && c.name.as_deref() == Some("OldAction")
        }));
    }

    #[test]
    fn diff_disambiguates_identical_sibling_twins_and_bounds_large_changes() {
        let mut children_after = Vec::new();
        for i in 0..80 {
            children_after.push(json!({
                "role": "button",
                "name": "Row",
                "value": format!("v{i}"),
                "ref_id": format!("@s2:e{i}")
            }));
        }
        let before = json!({ "role": "window", "name": "List", "children": [] });
        let after = json!({ "role": "window", "name": "List", "children": children_after });

        let diff = compute_tree_diff("s1", &before, "s2", &after);
        assert!(diff.changed);
        assert_eq!(diff.added_count, 80);
        assert!(diff.truncated);
        assert_eq!(diff.changes.len(), MAX_TREE_DIFF_ENTRIES);
    }

    #[test]
    fn extract_opened_surfaces_handles_string_and_object_arrays() {
        let data = json!({
            "surfaces": ["menu", { "surface": "sheet" }, { "kind": "alert" }, "menu"]
        });
        assert_eq!(
            extract_opened_surfaces(&data),
            vec!["alert", "menu", "sheet"]
        );
        assert!(extract_opened_surfaces(&json!({})).is_empty());
    }
}
