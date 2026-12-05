// 职责：向独立验收数据库写入可重现的大历史测试数据。
// 边界与依赖：仅使用真实 SQLite 事务；之后一律由生产服务读取、搜索和投影。
// 核心不变量：保留父子链和 FTS 触发器，夹具内容不进入产品或用户数据目录。
import { DatabaseSync } from "node:sqlite";
import { BENCH_MODEL } from "../lib/gateway.mjs";

export async function seedHistory(app, { count = 200, charsPerMessage = 2000 } = {}) {
  const chat = await app.client.command("create_conversation", { title: "App evaluation long history", activeModel: BENCH_MODEL });
  const db = new DatabaseSync(app.server.dbPath);
  try {
    db.exec("PRAGMA busy_timeout=5000; PRAGMA foreign_keys=ON; BEGIN IMMEDIATE");
    const insert = db.prepare(`INSERT INTO message_nodes
      (id, conversation_id, parent_id, children_ids_json, active_child_id, role, model, content, token_count, created_at)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`);
    const ids = Array.from({ length: count }, (_, i) => `app-eval-history-${chat.id}-${i}`);
    for (let i = 0; i < count; i += 1) {
      const content = `Historical ${i} 搜索验收编码\n` + "alpha bravo charlie delta echo ".repeat(Math.ceil(charsPerMessage / 31)).slice(0, charsPerMessage);
      insert.run(ids[i], chat.id, ids[i - 1] ?? null, JSON.stringify(ids[i + 1] ? [ids[i + 1]] : []), ids[i + 1] ?? null,
        i % 2 ? "assistant" : "user", i % 2 ? BENCH_MODEL : null, content, Math.ceil(content.length / 4), new Date().toISOString());
    }
    db.prepare("UPDATE conversations SET root_message_id = ? WHERE id = ?").run(ids[0], chat.id);
    db.exec("COMMIT");
    return { chat, ids, seededMessages: count, fixtureEstimatedTokens: count * Math.ceil(charsPerMessage / 4) };
  } finally { db.close(); }
}
