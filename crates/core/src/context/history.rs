use std::collections::HashMap;

use kernel::{AppError, AppResult, MessageNode, Store};

/// On a selected sibling branch only the shared fork ancestors are references.
/// Compaction and memory distillation process the side chat's own turns.
pub(crate) struct RunHistory<'a> {
    pub reference: &'a [MessageNode],
    pub current: &'a [MessageNode],
}

impl<'a> RunHistory<'a> {
    pub fn for_active_path(
        store: &dyn Store,
        reference_end_id: Option<&str>,
        path: &'a [MessageNode],
    ) -> AppResult<Self> {
        let prefix_len = match reference_end_id {
            None => 0,
            Some(end) => match path.iter().position(|node| node.id == end) {
                Some(index) => index + 1,
                None if path.is_empty() => 0,
                None => {
                    let original = ancestors_through(store, end)?;
                    let shared = path
                        .iter()
                        .zip(&original)
                        .take_while(|(active, copied)| active.id == copied.id)
                        .count();
                    if shared == 0 {
                        return Err(AppError::Storage(
                            "Side chat reference and selected branch have no common ancestor"
                                .into(),
                        ));
                    }
                    shared
                }
            },
        };
        let (reference, current) = path.split_at(prefix_len);
        Ok(Self { reference, current })
    }
}

/// A running reply stays on its own branch if the user selects another branch meanwhile.
pub(crate) fn history_before_reply(
    store: &dyn Store,
    active_path: &[MessageNode],
    assistant_message_id: &str,
) -> AppResult<Vec<MessageNode>> {
    if let Some(index) = active_path
        .iter()
        .position(|node| node.id == assistant_message_id)
    {
        return Ok(active_path[..index].to_vec());
    }
    let mut history = ancestors_through(store, assistant_message_id)?;
    history.truncate(history.len() - 1);
    Ok(history)
}

/// The messages from the conversation's root down to `message_id`, root first.
pub(crate) fn ancestors_through(
    store: &dyn Store,
    message_id: &str,
) -> AppResult<Vec<MessageNode>> {
    let target = store.get_message_node(message_id)?;
    let mut nodes: HashMap<String, MessageNode> = store
        .get_conversation_nodes(&target.conversation_id)?
        .into_iter()
        .map(|node| (node.id.clone(), node))
        .collect();
    let mut id = Some(target.id);
    let mut chain = Vec::new();
    while let Some(current) = id {
        let node = nodes
            .remove(&current)
            .ok_or_else(|| AppError::Storage("Broken or cyclic conversation ancestry".into()))?;
        id = node.parent_id.clone();
        chain.push(node);
    }
    chain.reverse();
    Ok(chain)
}
