//! Command declarations, tasks domain: todos, work tasks, agent roles and background tasks.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "tasks";
    direct "list_agent_roles", ListAgentRoles {} => |ctx| ctx.list_agent_roles()?;
    direct "save_custom_role", SaveCustomRole { role } => |ctx| ctx.save_custom_role(role)?;
    direct "delete_custom_role", DeleteCustomRole { role_id } => |ctx| ctx.delete_custom_role(&role_id)?;
    direct "list_todos", ListTodos { include_done, tag } => |ctx| {
        let inc = match include_done {
            Some(v) => v,
            None => true,
        };
        ctx.list_todos(inc, tag.as_deref())?
    };
    direct "save_todo", SaveTodo { todo } => |ctx| ctx.save_todo(todo)?;
    direct "delete_todo", DeleteTodo { todo_id } => |ctx| ctx.delete_todo(&todo_id)?;
    direct "list_work_tasks", ListWorkTasks { status, assigned_role, tag } => |ctx| ctx.list_work_tasks(status, assigned_role.as_deref(), tag.as_deref())?;
    direct "save_work_task", SaveWorkTask { task } => |ctx| ctx.save_work_task(task)?;
    direct "delete_work_task", DeleteWorkTask { task_id } => |ctx| ctx.delete_work_task(&task_id)?;
    direct "list_background_tasks", ListBackgroundTasks {} => |ctx| ctx.list_background_tasks()?;
    direct "cancel_background_task", CancelBackgroundTask { task_id } => |ctx| ctx.cancel_background_task(&task_id).await?;
}
