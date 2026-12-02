import type { Catalog } from "./types";

export const filesCatalog = {
  "files.tab": {
    en: "Files",
    zhCN: "文件",
    zhTW: "檔案",
  },
  "files.openFolder": {
    en: "Open folder",
    zhCN: "打开文件夹",
    zhTW: "開啟資料夾",
  },
  "files.workspace": {
    en: "Workspace",
    zhCN: "工作区",
    zhTW: "工作區",
  },
  "files.newWorkspace": {
    en: "New workspace",
    zhCN: "新建工作区",
    zhTW: "新增工作區",
  },
  "files.projectName": {
    en: "Project name",
    zhCN: "项目名称",
    zhTW: "專案名稱",
  },
  "files.newWorkspaceLocation": {
    en: "Saved in Documents/noexp/today's date/project name with a short unique ID. An existing conversation with a folder keeps its folder; this starts a new conversation.",
    zhCN: "保存在文档/noexp/创建日期/项目名与短ID目录。已关联文件夹的对话保留原目录，新工作区将开启新对话。",
    zhTW: "儲存在文件/noexp/建立日期/專案名與短ID目錄。已關聯資料夾的對話保留原目錄，新工作區將開啟新對話。",
  },
  "files.workspaceCreated": {
    en: "Workspace created: {path}",
    zhCN: "工作区已创建：{path}",
    zhTW: "工作區已建立：{path}",
  },
  "files.revealWorkspace": {
    en: "Show in file manager",
    zhCN: "在文件管理器中打开",
    zhTW: "在檔案管理員中開啟",
  },
  "files.copyFolderPath": {
    en: "Copy folder path",
    zhCN: "复制目录路径",
    zhTW: "複製目錄路徑",
  },
  "files.pathCopied": {
    en: "Folder path copied",
    zhCN: "目录路径已复制",
    zhTW: "目錄路徑已複製",
  },
  "files.pathCopyFailed": {
    en: "Could not copy the path. Select and copy it directly.",
    zhCN: "未能复制路径，请直接选择路径并复制。",
    zhTW: "無法複製路徑，請直接選取路徑並複製。",
  },
  "files.chooseFolder": {
    en: "Open a folder to browse and edit its files.",
    zhCN: "打开文件夹，即可浏览和编辑其中的文件。",
    zhTW: "開啟資料夾，即可瀏覽和編輯其中的檔案。",
  },
  "files.saved": {
    en: "Saved",
    zhCN: "已保存",
    zhTW: "已儲存",
  },
  "files.newFile": {
    en: "New file",
    zhCN: "新建文件",
    zhTW: "新增檔案",
  },
  "files.newFolder": {
    en: "New folder",
    zhCN: "新建文件夹",
    zhTW: "新增資料夾",
  },
  "files.rename": {
    en: "Rename",
    zhCN: "重命名",
    zhTW: "重新命名",
  },
  "files.delete": {
    en: "Delete",
    zhCN: "删除",
    zhTW: "刪除",
  },
  "files.refresh": {
    en: "Refresh folders",
    zhCN: "刷新目录",
    zhTW: "重新整理目錄",
  },
  "files.initGit": {
    en: "Initialize Git",
    zhCN: "初始化 Git",
    zhTW: "初始化 Git",
  },
  "files.gitReady": {
    en: "Git initialized. No commit was created.",
    zhCN: "Git 已初始化，尚未创建提交。",
    zhTW: "Git 已初始化，尚未建立提交。",
  },
  "files.planReadOnly": {
    en: "Plan mode: files are read-only. Switch to Collaborate to edit.",
    zhCN: "计划模式下文件只读，切换到协作模式即可编辑。",
    zhTW: "計畫模式下檔案唯讀，切換到協作模式即可編輯。",
  },
  "files.filter": {
    en: "Filter loaded files",
    zhCN: "筛选已加载文件",
    zhTW: "篩選已載入檔案",
  },
  "files.loading": {
    en: "Loading…",
    zhCN: "正在加载…",
    zhTW: "正在載入…",
  },
  "files.emptyFolder": {
    en: "No accessible files in this folder.",
    zhCN: "此目录没有可访问的文件。",
    zhTW: "此目錄沒有可存取的檔案。",
  },
  "files.selectFile": {
    en: "Select a file to view or edit.",
    zhCN: "选择文件以查看或编辑。",
    zhTW: "選擇檔案以檢視或編輯。",
  },
  "files.unsaved": {
    en: "Unsaved",
    zhCN: "未保存",
    zhTW: "未儲存",
  },
  "files.reload": {
    en: "Reload file",
    zhCN: "重新载入文件",
    zhTW: "重新載入檔案",
  },
  "files.reference": {
    en: "Reference in chat",
    zhCN: "引用到对话",
    zhTW: "引用到對話",
  },
  "files.referenceMain": {
    en: "Add to main draft",
    zhCN: "引用到主任务草稿",
    zhTW: "引用到主任務草稿",
  },
  "files.referenceSide": {
    en: "Add to side chat draft",
    zhCN: "引用到侧聊草稿",
    zhTW: "引用到側聊草稿",
  },
  "files.attach": {
    en: "Attach to chat",
    zhCN: "作为附件加入对话",
    zhTW: "作為附件加入對話",
  },
  "files.attachHint": {
    en: "Add this file's saved text to the main draft as an attachment",
    zhCN: "把这个文件已保存的内容作为附件加入主任务草稿",
    zhTW: "把這個檔案已儲存的內容作為附件加入主任務草稿",
  },
  "files.attached": {
    en: "Attached {name} to the chat draft.",
    zhCN: "已把 {name} 作为附件加入对话草稿。",
    zhTW: "已把 {name} 作為附件加入對話草稿。",
  },
  "files.copyHere": {
    en: "Copy text files from this device here",
    zhCN: "从本机复制文本文件到这里",
    zhTW: "從本機複製文字檔案到這裡",
  },
  "files.copyDoneOne": {
    en: "Copied {count} file to {folder}.",
    zhCN: "已复制 {count} 个文件到 {folder}。",
    zhTW: "已複製 {count} 個檔案到 {folder}。",
  },
  "files.copyDoneOther": {
    en: "Copied {count} files to {folder}.",
    zhCN: "已复制 {count} 个文件到 {folder}。",
    zhTW: "已複製 {count} 個檔案到 {folder}。",
  },
  "files.copyNotText": {
    en: "{name} was not copied: only UTF-8 text files of up to 5 MiB can be copied.",
    zhCN: "{name} 未复制：只能复制不超过 5 MiB 的 UTF-8 文本文件。",
    zhTW: "{name} 未複製：只能複製不超過 5 MiB 的 UTF-8 文字檔案。",
  },
  "files.copyFailed": {
    en: "{name} was not copied: {reason}",
    zhCN: "{name} 未复制：{reason}",
    zhTW: "{name} 未複製：{reason}",
  },
  "files.workingTree": {
    en: "Working files",
    zhCN: "当前文件",
    zhTW: "目前檔案",
  },
  "files.lastCommit": {
    en: "Last commit",
    zhCN: "最近提交",
    zhTW: "最近提交",
  },
  "files.lastCommitReadOnly": {
    en: "Last commit: read-only. Selected lines are added to the draft with the commit and their exact text.",
    zhCN: "最近提交：只读。选中的行会连同提交编号和原文加入草稿。",
    zhTW: "最近提交：唯讀。選取的行會連同提交編號與原文加入草稿。",
  },
  "files.quoteSelection": {
    en: "Add selected text to draft",
    zhCN: "将选中文字加入草稿",
    zhTW: "將選取文字加入草稿",
  },
  "files.saveBeforeReference": {
    en: "Save the file before referencing its lines",
    zhCN: "请先保存文件，再引用对应行",
    zhTW: "請先儲存檔案，再引用對應行",
  },
  "files.save": {
    en: "Save",
    zhCN: "保存",
    zhTW: "儲存",
  },
  "files.binary": {
    en: "Binary files cannot be edited here.",
    zhCN: "二进制文件无法在此编辑。",
    zhTW: "二進位檔案無法在此編輯。",
  },
  "files.truncated": {
    en: "This file exceeds the preview limit. The partial preview is read-only.",
    zhCN: "文件超出预览大小限制，当前仅显示部分内容，无法编辑。",
    zhTW: "檔案超出預覽大小限制，目前僅顯示部分內容，無法編輯。",
  },
  "files.editor": {
    en: "Edit {path}",
    zhCN: "编辑 {path}",
    zhTW: "編輯 {path}",
  },
  "files.fileAction": {
    en: "File operation",
    zhCN: "文件操作",
    zhTW: "檔案操作",
  },
  "files.deleteConfirm": {
    en: "Delete this entry?",
    zhCN: "确认删除此项目？",
    zhTW: "確認刪除此項目？",
  },
  "files.deleteWarning": {
    en: "This removes the entry and any contents, including unsaved drafts. It cannot be undone here.",
    zhCN: "将删除此项目及其内容，包括未保存的草稿。此操作无法在此撤销。",
    zhTW: "將刪除此項目及其內容，包括未儲存的草稿。此操作無法在此復原。",
  },
  "files.relativePath": {
    en: "Path relative to the open folder",
    zhCN: "相对于当前文件夹的路径",
    zhTW: "相對於目前資料夾的路徑",
  },
  "files.cancel": {
    en: "Cancel",
    zhCN: "取消",
    zhTW: "取消",
  },
  "files.confirm": {
    en: "Confirm",
    zhCN: "确认",
    zhTW: "確認",
  },
  "files.discardTitle": {
    en: "Discard unsaved changes?",
    zhCN: "丢弃未保存的修改？",
    zhTW: "捨棄未儲存的修改？",
  },
  "files.discardBody": {
    en: "Reloading replaces this draft with the current file on disk.",
    zhCN: "重新载入会用磁盘上的当前文件替换草稿。",
    zhTW: "重新載入會以磁碟上的目前檔案替換草稿。",
  },
  "files.serverFolders": {
    en: "Folders are on the computer running noexp.",
    zhCN: "这里显示运行 noexp 的电脑上的文件夹。",
    zhTW: "這裡顯示執行 noexp 的電腦上的資料夾。",
  },
  "files.parentFolder": {
    en: "Parent folder",
    zhCN: "上级目录",
    zhTW: "上一層目錄",
  },
  "files.folderPath": {
    en: "Folder path",
    zhCN: "文件夹路径",
    zhTW: "資料夾路徑",
  },
  "files.browse": {
    en: "Browse",
    zhCN: "浏览",
    zhTW: "瀏覽",
  },
  "files.recent": {
    en: "Recent folders",
    zhCN: "最近打开",
    zhTW: "最近開啟",
  },
  "files.noSubfolders": {
    en: "No accessible subfolders. You can open this folder.",
    zhCN: "没有可访问的子目录，可以打开当前文件夹。",
    zhTW: "沒有可存取的子目錄，可以開啟目前資料夾。",
  },
  "files.nativePicker": {
    en: "Choose in system dialog",
    zhCN: "使用系统选择器",
    zhTW: "使用系統選擇器",
  },
  "files.useFolder": {
    en: "Open this folder",
    zhCN: "打开此文件夹",
    zhTW: "開啟此資料夾",
  },
  "files.createConversation": {
    en: "Could not create a conversation. Try again.",
    zhCN: "无法创建对话，请重试。",
    zhTW: "無法建立對話，請重試。",
  },
  "files.bindFailed": {
    en: "Could not open the folder.",
    zhCN: "无法打开文件夹。",
    zhTW: "無法開啟資料夾。",
  },
  "files.cleanupPending": {
    en: "The folder change was saved, but cleaning up the previous workspace's creation marker failed. It will be retried on the next folder change or restart: {error}",
    zhCN: "文件夹已切换，但清理上一个工作区的创建标记失败，下次切换文件夹或重启时会重试：{error}",
    zhTW: "資料夾已切換，但清理上一個工作區的建立標記失敗，下次切換資料夾或重新啟動時會重試：{error}",
  },
} satisfies Catalog;
