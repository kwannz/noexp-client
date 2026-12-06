//! Where a compaction cuts the effective context (CTX-SUM-01): retain the newest non-empty
//! message and its tool results, splitting the final turn when necessary.
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
//! (From `findCutPoint`, `findValidCutPoints` and `findTurnStartIndex` in
//! `packages/coding-agent/src/core/compaction/compaction.ts`.)
//!
//! A noexp run stores its tool calls and outputs with its reply (CTX-ITEMS-01), so a reply is one
//! entry that always keeps its own tool results. Legacy `Tool` messages are tool results: never a
//! cut point, never a turn start. Stored `System` messages are prompt state, not conversation.

use kernel::{message_token_count, ContextEntry, MessageRole};

/// pi `CutPointResult`, as indices into the entries the cut was looked for in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CutPoint {
    /// The first entry kept verbatim.
    pub(crate) first_kept: usize,
    /// When the cut falls inside a turn, the user message that started it: the entries from
    /// there to `first_kept` are summarised as that turn's prefix (pi `isSplitTurn`).
    pub(crate) split_turn_start: Option<usize>,
}

/// pi `isCutPointMessage`: a user message or an assistant reply, never a tool result.
fn is_cut_point(entry: &ContextEntry<'_>) -> bool {
    matches!(entry, ContextEntry::Message(node)
        if matches!(node.role, MessageRole::User | MessageRole::Assistant))
}

/// pi `isTurnStartMessage`: a user message starts a turn.
fn is_turn_start(entry: &ContextEntry<'_>) -> bool {
    matches!(entry, ContextEntry::Message(node) if node.role == MessageRole::User)
}

fn entry_tokens(entry: &ContextEntry<'_>) -> u32 {
    match entry {
        ContextEntry::Message(node) => message_token_count(node),
        ContextEntry::Summary(segment) => segment.compacted_tokens,
    }
}

/// Keeps the newest non-empty entry, cutting at a user message or assistant reply. Trailing
/// tool results stay with their preceding reply; with no cut point the whole range is kept.
pub(crate) fn find_cut_point(entries: &[ContextEntry<'_>], start: usize) -> CutPoint {
    let cut_points: Vec<usize> = (start..entries.len())
        .filter(|&idx| is_cut_point(&entries[idx]))
        .collect();
    let Some(&first_cut_point) = cut_points.first() else {
        return CutPoint {
            first_kept: start,
            split_turn_start: None,
        };
    };

    let cut = (start..entries.len())
        .rev()
        .find(|&idx| entry_tokens(&entries[idx]) > 0)
        .map_or(first_cut_point, |idx| {
            cut_points
                .iter()
                .copied()
                .find(|&candidate| candidate >= idx)
                .unwrap_or(cut_points[cut_points.len() - 1])
        });

    let split_turn_start = if is_turn_start(&entries[cut]) {
        None
    } else {
        (start..=cut)
            .rev()
            .find(|&idx| is_turn_start(&entries[idx]))
    };
    CutPoint {
        first_kept: cut,
        split_turn_start,
    }
}

#[cfg(test)]
mod tests {
    use super::{find_cut_point, CutPoint};
    use kernel::{ContextEntry, MessageNode, MessageRole};

    fn node(id: &str, role: MessageRole, tokens: u32) -> MessageNode {
        MessageNode {
            id: id.into(),
            conversation_id: "c".into(),
            parent_id: None,
            children_ids: Vec::new(),
            active_child_id: None,
            role,
            model: None,
            bot_id: None,
            content: String::new(),
            reasoning: None,
            reasoning_duration_ms: None,
            muted_from_context: false,
            token_count: tokens,
            attachments: Vec::new(),
            token_usage: None,
            created_at: String::new(),
        }
    }

    fn cut(nodes: &[MessageNode]) -> CutPoint {
        let entries: Vec<ContextEntry<'_>> = nodes.iter().map(ContextEntry::Message).collect();
        find_cut_point(&entries, 0)
    }

    #[test]
    fn a_cut_at_an_assistant_reply_splits_its_turn() {
        let nodes = [
            node("u1", MessageRole::User, 100),
            node("a1", MessageRole::Assistant, 100),
            node("u2", MessageRole::User, 100),
            node("a2", MessageRole::Assistant, 300),
        ];
        assert_eq!(
            cut(&nodes),
            CutPoint {
                first_kept: 3,
                split_turn_start: Some(2)
            }
        );
    }

    #[test]
    fn the_cut_never_lands_on_a_tool_result() {
        let nodes = [
            node("u1", MessageRole::User, 100),
            node("a1", MessageRole::Assistant, 100),
            node("t1", MessageRole::Tool, 500),
            node("u2", MessageRole::User, 10),
        ];
        let point = cut(&nodes);
        assert_eq!(point.first_kept, 3);
        assert_eq!(point.split_turn_start, None);
        // Nothing at or after the tool result but the last message: still never the tool result.
        let point = cut(&nodes[..3]);
        assert_eq!(point.first_kept, 1, "the call before the result is kept");
    }

    #[test]
    fn only_the_newest_message_stays() {
        let nodes = [
            node("u1", MessageRole::User, 100),
            node("a1", MessageRole::Assistant, 100),
            node("u2", MessageRole::User, 100),
        ];
        assert_eq!(cut(&nodes).first_kept, 2);
    }
}
