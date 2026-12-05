// 职责：登记安全红队、存储耐久、长稳与五目标发布文件验收。
// 边界与依赖：不可变契约只执行不编辑，跨 OS 结论明确限制为本地契约。
// 核心不变量：真实沙箱、套接字、进程及数据库证据不得被静态字符串替代。
import { scenario } from "../lib/schema.mjs";
import { nodeCase, rustCase, legacyCase, sequence } from "../lib/execution.mjs";
import { runSecurity } from "../../scenarios/security.mjs";
import { stress } from "../lib/ui.mjs";
import { packages } from "../lib/release.mjs";
export const S091 = scenario("S091", "真实 pi 恶意工作区与秘密路径沙箱", "All", "Security", rustCase("app", "pi_redteam_e2e", "redteam_hostile_workspace_confinement_env_scrubbing_plan_gate_and_lan_rejection"));
export const S092 = scenario("S092", "APFS 混合大小写和前缀绕过拒绝", "All", "Security", rustCase("drivers", "pi_sandbox_tests", "macos_sandbox_refuses_sensitive_workspace_roots_and_blocks_mixed_case_secret_filenames"));
export const S093 = scenario("S093", "Linux bwrap 大树边界与真实 UDS 转发", "All", "Security", sequence(rustCase("drivers", "pi_scan_capacity", "bench_100_real_500k_scan_accepts_limit_and_refuses_one_more_entry", "真实 500000 / 500001 条目边界；未在 macOS 运行 Linux bwrap"), rustCase("drivers", "pi_sandbox_tests", "linux_bwrap_large_repo_and_property_tests_enforce_confinement_and_prefix_guards", "macOS 本地生成参数和真实文件扫描；Linux bwrap 原生隔离未测"), nodeCase("tests/pi-extension.test.mjs", "startUdsLoopbackRelay bridges", "真实环回套接字与 UDS 数据传递")));
export const S094 = scenario("S094", "SSRF 私网 IMDS 映射地址与 DNS 固定", "All", "Security", rustCase("net", "lib", "ce12_qdrant_blocks_ssrf_targets_and_redirects_before_reaching_internal_listener"));
export const S095 = scenario("S095", "多层 JSON 转义后的日志密钥脱敏", "All", "Security", rustCase("app", "log_redaction_after_escapes", ""));
export const S096 = scenario("S096", "CE-04 generation 合并与墓碑不复活", "All", "Security", rustCase("store", "integration", "ce04_secret_slot_merge::property_"));
export const S097 = scenario("S097", "SQLite 指纹漂移 WAL 归档与恢复", "All", "Security", rustCase("store", "lib", "ce01_drifted_v044_v048_v049_and_wal_legacy_databases_archive_losslessly_and_rebuild_cleanly"));
export const S098 = scenario("S098", "HTTP Cookie CSRF Host Origin 真实边界", "All", "HTTP_API", legacyCase(runSecurity, ["D1", "D2", "D3", "D4", "D7"]));
export const S099 = scenario("S099", "二十轮对话十次 PTY 长稳 RSS 与回收", "All", "WebUI", stress);
export const S100 = scenario("S100", "五目标 SHA256、pi 锁定和递归密钥审计", "All", "Package", packages);
