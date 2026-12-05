// 职责：读取基准独立数据目录中的实际凭据文件类型与权限。
// 边界与依赖：仅用 lstat 观察 .noexp_secret，不读凭据内容或跟随符号链接。
// 核心不变量：缺失和读取失败直接报错，0600 由实际文件元数据计算。
import fs from "node:fs";
import path from "node:path";

export function credentialFileState(dataDir) {
  const metadata = fs.lstatSync(path.join(dataDir, ".noexp_secret"));
  return { regularFile: metadata.isFile(), mode: (metadata.mode & 0o7777).toString(8).padStart(4, "0") };
}
