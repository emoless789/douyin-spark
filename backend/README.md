# 火种后端（axum）

`douyin-fire` 的 HTTP API 与自动化调度服务（前后端分离，仅提供 `/api`，不托管前端静态文件）：axum 0.8 + PostgreSQL（sqlx）+ tokio，提供账号会话、工作区数据（好友 / 计划 / 发送记录 / 偏好）、真实抖音扫码 / 密码登录、定时发送。

## 运行

```powershell
# 1) 可选：真实抖音协议签名 sidecar（默认 http://127.0.0.1:8790）
node ..\signature\src\server.js

# 2) 准备 PostgreSQL（示例；生产请换成受管数据库并设置强密码）
docker run -d --name douyin-fire-pg -e POSTGRES_PASSWORD=postgres -e POSTGRES_DB=spark -p 5432:5432 postgres:17-alpine

# 3) 后端（默认 http://127.0.0.1:8787，首次启动自动建表）
#    数据库地址写在 backend\config.yml（首次使用：复制 config.example.yml 为 config.yml 再修改）
copy config.example.yml config.yml
cargo run --bin backend
```

# 4) 前端（另开终端；Vite 会把 /api 代理到 127.0.0.1:8787）
cd ..\frontend
npm run dev
```

浏览器打开 `http://localhost:5173`。后端只提供 `http://127.0.0.1:8787/api/*`，访问非 `/api` 路径返回 404 JSON。生产环境可执行 `npm run build` 后由独立静态服务器（如 Nginx）托管 `frontend/dist`，并把 `/api` 反代到后端即可。

签名 sidecar 不可用时后端不会启动（启动前检测失败并退出）。前端连接页只在健康检查回报 `"signer": true` 时显示真实扫码 / 密码登录。

## 配置

所有配置都写在 `config.yml` 中，**不使用环境变量**。

- 后端从启动目录读取 `config.yml`（通常是 `backend/`）。签名服务（`signature/`）与前端（`frontend/vite.config.ts`）读取 `../backend/config.yml` 中各自的段落。
- 模板为 `config.example.yml`，复制为 `config.yml` 后按需修改；`config.yml` 含密钥，已被 `.gitignore` 忽略。
- 每个键都可以省略，省略时使用默认值。唯一必填的是 `database.url`，缺失时启动报错。

```yaml
database:
  url: "postgres://用户:密码@主机:5432/数据库名"
```

下表列出后端使用的键（签名服务与前端的键见 `signature/README.md` 与 `config.example.yml`）：

| 键 | 默认值 | 说明 |
|---|---|---|
| `server.bind` | `127.0.0.1:8787` | 监听地址 |
| `server.cors_origins` | `http://localhost:5173`、`http://127.0.0.1:5173` | 允许携带凭据的跨域来源（列表）；同源部署或 Vite 代理时无需改 |
| `server.cookie_secure` | `false` | HTTPS 部署时设为 `true`，会话 Cookie 加 `Secure` |
| `server.session_ttl_days` | `30` | 登录会话有效天数 |
| `database.url` | 无（必填） | PostgreSQL 连接串；启动时自动建表，`state_json` 为 `JSONB` |
| `database.test_url` | `postgres://postgres:postgres@127.0.0.1:5432/postgres` | 集成测试使用的服务器 |
| `signer.url` | `http://127.0.0.1:8790` | 签名 sidecar 地址 |
| `signer.token` | 空 | sidecar 设置了 `signer.token` 时填同一个值 |
| `douyin.web_base` | `https://www.douyin.com` | 抖音 Web 源站（聊天昵称补全等签名 JSON 请求）；测试可指向本地 mock |
| `douyin.imapi_base` | `https://imapi.douyin.com` | 抖音 IM protobuf 接口源站（聊天列表 / 历史 / 已读 / 发送）；测试可指向本地 mock |
| `douyin.im_report_access_key` | 空（使用内置页面 key） | 发送前一致性上报（`aweme/v1/im/consistency/action/report`）的页面 `access_key`；抖音前端改版后如上报被拒或发送仍返回 `check_code=8610`，换成聊天页 action manager 里的新值 |
| `storage.device_path` | `backend/data/device.json` | 抖音设备标识（`s_v_web_id` / `ttwid`）持久化路径 |
| `scheduler.enabled` | `true` | 是否运行后台定时发送任务 |
| `scheduler.interval_secs` | `15` | 调度器轮询间隔（秒，最小 1） |
| `log.filter` | `info,sqlx::postgres::notice=off` | 日志过滤规则（tracing 语法） |
| `log.color` | `auto` | `auto`（仅终端输出时着色）、`always`、`never` |
| `probe.*` | 全部关闭 | 调试工具 `probe` 的开关，正常使用保持默认 |


## API 概览

所有接口在 `/api` 下，JSON 请求 / 响应；错误统一为 `{ "error": "..." }`。认证使用 HttpOnly、SameSite=Lax 的 `hz_session` Cookie（也接受 `Authorization: Bearer <token>`）。

