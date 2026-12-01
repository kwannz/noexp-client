import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Check,
  CheckSquare,
  GitBranch,
  ListChecks,
  Pencil,
  Plus,
  RefreshCw,
  Sparkles,
  Square,
  Trash2,
  X,
} from "lucide-react";
import type {
  TodoPriority,
  WorkTaskItem,
  WorkTaskStatus,
} from "@/core/bindings";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button, Drawer } from "@/ui/primitives";
import {
  ASSIGNABLE_ROLE_IDS,
  buildWorkTaskTree,
  collectTagsFromItems,
  computeTodoProgress,
  createBlankWorkTask,
  filterTodos,
  filterWorkTaskTree,
  normalizeTaskTag,
  TODO_PRIORITIES,
  WORK_TASK_STATUSES,
  wouldCreateTaskCycle,
  type WorkTaskTreeNode,
} from "@/features/tasks/taskLogic";
import { useTasksStore } from "@/features/tasks/store";

export interface TasksDrawerProps {
  open: boolean;
  onClose: () => void;
  embedded?: boolean;
  onInspectRun?: (runId: string) => void;
}

function priorityVariant(
  p: TodoPriority,
): "danger" | "warm" | "cool" | "neutral" {
  switch (p) {
    case "urgent":
      return "danger";
    case "high":
      return "warm";
    case "medium":
      return "cool";
    case "low":
      return "neutral";
  }
}

function statusVariant(
  st: WorkTaskStatus,
): "emerald" | "cool" | "warm" | "danger" | "neutral" {
  switch (st) {
    case "done":
      return "emerald";
    case "review":
      return "warm";
    case "in_progress":
      return "cool";
    case "blocked":
      return "danger";
    case "todo":
      return "neutral";
  }
}

