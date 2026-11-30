//! Goal Phase 3 command dispatch: TodoList & Hierarchical Work TaskList.

use serde_json::Value;

use kernel::{AppResult, Command, TodoItem, WorkTaskItem, WorkTaskStatus};

use crate::wiring::AppContext;

impl AppContext {
    pub async fn try_dispatch_tasks(&self, cmd: Command) -> Result<AppResult<Value>, Command> {
        match cmd {
            Command::ListTodos { include_done, tag } => Ok(self
                .list_todos(include_done.unwrap_or(true), tag.as_deref())
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::SaveTodo { todo } => Ok(self
                .save_todo(todo)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::DeleteTodo { todo_id } => Ok(self
                .delete_todo(&todo_id)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ListWorkTasks {
                status,
                assigned_role,
                tag,
            } => Ok(self
                .list_work_tasks(status, assigned_role.as_deref(), tag.as_deref())
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::SaveWorkTask { task } => Ok(self
                .save_work_task(task)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::DeleteWorkTask { task_id } => Ok(self
                .delete_work_task(&task_id)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            other => Err(other),
        }
    }

    pub fn list_todos(&self, include_done: bool, tag: Option<&str>) -> AppResult<Vec<TodoItem>> {
        self.store.list_todos(include_done, tag)
    }

    pub fn save_todo(&self, todo: TodoItem) -> AppResult<TodoItem> {
        self.store.save_todo(&todo)
    }

    pub fn delete_todo(&self, todo_id: &str) -> AppResult<bool> {
        self.store.delete_todo(todo_id)
    }

    pub fn list_work_tasks(
        &self,
        status: Option<WorkTaskStatus>,
        assigned_role: Option<&str>,
        tag: Option<&str>,
    ) -> AppResult<Vec<WorkTaskItem>> {
        self.store.list_work_tasks(status, assigned_role, tag)
    }

    pub fn save_work_task(&self, task: WorkTaskItem) -> AppResult<WorkTaskItem> {
        self.store.save_work_task(&task)
    }

    pub fn delete_work_task(&self, task_id: &str) -> AppResult<bool> {
        self.store.delete_work_task(task_id)
    }
}