| 方法与路径 | 说明 |
|---|---|
| `GET /api/health` | 服务与签名 sidecar 状态：`{ ok, signer, signer_bdms }` |
| `POST /api/auth/register` | `{name,email,password}` → 201，新账号工作区为空 |
| `POST /api/auth/login` | `{email,password}` → 设置会话 Cookie，返回工作区 |
| `POST /api/auth/logout` | 删除会话并清除 Cookie |
| `POST /api/auth/password` | `{currentPassword,newPassword}` → 修改密码；其它设备的会话全部失效，当前会话保留。当前密码错误返回 400 |
| `DELETE /api/auth/account` | `{password}` → 验证密码后永久删除账号（会话、抖音凭证级联删除）并清除 Cookie |
| `GET /api/workspace` | 返回完整 `AppState`（`user, douyin, sparks, schedules, history, prefs, startedAt`） |
| `PATCH /api/workspace/profile` | `{name,email}` |
| `PATCH /api/workspace/prefs` | `{notifyFailure?, notifySummary?}` |
| `POST /api/sparks` | 新增好友及其守护计划（`name, douyinId, tone, time, days, messages, enabled?, conversationId?, conversationShortId?, conversationType?`）；`conversationId` 重复返回 409 |
| `PUT /api/schedules/{id}` | 保存计划（`time, days, messages, enabled`） |
| `POST /api/schedules/{id}/toggle` | 暂停 / 恢复计划；可带 `{enabled}` 指定目标状态（重复请求幂等） |
| `POST /api/schedules/{id}/send` | 立即发送（同一计划每天最多一条；返回更新后的工作区，失败会记为 failed 记录） |
| `POST /api/deliveries/{id}/retry` | 重试失败的发送记录 |
| `POST /api/douyin/qr` | 开始 / 刷新真实扫码登录，返回 `{status, expires_at, qr_serial}` |
| `GET /api/douyin/qr/status` | 轮询扫码状态（后端节流到约 2.2 秒一次上游请求）；`done` 时带 `account` |
| `GET /api/douyin/qr/image` | 当前用户二维码 PNG（`Cache-Control: no-store`） |
| `DELETE /api/douyin/qr` | 取消当前扫码流程 |
| `POST /api/douyin/password` | `{account,password}` 真实密码登录（密码只转发给 sidecar 签名，不落库、不写日志） |
| `GET /api/douyin/chats?limit=100` | 真实抖音聊天列表（按最近消息倒序；`limit` 1–300）：`{chats: [{conversationId, conversationType, conversationShortId, name, avatar?, isGroup, peerUid?, peerSecUid?, lastMessage?, lastMessageTime, lastMessageIndex?, unreadCount, streakDays, streakExpiresAt?, sparkStatus, sparkStatusText?, sparkStatusUntil?}]}`，`streakDays` 为抖音火花天数（重燃中 / 待重燃时为待恢复的原天数，无火花为 0）；`sparkStatus` 为火花状态：`lit` 今日已点亮、`unlit` 今日未点亮（灰火花）、`rekindling` 重燃中、`pending` 待重燃、`none` 无火花，`sparkStatusText` 是抖音原文（如 `重燃中 1/3`、`2 天后消失`），`sparkStatusUntil` 是当前状态窗口结束的毫秒时间戳（通常为次日零点）；直聊昵称经签名的 `im/user/info` 补全，失败保留备注/兜底名 |
| `GET /api/douyin/chats/messages` | 会话历史一页：`conversationId, conversationType, conversationShortId`，可选 `cursor`（上一页 `nextCursor`，空为最新一页）、`limit`（1–100）；返回 `{messages: [{serverMessageId, index, senderUid, senderSecUid?, messageType, text, time, isMine}], nextCursor, hasMore}` |
| `POST /api/douyin/chats/read` | `{conversationId, conversationType, conversationShortId, readIndex}` 在抖音服务器标记已读（`v3/conversation/mark_read`） |
| `DELETE /api/douyin` | 断开抖音连接（保留好友、计划与记录） |

数据变更接口都返回完整的最新工作区，前端（axios）直接用响应替换本地状态。

## 数据与安全