function TaskTreeBranch({
  node,
  skillsWithChecklist,
  onStatusChange,
  onEdit,
  onAddSubtask,
  onSplitFromSkill,
  onDelete,
  onInspectRun,
}: {
  node: WorkTaskTreeNode;
  skillsWithChecklist: ReadonlyArray<{ id: string; title: string }>;
  onStatusChange: (task: WorkTaskItem, status: WorkTaskStatus) => void;
  onEdit: (task: WorkTaskItem) => void;
  onAddSubtask: (parentId: string) => void;
  onSplitFromSkill: (task: WorkTaskItem, skillId: string) => void;
  onDelete: (taskId: string) => void;
  onInspectRun?: (runId: string) => void;
}) {
  const { t: t3 } = useI18n();
  const [showSkillSplit, setShowSkillSplit] = useState(false);
  const { task } = node;

  return (
    <div
      data-task-id={task.id}
      className={
        node.depth > 0 ? "mt-2 ml-4 border-l border-hairline pl-3" : ""
      }
    >
      <div className="rounded-xl border border-hairline bg-surface p-3 text-xs space-y-2">
        <div className="flex items-start justify-between gap-2">
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-1.5">
              {node.depth > 0 && (
                <GitBranch className="h-3 w-3 text-accent-cool shrink-0" />
              )}
              <span className="font-semibold text-ink-primary break-words">
                {task.title}
              </span>
              <Badge variant={statusVariant(task.status)}>
                {t3(`tasks.status.${task.status}` as TranslationKey)}
              </Badge>
              {task.assignedRole && (
                <Badge variant="cool">{task.assignedRole}</Badge>
              )}
            </div>
            {task.description && (
              <p className="mt-1 text-ink-secondary">{task.description}</p>
            )}
          </div>
          <span className="shrink-0 font-mono text-[11px] font-semibold tabular-nums text-ink-primary">
            {node.computedProgressPct}%
          </span>
        </div>

        {/* Progress Bar */}
        <div className="h-1.5 w-full overflow-hidden rounded-full bg-subtle">
          <div
            className="h-full bg-accent-emerald transition-all"
            style={{ width: `${node.computedProgressPct}%` }}
          />
        </div>

        {/* Criteria, Evidence & Tags */}
        <div className="flex flex-wrap items-center gap-1.5 text-[10.5px] text-ink-muted">
          {task.acceptanceCriteria.length > 0 && (
            <Badge variant="neutral">
              <ListChecks className="h-2.5 w-2.5" />
              {t3("tasks.criteriaCount", {
                count: task.acceptanceCriteria.length,
              })}
            </Badge>
          )}
          {task.evidenceRefs.length > 0 && (
            <Badge variant="emerald">
              {t3("tasks.evidenceCount", { count: task.evidenceRefs.length })}
            </Badge>
          )}
          {task.tags.map((tag) => (
            <Badge key={tag} variant="neutral">
              #{tag}
            </Badge>
          ))}
        </div>

        {/* Actions */}
        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-hairline pt-2">
          <div className="flex flex-wrap items-center gap-1.5">
            <select
              aria-label={task.title}
              value={task.status}
              onChange={(e) =>
                onStatusChange(task, e.target.value as WorkTaskStatus)
              }
              className="h-6 rounded-md border border-hairline bg-elevated px-1.5 text-[10.5px] text-ink-primary focus:border-accent-warm focus:outline-none"
            >
              {WORK_TASK_STATUSES.map((st) => (
                <option key={st} value={st}>
                  {t3(`tasks.status.${st}` as TranslationKey)}
                </option>
              ))}
            </select>

            <Button
              size="xs"
              variant="ghost"
              onClick={() => onAddSubtask(task.id)}
            >
              <Plus className="h-3 w-3" />
              {t3("tasks.addSubtask")}
            </Button>

            {skillsWithChecklist.length > 0 && (
              <Button
                size="xs"
                variant="ghost"
                onClick={() => setShowSkillSplit((v) => !v)}
              >
                <Sparkles className="h-3 w-3 text-accent-warm" />
                {t3("tasks.fromSkillChecklist")}
              </Button>
            )}
          </div>

          <div className="flex items-center gap-1">
            {task.linkedRunId && onInspectRun && (
              <button
                type="button"
                onClick={() => onInspectRun(task.linkedRunId!)}
                className="font-mono text-[10.5px] text-accent-cool hover:underline px-1"
              >
                {t3("tasks.inspectRun")}
              </button>
            )}
            <Button size="xs" variant="ghost" onClick={() => onEdit(task)}>
              <Pencil className="h-3 w-3" />
            </Button>
            <Button
              size="xs"
              variant="ghost"
              onClick={() => onDelete(task.id)}
            >
              <Trash2 className="h-3 w-3 text-accent-rose" />
            </Button>
          </div>
        </div>

        {showSkillSplit && (
          <div className="flex items-center gap-1.5 rounded-lg border border-hairline bg-subtle/50 p-2">
            <select
              defaultValue=""
              onChange={(e) => {
                if (e.target.value) {
                  onSplitFromSkill(task, e.target.value);
                  setShowSkillSplit(false);
                }
              }}
              className="h-7 flex-1 rounded-md border border-hairline bg-surface px-2 text-[11px] text-ink-primary"
            >
              <option value="" disabled>
                {t3("tasks.selectSkillPlaceholder")}
              </option>
              {skillsWithChecklist.map((sk) => (
                <option key={sk.id} value={sk.id}>
                  {sk.title}
                </option>
              ))}
            </select>
            <Button
              size="xs"
              variant="ghost"
              onClick={() => setShowSkillSplit(false)}
            >
              <X className="h-3 w-3" />
            </Button>
          </div>
        )}
      </div>

      {node.children.map((child) => (
        <TaskTreeBranch
          key={child.task.id}
          node={child}
          skillsWithChecklist={skillsWithChecklist}
          onStatusChange={onStatusChange}
          onEdit={onEdit}
          onAddSubtask={onAddSubtask}
          onSplitFromSkill={onSplitFromSkill}
          onDelete={onDelete}
          onInspectRun={onInspectRun}
        />
      ))}
    </div>
  );
}

