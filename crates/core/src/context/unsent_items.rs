//! CTX-ITEMS-01: the stored run items of history replies that a speaker's requests do not send,
//! and what that does to the count the budget and the compaction checks take.
//!
//! A reply's `token_count` includes its stored run items, and the gateway usage of the request
//! that wrote it (`Store::reported_context`) measured them too. Two kinds of reply are sent
//! without them: a reply of this speaker whose items alone pass the window (`CTX-023`), and, in
//! a group chat, another member's reply, which this speaker sees quoted as text. For both, the
//! text alone is counted and the usage that measured the items does not anchor the count.

use std::collections::HashSet;

use kernel::{
    estimate_message_tokens, message_token_count, MessageNode, MessageRole, ReportedContext,
    RunItemsByMessage,
};

/// The replies of a path whose run items this speaker's requests do not send.
#[derive(Debug, Clone, Default)]
pub(crate) struct UnsentRunItems {
    /// This speaker's replies whose items alone pass the window (`CTX-023`).
    left_out: Vec<String>,
    /// Other group members' replies, quoted to this speaker as text.
    quoted: Vec<String>,
    /// The reply the run writes. Its requests never carried the left-out items, so its usage
    /// stays a valid anchor for the check after the run.
    own_reply: String,
}

impl UnsentRunItems {
    pub(crate) fn new(left_out: Vec<String>, quoted: Vec<String>, own_reply: &str) -> Self {
        Self {
            left_out,
            quoted,
            own_reply: own_reply.to_owned(),
        }
    }

    /// This speaker's replies sent without their items because they alone pass the window.
    pub(crate) fn left_out(&self) -> &[String] {
        &self.left_out
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.left_out.is_empty() && self.quoted.is_empty()
    }

    fn is_unsent(&self, id: &str) -> bool {
        self.left_out.iter().any(|left| left == id) || self.quoted.iter().any(|q| q == id)
    }

    /// A copy of `nodes` in which every reply whose items are not sent counts its text only.
    pub(crate) fn text_only(&self, nodes: &[MessageNode]) -> Vec<MessageNode> {
        nodes
            .iter()
            .map(|node| {
                let mut node = node.clone();
                if self.is_unsent(&node.id) {
                    node.token_count = estimate_message_tokens(&node);
                }
                node
            })
            .collect()
    }

    /// The reported contexts of `path` that may anchor the count (pi `estimateContextTokens`).
    /// Left out: the usage of a quoted member reply, which measured that member's context with
    /// its items, and the usage of every reply from the first left-out one on, whose requests
    /// may have carried the left-out items (they were made while those still fit, under a model
    /// with a larger window), except the usage of the reply this run writes. The count then
    /// starts from an earlier anchor, or from the estimate, which counts those replies' text.
    pub(crate) fn anchors(
        &self,
        reported: Vec<ReportedContext>,
        path: &[MessageNode],
    ) -> Vec<ReportedContext> {
        if self.is_empty() {
            return reported;
        }
        let first_left_out = path
            .iter()
            .position(|node| self.left_out.contains(&node.id));
        let stale: HashSet<&str> = path
            .iter()
            .enumerate()
            .filter(|(index, node)| {
                self.quoted.contains(&node.id)
                    || first_left_out
                        .is_some_and(|first| *index >= first && node.id != self.own_reply)
            })
            .map(|(_, node)| node.id.as_str())
            .collect();
        reported
            .into_iter()
            .filter(|usage| !stale.contains(usage.message_id.as_str()))
            .collect()
    }
}

/// A reply's `token_count` includes its stored run items, compaction always keeps the newest
/// messages verbatim and writes summaries from reply text only (until CTX-SUM-01). A reply whose
/// items push it past the window on its own (a later model with a smaller window, a side chat
/// whose reference takes part of it) could then never be sent again, and
/// `validate_single_message_fits` would refuse every later request of the conversation. Such a
/// reply sends its text without its items: they are removed from `run_items` here, and the
/// caller tells the user (`CTX-023`) and counts the reply's text only
/// ([`UnsentRunItems::text_only`]). Returns the ids of those replies.
pub(crate) fn leave_out_run_items_that_do_not_fit(
    active_path: &[MessageNode],
    run_items: &mut RunItemsByMessage,
    fixed_overhead_tokens: u32,
    context_window: u32,
) -> Vec<String> {
    if context_window == 0 {
        return Vec::new();
    }
    let left_out: Vec<String> = active_path
        .iter()
        .filter(|node| {
            !node.muted_from_context
                && node.role == MessageRole::Assistant
                && run_items.contains_key(&node.id)
                && fixed_overhead_tokens.saturating_add(message_token_count(node)) > context_window
        })
        .map(|node| node.id.clone())
        .collect();
    for id in &left_out {
        run_items.remove(id);
    }
    left_out
}
