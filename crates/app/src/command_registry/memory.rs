//! Command declarations, memory domain: memory palaces and their entries.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "memory";
    direct "list_palaces", ListPalaces {} => |ctx| ctx.list_palaces()?;
    direct "save_palace", SavePalace { palace } => |ctx| ctx.save_palace(&palace)?;
    direct "delete_palace", DeletePalace { palace_id } => |ctx| ctx.delete_palace(&palace_id)?;
    direct "mount_palaces", MountPalaces { conversation_id, palace_ids } => |ctx| ctx.mount_palaces(&conversation_id, &palace_ids)?;
    direct "list_mounted_palaces", ListMountedPalaces { conversation_id } => |ctx| ctx.list_mounted_palaces(&conversation_id)?;
    direct "list_memories", ListMemories { palace_id, room, query, limit } => |ctx| ctx.list_memories(&palace_id, room.as_deref(), query.as_deref(), limit).await?;
    direct "remember_entry", RememberEntry { palace_id, room, content, conversation_id, message_id, source } => |ctx, sink| ctx.remember_entry(&palace_id, &room, &content, conversation_id, message_id, source, sink.as_ref()).await?;
    direct "delete_memory", DeleteMemory { palace_id, entry_id } => |ctx| ctx.delete_memory(&palace_id, &entry_id).await?;
    direct "export_palace", ExportPalace { palace_id } => |ctx| ctx.export_palace(&palace_id).await?;
    direct "import_palace", ImportPalace { palace_id, entries } => |ctx| ctx.import_palace(&palace_id, &entries).await?;
    direct "rebuild_palace_index", RebuildPalaceIndex { palace_id } => |ctx| ctx.rebuild_palace_index(&palace_id).await?;
}
