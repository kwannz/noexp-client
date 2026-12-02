import type { Catalog } from "./types";

export const memoryCatalog = {
  "memory.title": {
    en: "Memory Palaces",
    zhCN: "记忆宫殿",
    zhTW: "記憶宮殿",
  },
  "memory.subtitle": {
    en: "Isolated long-term memory libraries with multi-read, single-write mounting",
    zhCN: "物理隔离的长期记忆库，支持当前对话多读单写挂载",
    zhTW: "實體隔離的長期記憶庫，支援目前對話多讀單寫掛載",
  },
  "memory.newPalace": {
    en: "New Palace",
    zhCN: "新建宫殿",
    zhTW: "新增宮殿",
  },
  "memory.editPalace": {
    en: "Edit Palace",
    zhCN: "编辑宫殿",
    zhTW: "編輯宮殿",
  },
  "memory.createPalace": {
    en: "Create Palace",
    zhCN: "创建记忆宫殿",
    zhTW: "建立記憶宮殿",
  },
  "memory.deletePalace": {
    en: "Delete palace",
    zhCN: "删除宫殿",
    zhTW: "刪除宮殿",
  },
  "memory.palaceName": {
    en: "Palace Name",
    zhCN: "宫殿名称",
    zhTW: "宮殿名稱",
  },
  "memory.palaceNamePlaceholder": {
    en: "e.g. Work Engineering",
    zhCN: "例如：工作项目库",
    zhTW: "例如：工作專案庫",
  },
  "memory.backend": {
    en: "Storage Backend",
    zhCN: "存储后端",
    zhTW: "儲存後端",
  },
  "memory.backend.embedded": {
    en: "Embedded SQLite (Local file)",
    zhCN: "内嵌 SQLite（本地独立文件）",
    zhTW: "內嵌 SQLite（本機獨立檔案）",
  },
  "memory.backend.qdrant": {
    en: "External Qdrant (REST v1)",
    zhCN: "外部 Qdrant（REST v1）",
    zhTW: "外部 Qdrant（REST v1）",
  },
  "memory.externalUrl": {
    en: "Qdrant URL",
    zhCN: "Qdrant 地址",
    zhTW: "Qdrant 位址",
  },
  "memory.externalUrlPlaceholder": {
    en: "http://127.0.0.1:6333",
    zhCN: "http://127.0.0.1:6333",
    zhTW: "http://127.0.0.1:6333",
  },
  "memory.externalApiKey": {
    en: "Qdrant API Key (kept in a protected file in the app's data folder that only you can read)",
    zhCN: "Qdrant 密钥（存在应用数据文件夹里一个仅你可读的受保护文件中）",
    zhTW: "Qdrant 金鑰（存在應用程式資料夾裡一個僅你可讀的受保護檔案中）",
  },
  "memory.externalApiKeyPlaceholder": {
    en: "Leave empty if unauthenticated",
    zhCN: "无鉴权可留空",
    zhTW: "無驗證可留空",
  },
  "memory.externalApiKeySaved": {
    en: "API key saved in a protected file",
    zhCN: "密钥已存入受保护文件",
    zhTW: "金鑰已存入受保護檔案",
  },
  "memory.embeddingModel": {
    en: "Embedding Model",
    zhCN: "向量模型",
    zhTW: "向量模型",
  },
  "memory.embeddingDim": {
    en: "Vector Dim",
    zhCN: "向量维度",
    zhTW: "向量維度",
  },
  "memory.chunkSize": {
    en: "Chunk Size",
    zhCN: "分段大小",
    zhTW: "分段大小",
  },
  "memory.chunkOverlap": {
    en: "Chunk Overlap",
    zhCN: "分段重叠",
    zhTW: "分段重疊",
  },
  "memory.keywordOnly": {
    en: "Keyword-only mode",
    zhCN: "仅关键词检索",
    zhTW: "僅關鍵字檢索",
  },
  "memory.keywordOnlyHint": {
    en: "Memory search uses keywords in the selected palace.",
    zhCN: "在所选记忆宫殿中按关键词检索。",
    zhTW: "在所選記憶宮殿中以關鍵字檢索。",
  },
  "memory.savePalace": {
    en: "Save Palace",
    zhCN: "保存宫殿",
    zhTW: "儲存宮殿",
  },
  "memory.emptyPalacesTitle": {
    en: "No memory palaces yet",
    zhCN: "还没有记忆宫殿",
    zhTW: "尚未建立記憶宮殿",
  },
  "memory.emptyPalacesDesc": {
    en: "Create an isolated memory palace to remember preferences and project facts across conversations.",
    zhCN: "创建独立的记忆宫殿，在多个对话间安全保存你的偏好与项目事实。",
    zhTW: "建立獨立的記憶宮殿，在多個對話間安全保存你的偏好與專案事實。",
  },
  "memory.mountSection": {
    en: "Mounted for Current Conversation",
    zhCN: "当前对话挂载配置",
    zhTW: "目前對話掛載設定",
  },
  "memory.mountHint": {
    en: "Multiple palaces can be read; only the default write palace receives new memories.",
    zhCN: "支持同时挂载多个宫殿只读检索，仅默认写入宫殿接收新记忆。",
    zhTW: "支援同時掛載多個宮殿唯讀檢索，僅預設寫入宮殿接收新記憶。",
  },
  "memory.mountedRead": {
    en: "Mounted",
    zhCN: "已挂载",
    zhTW: "已掛載",
  },
  "memory.notMounted": {
    en: "Mount",
    zhCN: "挂载",
    zhTW: "掛載",
  },
  "memory.defaultWrite": {
    en: "Default write",
    zhCN: "默认写入",
    zhTW: "預設寫入",
  },
  "memory.setDefaultWrite": {
    en: "Set as write target",
    zhCN: "设为写入宫殿",
    zhTW: "設為寫入宮殿",
  },
  "memory.exportJson": {
    en: "Export",
    zhCN: "导出",
    zhTW: "匯出",
  },
  "memory.importJson": {
    en: "Import",
    zhCN: "导入",
    zhTW: "匯入",
  },
  "memory.rebuildIndex": {
    en: "Rebuild index",
    zhCN: "重建索引",
    zhTW: "重建索引",
  },
  "memory.entriesTitle": {
    en: "Stored Memories ({count})",
    zhCN: "已存记忆（{count}）",
    zhTW: "已存記憶（{count}）",
  },
  "memory.searchEntries": {
    en: "Search memories or room…",
    zhCN: "搜索记忆内容或房间…",
    zhTW: "搜尋記憶內容或房間…",
  },
  "memory.roomFilterPlaceholder": {
    en: "Room (optional)",
    zhCN: "按房间筛选（可选）",
    zhTW: "依房間篩選（選填）",
  },
  "memory.addEntryPlaceholder": {
    en: "Add an explicit memory to this palace…",
    zhCN: "手动添加一条长期记忆到此宫殿…",
    zhTW: "手動新增一條長期記憶至此宮殿…",
  },
  "memory.addEntryRoom": {
    en: "Room",
    zhCN: "房间",
    zhTW: "房間",
  },
  "memory.addEntryButton": {
    en: "Remember",
    zhCN: "记住",
    zhTW: "記住",
  },
  "memory.emptyEntries": {
    en: "No memories stored in this palace yet.",
    zhCN: "该记忆宫殿中暂无记忆条目。",
    zhTW: "此記憶宮殿中尚無記憶項目。",
  },
  "memory.source.auto_distill": {
    en: "Auto",
    zhCN: "自动沉淀",
    zhTW: "自動沉澱",
  },
  "memory.source.explicit_user": {
    en: "User",
    zhCN: "用户写入",
    zhTW: "使用者寫入",
  },
  "memory.source.explicit_model": {
    en: "Assistant",
    zhCN: "助手记住",
    zhTW: "助手記住",
  },
  "memory.source.tool_artifact": {
    en: "Artifact",
    zhCN: "产物记录",
    zhTW: "產物記錄",
  },
  "memory.deleteEntry": {
    en: "Delete memory",
    zhCN: "删除该条记忆",
    zhTW: "刪除此條記憶",
  },
  "memory.rememberedLabel": {
    en: "Remembered ({room}):",
    zhCN: "已记住（{room}）：",
    zhTW: "已記住（{room}）：",
  },
  "memory.undoRemember": {
    en: "Undo",
    zhCN: "撤销",
    zhTW: "復原",
  },
  "memory.undoDismiss": {
    en: "Dismiss remembered notice",
    zhCN: "关闭提示",
    zhTW: "關閉提示",
  },
  "memory.importSuccess": {
    en: "Imported {count} memories",
    zhCN: "已导入 {count} 条记忆",
    zhTW: "已匯入 {count} 條記憶",
  },
  "memory.rebuildSuccess": {
    en: "Rebuilt index for {count} memories",
    zhCN: "已为 {count} 条记忆重建索引",
    zhTW: "已為 {count} 條記憶重建索引",
  },
  "memory.importInvalid": {
    en: "Invalid JSON file: expected an array of memory entries.",
    zhCN: "JSON 文件格式无效：需要包含记忆条目数组。",
    zhTW: "JSON 檔案格式無效：需要包含記憶項目陣列。",
  },
} satisfies Catalog;
