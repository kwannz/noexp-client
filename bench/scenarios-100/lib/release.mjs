// 职责：只读校验五目标打包清单、递归安全审计与 pi 固定哈希。
// 边界与依赖：复用唯一打包审计器，外国目标仅校验文件，不伪称原生运行。
// 核心不变量：缺失和篡改均失败，每个目标记录清单声明的源码版本。
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import path from "node:path";
import { auditPackage, verifyInventory } from "../../../scripts/package-client.mjs";
import { verifyFile, loadManifest } from "../../../scripts/pi-sidecar.mjs";
import { repo } from "../../app-eval/fixture.mjs";
import { record } from "./execution.mjs";
export async function packages(ctx) {
  const manifest = await loadManifest(repo);
  assert.equal(manifest.version, "1.7.0");
  await verifyFile(process.env.NOEXP_PI_BIN, manifest.assets[`${process.platform}-${process.arch}`].binarySha256, "host pi v1.7.0");
  const results = [];
  for (const target of ["macos-arm64", "macos-x64", "linux-x64", "linux-arm64", "windows-x64"]) {
    const dir = path.join(repo, "dist-release", target);
    const inventory = await verifyInventory(dir);
    const audit = await auditPackage(dir);
    const sums = await readFile(path.join(dir, "SHA256SUMS.txt"), "utf8");
    assert.ok(sums.trim().length > 0);
    results.push({ target, inventory, audit, nativeRuntime: "未测：这里只校验打包内容，未安装或启动这些包" });
  }
  return { ...await record(ctx, results, { targets: results.length, filesInspected: results.reduce((n, r) => n + r.audit.filesInspected, 0) }), status: "PASS_LOCAL_CONTRACT" };
}
