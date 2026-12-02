import type { Catalog } from "./types";

export const reasoningCatalog = {
  "reasoning.thinking": {
    en: "Thinking · {seconds}",
    zhCN: "思考中 · {seconds}",
    zhTW: "思考中 · {seconds}",
  },
  "reasoning.thoughtFor": {
    en: "Thought for {seconds}",
    zhCN: "已深度思考 {seconds}",
    zhTW: "已深度思考 {seconds}",
  },
  "reasoning.label": {
    en: "Reasoning",
    zhCN: "思考过程",
    zhTW: "推理過程",
  },
} satisfies Catalog;