export function TasksDrawer({
  open,
  onClose,
  embedded = false,
  onInspectRun,
}: TasksDrawerProps) {
  const { t: t3 } = useI18n();
  const {
    activeTab,
    todos,
    workTasks,
    skills,
    loading,
    saving,
    error,
    notice,
    includeDone,
    todoTagFilter,
    workTaskStatusFilter,
    workTaskRoleFilter,
    workTaskTagFilter,
    clearFeedback,
    setActiveTab,
    setIncludeDone,
    setTodoTagFilter,
    setWorkTaskStatusFilter,
    setWorkTaskRoleFilter,
    setWorkTaskTagFilter,
    refresh,
    addTodo,
    toggleTodoDone,
    deleteTodo,
    saveWorkTask,
    updateWorkTaskStatus,
    deleteWorkTask,
    createSubtasksFromSkill,
  } = useTasksStore();

  useEffect(() => {
    if (open) {
      clearFeedback();
      void refresh();
    }
  }, [open, clearFeedback, refresh]);

  // Todo quick-add form state
  const [todoTitle, setTodoTitle] = useState("");
  const [todoPriority, setTodoPriority] = useState<TodoPriority>("medium");
  const [todoTagInput, setTodoTagInput] = useState("");

  // Task create/edit state
  const [editingTask, setEditingTask] = useState<WorkTaskItem | null>(null);
  const [criteriaText, setCriteriaText] = useState("");
  const [evidenceText, setEvidenceText] = useState("");
  const [taskTagInput, setTaskTagInput] = useState("");
  const [formError, setFormError] = useState<string | null>(null);

  const todoProgress = useMemo(() => computeTodoProgress(todos), [todos]);
  const allTodoTags = useMemo(() => collectTagsFromItems(todos), [todos]);
  const visibleTodos = useMemo(
    () =>
      filterTodos(todos, {
        includeDone,
        tag: todoTagFilter,
      }),
    [todos, includeDone, todoTagFilter],
  );

  const allTaskTags = useMemo(() => collectTagsFromItems(workTasks), [workTasks]);
  const fullTaskTree = useMemo(() => buildWorkTaskTree(workTasks), [workTasks]);
  const visibleTaskTree = useMemo(
    () =>
      filterWorkTaskTree(fullTaskTree, {
        status: workTaskStatusFilter,
        role: workTaskRoleFilter,
        tag: workTaskTagFilter,
      }),
    [fullTaskTree, workTaskStatusFilter, workTaskRoleFilter, workTaskTagFilter],
  );

  const skillsWithChecklist = useMemo(
    () => skills.filter((s) => s.checklist.length > 0),
    [skills],
  );

  const handleAddTodo = async () => {
    if (!todoTitle.trim()) return;
    const tags = todoTagInput
      .split(",")
      .map(normalizeTaskTag)
      .filter((t): t is string => t !== null);
    const created = await addTodo(todoTitle, todoPriority, tags);
    if (created) {
      setTodoTitle("");
      setTodoTagInput("");
    }
  };

  const openTaskEditor = (task: WorkTaskItem) => {
    setEditingTask({ ...task, tags: [...task.tags] });
    setCriteriaText(task.acceptanceCriteria.join("\n"));
    setEvidenceText(task.evidenceRefs.join(", "));
    setTaskTagInput("");
    setFormError(null);
  };

  const handleAddTaskTag = () => {
    if (!editingTask) return;
    const norm = normalizeTaskTag(taskTagInput);
    if (!norm) return;
    if (!editingTask.tags.includes(norm)) {
      setEditingTask({ ...editingTask, tags: [...editingTask.tags, norm] });
    }
    setTaskTagInput("");
  };

  const handleSaveTask = async () => {
    if (!editingTask) return;
    if (!editingTask.title.trim()) {
      setFormError("Task title is required");
      return;
    }
    if (wouldCreateTaskCycle(workTasks, editingTask.id, editingTask.parentId)) {
      setFormError(t3("tasks.cycleError"));
      return;
    }
    const saved = await saveWorkTask({
      ...editingTask,
      title: editingTask.title.trim(),
      description: editingTask.description.trim(),
      acceptanceCriteria: criteriaText
        .split("\n")
        .map((l) => l.trim())
        .filter(Boolean),
      evidenceRefs: evidenceText
        .split(",")
        .map((l) => l.trim())
        .filter(Boolean),
    });
    if (saved) {
      setEditingTask(null);
      setFormError(null);
    }
  };

  const noticeText = notice
    ? notice === "saved"
      ? t3("tasks.savedNotice")
      : notice.startsWith("subtasks:")
        ? t3("tasks.subtasksCreated", {
            count: Number(notice.split(":")[1] ?? 0),
          })
        : null
    : null;

  const body = (
    <div className="flex flex-col gap-3.5">
        {/* Top Tabs */}
        <div className="flex items-center justify-between gap-2 border-b border-hairline pb-2.5">
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={() => setActiveTab("todos")}
              className={`rounded-lg border px-3 py-1.5 text-xs font-medium transition-colors ${
                activeTab === "todos"
                  ? "border-accent-warm/40 bg-[var(--accent-warm-soft)] text-accent-warm"
                  : "border-transparent text-ink-secondary hover:bg-subtle hover:text-ink-primary"
              }`}
            >
              {t3("tasks.tabTodos", {
                done: todoProgress.done,
                total: todoProgress.total,
              })}
            </button>
            <button
              type="button"
              onClick={() => setActiveTab("work_tasks")}
              className={`rounded-lg border px-3 py-1.5 text-xs font-medium transition-colors ${
                activeTab === "work_tasks"
                  ? "border-accent-warm/40 bg-[var(--accent-warm-soft)] text-accent-warm"
                  : "border-transparent text-ink-secondary hover:bg-subtle hover:text-ink-primary"
              }`}
            >
              {t3("tasks.tabTasks", { count: workTasks.length })}
            </button>
          </div>
          <Button
            size="xs"
            variant="outline"
            disabled={loading}
            onClick={() => void refresh()}
          >
            <RefreshCw
              className={loading ? "h-3 w-3 animate-spin" : "h-3 w-3"}
            />
            {t3("tasks.refresh")}
          </Button>
        </div>

        {noticeText && (
          <div
            role="status"
            className="flex items-center gap-2 rounded-xl border border-accent-emerald/35 bg-[var(--accent-emerald-soft)] px-3 py-2 text-xs text-accent-emerald"
          >
            <Check className="h-3.5 w-3.5 shrink-0" />
            <span>{noticeText}</span>
          </div>
        )}

        {(error || formError) && (
          <div
            role="alert"
            className="flex items-start gap-2 rounded-xl border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-3 py-2 text-xs text-accent-rose"
          >
            <AlertTriangle className="h-3.5 w-3.5 mt-0.5 shrink-0" />
            <span>{formError ?? error}</span>
          </div>
        )}

        {activeTab === "todos" ? (
          <div className="space-y-3">
            {/* Quick-Add Todo */}
            <div className="rounded-xl border border-hairline bg-subtle/40 p-2.5 space-y-2">
              <div className="flex items-center gap-1.5">
                <input
                  type="text"
                  value={todoTitle}
                  onChange={(e) => setTodoTitle(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && !isImeComposing(e)) {
                      e.preventDefault();
                      void handleAddTodo();
                    }
                  }}
                  placeholder={t3("tasks.todoPlaceholder")}
                  className="h-8 flex-1 rounded-lg border border-hairline bg-surface px-2.5 text-xs text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none"
                />
                <select
                  value={todoPriority}
                  onChange={(e) =>
                    setTodoPriority(e.target.value as TodoPriority)
                  }
                  className="h-8 rounded-lg border border-hairline bg-surface px-2 text-xs text-ink-primary"
                >
                  {TODO_PRIORITIES.map((p) => (
                    <option key={p} value={p}>
                      {t3(`tasks.priority.${p}` as TranslationKey)}
                    </option>
                  ))}
                </select>
                <Button
                  size="sm"
                  variant="accent"
                  disabled={saving || !todoTitle.trim()}
                  onClick={() => void handleAddTodo()}
                >
                  <Plus className="h-3 w-3" />
                  {t3("tasks.todoAdd")}
                </Button>
              </div>
              <div className="flex flex-wrap items-center justify-between gap-2">
                <input
                  type="text"
                  value={todoTagInput}
                  onChange={(e) => setTodoTagInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && !isImeComposing(e)) {
                      e.preventDefault();
                      void handleAddTodo();
                    }
                  }}
                  placeholder={t3("tasks.fieldTagPlaceholder")}
                  className="h-6 w-44 rounded-md border border-hairline bg-surface px-2 text-[11px] text-ink-primary placeholder:text-ink-muted"
                />
                <label className="inline-flex items-center gap-1.5 text-[11px] text-ink-secondary cursor-pointer">
                  <input
                    type="checkbox"
                    checked={includeDone}
                    onChange={(e) => setIncludeDone(e.target.checked)}
                  />
                  <span>{t3("tasks.todoShowDone")}</span>
                </label>
              </div>
            </div>

            {todos.length > 0 && (
              <div className="space-y-1">
                <div className="flex items-center justify-between text-[11px] text-ink-muted">
                  <span>{t3("tasks.todoProgress", todoProgress)}</span>
                </div>
                <div className="h-1.5 w-full overflow-hidden rounded-full bg-subtle">
                  <div
                    className="h-full bg-accent-emerald transition-all"
                    style={{ width: `${todoProgress.pct}%` }}
                  />
                </div>
              </div>
            )}

            {allTodoTags.length > 0 && (
              <div className="flex flex-wrap gap-1">
                {allTodoTags.map((tag) => (
                  <button
                    key={tag}
                    type="button"
                    onClick={() =>
                      setTodoTagFilter(todoTagFilter === tag ? null : tag)
                    }
                    className={`rounded-md border px-1.5 py-0.5 font-mono text-[10.5px] ${
                      todoTagFilter === tag
                        ? "border-accent-cool/50 bg-[var(--accent-cool-soft)] text-accent-cool"
                        : "border-hairline bg-surface text-ink-muted"
                    }`}
                  >
                    #{tag}
                  </button>
                ))}
              </div>
            )}

            {visibleTodos.length === 0 ? (
              <div className="rounded-xl border border-dashed border-hairline py-8 text-center text-xs text-ink-muted">
                {t3("tasks.todoEmpty")}
              </div>
            ) : (
              <ul className="space-y-1.5">
                {visibleTodos.map((item) => (
                  <li
                    key={item.id}
                    data-todo-id={item.id}
                    className="flex items-center justify-between gap-2 rounded-xl border border-hairline bg-surface px-3 py-2 text-xs"
                  >
                    <button
                      type="button"
                      onClick={() => void toggleTodoDone(item)}
                      className="flex items-center gap-2 min-w-0 flex-1 text-left"
                    >
                      {item.done ? (
                        <CheckSquare className="h-4 w-4 text-accent-emerald shrink-0" />
                      ) : (
                        <Square className="h-4 w-4 text-ink-muted shrink-0" />
                      )}
                      <span
                        className={
                          item.done
                            ? "line-through text-ink-muted truncate"
                            : "text-ink-primary truncate"
                        }
                      >
                        {item.title}
                      </span>
                    </button>
                    <div className="flex items-center gap-1.5 shrink-0">
                      <Badge variant={priorityVariant(item.priority)}>
                        {t3(`tasks.priority.${item.priority}` as TranslationKey)}
                      </Badge>
                      {item.tags.map((tag) => (
                        <Badge key={tag} variant="neutral">
                          #{tag}
                        </Badge>
                      ))}
                      <button
                        type="button"
                        onClick={() => void deleteTodo(item.id)}
                        aria-label={t3("tasks.delete")}
                        className="p-1 text-ink-muted hover:text-accent-rose"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </div>
        ) : (
          <div className="space-y-3">
            {/* TaskList Action & Filter Bar */}
            <div className="flex flex-wrap items-center justify-between gap-2">
              <Button
                size="xs"
                variant="accent"
                onClick={() => openTaskEditor(createBlankWorkTask(null))}
              >
                <Plus className="h-3 w-3" />
                {t3("tasks.newTask")}
              </Button>

              <div className="flex flex-wrap items-center gap-1.5">
                <select
                  value={workTaskStatusFilter}
                  onChange={(e) =>
                    setWorkTaskStatusFilter(
                      e.target.value as "all" | WorkTaskStatus,
                    )
                  }
                  className="h-7 rounded-lg border border-hairline bg-surface px-2 text-[11px] text-ink-primary"
                >
                  <option value="all">{t3("tasks.status.all")}</option>
                  {WORK_TASK_STATUSES.map((st) => (
                    <option key={st} value={st}>
                      {t3(`tasks.status.${st}` as TranslationKey)}
                    </option>
                  ))}
                </select>

                <select
                  value={workTaskRoleFilter}
                  onChange={(e) => setWorkTaskRoleFilter(e.target.value)}
                  className="h-7 rounded-lg border border-hairline bg-surface px-2 text-[11px] text-ink-primary"
                >
                  <option value="all">{t3("tasks.roleAll")}</option>
                  {ASSIGNABLE_ROLE_IDS.map((r) => (
                    <option key={r} value={r}>
                      {r}
                    </option>
                  ))}
                </select>
              </div>
            </div>

            {allTaskTags.length > 0 && (
              <div className="flex flex-wrap gap-1">
                {allTaskTags.map((tag) => (
                  <button
                    key={tag}
                    type="button"
                    onClick={() =>
                      setWorkTaskTagFilter(workTaskTagFilter === tag ? null : tag)
                    }
                    className={`rounded-md border px-1.5 py-0.5 font-mono text-[10.5px] ${
                      workTaskTagFilter === tag
                        ? "border-accent-cool/50 bg-[var(--accent-cool-soft)] text-accent-cool"
                        : "border-hairline bg-surface text-ink-muted"
                    }`}
                  >
                    #{tag}
                  </button>
                ))}
              </div>
            )}

            {editingTask ? (
              <div className="rounded-xl border border-accent-warm/35 bg-surface p-3.5 space-y-2.5 text-xs">
                <label className="block space-y-1">
                  <span className="text-ink-secondary">
                    {t3("tasks.fieldTitle")}
                  </span>
                  <input
                    type="text"
                    value={editingTask.title}
                    onChange={(e) =>
                      setEditingTask({ ...editingTask, title: e.target.value })
                    }
                    className="h-8 w-full rounded-lg border border-hairline bg-elevated px-2.5 text-xs text-ink-primary"
                  />
                </label>

                <label className="block space-y-1">
                  <span className="text-ink-secondary">
                    {t3("tasks.fieldDescription")}
                  </span>
                  <textarea
                    rows={2}
                    value={editingTask.description}
                    onChange={(e) =>
                      setEditingTask({
                        ...editingTask,
                        description: e.target.value,
                      })
                    }
                    className="w-full rounded-lg border border-hairline bg-elevated p-2 text-xs text-ink-primary"
                  />
                </label>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                  <label className="space-y-1">
                    <span className="text-ink-secondary">
                      {t3("tasks.fieldParent")}
                    </span>
                    <select
                      value={editingTask.parentId ?? ""}
                      onChange={(e) =>
                        setEditingTask({
                          ...editingTask,
                          parentId: e.target.value || null,
                        })
                      }
                      className="h-8 w-full rounded-lg border border-hairline bg-elevated px-2 text-xs text-ink-primary"
                    >
                      <option value="">{t3("tasks.fieldParentNone")}</option>
                      {workTasks
                        .filter(
                          (candidate) =>
                            candidate.id !== editingTask.id &&
                            !wouldCreateTaskCycle(
                              workTasks,
                              editingTask.id,
                              candidate.id,
                            ),
                        )
                        .map((candidate) => (
                          <option key={candidate.id} value={candidate.id}>
                            {candidate.title}
                          </option>
                        ))}
                    </select>
                  </label>

                  <label className="space-y-1">
                    <span className="text-ink-secondary">
                      {t3("tasks.fieldRole")}
                    </span>
                    <select
                      value={editingTask.assignedRole ?? ""}
                      onChange={(e) =>
                        setEditingTask({
                          ...editingTask,
                          assignedRole: e.target.value || null,
                        })
                      }
                      className="h-8 w-full rounded-lg border border-hairline bg-elevated px-2 text-xs text-ink-primary"
                    >
                      <option value="">{t3("tasks.roleNone")}</option>
                      {ASSIGNABLE_ROLE_IDS.map((r) => (
                        <option key={r} value={r}>
                          {r}
                        </option>
                      ))}
                    </select>
                  </label>
                </div>

                <label className="block space-y-1">
                  <span className="text-ink-secondary">
                    {t3("tasks.fieldCriteria")}
                  </span>
                  <textarea
                    rows={2}
                    value={criteriaText}
                    onChange={(e) => setCriteriaText(e.target.value)}
                    className="w-full rounded-lg border border-hairline bg-elevated p-2 text-xs text-ink-primary"
                  />
                </label>

                <label className="block space-y-1">
                  <span className="text-ink-secondary">
                    {t3("tasks.fieldEvidence")}
                  </span>
                  <input
                    type="text"
                    value={evidenceText}
                    onChange={(e) => setEvidenceText(e.target.value)}
                    className="h-8 w-full rounded-lg border border-hairline bg-elevated px-2.5 font-mono text-xs text-ink-primary"
                  />
                </label>

                <div className="space-y-1">
                  <span className="text-ink-secondary">
                    {t3("tasks.fieldTags")}
                  </span>
                  <div className="flex items-center gap-1.5">
                    <input
                      type="text"
                      value={taskTagInput}
                      onChange={(e) => setTaskTagInput(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" && !isImeComposing(e)) {
                          e.preventDefault();
                          handleAddTaskTag();
                        }
                      }}
                      placeholder={t3("tasks.fieldTagPlaceholder")}
                      className="h-7 flex-1 rounded-lg border border-hairline bg-elevated px-2 text-xs text-ink-primary"
                    />
                    <Button size="xs" variant="outline" onClick={handleAddTaskTag}>
                      <Plus className="h-3 w-3" />
                    </Button>
                  </div>
                  {editingTask.tags.length > 0 && (
                    <div className="flex flex-wrap gap-1 pt-1">
                      {editingTask.tags.map((tag) => (
                        <Badge key={tag} variant="neutral" className="gap-1">
                          <span>#{tag}</span>
                          <button
                            type="button"
                            onClick={() =>
                              setEditingTask({
                                ...editingTask,
                                tags: editingTask.tags.filter((x) => x !== tag),
                              })
                            }
                          >
                            <X className="h-2.5 w-2.5" />
                          </button>
                        </Badge>
                      ))}
                    </div>
                  )}
                </div>

                <div className="flex justify-end gap-1.5 pt-1">
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() => {
                      setEditingTask(null);
                      setFormError(null);
                    }}
                  >
                    {t3("tasks.cancel")}
                  </Button>
                  <Button
                    size="sm"
                    variant="accent"
                    disabled={saving}
                    onClick={() => void handleSaveTask()}
                  >
                    {t3("tasks.saveTask")}
                  </Button>
                </div>
              </div>
            ) : visibleTaskTree.length === 0 ? (
              <div className="rounded-xl border border-dashed border-hairline py-8 text-center text-xs text-ink-muted">
                {t3("tasks.emptyTasks")}
              </div>
            ) : (
              <div className="space-y-2.5">
                {visibleTaskTree.map((node) => (
                  <TaskTreeBranch
                    key={node.task.id}
                    node={node}
                    skillsWithChecklist={skillsWithChecklist}
                    onStatusChange={(t, st) => void updateWorkTaskStatus(t, st)}
                    onEdit={openTaskEditor}
                    onAddSubtask={(parentId) =>
                      openTaskEditor(createBlankWorkTask(parentId))
                    }
                    onSplitFromSkill={(parentTask, skillId) => {
                      const sk = skills.find((s) => s.id === skillId);
                      if (sk) void createSubtasksFromSkill(parentTask, sk);
                    }}
                    onDelete={(id) => void deleteWorkTask(id)}
                    onInspectRun={onInspectRun}
                  />
                ))}
              </div>
            )}
          </div>
        )}
    </div>
  );

  if (embedded) return body;

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={t3("tasks.title")}
      subtitle={t3("tasks.subtitle")}
      widthClass="w-full sm:w-[620px]"
    >
      {body}
    </Drawer>
  );
}
