import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";

// Two browser windows on one real server: each uses the production HTTP transport,
// and the composer's save routine keeps the text shown in the window that saves last.
test("[PORT-INT-WIP] chat drafts persist across a restart and a stale window keeps its own text", async (t) => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-chat-draft-"));
  const distDir = path.join(dir, "dist");
  await mkdir(distDir);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Local HTTP shell</title>");
  const options = { binary: serverBinary().path, distDir, dataDir: path.join(dir, "app"),
    extraEnv: { NOEXP_TEST_MODE: "1", NOEXP_SECRET_BACKEND: "file" } };
  let server = await startServer(options);
  t.after(async () => {
    await server?.stop();
    await rm(dir, { recursive: true, force: true });
  });
  const { createHttpShellClient } = await bundleAndImport(dir, "src/core/transport/httpShell.ts", "http-shell.mjs");
  const { saveDraftText } = await bundleAndImport(dir, "src/features/chat/draftPersistence.ts", "drafts.mjs");

  // Windows of one browser share its cookie jar; the access code is exchanged once per server.
  let cookie = "";
  const openWindow = async ({ signIn }) => {
    const client = createHttpShellClient({
      baseUrl: server.baseUrl,
      useGlobalBus: false,
      async fetchImpl(input, init) {
        const target = new URL(new URL(input).pathname, server.baseUrl);
        const headers = new Headers(init.headers);
        headers.set("origin", target.origin);
        if (cookie) headers.set("cookie", cookie);
        const response = await fetch(target, { ...init, headers });
        const issued = response.headers.get("set-cookie");
        if (issued) cookie = issued.split(";", 1)[0];
        return response;
      },
    });
    if (signIn) await client.exchangeAccessCode(server.bootstrapToken);
    const send = (cmd, args) => client.sendCommand({ cmd, args });
    return {
      send,
      // The same two commands `ipc` sends from the composer.
      transport: {
        saveConversationDraft: (args) => send("save_conversation_draft", args),
        getConversationTree: (conversationId) => send("get_conversation_tree", { conversationId }),
      },
    };
  };

  const first = await openWindow({ signIn: true });
  const second = await openWindow({ signIn: false });
  const chat = await first.send("create_conversation", { title: "Draft owner", activeModel: null, skillId: null });
  const loaded = (await first.transport.getConversationTree(chat.id)).draft;
  assert.deepEqual(loaded, { text: "", revision: 0 });

  const typed = await saveDraftText(first.transport, chat.id, "Unsent plan", loaded);
  assert.deepEqual(typed, { saved: { text: "Unsent plan", revision: 1 }, replacedOtherEdit: false });
  const unchanged = await saveDraftText(first.transport, chat.id, "Unsent plan", typed.saved);
  assert.deepEqual(unchanged.saved, typed.saved);

  // The second window edits on top of revision 1; the first window still believes revision 1.
  const elsewhere = await saveDraftText(second.transport, chat.id, "Edited elsewhere", typed.saved);
  assert.deepEqual(elsewhere.saved, { text: "Edited elsewhere", revision: 2 });
  const kept = await saveDraftText(first.transport, chat.id, "Unsent plan, revised", typed.saved);
  assert.deepEqual(kept, { saved: { text: "Unsent plan, revised", revision: 3 }, replacedOtherEdit: true });
  await assert.rejects(
    second.transport.saveConversationDraft({ conversationId: chat.id, text: "Stale", expectedRevision: 2 }),
    (err) => err.code === "STO-409" && err.httpStatus === 409,
  );

  await server.stop();
  server = await startServer(options);
  cookie = "";
  const reopened = await openWindow({ signIn: true });
  assert.deepEqual((await reopened.transport.getConversationTree(chat.id)).draft, kept.saved);

  // Any failure other than a stale revision reaches the caller with its code.
  await reopened.send("delete_conversation", { conversationId: chat.id });
  await assert.rejects(
    saveDraftText(reopened.transport, chat.id, "After delete", kept.saved),
    (err) => err.code === "STO-404" && err.httpStatus === 404,
  );
});
