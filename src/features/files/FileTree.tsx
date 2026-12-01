import { ChevronDown, ChevronRight, File, Folder } from "lucide-react";
import type { WorkspaceFileEntry } from "@/core/bindings";
import { cn } from "@/ui/utils";

interface FileTreeProps {
  directory: string;
  directories: Record<string, WorkspaceFileEntry[]>;
  expanded: string[];
  selected: string | null;
  dirtyPaths: string[];
  filter: string;
  onSelect: (entry: WorkspaceFileEntry) => void;
  depth?: number;
}

export function FileTree(props: FileTreeProps) {
  const { directory, directories, expanded, selected, dirtyPaths, filter, onSelect, depth = 0 } = props;
  return <ul role={depth === 0 ? "tree" : "group"} className="min-w-0">
    {(directories[directory] ?? []).filter((entry) => entry.isDir || entry.relPath.toLocaleLowerCase().includes(filter.toLocaleLowerCase())).map((entry) => {
      const open = expanded.includes(entry.relPath);
      return <li key={entry.relPath} role="none">
        <button type="button" role="treeitem" aria-selected={selected === entry.relPath}
          aria-expanded={entry.isDir ? open : undefined} title={entry.relPath}
          onClick={() => onSelect(entry)} style={{ paddingLeft: 8 + depth * 12 }}
          className={cn("w-full min-w-0 flex items-center gap-1.5 pr-2 py-1.5 text-left text-[12px] hover:bg-subtle focus-visible:outline focus-visible:outline-1 focus-visible:outline-accent-warm",
            selected === entry.relPath ? "bg-elevated text-ink-primary" : "text-ink-secondary")}>
          {entry.isDir ? <>{open ? <ChevronDown className="h-3 w-3 shrink-0" /> : <ChevronRight className="h-3 w-3 shrink-0" />}<Folder className="h-3.5 w-3.5 shrink-0" /></> : <File className="ml-4 h-3.5 w-3.5 shrink-0" />}
          <span className="truncate">{entry.name}</span>
          {dirtyPaths.includes(entry.relPath) && <span className="h-1.5 w-1.5 rounded-full bg-accent-warm shrink-0" />}
          {entry.gitStatus && <span className="ml-auto font-mono text-[10px] text-ink-muted">{entry.gitStatus}</span>}
        </button>
        {entry.isDir && open && <FileTree {...props} directory={entry.relPath} depth={depth + 1} />}
      </li>;
    })}
  </ul>;
}
