/**
 * 职责：个人待办与层级工作任务树（环检测、自底向上进度聚合、筛选剪枝、技能清单拆解）的纯函数逻辑。
 * 边界与依赖：仅依赖 `@/core/bindings`，零副作用、零跨特性依赖。
 * 核心不变量/约束：`wouldCreateTaskCycle` 阻断自环与祖先环；`buildWorkTaskTree` 自底向上递归均值聚合子节点完成率，零 `as` 断言。
 */
import type { Skill, TodoItem, TodoPriority, WorkTaskItem, WorkTaskStatus } from "@/core/bindings";

export const TODO_PRIORITIES: ReadonlyArray<TodoPriority> = ["urgent", "high", "medium", "low"];
export const WORK_TASK_STATUSES: ReadonlyArray<WorkTaskStatus> = [
  "todo",
  "in_progress",
  "review",
  "done",
  "blocked",
];
export const ASSIGNABLE_ROLE_IDS: ReadonlyArray<string> = [
  "research_scientist",
  "software_engineer",
  "operations_specialist",
  "researcher",
  "builder",
  "operator",
  "verifier",
  "general",
];

export interface WorkTaskTreeNode {
  task: WorkTaskItem;
  depth: number;
  computedProgressPct: number;
  children: WorkTaskTreeNode[];
}

export function isTodoPriority(raw: unknown): raw is TodoPriority {
  return raw === "urgent" || raw === "high" || raw === "medium" || raw === "low";
}

export function isWorkTaskStatus(raw: unknown): raw is WorkTaskStatus {
  return raw === "todo" || raw === "in_progress" || raw === "review" || raw === "done" || raw === "blocked";
}

export function normalizeTaskTag(raw: string): string | null {
  const cleaned = raw
    .trim()
    .toLowerCase()
    .replace(/\s+/g, "-")
    .replace(/[^a-z0-9_\u4e00-\u9fff-]/g, "");
  return cleaned.length > 0 ? cleaned.slice(0, 32) : null;
}

export function createBlankTodo(title: string, priority: TodoPriority = "medium", tags: string[] = []): TodoItem {
  const now = new Date().toISOString();
  return {
    id: `todo-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
    title: title.trim(),
    done: false,
    priority,
    tags,
    dueAt: null,
    linkedTaskId: null,
    createdAt: now,
    updatedAt: now,
  };
}

export function createBlankWorkTask(parentId: string | null = null): WorkTaskItem {
  const now = new Date().toISOString();
  return {
    id: `task-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
    parentId,
    title: "",
    description: "",
    status: "todo",
    assignedRole: null,
    tags: [],
    acceptanceCriteria: [],
    evidenceRefs: [],
    linkedRunId: null,
    progressPct: 0,
    createdAt: now,
    updatedAt: now,
  };
}

export function computeTodoProgress(todos: ReadonlyArray<TodoItem>): { done: number; total: number; pct: number } {
  const total = todos.length;
  const done = todos.filter((t) => t.done).length;
  return { done, total, pct: total === 0 ? 0 : Math.round((done / total) * 100) };
}

export function collectTagsFromItems(items: ReadonlyArray<{ tags: ReadonlyArray<string> }>): string[] {
  const set = new Set<string>();
  for (const item of items) {
    for (const tag of item.tags) {
      const norm = normalizeTaskTag(tag);
      if (norm) set.add(norm);
    }
  }
  return Array.from(set).sort();
}

const PRIORITY_RANK: Record<TodoPriority, number> = { urgent: 0, high: 1, medium: 2, low: 3 };

export function filterTodos(
  todos: ReadonlyArray<TodoItem>,
  filter: { includeDone?: boolean; tag?: string | null; query?: string },
): TodoItem[] {
  const includeDone = filter.includeDone ?? true;
  const tag = filter.tag?.trim().toLowerCase() ?? "";
  const q = filter.query?.trim().toLowerCase() ?? "";
  return todos
    .filter((t) => {
      if (!includeDone && t.done) return false;
      if (tag && !t.tags.some((x) => x.toLowerCase() === tag)) return false;
      return !q || t.title.toLowerCase().includes(q);
    })
    .sort((a, b) => (a.done !== b.done ? (a.done ? 1 : -1) : PRIORITY_RANK[a.priority] - PRIORITY_RANK[b.priority]));
}