- 密码使用 Argon2id 哈希（并发哈希用信号量限制为 4，避免内存耗尽）；会话令牌 32 字节随机值，数据库只存 SHA-256 摘要。未知邮箱登录也会执行一次等价哈希校验，避免通过响应时间枚举邮箱。
- 认证接口按 IP / 邮箱做固定窗口限流（注册 20 次/10 分钟/IP、5 次/10 分钟/邮箱；登录 30 次/5 分钟/IP、8 次/5 分钟/邮箱；抖音密码登录与二维码开始按用户限流），超限返回 `429`。
- 所有变更请求（POST/PUT/PATCH/DELETE）带 `Origin` 头时，只接受同 Host 或 `CORS_ORIGINS` 白名单来源，否则返回 `403`；会话 Cookie 为 `HttpOnly; SameSite=Lax`，与 JSON 请求体和 CORS 白名单共同防 CSRF。
- 每个用户的工作区、抖音会话相互隔离；调度器与手动发送 / 重试共用按用户粒度的互斥锁，避免同一计划并发重复发送。发送结果只记录不回写会话，避免与并发重连互相覆盖。
- PostgreSQL 表：`users`（含 `state_json` JSONB 工作区）、`sessions`、`douyin_sessions`（Cookie / 设备 / 账号资料 JSON）。工作区变更在事务内用 `SELECT ... FOR UPDATE` 锁行，并发写入不会互相覆盖。
- 发送要求账号已连接真实抖音会话（扫码 / 密码登录保存 Cookie），未连接时发送会记为失败；真实连接按浏览器顺序调用：先经 sidecar 加密并签名提交 `www.douyin.com/aweme/v1/im/consistency/action/report`（用同一 `client_message_id` 与内容 MD5 登记本次发送），再取 identity security token，最后调用 imapi `v1/message/send`。缺少 action report 时 `message/send` 会返回 `check_code=8610`；action report 失败会直接中止本次发送。
- 火花状态来自会话扩展字段 `a:consecutive_chat_data`（`flame_infos` 按时间窗口给出 `state`：`1` 已点亮、`2` 今日未续/灰、`3` 重燃中或待重燃，配合 `text` / `simplify_text` 区分），缺少时回退到 `a:consecutive_chat`（`天数:开始:截止:…`，按当天是否聊过推断已点亮 / 未点亮，截止时间之后视为无火花）。真实账号的好友每 10 分钟由调度器从聊天列表刷新一次 `streak`、`sparkStatus` / `sparkStatusText` / `sparkStatusUntil` 与头像；扫码 / 密码连接真实账号时会清理未绑定真实会话的好友、计划与发送记录。
- 真实聊天列表来自 imapi `v1/message/get_message_by_init`（cmd 2043，游标分页）；前端「新增守护」在真实账号下直接列出聊天，并把 `conversationId` / `conversationShortId` / `conversationType` 写入 `Spark`。发送时若已存短 ID/类型则跳过 inbox 扫描直接取会话票据，旧数据才会回退分页查找。未连接抖音的账号调用聊天接口返回 400。
- 扫码 / 密码登录与发送流程沿用已验证的 web 协议；昵称补全（`aweme/v1/web/im/user/info`）走 sidecar `/sign`，失败只降级显示不阻断列表。已读标记（cmd 2002）不会自动触发，由前端/调用方显式提交 `readIndex`。
- SMS 验证码登录未接入抖音协议，前端会提示改用扫码或密码登录。
- 调度器只发送落在 `(上次轮询, 本次轮询]` 区间、计划启用后（`enabledAt` 之后）且当天尚未发过的计划；窗口跨本地午夜时会同时检查前一天与当天的时段。停机或断连期间错过的时刻不会补发，正在发送的计划即使被编辑也会如实记录本次发送。

## 测试

```powershell
cargo test --all-targets
```

测试数据库由 `config.yml` 的 `database.test_url` 指定。集成测试会在该服务器上为每个测试创建独立 schema，不依赖开发库。`tests/api.rs` 覆盖注册 / 登录 / 登出、会话隔离、工作区、计划与好友增改、立即发送与同日去重、失败发送与轮换推进、断开 / 重连、签名服务不可用时的错误码、Origin 防护与限流，以及调度器到期发送 / 不追溯 / 不重复。`src/bin/probe.rs` 仍保留为抖音协议调试工具，其开关在 `probe` 段中；`probe send` 与正式发送一样先提交 action report 再发 `message/send`（`dry_run` 只构造不提交，`dump` 会把 report 请求写到 `.probe/last_report_*`）。

## 代码结构

```
src/
  main.rs            # 启动入口、优雅退出
  lib.rs             # 模块导出（供集成测试使用）
  app/
    api.rs           # axum 路由与处理函数（仅 /api，不含静态托管）
    scheduler.rs     # 后台定时发送
    state.rs         # AppState 与每用户发送锁
  config/
    mod.rs           # config.yml 读取（统一配置）
  common/
    error.rs         # ApiError → JSON
    util.rs          # 通用小工具
  domain/
    models.rs        # Spark / Schedule / Delivery 等模型
    seed.rs          # 新账号的空工作区
    time_util.rs     # 本地时区 HH:mm 时段计算
  infrastructure/
    db.rs            # PostgreSQL 存储（sqlx 连接池）
    email.rs         # 验证码邮件发送
    logging.rs       # tracing 日志格式
  middleware/
    auth.rs          # Argon2、会话 Cookie、AuthUser 提取器
    ratelimit.rs     # 请求限流
  modules/
    admin/
      mod.rs         # 管理后台路由
      config.rs      # 管理员凭据配置
      db.rs          # 管理后台存储与审计
    douyin/
      mod.rs         # 设备 / Cookie、扫码与密码登录、发送调度
      signer.rs      # 本地签名 sidecar 客户端
      proto.rs       # IM protobuf 封装、聊天列表 / 历史 / 已读 / v1/message/send
  bin/probe.rs       # 既有协议探测工具
tests/api.rs         # 集成测试
```
