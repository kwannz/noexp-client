import type { Catalog } from "./types";

export const lanCatalog = {
  "lan.notice": {
    en: "LAN mode: anyone on your local network who opens this address can use noexp on this computer without signing in. To stop sharing, restart the server without --lan or --bind.",
    zhCN: "局域网模式：同一局域网内任何人打开此地址，无需登录即可在这台电脑上使用 noexp。要停止共享，请不带 --lan 或 --bind 重新启动服务端。",
    zhTW: "區域網路模式：同一區域網路內任何人開啟此位址，無需登入即可在這台電腦上使用 noexp。要停止共享，請不帶 --lan 或 --bind 重新啟動伺服器。",
  },
  "lan.unknown": {
    en: "Could not confirm whether this page is reachable from your local network. If the server was started with --lan or --bind, anyone on the network can use noexp on this computer without signing in.",
    zhCN: "无法确认此页面是否可从局域网访问。如果服务端以 --lan 或 --bind 启动，同一局域网内任何人无需登录即可在这台电脑上使用 noexp。",
    zhTW: "無法確認此頁面是否可從區域網路存取。如果伺服器以 --lan 或 --bind 啟動，同一區域網路內任何人無需登入即可在這台電腦上使用 noexp。",
  },
} satisfies Catalog;
