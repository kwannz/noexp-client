/**
 * 职责：个人待办清单（TodoList）与层级工作任务树（WorkTaskTree）管理视图（支持独立抽屉与 `TasksHubDrawer` 嵌入页签）。
 * 边界与依赖：复用 `@/ui/EntityDrawer`、`TagListInput` 与 `@/ui/primitives`，数据源自 `@/core/skillsCatalog` 与 `./store`，零跨 `features/` 依赖。
 * 核心不变量/约束：零 `as` 类型断言；所有回车输入经 `isImeComposing` 守卫；父任务下拉自动过滤会造成环路的节点。
 */
import { useEffect, useMemo, useState } from "react";
import { CheckSquare, GitBranch, ListChecks, Pencil, Plus, Sparkles, Square, Trash2, X } from "lucide-react";
import type { TodoPriority, WorkTaskItem, WorkTaskStatus } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { EntityDrawer, TagListInput } from "@/ui/EntityDrawer";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button, Meter } from "@/ui/primitives";
import {
  ASSIGNABLE_ROLE_IDS,
  buildWorkTaskTree,
  collectTagsFromItems,
  computeTodoProgress,
  createBlankWorkTask,
  filterTodos,
  filterWorkTaskTree,
  isTodoPriority,
  isWorkTaskStatus,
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

const PRIORITY_VARIANT: Record<TodoPriority, "danger" | "warm" | "cool" | "neutral"> = {
  urgent: "danger",
  high: "warm",
  medium: "cool",
  low: "neutral",
};

const STATUS_VARIANT: Record<WorkTaskStatus, "emerald" | "cool" | "warm" | "danger" | "neutral"> = {
  done: "emerald",
  review: "warm",
  in_progress: "cool",
  blocked: "danger",
  todo: "neutral",
};

const INPUT = "h-8 w-full rounded-lg border border-hairline bg-elevated px-2.5 text-xs text-ink-primary";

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
  const { t } = useI18n();
  const [showSkillSplit, setShowSkillSplit] = useState(false);
  const { task } = node;

  return (
    <div data-task-id={task.id} className={node.depth > 0 ? "mt-2 ml-4 border-l border-hairline pl-3" : ""}>
      <div className="rounded-xl border border-hairline bg-surface p-3 text-xs space-y-2">
        <div className="flex items-start justify-between gap-2">
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-1.5">
              {node.depth > 0 && <GitBranch className="h-3 w-3 text-accent-cool shrink-0" />}
              <span className="font-semibold text-ink-primary break-words">{task.title}</span>
              <Badge variant={STATUS_VARIANT[task.status]}>{t(`tasks.status.${task.status}`)}</Badge>
              {task.assignedRole && <Badge variant="cool">{task.assignedRole}</Badge>}
            </div>
            {task.description && <p className="mt-1 text-ink-secondary">{task.description}</p>}
          </div>
          <span className="shrink-0 font-mono text-[11px] font-semibold tabular-nums text-ink-primary">
            {node.computedProgressPct}%
          </span>
        </div>

        <Meter segments={[{ pct: node.computedProgressPct, className: "bg-accent-emerald" }]} />

        <div className="flex flex-wrap items-center gap-1.5 text-[10.5px] text-ink-muted">
          {task.acceptanceCriteria.length > 0 && (
            <Badge variant="neutral">
              <ListChecks className="h-2.5 w-2.5" />
              {t("tasks.criteriaCount", { count: task.acceptanceCriteria.length })}
            </Badge>
          )}
          {task.evidenceRefs.length > 0 && (
            <Badge variant="emerald">{t("tasks.evidenceCount", { count: task.evidenceRefs.length })}</Badge>
          )}
          {task.tags.map((tag) => (
            <Badge key={tag} variant="neutral">
              #{tag}
            </Badge>
          ))}
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-hairline pt-2">
          <div className="flex flex-wrap items-center gap-1.5">
            <select
              aria-label={task.title}
              value={task.status}
              onChange={(e) => {
                if (isWorkTaskStatus(e.target.value)) onStatusChange(task, e.target.value);
              }}
              className="h-6 rounded-md border border-hairline bg-elevated px-1.5 text-[10.5px] text-ink-primary focus:border-accent-warm focus:outline-none"
            >
              {WORK_TASK_STATUSES.map((st) => (
                <option key={st} value={st}>
                  {t(`tasks.status.${st}`)}
                </option>
              ))}
            </select>
            <Button size="xs" variant="ghost" onClick={() => onAddSubtask(task.id)}>
              <Plus className="h-3 w-3" />
              {t("tasks.addSubtask")}
            </Button>
            {skillsWithChecklist.length > 0 && (
              <Button size="xs" variant="ghost" onClick={() => setShowSkillSplit((v) => !v)}>
                <Sparkles className="h-3 w-3 text-accent-warm" />
                {t("tasks.fromSkillChecklist")}
              </Button>
            )}
          </div>

          <div className="flex items-center gap-1">
            {task.linkedRunId && onInspectRun && (
              <button
                type="button"
                onClick={() => {
                  if (task.linkedRunId) onInspectRun(task.linkedRunId);
                }}
                className="font-mono text-[10.5px] text-accent-cool hover:underline px-1"
              >
                {t("tasks.inspectRun")}
              </button>
            )}
            <Button size="xs" variant="ghost" onClick={() => onEdit(task)}>
              <Pencil className="h-3 w-3" />
            </Button>
            <Button size="xs" variant="ghost" onClick={() => onDelete(task.id)}>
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
                {t("tasks.selectSkillPlaceholder")}
              </option>
              {skillsWithChecklist.map((sk) => (
                <option key={sk.id} value={sk.id}>
                  {sk.title}
                </option>
              ))}
            </select>
            <Button size="xs" variant="ghost" onClick={() => setShowSkillSplit(false)}>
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

export function TasksDrawer({ open, onClose, embedded = false, onInspectRun }: TasksDrawerProps) {
  const { t } = useI18n();
  const {
    activeTab,
    todos,
    workTasks,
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
  const skills = useSkillsCatalog((s) => s.skills);

  useEffect(() => {
    if (open) clearFeedback();
  }, [open, clearFeedback]);

  const [todoTitle, setTodoTitle] = useState("");
  const [todoPriority, setTodoPriority] = useState<TodoPriority>("medium");
  const [todoTagInput, setTodoTagInput] = useState("");
  const [editingTask, setEditingTask] = useState<WorkTaskItem | null>(null);
  const [criteriaText, setCriteriaText] = useState("");
  const [evidenceText, setEvidenceText] = useState("");
  const [formError, setFormError] = useState<string | null>(null);

  const todoProgress = useMemo(() => computeTodoProgress(todos), [todos]);
  const allTodoTags = useMemo(() => collectTagsFromItems(todos), [todos]);
  const visibleTodos = useMemo(() => filterTodos(todos, { includeDone, tag: todoTagFilter }), [todos, includeDone, todoTagFilter]);
  const allTaskTags = useMemo(() => collectTagsFromItems(workTasks), [workTasks]);
  const fullTaskTree = useMemo(() => buildWorkTaskTree(workTasks), [workTasks]);
  const visibleTaskTree = useMemo(
    () => filterWorkTaskTree(fullTaskTree, { status: workTaskStatusFilter, role: workTaskRoleFilter, tag: workTaskTagFilter }),
    [fullTaskTree, workTaskStatusFilter, workTaskRoleFilter, workTaskTagFilter],
  );
  const skillsWithChecklist = useMemo(() => skills.filter((s) => s.checklist.length > 0), [skills]);

  const handleAddTodo = async () => {
    if (!todoTitle.trim()) return;
    const tags = todoTagInput.split(",").map(normalizeTaskTag).filter((x): x is string => x !== null);
    if (await addTodo(todoTitle, todoPriority, tags)) {
      setTodoTitle("");
      setTodoTagInput("");
    }
  };

  const openTaskEditor = (task: WorkTaskItem) => {
    setEditingTask({ ...task, tags: [...task.tags] });
    setCriteriaText(task.acceptanceCriteria.join("\n"));
    setEvidenceText(task.evidenceRefs.join(", "));
    setFormError(null);
  };

  const handleSaveTask = async () => {
    if (!editingTask) return;
    if (!editingTask.title.trim()) {
      setFormError("Task title is required");
      return;
    }
    if (wouldCreateTaskCycle(workTasks, editingTask.id, editingTask.parentId)) {
      setFormError(t("tasks.cycleError"));
      return;
    }
    const saved = await saveWorkTask({
      ...editingTask,
      title: editingTask.title.trim(),
      description: editingTask.description.trim(),
      acceptanceCriteria: criteriaText.split("\n").map((l) => l.trim()).filter(Boolean),
      evidenceRefs: evidenceText.split(",").map((l) => l.trim()).filter(Boolean),
    });
    if (saved) {
      setEditingTask(null);
      setFormError(null);
    }
  };

  const noticeText =
    notice === "saved"
      ? t("tasks.savedNotice")
      : notice?.startsWith("subtasks:")
        ? t("tasks.subtasksCreated", { count: Number(notice.split(":")[1] ?? 0) })
        : null;

  return (
    <EntityDrawer
      open={open}
      onClose={onClose}
      embedded={embedded}
      title={t("tasks.title")}
      subtitle={t("tasks.subtitle")}
      widthClass="w-full sm:w-[620px]"
      loading={loading}
      error={formError ?? error}
      notice={noticeText}
      onRefresh={refresh}
      toolbar={
        <>
          {(
            [
              ["todos", t("tasks.tabTodos", { done: todoProgress.done, total: todoProgress.total })],
              ["work_tasks", t("tasks.tabTasks", { count: workTasks.length })],
            ] as const
          ).map(([tab, label]) => (
            <button
              key={tab}
              type="button"
              onClick={() => setActiveTab(tab)}
              className={`rounded-lg border px-3 py-1.5 text-xs font-medium transition-colors ${
                activeTab === tab
                  ? "border-accent-warm/40 bg-[var(--accent-warm-soft)] text-accent-warm"
                  : "border-transparent text-ink-secondary hover:bg-subtle hover:text-ink-primary"
              }`}
            >
              {label}
            </button>
          ))}
        </>
      }
    >
      {activeTab === "todos" ? (
        <div className="space-y-3">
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
                placeholder={t("tasks.todoPlaceholder")}
                className="h-8 flex-1 rounded-lg border border-hairline bg-surface px-2.5 text-xs text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none"
              />
              <select
                value={todoPriority}
                onChange={(e) => {
                  if (isTodoPriority(e.target.value)) setTodoPriority(e.target.value);
                }}
                className="h-8 rounded-lg border border-hairline bg-surface px-2 text-xs text-ink-primary"
              >
                {TODO_PRIORITIES.map((p) => (
                  <option key={p} value={p}>
                    {t(`tasks.priority.${p}`)}
                  </option>
                ))}
              </select>
              <Button size="sm" variant="accent" disabled={saving || !todoTitle.trim()} onClick={() => void handleAddTodo()}>
                <Plus className="h-3 w-3" />
                {t("common.add")}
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
                placeholder={t("tasks.fieldTagPlaceholder")}
                className="h-6 w-44 rounded-md border border-hairline bg-surface px-2 text-[11px] text-ink-primary placeholder:text-ink-muted"
              />
              <label className="inline-flex items-center gap-1.5 text-[11px] text-ink-secondary cursor-pointer">
                <input type="checkbox" checked={includeDone} onChange={(e) => setIncludeDone(e.target.checked)} />
                <span>{t("tasks.todoShowDone")}</span>
              </label>
            </div>
          </div>

          {todos.length > 0 && (
            <div className="space-y-1">
              <div className="text-[11px] text-ink-muted">{t("tasks.todoProgress", todoProgress)}</div>
              <Meter segments={[{ pct: todoProgress.pct, className: "bg-accent-emerald" }]} />
            </div>
          )}

          {allTodoTags.length > 0 && (
            <div className="flex flex-wrap gap-1">
              {allTodoTags.map((tag) => (
                <button
                  key={tag}
                  type="button"
                  onClick={() => setTodoTagFilter(todoTagFilter === tag ? null : tag)}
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
              {t("tasks.todoEmpty")}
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
                    <span className={item.done ? "line-through text-ink-muted truncate" : "text-ink-primary truncate"}>
                      {item.title}
                    </span>
                  </button>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <Badge variant={PRIORITY_VARIANT[item.priority]}>{t(`tasks.priority.${item.priority}`)}</Badge>
                    {item.tags.map((tag) => (
                      <Badge key={tag} variant="neutral">
                        #{tag}
                      </Badge>
                    ))}
                    <button
                      type="button"
                      onClick={() => void deleteTodo(item.id)}
                      aria-label={t("common.delete")}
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
          <div className="flex flex-wrap items-center justify-between gap-2">
            <Button size="xs" variant="accent" onClick={() => openTaskEditor(createBlankWorkTask(null))}>
              <Plus className="h-3 w-3" />
              {t("tasks.newTask")}
            </Button>
            <div className="flex flex-wrap items-center gap-1.5">
              <select
                value={workTaskStatusFilter}
                onChange={(e) => {
                  const val = e.target.value;
                  if (val === "all" || isWorkTaskStatus(val)) setWorkTaskStatusFilter(val);
                }}
                className="h-7 rounded-lg border border-hairline bg-surface px-2 text-[11px] text-ink-primary"
              >
                <option value="all">{t("tasks.status.all")}</option>
                {WORK_TASK_STATUSES.map((st) => (
                  <option key={st} value={st}>
                    {t(`tasks.status.${st}`)}
                  </option>
                ))}
              </select>
              <select
                value={workTaskRoleFilter}
                onChange={(e) => setWorkTaskRoleFilter(e.target.value)}
                className="h-7 rounded-lg border border-hairline bg-surface px-2 text-[11px] text-ink-primary"
              >
                <option value="all">{t("common.allRoles")}</option>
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
                  onClick={() => setWorkTaskTagFilter(workTaskTagFilter === tag ? null : tag)}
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
                <span className="text-ink-secondary">{t("tasks.fieldTitle")}</span>
                <input
                  type="text"
                  value={editingTask.title}
                  onChange={(e) => setEditingTask({ ...editingTask, title: e.target.value })}
                  className={INPUT}
                />
              </label>
              <label className="block space-y-1">
                <span className="text-ink-secondary">{t("tasks.fieldDescription")}</span>
                <textarea
                  rows={2}
                  value={editingTask.description}
                  onChange={(e) => setEditingTask({ ...editingTask, description: e.target.value })}
                  className="w-full rounded-lg border border-hairline bg-elevated p-2 text-xs text-ink-primary"
                />
              </label>
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                <label className="space-y-1">
                  <span className="text-ink-secondary">{t("tasks.fieldParent")}</span>
                  <select
                    value={editingTask.parentId ?? ""}
                    onChange={(e) => setEditingTask({ ...editingTask, parentId: e.target.value || null })}
                    className={INPUT}
                  >
                    <option value="">{t("tasks.fieldParentNone")}</option>
                    {workTasks
                      .filter((c) => c.id !== editingTask.id && !wouldCreateTaskCycle(workTasks, editingTask.id, c.id))
                      .map((c) => (
                        <option key={c.id} value={c.id}>
                          {c.title}
                        </option>
                      ))}
                  </select>
                </label>
                <label className="space-y-1">
                  <span className="text-ink-secondary">{t("tasks.fieldRole")}</span>
                  <select
                    value={editingTask.assignedRole ?? ""}
                    onChange={(e) => setEditingTask({ ...editingTask, assignedRole: e.target.value || null })}
                    className={INPUT}
                  >
                    <option value="">{t("tasks.roleNone")}</option>
                    {ASSIGNABLE_ROLE_IDS.map((r) => (
                      <option key={r} value={r}>
                        {r}
                      </option>
                    ))}
                  </select>
                </label>
              </div>
              <label className="block space-y-1">
                <span className="text-ink-secondary">{t("tasks.fieldCriteria")}</span>
                <textarea
                  rows={2}
                  value={criteriaText}
                  onChange={(e) => setCriteriaText(e.target.value)}
                  className="w-full rounded-lg border border-hairline bg-elevated p-2 text-xs text-ink-primary"
                />
              </label>
              <label className="block space-y-1">
                <span className="text-ink-secondary">{t("tasks.fieldEvidence")}</span>
                <input
                  type="text"
                  value={evidenceText}
                  onChange={(e) => setEvidenceText(e.target.value)}
                  className={`${INPUT} font-mono`}
                />
              </label>
              <div className="space-y-1">
                <span className="text-ink-secondary">{t("common.tags")}</span>
                <TagListInput
                  tags={editingTask.tags}
                  normalize={normalizeTaskTag}
                  placeholder={t("tasks.fieldTagPlaceholder")}
                  onChange={(tags) => setEditingTask({ ...editingTask, tags })}
                />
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
                  {t("common.cancel")}
                </Button>
                <Button size="sm" variant="accent" disabled={saving} onClick={() => void handleSaveTask()}>
                  {t("tasks.saveTask")}
                </Button>
              </div>
            </div>
          ) : visibleTaskTree.length === 0 ? (
            <div className="rounded-xl border border-dashed border-hairline py-8 text-center text-xs text-ink-muted">
              {t("tasks.emptyTasks")}
            </div>
          ) : (
            <div className="space-y-2.5">
              {visibleTaskTree.map((node) => (
                <TaskTreeBranch
                  key={node.task.id}
                  node={node}
                  skillsWithChecklist={skillsWithChecklist}
                  onStatusChange={(task, st) => void updateWorkTaskStatus(task, st)}
                  onEdit={openTaskEditor}
                  onAddSubtask={(parentId) => openTaskEditor(createBlankWorkTask(parentId))}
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
    </EntityDrawer>
  );
}