export function wouldCreateTaskCycle(
  tasks: ReadonlyArray<WorkTaskItem>,
  taskId: string,
  candidateParentId: string | null | undefined,
): boolean {
  if (!candidateParentId) return false;
  if (candidateParentId === taskId) return true;
  const byId = new Map(tasks.map((t) => [t.id, t]));
  const visited = new Set<string>([taskId]);
  let cursor: string | null | undefined = candidateParentId;
  while (cursor) {
    if (visited.has(cursor)) return true;
    visited.add(cursor);
    cursor = byId.get(cursor)?.parentId;
  }
  return false;
}

function leafProgressPct(task: WorkTaskItem): number {
  if (task.status === "done") return 100;
  if (Number.isFinite(task.progressPct) && task.progressPct > 0) {
    return Math.max(0, Math.min(100, Math.round(task.progressPct)));
  }
  if (task.status === "review") return 75;
  if (task.status === "in_progress") return 40;
  return 0;
}

export function buildWorkTaskTree(tasks: ReadonlyArray<WorkTaskItem>): WorkTaskTreeNode[] {
  const byId = new Map<string, WorkTaskTreeNode>(
    tasks.map((task) => [task.id, { task, depth: 0, computedProgressPct: leafProgressPct(task), children: [] }]),
  );
  const roots: WorkTaskTreeNode[] = [];
  for (const task of tasks) {
    const node = byId.get(task.id);
    if (!node) continue;
    const parent = task.parentId && task.parentId !== task.id ? byId.get(task.parentId) : undefined;
    if (parent && !wouldCreateTaskCycle(tasks, task.id, parent.task.id)) parent.children.push(node);
    else roots.push(node);
  }

  const visited = new Set<string>();
  const finalize = (node: WorkTaskTreeNode, depth: number): number => {
    visited.add(node.task.id);
    node.depth = depth;
    if (node.children.length === 0) return (node.computedProgressPct = leafProgressPct(node.task));
    let sum = 0;
    let count = 0;
    for (const child of node.children) {
      if (visited.has(child.task.id)) continue;
      sum += finalize(child, depth + 1);
      count += 1;
    }
    return (node.computedProgressPct = count > 0 ? Math.round(sum / count) : leafProgressPct(node.task));
  };
  for (const root of roots) {
    if (!visited.has(root.task.id)) finalize(root, 0);
  }
  return roots;
}

export function filterWorkTaskTree(
  roots: ReadonlyArray<WorkTaskTreeNode>,
  filter: { status?: "all" | WorkTaskStatus; role?: string | null; tag?: string | null; query?: string },
): WorkTaskTreeNode[] {
  const q = filter.query?.trim().toLowerCase() ?? "";
  if (
    (!filter.status || filter.status === "all") &&
    (!filter.role || filter.role === "all") &&
    !filter.tag &&
    !q
  ) {
    return [...roots];
  }

  const matches = (t: WorkTaskItem): boolean => {
    if (filter.status && filter.status !== "all" && t.status !== filter.status) return false;
    if (filter.role && filter.role !== "all" && t.assignedRole !== filter.role) return false;
    if (filter.tag && !t.tags.includes(filter.tag)) return false;
    if (!q) return true;
    return [t.title, t.description, t.assignedRole ?? "", ...t.tags, ...t.acceptanceCriteria].some((s) =>
      s.toLowerCase().includes(q),
    );
  };

  const visit = (node: WorkTaskTreeNode): WorkTaskTreeNode | null => {
    const children = node.children.map(visit).filter((n): n is WorkTaskTreeNode => n !== null);
    return matches(node.task) || children.length > 0 ? { ...node, children } : null;
  };
  return roots.map(visit).filter((n): n is WorkTaskTreeNode => n !== null);
}

export function expandSkillChecklistToSubtasks(
  parentTask: WorkTaskItem,
  skill: Pick<Skill, "title" | "checklist" | "recommendedRole" | "tags">,
): WorkTaskItem[] {
  const now = new Date().toISOString();
  const baseTags = Array.from(new Set([...parentTask.tags, ...skill.tags]));
  const todoStatus: WorkTaskStatus = "todo";
  return skill.checklist
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line, idx) => ({
      id: `task-${Date.now().toString(36)}-${idx}-${Math.random().toString(36).slice(2, 5)}`,
      parentId: parentTask.id,
      title: line,
      description: `Generated from skill: ${skill.title}`,
      status: todoStatus,
      assignedRole: skill.recommendedRole ?? parentTask.assignedRole ?? null,
      tags: baseTags,
      acceptanceCriteria: [line],
      evidenceRefs: [],
      linkedRunId: null,
      progressPct: 0,
      createdAt: now,
      updatedAt: now,
    }));
}
