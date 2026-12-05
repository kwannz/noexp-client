#!/usr/bin/env node
// 职责：提供 pnpm bench:100 的选择器与完整百场景入口。
// 边界与依赖：登记校验后交给隔离执行器，产物只写 bench/results。
// 核心不变量：不匹配参数失败；真实失败非零退出；局部运行明确保留范围。
import { scenarios } from "./registry.mjs";
import { parseOptions, validateRegistry } from "./lib/schema.mjs";
import { runScenarios } from "./lib/runner.mjs";

validateRegistry(scenarios);
process.exitCode = await runScenarios(scenarios, parseOptions(process.argv.slice(2)));
