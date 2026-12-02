import type { Catalog } from "./types";

export const errorCatalog = {
  "error.sto.summary": {
    en: "Local storage encountered an error.",
    zhCN: "本地存储读写失败。",
    zhTW: "本機儲存讀寫失敗。",
  },
  "error.sto.next": {
    en: "Check disk space and file permissions, then try again.",
    zhCN: "请检查磁盘空间与目录权限后重试。",
    zhTW: "請檢查磁碟空間與目錄權限後重試。",
  },
  "error.stoNotFound.summary": {
    en: "The requested conversation or record was not found.",
    zhCN: "未找到对应的对话或记录。",
    zhTW: "找不到對應的對話或紀錄。",
  },
  "error.stoNotFound.next": {
    en: "Refresh the list or create a new conversation.",
    zhCN: "请刷新列表或新建一个对话。",
    zhTW: "請重新整理列表或建立新對話。",
  },
  "error.net.summary": {
    en: "The model gateway could not complete this request.",
    zhCN: "模型网关未能完成本次请求。",
    zhTW: "模型閘道未能完成本次請求。",
  },
  "error.net.next": {
    en: "Verify your Gateway URL, API key, and network connection in Settings.",
    zhCN: "请在设置中检查网关地址、密钥与网络连接后重试。",
    zhTW: "請在設定中檢查閘道網址、金鑰與網路連線後重試。",
  },
  "error.gatewayAuth.summary": {
    en: "The gateway rejected your API key. Please check it in Settings.",
    zhCN: "网关拒绝了密钥，请到设置里检查。",
    zhTW: "閘道拒絕了金鑰，請到設定裡檢查。",
  },
  "error.gatewayAuth.next": {
    en: "Open Settings to verify your API key and gateway URL, then try again.",
    zhCN: "打开设置核对密钥与网关地址后重试。",
    zhTW: "打開設定核對金鑰與閘道網址後重試。",
  },
  "error.brw.summary": {
    en: "The ego lite browser tool ran into a problem.",
    zhCN: "ego lite 浏览器工具执行失败。",
    zhTW: "ego lite 瀏覽器工具執行失敗。",
  },
  "error.brw.next": {
    en: "Check that ego lite is installed and retry the page action.",
    zhCN: "请确认 ego lite 已安装并可用，然后重试操作。",
    zhTW: "請確認 ego lite 已安裝且可用，再重試操作。",
  },
  "error.spk.summary": {
    en: "Narration could not be rendered on this computer.",
    zhCN: "无法在本机生成配音。",
    zhTW: "無法在本機產生配音。",
  },
  "error.spk.next": {
    en: "Check the script and this computer's speech engine, then try again.",
    zhCN: "请检查文稿和本机的语音引擎，然后重试。",
    zhTW: "請檢查文稿與本機的語音引擎，然後重試。",
  },
  "error.stt.summary": {
    en: "The audio could not be transcribed on this computer.",
    zhCN: "无法在本机转写这段音频。",
    zhTW: "無法在本機轉寫這段音訊。",
  },
  "error.stt.next": {
    en: "Check the audio file and this computer's whisper.cpp program and model, then try again.",
    zhCN: "请检查音频文件以及本机的 whisper.cpp 程序和模型，然后重试。",
    zhTW: "請檢查音訊檔案以及本機的 whisper.cpp 程式與模型，然後重試。",
  },
  "error.vid.summary": {
    en: "The video could not be encoded with FFmpeg.",
    zhCN: "无法用 FFmpeg 编码这段视频。",
    zhTW: "無法用 FFmpeg 編碼這段影片。",
  },
  "error.vid.next": {
    en: "Check the images and FFmpeg on the computer running noexp, then try again.",
    zhCN: "请检查图片以及运行 noexp 的电脑上的 FFmpeg，然后重试。",
    zhTW: "請檢查圖片以及執行 noexp 的電腦上的 FFmpeg，然後重試。",
  },
  "error.ssh.summary": {
    en: "The remote SSH command could not be completed.",
    zhCN: "远程 SSH 命令执行失败。",
    zhTW: "遠端 SSH 指令執行失敗。",
  },
  "error.ssh.next": {
    en: "Verify host reachability, credentials, and read-only mode in SSH settings.",
    zhCN: "请在 SSH 面板检查主机连通性、凭据与只读模式设置。",
    zhTW: "請在 SSH 面板檢查主機連線、憑證與唯讀模式設定。",
  },
  "error.grd.summary": {
    en: "This action was declined and did not run.",
    zhCN: "你已拒绝本次操作，操作未执行。",
    zhTW: "你已拒絕本次操作，操作未執行。",
  },
  "error.grd.next": {
    en: "You can adjust your request or allow the action if you trust it.",
    zhCN: "可以调整指令，或在确认安全后重新允许执行。",
    zhTW: "你可以調整指令，或在確認安全後重新允許執行。",
  },
  "error.runCancel.summary": {
    en: "Generation was stopped.",
    zhCN: "已停止本次生成。",
    zhTW: "已停止本次生成。",
  },
  "error.runCancel.next": {
    en: "Partial output was kept; you can continue or retry anytime.",
    zhCN: "已保留已生成内容，可随时继续或重试。",
    zhTW: "已保留已生成內容，隨時可繼續或重試。",
  },
  "error.runLoop.summary": {
    en: "The run stopped after reaching the safety step limit.",
    zhCN: "运行触发安全步数上限，已自动停止。",
    zhTW: "執行觸發安全步數上限，已自動停止。",
  },
  "error.runLoop.next": {
    en: "Open Diagnostics to see repeated steps, or narrow the instruction.",
    zhCN: "可打开诊断面板查看重复步骤，或缩小任务范围后重试。",
    zhTW: "可開啟診斷面板檢視重複步驟，或縮小任務範圍後重試。",
  },
  "error.input.summary": {
    en: "Some required input is missing or invalid.",
    zhCN: "输入参数不完整或格式不正确。",
    zhTW: "輸入參數不完整或格式不正確。",
  },
  "error.input.next": {
    en: "Review the highlighted fields and try again.",
    zhCN: "请检查必填项与格式后重试。",
    zhTW: "請檢查必填欄位與格式後重試。",
  },
  "error.bug.summary": {
    en: "An unexpected internal defect stopped this operation.",
    zhCN: "程序内部异常导致当前操作中止。",
    zhTW: "程式內部異常導致目前操作中止。",
  },
  "error.bug.next": {
    en: "Copy diagnostics and inspect the Diagnostics timeline.",
    zhCN: "请点击「复制诊断信息」或打开诊断面板查看现场。",
    zhTW: "請點擊「複製診斷資訊」或開啟診斷面板查看現場。",
  },
  "error.generic.summary": {
    en: "The operation could not be completed.",
    zhCN: "本次操作未能完成。",
    zhTW: "本次操作未能完成。",
  },
  "error.update.summary": {
    en: "The desktop update could not be completed.",
    zhCN: "桌面更新未能完成。",
    zhTW: "桌面更新未能完成。",
  },
  "error.update.next": {
    en: "Check the update source in Settings, then try again.",
    zhCN: "请在设置中检查更新源，然后重试。",
    zhTW: "請在設定中檢查更新來源，然後重試。",
  },
  "error.updateStale.summary": {
    en: "This update offer has expired or changed.",
    zhCN: "这次更新的信息已过期或已变化。",
    zhTW: "這次更新的資訊已過期或已變更。",
  },
  "error.updateStale.next": {
    en: "Check for updates again, then install.",
    zhCN: "请重新检查更新，然后再安装。",
    zhTW: "請重新檢查更新，然後再安裝。",
  },
  "error.updateInstall.summary": {
    en: "The update could not be downloaded or installed.",
    zhCN: "更新未能下载或安装。",
    zhTW: "更新未能下載或安裝。",
  },
  "error.updateInstall.next": {
    en: "Check your connection and try again; if the reason mentions the signature, do not install this package.",
    zhCN: "请检查网络后重试；如果原因提到签名，请不要安装这个更新包。",
    zhTW: "請檢查網路後重試；如果原因提到簽章，請不要安裝這個更新套件。",
  },
  "error.withDetail": {
    en: "{summary} Reason: {detail}",
    zhCN: "{summary} 原因：{detail}",
    zhTW: "{summary} 原因：{detail}",
  },
  "error.generic.next": {
    en: "Try again, or copy diagnostics for details.",
    zhCN: "请稍后重试，或复制诊断信息排查原因。",
    zhTW: "請稍後重試，或複製診斷資訊排查原因。",
  },
  "error.fileConflict.summary": {
    en: "The file changed or the destination already exists.",
    zhCN: "文件已被修改，或目标名称已存在。",
    zhTW: "檔案已被修改，或目標名稱已存在。",
  },
  "error.fileConflict.next": {
    en: "Your draft is kept. Reload the file before saving again.",
    zhCN: "草稿已保留，请重新载入文件后再保存。",
    zhTW: "草稿已保留，請重新載入檔案後再儲存。",
  },
  "error.folderBinding.summary": {
    en: "The selected folder is no longer available at its bound location.",
    zhCN: "所选文件夹已无法从原位置访问。",
    zhTW: "所選資料夾已無法從原位置存取。",
  },
  "error.folderBinding.next": {
    en: "Open the folder again to continue.",
    zhCN: "请重新打开文件夹后继续。",
    zhTW: "請重新開啟資料夾後繼續。",
  },
  "error.runActive.summary": {
    en: "This conversation is still running, so its files can't be rolled back, reverted or committed yet.",
    zhCN: "这个对话仍在运行，暂时不能退回、退回文件或提交。",
    zhTW: "這個對話仍在執行，暫時不能退回、退回檔案或提交。",
  },
  "error.runActive.next": {
    en: "Wait for the reply to finish or stop it, then try again.",
    zhCN: "等回复结束或停止后再试。",
    zhTW: "等回覆結束或停止後再試。",
  },
  "error.sideContext.summary": {
    en: "This side chat has more reference content than the model can read at once.",
    zhCN: "此侧聊的参考内容超出了模型一次可读取的范围。",
    zhTW: "此側聊的參考內容超出了模型一次可讀取的範圍。",
  },
  "error.sideContext.next": {
    en: "Open it from an earlier message or shorten your current message. Your history is kept.",
    zhCN: "请从更早的消息开启侧聊，或缩短当前消息。聊天历史已保留。",
    zhTW: "請從更早的訊息開啟側聊，或縮短目前訊息。聊天歷史已保留。",
  },
  "error.contextOverflow.summary": {
    en: "The model refused this request: it is larger than the model's context window.",
    zhCN: "模型拒绝了这次请求：内容超出了模型的上下文窗口。",
    zhTW: "模型拒絕了這次請求：內容超出了模型的上下文視窗。",
  },
  "error.contextOverflow.next": {
    en: "Compact the conversation in the context panel, exclude long messages from the context, or switch to a model with a larger window. This request was not retried.",
    zhCN: "请在上下文面板压缩对话、把较长的消息排除出上下文，或换用窗口更大的模型。这次请求没有重试。",
    zhTW: "請在上下文面板壓縮對話、把較長的訊息排除出上下文，或換用視窗更大的模型。這次請求沒有重試。",
  },
  "error.contextOverflowRetry.summary": {
    en: "The request was larger than the model's context window.",
    zhCN: "这次请求超出了模型的上下文窗口。",
    zhTW: "這次請求超出了模型的上下文視窗。",
  },
  "error.contextOverflowRetry.next": {
    en: "Compacting the conversation and retrying once. The original messages are kept and can be restored.",
    zhCN: "正在压缩对话并重试一次。原文保留，可以恢复。",
    zhTW: "正在壓縮對話並重試一次。原文保留，可以恢復。",
  },
  "error.compactionNotStopped.summary": {
    en: "This conversation was not compacted.",
    zhCN: "这段对话没有压缩。",
    zhTW: "這段對話沒有壓縮。",
  },
  "error.compactionNotStopped.next": {
    en: "Compacting first stops the running reply or compaction, and it did not stop in time. Stop it yourself, then compact again.",
    zhCN: "压缩前会先停止正在进行的回复或压缩，但它没有及时停下。请手动停止它，再压缩一次。",
    zhTW: "壓縮前會先停止正在進行的回覆或壓縮，但它沒有及時停下。請手動停止它，再壓縮一次。",
  },
  "error.replyWhileCompacting.summary": {
    en: "The reply was not started because this conversation is being compacted.",
    zhCN: "这段对话正在压缩，回复没有开始。",
    zhTW: "這段對話正在壓縮，回覆沒有開始。",
  },
  "error.replyWhileCompacting.next": {
    en: "Wait for the compaction to finish, or stop it, then send again.",
    zhCN: "等压缩结束或先停止压缩，再发送一次。",
    zhTW: "等壓縮結束或先停止壓縮，再傳送一次。",
  },
  "error.nothingToCompact.summary": {
    en: "There is nothing to compact yet.",
    zhCN: "暂时没有可压缩的内容。",
    zhTW: "暫時沒有可壓縮的內容。",
  },
  "error.nothingToCompact.next": {
    en: "Compaction always keeps the latest message. Continue the conversation and compact later.",
    zhCN: "压缩总会保留最新一条消息。继续对话后再压缩。",
    zhTW: "壓縮總會保留最新一則訊息。繼續對話後再壓縮。",
  },
  "error.contextOverflowFailed.summary": {
    en: "Automatic compaction could not make the request fit the model's context window.",
    zhCN: "自动压缩未能让请求放进模型的上下文窗口。",
    zhTW: "自動壓縮未能讓請求放進模型的上下文視窗。",
  },
  "error.contextOverflowFailed.next": {
    en: "Text from the steps of this reply that finished is kept, and later requests still send it. Exclude long messages from the context, start a new chat, or switch to a model with a larger window.",
    zhCN: "这条回复中已完成步骤的文字会保留，之后的请求仍会发送。请把较长的消息排除出上下文、开启新对话，或换用窗口更大的模型。",
    zhTW: "這則回覆中已完成步驟的文字會保留，之後的請求仍會傳送。請把較長的訊息排除出上下文、開啟新對話，或換用視窗更大的模型。",
  },
  "error.cacheKeyRejected.summary": {
    en: "The gateway does not support a prompt cache key.",
    zhCN: "网关不支持缓存键。",
    zhTW: "閘道不支援快取鍵。",
  },
  "error.cacheKeyRejected.next": {
    en: "The request was sent again without it, and later requests leave it out. Nothing else changes.",
    zhCN: "这次请求已去掉它重新发送，之后的请求也不再携带。其他不受影响。",
    zhTW: "這次請求已去掉它重新傳送，之後的請求也不再攜帶。其他不受影響。",
  },
  "error.runItemNotSaved.summary": {
    en: "A tool call or its result could not be saved with this reply.",
    zhCN: "有一次工具调用或它的结果没能和这条回复一起保存。",
    zhTW: "有一次工具呼叫或它的結果沒能和這則回覆一起儲存。",
  },
  "error.runItemNotSaved.next": {
    en: "This reply continues. Later replies will not see that call or result; check free disk space if it happens again.",
    zhCN: "这条回复会继续。之后的回复看不到这次调用或结果；如果再次出现，请检查磁盘剩余空间。",
    zhTW: "這則回覆會繼續。之後的回覆看不到這次呼叫或結果；如果再次出現，請檢查磁碟剩餘空間。",
  },
  "error.compactionSummaryRefused.summary": {
    en: "The model's summary of earlier messages was incomplete, so nothing was compacted.",
    zhCN: "模型给出的较早消息摘要不完整，这次没有压缩。",
    zhTW: "模型給出的較早訊息摘要不完整，這次沒有壓縮。",
  },
  "error.compactionSummaryRefused.next": {
    en: "The original messages are unchanged. Try compacting again; if it keeps failing, check the details below.",
    zhCN: "原始消息没有变化。请再试一次压缩；如果一直失败，请查看下面的详情。",
    zhTW: "原始訊息沒有變化。請再試一次壓縮；如果一直失敗，請查看下面的詳情。",
  },
  "error.runItemsLeftOut.summary": {
    en: "An earlier reply's tool calls and results no longer fit this model's context window.",
    zhCN: "较早一条回复的工具调用与结果已经放不进这个模型的上下文窗口。",
    zhTW: "較早一則回覆的工具呼叫與結果已經放不進這個模型的上下文視窗。",
  },
  "error.runItemsLeftOut.next": {
    en: "This request sends that reply's text without them. To include them again, switch to a model with a larger window.",
    zhCN: "这次请求只发送那条回复的文字，不带它们。若要重新带上，请换用窗口更大的模型。",
    zhTW: "這次請求只傳送那則回覆的文字，不帶它們。若要重新帶上，請換用視窗更大的模型。",
  },
  "error.contextSilentOverflow.summary": {
    en: "The gateway reported more input for this request than the model's context window holds.",
    zhCN: "网关回报这次请求的输入量超过了模型的上下文窗口。",
    zhTW: "閘道回報這次請求的輸入量超過了模型的上下文視窗。",
  },
  "error.contextSilentOverflow.next": {
    en: "Part of the context may have been left out of this reply. The reply is kept and was not retried.",
    zhCN: "这条回复可能没有看到部分上下文。回复已保留，没有重试。",
    zhTW: "這則回覆可能沒有看到部分上下文。回覆已保留，沒有重試。",
  },
  "error.sideReference.summary": {
    en: "This reply belongs to the shared reference history.",
    zhCN: "这条回复属于共享的参考历史。",
    zhTW: "這則回覆屬於共享的參考歷史。",
  },
  "error.sideReference.next": {
    en: "Send a new message in the side chat to discuss it or request further work.",
    zhCN: "请在侧聊发送新消息，讨论这条回复或提出后续工作要求。",
    zhTW: "請在側聊傳送新訊息，討論這則回覆或提出後續工作要求。",
  },
  "error.sshRemoteMayRun.summary": {
    en: "Disconnected, but the remote commands could not be confirmed stopped. They may still be running.",
    zhCN: "已断开，但无法确认远端命令已停止，它们可能仍在运行。",
    zhTW: "已中斷連線，但無法確認遠端指令已停止，它們可能仍在執行。",
  },
  "error.sshRemoteMayRun.next": {
    en: "Connect again and check the remote host, and stop those commands there if needed.",
    zhCN: "请重新连接并检查远端主机，必要时在远端停止这些命令。",
    zhTW: "請重新連線並檢查遠端主機，必要時在遠端停止這些指令。",
  },
  "error.modelUnsynced.summary": {
    en: "The NOEXP model list has not been synced yet, so this model cannot be checked. Nothing was saved.",
    zhCN: "尚未同步 NOEXP 模型列表，无法检查这个模型。未保存任何内容。",
    zhTW: "尚未同步 NOEXP 模型清單，無法檢查這個模型。未儲存任何內容。",
  },
  "error.modelUnsynced.next": {
    en: "Test the connection or sync models in Settings, then try again.",
    zhCN: "请在设置中测试连接或同步模型，然后重试。",
    zhTW: "請在設定中測試連線或同步模型，然後重試。",
  },
  "error.modelNotOffered.summary": {
    en: "This model is not in the NOEXP model list last synced. Nothing was saved.",
    zhCN: "这个模型不在最近一次同步的 NOEXP 模型列表中。未保存任何内容。",
    zhTW: "這個模型不在最近一次同步的 NOEXP 模型清單中。未儲存任何內容。",
  },
  "error.modelNotOffered.next": {
    en: "Choose a listed model, or sync models in Settings to refresh the list.",
    zhCN: "请选择列表中的模型，或在设置中同步模型以刷新列表。",
    zhTW: "請選擇清單中的模型，或在設定中同步模型以重新整理清單。",
  },
  "error.apiKeyWhitespace.summary": {
    en: "The API key contains spaces or line breaks, so it cannot be a key. Nothing was saved.",
    zhCN: "API 密钥中含有空格或换行，不可能是密钥。未保存任何内容。",
    zhTW: "API 金鑰中含有空格或換行，不可能是金鑰。未儲存任何內容。",
  },
  "error.apiKeyWhitespace.next": {
    en: "Paste only the key itself (NOEXP keys start with sk-), without any surrounding text.",
    zhCN: "请只粘贴密钥本身（NOEXP 密钥以 sk- 开头），不要带其他文字。",
    zhTW: "請只貼上金鑰本身（NOEXP 金鑰以 sk- 開頭），不要帶其他文字。",
  },
  "error.apiKeyTooLong.summary": {
    en: "The API key is longer than a key can be. Nothing was saved.",
    zhCN: "API 密钥超过了密钥可能的长度。未保存任何内容。",
    zhTW: "API 金鑰超過了金鑰可能的長度。未儲存任何內容。",
  },
  "error.apiKeyTooLong.next": {
    en: "Paste only the key itself (NOEXP keys start with sk-), without any surrounding text.",
    zhCN: "请只粘贴密钥本身（NOEXP 密钥以 sk- 开头），不要带其他文字。",
    zhTW: "請只貼上金鑰本身（NOEXP 金鑰以 sk- 開頭），不要帶其他文字。",
  },
} satisfies Catalog;
