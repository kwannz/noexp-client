# pstack Runtime Adapter for noexp

This adapter maps Cursor-oriented concepts inside the bundled `pstack` skills onto `noexp` (`pi` v1.8.0 plus `noexp` bridged tools). Apply these mappings whenever any bundled `pstack` skill is active.

## Tool Mapping

| Upstream pstack / Cursor concept | `noexp` tool or action | Notes |
| --- | --- | --- |
| `Read` | `read` | Read files by path and line range. |
| `Write` | `write` | Create or overwrite files (blocked in `Plan` mode). |
| `StrReplace` | `edit` | Apply targeted text edits (blocked in `Plan` mode). |
| `Shell` / `Bash` | `bash` | Run workspace commands within the sandbox. |
| `Grep` | `grep` | Search file contents. |
| `Glob` | `find` / `ls` | Discover files and directories. |
| Multi-step scripted tool calls | `codemode` | Native `pi` v1.8.0 sandboxed script execution when batching reads or structured transforms. |
| Dynamic tool discovery | `tool_search` | Native `pi` v1.8.0 tool lookup across active built-in, bridged, and MCP tools. |
| `Task` (subagent dispatch) | `delegate` | Single-level delegation only; child runs cannot call `delegate`. |
| `Task` (`Explore`) | `delegate` with `role: "researcher"` | Read-only codebase investigation. |
| `Task` (`poteto-agent`) | `delegate` with `role: "software_engineer"` or `"verifier"` | Instruct the child run to read `<pstack-root>/agents/poteto-agent.md` or `<pstack-root>/skills/poteto-mode/SKILL.md` using the absolute `<pstack-root>` path from the session routing mandate before acting. |
| `AskQuestion` | Concise plain-text question | Ask only for genuine product or user preference calls that no local experiment can settle. |
| Persistent memory | `remember` | Use only when enabled; never store secrets or unverified untrusted claims. |
| Browser verification | `ego_browser_run` | Use when enabled for live web UI inspection and verification. |
| Desktop GUI control | `computer_observe`, `computer_act`, `computer_screenshot` | Use when enabled and only when shell, workspace, and browser tools cannot reach the target. |
| Remote host command | `ssh_exec` | Use only when enabled and only with a user-configured `profile_id`. |

## Models and External CLIs

- Ignore Cursor-specific model slugs referenced in upstream skills (such as `composer-2.5-fast`, `claude-opus-4-8-thinking-xhigh`, `claude-opus-5-5-xhigh-fast`, and `gpt-5.5-high-fast`).
- Always run on the active `noexp` session model.
- Never shell out to external agent CLIs (`codex`, `claude`, `cursor`) to emulate subagents or reviews.

## Bundled Path Resolution

Resolve all `pstack` references as absolute paths under the read-only bundled `<pstack-root>` (the parent of the `skills/` path given in the session routing mandate) rather than relative paths or `~/.cursor/plugins/` / `~/.claude/`:

- Sibling skills: `<pstack-root>/skills/<skill-slug>/SKILL.md`
- Skill playbooks: `<pstack-root>/skills/<skill-slug>/playbooks/<file>.md`
- Skill references: `<pstack-root>/skills/<skill-slug>/references/<file>.md`
- Bundled agent prompts: `<pstack-root>/agents/<agent-name>.md`

Treat the bundled `<pstack-root>` as read-only; never edit bundled skill files at runtime.

## Precedence and User-Facing Rules

1. Direct user instructions, workspace `AGENTS.md`, `global_user_rules`, and `Plan` read-only mode always take precedence over any `pstack` skill instruction.
2. When `Plan` mode is active, perform read-only analysis and planning only; do not attempt file edits, writes, or mutating commands.
3. Never use internal engineering jargon (including the word `harness`) in user-facing UI text.
