//! 职责：定位旁支对话分叉前缀边界，提取仅属于当前对话的自有消息片段供模型压缩使用。
//! 边界与依赖：位于 `crates/core/src/context`（Layer 0），仅依赖 `kernel`。
//! 核心不变量/约束：继承自父对话的分叉前缀消息永远不进入当前会话的模型摘要输入。

use std::collections::HashMap;

use kernel::{AppError, AppResult, MessageNode, Store};

pub(crate) struct RunHistory<'a> {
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
        let (_, current) = path.split_at(prefix_len);
        Ok(Self { current })
    }
}

fn ancestors_through(store: &dyn Store, message_id: &str) -> AppResult<Vec<MessageNode>> {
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
