//! Command declarations, ssh domain: SSH profiles, connections, port forwards, remote commands and remote files.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "ssh";
    direct "list_ssh_config_aliases", ListSshConfigAliases {} => |ctx| ctx.list_ssh_config_aliases()?;
    direct "list_ssh_profiles", ListSshProfiles {} => |ctx| ctx.list_ssh_profiles().await?;
    direct "save_ssh_profile", SaveSshProfile { profile } => |ctx, sink| ctx.save_ssh_profile(&profile, sink.as_ref()).await?;
    direct "delete_ssh_profile", DeleteSshProfile { profile_id } => |ctx| ctx.delete_ssh_profile(&profile_id)?;
    direct "connect_ssh_profile", ConnectSshProfile { profile_id, read_only_mode } => |ctx, sink| {
        let ro = match read_only_mode {
            Some(v) => v,
            None => true,
        };
        ctx.connect_ssh_profile(&profile_id, ro, sink.as_ref()).await?
    };
    direct "disconnect_ssh_profile", DisconnectSshProfile { profile_id } => |ctx, sink| ctx.disconnect_ssh_profile(&profile_id, sink.as_ref()).await?;
    direct "add_ssh_port_forward", AddSshPortForward { profile_id, local_port, remote_port } => |ctx, sink| ctx.add_ssh_port_forward(&profile_id, local_port, remote_port, sink.as_ref()).await?;
    direct "cancel_ssh_port_forward", CancelSshPortForward { profile_id, local_port, remote_port } => |ctx, sink| ctx.cancel_ssh_port_forward(&profile_id, local_port, remote_port, sink.as_ref()).await?;
    direct "execute_ssh_command", ExecuteSshCommand { req } => |ctx, sink| ctx.execute_ssh_command(req, sink.as_ref()).await?;
    direct "bind_conversation_ssh", BindConversationSsh { conversation_id, profile_id } => |ctx| ctx.bind_conversation_ssh(&conversation_id, profile_id.as_deref()).await?;
    direct "set_ssh_remote_dir", SetSshRemoteDir { profile_id, remote_dir } => |ctx, sink| ctx.set_ssh_remote_dir(&profile_id, remote_dir.as_deref(), sink.as_ref()).await?;
    direct "list_ssh_remote_dir", ListSshRemoteDir { profile_id, path } => |ctx| ctx.ssh.list_remote_dir(&profile_id, path.as_deref()).await?;
    direct "read_ssh_remote_file", ReadSshRemoteFile { profile_id, path } => |ctx| ctx.ssh.read_remote_file(&profile_id, &path).await?;
}
