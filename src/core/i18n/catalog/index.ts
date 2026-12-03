// Every UI string, one file per key namespace (the text before the first dot).
// Each key keeps its English, Simplified and Traditional Chinese text side by side;
// `satisfies Catalog` in each file makes a missing language a type error, and
// `pnpm check` (rule i18n-catalog) also rejects it.
import type { CatalogLocale } from "./types";
import { accountCatalog } from "./account";
import { appCatalog } from "./app";
import { artifactCatalog } from "./artifact";
import { askCatalog } from "./ask";
import { authCatalog } from "./auth";
import { bgCatalog } from "./bg";
import { browserCatalog } from "./browser";
import { budgetCatalog } from "./budget";
import { chatCatalog } from "./chat";
import { codeMetricsCatalog } from "./codeMetrics";
import { commonCatalog } from "./common";
import { composerCatalog } from "./composer";
import { composerSkillCatalog } from "./composerSkill";
import { computerCatalog } from "./computer";
import { delegateCatalog } from "./delegate";
import { diagCatalog } from "./diag";
import { diagnoseCatalog } from "./diagnose";
import { effortCatalog } from "./effort";
import { envCatalog } from "./env";
import { errorCatalog } from "./error";
import { fanoutCatalog } from "./fanout";
import { feedbackCatalog } from "./feedback";
import { filesCatalog } from "./files";
import { groundingCatalog } from "./grounding";
import { groupCatalog } from "./group";
import { homeCatalog } from "./home";
import { lanCatalog } from "./lan";
import { langCatalog } from "./lang";
import { layoutCatalog } from "./layout";
import { m6Catalog } from "./m6";
import { memoryCatalog } from "./memory";
import { modelsCatalog } from "./models";
import { monitorCatalog } from "./monitor";
import { monitorTabsCatalog } from "./monitorTabs";
import { narrationCatalog } from "./narration";
import { navCatalog } from "./nav";
import { permCatalog } from "./perm";
import { permSettingsCatalog } from "./permSettings";
import { phaseCatalog } from "./phase";
import { pluginsCatalog } from "./plugins";
import { queueCatalog } from "./queue";
import { reasoningCatalog } from "./reasoning";
import { reviewCatalog } from "./review";
import { rolesCatalog } from "./roles";
import { rulesCatalog } from "./rules";
import { schedulesCatalog } from "./schedules";
import { settingsCatalog } from "./settings";
import { sideCatalog } from "./side";
import { sidebarCatalog } from "./sidebar";
import { sidebarTagsCatalog } from "./sidebarTags";
import { skillsCatalog } from "./skills";
import { slidesCatalog } from "./slides";
import { splitCatalog } from "./split";
import { sshCatalog } from "./ssh";
import { staleBuildCatalog } from "./staleBuild";
import { starterCatalog } from "./starter";
import { studioCatalog } from "./studio";
import { tasksCatalog } from "./tasks";
import { terminalCatalog } from "./terminal";
import { timeCatalog } from "./time";
import { toastCatalog } from "./toast";
import { traceCatalog } from "./trace";
import { updateCatalog } from "./update";
import { usageCatalog } from "./usage";
import { versionsCatalog } from "./versions";
import { transcriptionCatalog } from "./transcription";
import { videoCatalog } from "./video";
import { wfCatalog } from "./wf";
import { workspaceCatalog } from "./workspace";
import { worktreeCleanupCatalog } from "./worktreeCleanup";

const CATALOG = {
  ...accountCatalog,
  ...appCatalog,
  ...artifactCatalog,
  ...askCatalog,
  ...authCatalog,
  ...bgCatalog,
  ...browserCatalog,
  ...budgetCatalog,
  ...chatCatalog,
  ...codeMetricsCatalog,
  ...commonCatalog,
  ...composerCatalog,
  ...composerSkillCatalog,
  ...computerCatalog,
  ...delegateCatalog,
  ...diagCatalog,
  ...diagnoseCatalog,
  ...effortCatalog,
  ...envCatalog,
  ...errorCatalog,
  ...fanoutCatalog,
  ...feedbackCatalog,
  ...filesCatalog,
  ...groundingCatalog,
  ...groupCatalog,
  ...homeCatalog,
  ...lanCatalog,
  ...langCatalog,
  ...layoutCatalog,
  ...m6Catalog,
  ...memoryCatalog,
  ...modelsCatalog,
  ...monitorCatalog,
  ...monitorTabsCatalog,
  ...narrationCatalog,
  ...navCatalog,
  ...permCatalog,
  ...permSettingsCatalog,
  ...phaseCatalog,
  ...pluginsCatalog,
  ...queueCatalog,
  ...reasoningCatalog,
  ...reviewCatalog,
  ...rolesCatalog,
  ...rulesCatalog,
  ...schedulesCatalog,
  ...settingsCatalog,
  ...sideCatalog,
  ...sidebarCatalog,
  ...sidebarTagsCatalog,
  ...skillsCatalog,
  ...slidesCatalog,
  ...splitCatalog,
  ...sshCatalog,
  ...staleBuildCatalog,
  ...starterCatalog,
  ...studioCatalog,
  ...tasksCatalog,
  ...terminalCatalog,
  ...timeCatalog,
  ...toastCatalog,
  ...traceCatalog,
  ...updateCatalog,
  ...usageCatalog,
  ...versionsCatalog,
  ...transcriptionCatalog,
  ...videoCatalog,
  ...wfCatalog,
  ...workspaceCatalog,
  ...worktreeCleanupCatalog,
};

export type TranslationKey = keyof typeof CATALOG;

/** One language's text for every key, read from the shared catalog. */
export function localeColumn(locale: CatalogLocale): Record<TranslationKey, string> {
  const column = {} as Record<TranslationKey, string>;
  for (const key of Object.keys(CATALOG) as TranslationKey[]) {
    column[key] = CATALOG[key][locale];
  }
  return column;
}
