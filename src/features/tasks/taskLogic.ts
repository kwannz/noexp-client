import type {
  ScenarioPreset,
  TodoItem,
  TodoPriority,
  WorkTaskItem,
  WorkTaskStatus,
} from "@/core/bindings";

export const TODO_PRIORITIES: ReadonlyArray<TodoPriority> = [
  "urgent",
  "high",
  "medium",
  "low",
];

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

export function normalizeTaskTag(raw: string): string | null {
  const cleaned = raw
    .trim()
    .toLowerCase()
    .replace(/\s+/g, "-")
    .replace(/[^a-z0-9_\u4e00-\u9fff-]/g, "");
  return cleaned.length > 0 ? cleaned.slice(0, 32) : null;
}

export function createBlankTodo(
  title: string,
  priority: TodoPriority = "medium",
  tags: string[] = [],
): TodoItem {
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

export function computeTodoProgress(todos: ReadonlyArray<TodoItem>): {
  done: number;
  total: number;
  pct: number;
} {
  const total = todos.length;
  const done = todos.filter((t) => t.done).length;
  const pct = total === 0 ? 0 : Math.round((done / total) * 100);
  return { done, total, pct };
}

export function collectTagsFromItems(
  items: ReadonlyArray<{ tags: ReadonlyArray<string> }>,
): string[] {
  const set = new Set<string>();
  for (const item of items) {
    for (const tag of item.tags) {
      const norm = normalizeTaskTag(tag);
      if (norm) set.add(norm);
    }
  }
  return Array.from(set).sort();
}

export function filterTodos(
  todos: ReadonlyArray<TodoItem>,
  filter: { includeDone?: boolean; tag?: string | null; query?: string },
): TodoItem[] {
  const includeDone = filter.includeDone ?? true;
  const tag = filter.tag?.trim().toLowerCase() ?? "";
  const q = filter.query?.trim().toLowerCase() ?? "";
  const priorityRank: Record<TodoPriority, number> = {
    urgent: 0,
    high: 1,
    medium: 2,
    low: 3,
  };

  return todos
    .filter((t) => {
      if (!includeDone && t.done) return false;
      if (tag && !t.tags.some((x) => x.toLowerCase() === tag)) return false;
      if (q && !t.title.toLowerCase().includes(q)) return false;
      return true;
    })
    .sort((a, b) => {
      if (a.done !== b.done) return a.done ? 1 : -1;
      return priorityRank[a.priority] - priorityRank[b.priority];
    });
}

/**
 * Checks whether setting `candidateParentId` as the parent of `taskId`
 * would introduce a self-loop or ancestor-descendant cycle.
 */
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

/**
 * Builds a cycle-safe hierarchical WorkTask tree and computes bottom-up progressPct
 * (parent nodes aggregate their children's completion percentage).
 */
export function buildWorkTaskTree(
  tasks: ReadonlyArray<WorkTaskItem>,
): WorkTaskTreeNode[] {
  const byId = new Map<string, WorkTaskTreeNode>();
  for (const task of tasks) {
    byId.set(task.id, {
      task,
      depth: 0,
      computedProgressPct: leafProgressPct(task),
      children: [],
    });
  }

  const roots: WorkTaskTreeNode[] = [];
  for (const task of tasks) {
    const node = byId.get(task.id);
    if (!node) continue;
    const parentId = task.parentId ?? null;
    const parent =
      parentId && parentId !== task.id ? byId.get(parentId) : undefined;
    if (parent && !wouldCreateTaskCycle(tasks, task.id, parent.task.id)) {
      parent.children.push(node);
    } else {
      roots.push(node);
    }
  }

  const finalize = (
    node: WorkTaskTreeNode,
    depth: number,
    visited: Set<string>,
  ): number => {
    visited.add(node.task.id);
    node.depth = depth;
    if (node.children.length === 0) {
      node.computedProgressPct = leafProgressPct(node.task);
      return node.computedProgressPct;
    }
    let sum = 0;
    let count = 0;
    for (const child of node.children) {
      if (visited.has(child.task.id)) continue;
      sum += finalize(child, depth + 1, visited);
      count += 1;
    }
    node.computedProgressPct =
      count > 0 ? Math.round(sum / count) : leafProgressPct(node.task);
    return node.computedProgressPct;
  };

  const visited = new Set<string>();
  for (const root of roots) {
    if (!visited.has(root.task.id)) {
      finalize(root, 0, visited);
    }
  }
  return roots;
}

export function filterWorkTaskTree(
  roots: ReadonlyArray<WorkTaskTreeNode>,
  filter: {
    status?: "all" | WorkTaskStatus;
    role?: string | null;
    tag?: string | null;
    query?: string;
  },
): WorkTaskTreeNode[] {
  const hasFilter =
    Boolean(filter.status && filter.status !== "all") ||
    Boolean(filter.role && filter.role !== "all") ||
    Boolean(filter.tag) ||
    Boolean(filter.query?.trim());

  if (!hasFilter) return [...roots];

  const q = filter.query?.trim().toLowerCase() ?? "";
  const matches = (t: WorkTaskItem): boolean => {
    if (filter.status && filter.status !== "all" && t.status !== filter.status) {
      return false;
    }
    if (filter.role && filter.role !== "all" && t.assignedRole !== filter.role) {
      return false;
    }
    if (filter.tag && !t.tags.includes(filter.tag)) {
      return false;
    }
    if (q) {
      const hay = [
        t.title,
        t.description,
        t.assignedRole ?? "",
        ...t.tags,
        ...t.acceptanceCriteria,
      ];
      if (!hay.some((s) => s.toLowerCase().includes(q))) return false;
    }
    return true;
  };

  const visit = (node: WorkTaskTreeNode): WorkTaskTreeNode | null => {
    const kids = node.children
      .map(visit)
      .filter((n): n is WorkTaskTreeNode => n !== null);
    if (matches(node.task) || kids.length > 0) {
      return { ...node, children: kids };
    }
    return null;
  };

  return roots
    .map(visit)
    .filter((n): n is WorkTaskTreeNode => n !== null);
}

/**
 * Generates child WorkTask items from a Skill's checklist under `parentTask`.
 */
export function expandSkillChecklistToSubtasks(
  parentTask: WorkTaskItem,
  skill: Pick<ScenarioPreset, "title" | "checklist" | "recommendedRole" | "tags">,
): WorkTaskItem[] {
  const now = new Date().toISOString();
  const baseTags = Array.from(new Set([...parentTask.tags, ...skill.tags]));
  return skill.checklist
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line, idx) => ({
      id: `task-${Date.now().toString(36)}-${idx}-${Math.random().toString(36).slice(2, 5)}`,
      parentId: parentTask.id,
      title: line,
      description: `Generated from skill: ${skill.title}`,
      status: "todo" as WorkTaskStatus,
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
