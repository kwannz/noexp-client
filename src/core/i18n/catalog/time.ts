import type { Catalog } from "./types";

export const timeCatalog = {
  "time.justNow": {
    en: "just now",
    zhCN: "刚刚",
    zhTW: "剛剛",
  },
  "time.minutesAgo": {
    en: "{count}m ago",
    zhCN: "{count} 分钟前",
    zhTW: "{count} 分鐘前",
  },
  "time.hoursAgo": {
    en: "{count}h ago",
    zhCN: "{count} 小时前",
    zhTW: "{count} 小時前",
  },
  "time.daysAgo": {
    en: "{count}d ago",
    zhCN: "{count} 天前",
    zhTW: "{count} 天前",
  },
} satisfies Catalog;
