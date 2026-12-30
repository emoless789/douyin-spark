# douyin-fire-playwright-worker

`douyin-fire` 的 Playwright 浏览器登录 worker：用 `playwright-core` 驱动本机真实 Chrome / Edge 打开抖音页面，用户在浏览器窗口中手动完成登录（扫码 / 验证码），worker 只把登录后的会话 Cookie 回传给 Rust 后端。

**边界**：浏览器只用于登录。后端把 Cookie 导入 `douyin_sessions` 后，好友同步、聊天列表与 IM 消息发送仍然只走协议通道（`signature/` sidecar），不经过 Playwright。

## 安装与运行

需要 Node.js 20+，以及本机已安装的 Chrome 或 Edge。

```powershell
cd playwright-worker
npm install          # 安装 playwright-core 与 yaml（不会下载浏览器）
node src/main.js     # 监听 http://127.0.0.1:8791
```

后端默认开启了 `playwright.auto_start`：当用户在登录面板点开「浏览器登录」时，后端会自动用 `node playwright-worker/src/main.js` 拉起 worker，一般无需手动启动。也可以关闭自动拉起、手动常驻本进程。

所有配置都在 `backend/config.yml` 的 `playwright` 段（与后端共用同一个文件），见 `backend/config.example.yml`。浏览器路径、无头模式、登录超时与各登录方式开关也可以在管理后台「运行参数」页调整（存数据库，立即生效，下一次打开浏览器时使用）。

## 为什么单独一个进程

- 与 `signature/` 隔离：签名 sidecar 会加载官方 `bdms` 脚本并替换部分 Node 全局对象，Playwright 需要正常的 Node 环境。
- 可选：worker 不可用时后端照常启动，协议登录（扫码 / 密码 / 验证码）与 IM 发送不受影响；`/api/health` 的 `playwright.ready` 为 `false`，登录面板仍会展示开关允许的方式并在开始时报错提示。

## HTTP 接口

监听 `playwright.host:playwright.port`（默认 `127.0.0.1:8791`）。设置 `playwright.token` 后除 `/healthz` 外的请求需要 `Authorization: Bearer <token>`。

### `GET /healthz?executable=`

```json
{ "ok": true, "service": "douyin-fire-playwright", "playwright": true, "browser": "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", "error": "" }
```

`playwright` 表示 `playwright-core` 是否可加载；`browser` 是找到的 Chrome / Edge 路径（`executable` 查询参数可临时覆盖探测目标）；`error` 给出不可用原因。

### `POST /session`

```json
{ "options": { "executable": "", "headless": false, "timeoutMinutes": 10 } }
```

关闭旧会话（如果存在），打开持久化 profile 的浏览器窗口并导航到 `https://www.douyin.com/`。返回当前快照：

```json
{
  "status": "waiting",
  "description": "请在打开的浏览器窗口中完成抖音登录（扫码或验证码）",
  "startedAt": 1798529207886,
  "finishedAt": null,
  "cookies": [],
  "cookieDomains": {},
  "account": null
}
```

`startedAt` 是单调递增的会话标识：后端用它判断某个用户轮询到的会话是否仍属于自己（共享 worker 同一时刻只有一个浏览器，新会话会替换旧会话）。

### `GET /session`

返回当前快照；没有会话时 404。登录成功（出现 `sessionid` 或 `sessionid_ss` Cookie）后 `status` 变为 `done`，`cookies` 为 douyin.com 域 Cookie 的 `{name, value}` 列表，`cookieDomains` 为 `name -> domain`（保留 `.douyin.com` 前导点以区分域 Cookie 与 host-only Cookie）。浏览器窗口保持打开，直到后端 `DELETE`、被新会话替换或超时。

### `DELETE /session?startedAt=<ms>`

关闭会话与浏览器窗口。带 `startedAt` 时只在当前会话仍是它时才关闭，避免误关其他用户新开的会话。

### `POST /shutdown`

关闭当前浏览器并退出 worker（后端优雅退出时调用）。

## 超时与失败

- 超过 `timeoutMinutes`（管理后台可调，1–60）未完成登录 → `status: "timeout"`，窗口关闭。
- 用户直接关闭浏览器窗口 → `status: "cancelled"`。
- 找不到浏览器 / 启动失败 → `status: "error"`，`description` 给出原因（管理后台可填写浏览器路径）。
- 新会话开始时旧会话被替换 → 旧会话不再能被其启动者读取，后端返回 `replaced`。

## 安全说明

- 只监听 `127.0.0.1`，不要暴露到公网；可设置 `playwright.token` 做鉴权。
- worker 只上报 Cookie 名称、值与域名元数据，不落盘；会话由后端存入 `douyin_sessions`。
- 后端导入时把 Cookie 域名收敛到 `douyin.com`，并只接受含 `sessionid` / `sessionid_ss` 的会话。
- 浏览器使用独立的持久化 profile（默认 `backend/data/playwright-profile`，已被 `.gitignore` 忽略），保留登录态，便于下次直接检测到已登录。
