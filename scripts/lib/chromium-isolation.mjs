// 职责：为真实测试浏览器选择不访问用户凭据库的存储后端。
// 边界与依赖：仅供隔离 Chromium 与 BrowserContext 池的启动器复用。
// 核心不变量：测试 Cookie 留在临时配置目录，macOS 不弹出系统钥匙串写入授权。
export const chromiumCredentialIsolation = ["--password-store=basic", "--use-mock-keychain"];
