import { useEffect, useMemo, useState } from "react";
import { AlertCircle, Bot, Copy, Plus, Save, Trash2 } from "lucide-react";
import type { AgentRoleInfo } from "@/core/bindings";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { Badge, Button, Drawer } from "@/ui/primitives";
import { useRolesStore } from "@/features/roles/store";

const BUILTIN_TOOL_OPTIONS = [
  "ego_browser_run",
  "ssh_exec",
  "fetch_ref",
  "retrieve",
  "remember",
] as const;

export interface RolesDrawerProps {
  open: boolean;
  onClose: () => void;
  onNotice?: (message: string) => void;
}

export function RolesDrawer({ open, onClose, onNotice }: RolesDrawerProps) {
  const { t } = useI18n();
  const { roles, loading, error, load, saveCustomRole, deleteCustomRole } =
    useRolesStore();

  const [editId, setEditId] = useState("");
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [systemPrompt, setSystemPrompt] = useState("");
  const [selectedTools, setSelectedTools] = useState<string[]>([
    "fetch_ref",
    "retrieve",
  ]);
  const [extraToolsText, setExtraToolsText] = useState("");
  const [maxToolSteps, setMaxToolSteps] = useState(8);
  const [maxDurationSecs, setMaxDurationSecs] = useState(120);

  useEffect(() => {
    if (open) {
      void load();
    }
  }, [open, load]);

  const builtinRoles = useMemo(
    () => roles.filter((r) => r.isBuiltin),
    [roles],
  );
  const customRoles = useMemo(
    () => roles.filter((r) => !r.isBuiltin),
    [roles],
  );

  const toggleTool = (tool: string) => {
    setSelectedTools((prev) =>
      prev.includes(tool) ? prev.filter((item) => item !== tool) : [...prev, tool],
    );
  };

  const handleCopyFromRole = (source: AgentRoleInfo) => {
    setEditId("");
    setName(`${source.name} Custom`);
    setDescription(source.description);
    setSystemPrompt(source.systemPrompt);
    const builtinSet = new Set<string>(BUILTIN_TOOL_OPTIONS);
    setSelectedTools(source.allowedTools.filter((tool) => builtinSet.has(tool)));
    setExtraToolsText(
      source.allowedTools.filter((tool) => !builtinSet.has(tool)).join(", "),
    );
    setMaxToolSteps(source.maxToolSteps);
    setMaxDurationSecs(source.maxDurationSecs);
  };

  const handleEditCustom = (role: AgentRoleInfo) => {
    setEditId(role.id);
    setName(role.name);
    setDescription(role.description);
    setSystemPrompt(role.systemPrompt);
    const builtinSet = new Set<string>(BUILTIN_TOOL_OPTIONS);
    setSelectedTools(role.allowedTools.filter((tool) => builtinSet.has(tool)));
    setExtraToolsText(
      role.allowedTools.filter((tool) => !builtinSet.has(tool)).join(", "),
    );
    setMaxToolSteps(role.maxToolSteps);
    setMaxDurationSecs(role.maxDurationSecs);
  };

  const handleSave = async () => {
    const extras = extraToolsText
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const allowedTools = Array.from(new Set([...selectedTools, ...extras]));
    const ok = await saveCustomRole({
      id: editId,
      name: name.trim(),
      description: description.trim(),
      systemPrompt: systemPrompt.trim(),
      allowedTools,
      maxToolSteps,
      maxDurationSecs,
      updatedAt: "",
    });
    if (ok) {
      setEditId("");
      setName("");
      setDescription("");
      setSystemPrompt("");
      setExtraToolsText("");
      onNotice?.(t("roles.saved"));
    }
  };

  const handleDelete = async (roleId: string) => {
    if (await deleteCustomRole(roleId)) {
      if (editId === roleId) setEditId("");
      onNotice?.(t("roles.deleted"));
    }
  };

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={t("roles.title")}
      subtitle={t("roles.subtitle")}
      widthClass="w-full sm:w-[560px]"
    >
      <div className="space-y-5">
        {error != null && (
          <div className="rounded-xl border border-accent-rose/40 bg-[var(--accent-rose-soft)] px-3 py-2 text-[12px] text-accent-rose flex items-start gap-2">
            <AlertCircle className="h-4 w-4 shrink-0 mt-0.5" />
            <span className="break-words">{describeErrorSummary(error, t)}</span>
          </div>
        )}

        {/* Built-in read-only roles */}
        <section className="space-y-2">
          <h3 className="text-[12.5px] font-semibold text-ink-primary flex items-center gap-1.5">
            <Bot className="h-3.5 w-3.5 text-accent-cool" />
            {t("roles.builtinSection")}
          </h3>
          <div className="grid grid-cols-1 gap-2">
            {builtinRoles.map((role) => (
              <div
                key={role.id}
                className="rounded-xl border border-hairline bg-elevated/40 p-3 flex items-start justify-between gap-3"
              >
                <div className="min-w-0 space-y-1">
                  <div className="flex items-center gap-1.5 flex-wrap">
                    <span className="text-[12.5px] font-medium text-ink-primary">
                      {role.name}
                    </span>
                    <Badge variant="neutral" className="font-mono text-[10px]">
                      {role.id}
                    </Badge>
                    {role.templateVersion && (
                      <Badge variant="cool">{role.templateVersion}</Badge>
                    )}
                    <Badge variant="neutral">
                      {role.maxToolSteps} steps · {role.maxDurationSecs}s
                    </Badge>
                  </div>
                  <div className="flex flex-wrap gap-1">
                    {role.allowedTools.map((tool) => (
                      <span
                        key={tool}
                        className="px-1.5 py-0.5 rounded bg-canvas border border-hairline font-mono text-[10px] text-ink-secondary"
                      >
                        {tool}
                      </span>
                    ))}
                  </div>
                </div>
                <Button
                  size="xs"
                  variant="outline"
                  onClick={() => handleCopyFromRole(role)}
                >
                  <Copy className="h-3 w-3" />
                  {t("roles.copyToCustomize")}
                </Button>
              </div>
            ))}
          </div>
        </section>

        {/* Custom roles list */}
        <section className="space-y-2">
          <h3 className="text-[12.5px] font-semibold text-ink-primary">
            {t("roles.customSection")}
          </h3>
          {customRoles.length === 0 ? (
            <p className="text-[11.5px] text-ink-muted">{t("roles.noCustomRoles")}</p>
          ) : (
            <div className="space-y-2">
              {customRoles.map((role) => (
                <div
                  key={role.id}
                  className="rounded-xl border border-hairline bg-elevated/40 p-3 flex items-start justify-between gap-2"
                >
                  <div className="min-w-0 space-y-1">
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => handleEditCustom(role)}
                        className="text-[12.5px] font-medium text-accent-cool hover:underline text-left"
                      >
                        {role.name}
                      </button>
                      <Badge variant="neutral">
                        {role.maxToolSteps} steps · {role.maxDurationSecs}s
                      </Badge>
                    </div>
                    <div className="flex flex-wrap gap-1">
                      {role.allowedTools.map((tool) => (
                        <span
                          key={tool}
                          className="px-1.5 py-0.5 rounded bg-canvas border border-hairline font-mono text-[10px] text-ink-secondary"
                        >
                          {tool}
                        </span>
                      ))}
                    </div>
                  </div>
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => void handleDelete(role.id)}
                  >
                    <Trash2 className="h-3 w-3 text-accent-rose" />
                  </Button>
                </div>
              ))}
            </div>
          )}
        </section>

        {/* Custom role editor */}
        <section className="space-y-2.5 rounded-xl border border-hairline bg-elevated/40 p-3.5">
          <h3 className="text-[12.5px] font-semibold text-ink-primary flex items-center gap-1.5">
            <Plus className="h-3.5 w-3.5 text-accent-emerald" />
            {t("roles.newCustomRole")}
          </h3>
          <input
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder={t("roles.nameLabel")}
            className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary placeholder:text-ink-muted"
          />
          <input
            value={description}
            onChange={(e) => setDescription(e.target.value)}
            placeholder={t("roles.descLabel")}
            className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary placeholder:text-ink-muted"
          />
          <textarea
            rows={4}
            value={systemPrompt}
            onChange={(e) => setSystemPrompt(e.target.value)}
            placeholder={t("roles.promptLabel")}
            className="w-full p-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary placeholder:text-ink-muted resize-y"
          />

          <div className="space-y-1.5">
            <div className="text-[11.5px] font-medium text-ink-secondary">
              {t("roles.toolsLabel")}
            </div>
            <div className="flex flex-wrap gap-1.5">
              {BUILTIN_TOOL_OPTIONS.map((tool) => {
                const active = selectedTools.includes(tool);
                return (
                  <button
                    key={tool}
                    type="button"
                    onClick={() => toggleTool(tool)}
                    className={
                      active
                        ? "px-2 py-1 rounded-md border border-accent-emerald/50 bg-[var(--accent-emerald-soft)] font-mono text-[11px] text-ink-primary"
                        : "px-2 py-1 rounded-md border border-hairline bg-canvas font-mono text-[11px] text-ink-muted"
                    }
                  >
                    {tool}
                  </button>
                );
              })}
            </div>
            <input
              value={extraToolsText}
              onChange={(e) => setExtraToolsText(e.target.value)}
              placeholder={t("roles.extraToolsPlaceholder")}
              className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[11.5px] text-ink-primary placeholder:text-ink-muted"
            />
          </div>

          <div className="grid grid-cols-2 gap-2">
            <label className="space-y-1 text-[11.5px] text-ink-secondary">
              <span>{t("roles.maxStepsLabel")}</span>
              <input
                type="number"
                min={1}
                max={32}
                value={maxToolSteps}
                onChange={(e) => setMaxToolSteps(Number(e.target.value) || 1)}
                className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[12px] text-ink-primary"
              />
            </label>
            <label className="space-y-1 text-[11.5px] text-ink-secondary">
              <span>{t("roles.maxDurationLabel")}</span>
              <input
                type="number"
                min={5}
                max={600}
                value={maxDurationSecs}
                onChange={(e) => setMaxDurationSecs(Number(e.target.value) || 5)}
                className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[12px] text-ink-primary"
              />
            </label>
          </div>

          <div className="flex justify-end">
            <Button
              size="sm"
              variant="accent"
              disabled={loading || !name.trim() || !systemPrompt.trim()}
              onClick={() => void handleSave()}
            >
              <Save className="h-3.5 w-3.5" />
              {t("roles.saveRole")}
            </Button>
          </div>
        </section>
      </div>
    </Drawer>
  );
}
