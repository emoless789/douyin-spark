# 火种后端（axum）

`douyin-fire` 的 HTTP API 与自动化调度服务（前后端分离，仅提供 `/api`，不托管前端静态文件）：axum 0.8 + PostgreSQL（sqlx）+ tokio，提供账号会话、工作区数据（好友 / 计划 / 发送记录 / 偏好）、真实抖音扫码 / 密码 / 短信验证码 / Playwright 浏览器登录、定时发送。

## 运行

```powershell
# 1) 可选：真实抖音协议签名 sidecar（默认 http://127.0.0.1:8790）
node ..\signature\src\main.js

# 1.5) 可选：Playwright 浏览器登录 worker（默认 http://127.0.0.1:8791）
#      首次使用先安装依赖；后端默认会在需要时自动拉起，也可以手动启动
cd ..\playwright-worker
npm install
node src\main.js
cd ..\backend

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

签名 sidecar 不可用时后端不会启动（启动前检测失败并退出）。前端连接页只在健康检查回报 `"signer": true` 时显示真实扫码 / 密码 / 验证码登录。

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
| `douyin.imapi_base` | `https://imapi.douyin.com` | 抖音 IM protobuf 接口源站（聊天列表 / 发送）；测试可指向本地 mock |
| `douyin.im_report_access_key` | 空（使用内置页面 key） | 发送前一致性上报（`aweme/v1/im/consistency/action/report`）的页面 `access_key`；抖音前端改版后如上报被拒或发送仍返回 `check_code=8610`，换成聊天页 action manager 里的新值 |
| `storage.device_path` | `backend/data/device.json` | 抖音设备标识（`s_v_web_id` / `ttwid`）持久化路径 |
| `scheduler.enabled` | `true` | 后台定时发送总开关的初始值（之后可在管理后台「运行参数」里调整，存数据库） |
| `scheduler.interval_secs` | `15` | 调度器轮询间隔（秒，最小 1）的初始值（之后可在管理后台「运行参数」里调整） |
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
| `GET /api/state` | 返回当前用户的完整状态快照 `AppState`（`user, douyin, sparks, schedules, history, prefs, startedAt, fallbackPollSecs`） |
| `PATCH /api/state/profile` | `{name,email}` |
| `PATCH /api/state/prefs` | `{notifyFailure?, notifySummary?}` |
| `GET /api/events` | SSE 长连接：用户数据变化推送 `event: state`，会话被撤销 / 过期推送 `event: session`；15 秒心跳注释帧、30 秒复查会话（均可在管理后台「运行参数」调整） |
| `POST /api/sparks/batch` | 批量新增好友及其守护计划：`{sparks: [{name, douyinId, tone, time, message, enabled?, conversationId?, conversationShortId?, conversationType?}]}`；`conversationId` 重复返回 409 |
| `POST /api/sparks/batch/delete` | `{sparkIds}` 批量移除好友及其计划与发送记录 |
| `PUT /api/schedules/{id}` | 保存计划（`time, message, enabled`） |
| `PUT /api/schedules/batch` | 对多条计划应用同一份 `{time, message, enabled}`（`scheduleIds` 指定计划） |
| `POST /api/schedules/batch/toggle` | `{scheduleIds, enabled}` 批量暂停 / 恢复 |
| `POST /api/schedules/batch/send` | `{scheduleIds}` 批量立即发送，返回 `{state, results}` |
| `POST /api/schedules/{id}/toggle` | 暂停 / 恢复计划；可带 `{enabled}` 指定目标状态（重复请求幂等） |
| `POST /api/schedules/{id}/send` | 立即发送（同一计划每天最多一条；返回更新后的工作区，失败会记为 failed 记录） |
| `POST /api/deliveries/{id}/retry` | 重试失败的发送记录 |
| `POST /api/douyin/qr` | 开始 / 刷新真实扫码登录，返回 `{status, expires_at, expires_in_secs, qr_serial}` |
| `GET /api/douyin/qr/status` | 轮询扫码状态（后端节流到约 2.2 秒一次上游请求）；`done` 时带 `account`。抖音二维码展示有效期约 60 秒：未扫码时后端自动换新码（`qr_serial` / `expires_in_secs` 随之更新）；已扫码后继续轮询同一 token（允许手机确认 / 2046 验证耗时超过 60 秒），前端倒计时归零会显示手动刷新入口，且重载 / 第二标签页不会顶掉进行中的流程。遇到 2046 二次验证时返回 `verify`；短信或原设备扫码验证通过后，后端保留已通过的验证状态，并用 2046 决策里的 `biz_params`（如 `passport_mfa_retry_tag`）与实际完成的 `std_verify_way` 重新发起一条全新签名的 `check_qrconnect` 轮询（新 `p_ts`/`p_no`/`sign`，`p_ver_real=1.0.0.444`，`sign` 仅覆盖原始 6 个表单字段），等抖音放行后返回 `confirmed` 并保存会话；等待期间不会因超时清掉已验证的二维码或反复要求重新验证。抖音对登录限流时（`check_qrconnect` 返回 `error_code=7`，如“访问太频繁，请稍后再试”）快照带 `rate_limited: true` 且 `description` 为限流说明，后端按连续限流次数指数退避并保留已通过的验证状态，前端明确提示用户当前无法登录，限流解除后标记自动清除并恢复正常扫码流程 |
| `GET /api/douyin/qr/image` | 当前用户二维码 PNG（`Cache-Control: no-store`） |
| `DELETE /api/douyin/qr` | 取消当前扫码流程 |
| `POST /api/douyin/password` | `{account,password}` 真实密码登录（密码只转发给 sidecar 签名，不落库、不写日志） |
| `POST /api/douyin/playwright` | 开始（或返回进行中的）Playwright 浏览器登录：后端通过本机 `playwright-worker` 打开真实 Chrome / Edge 窗口，由用户手动完成抖音登录（扫码或验证码）。返回 `{status, description, account?}`，`status` 为 `starting` / `waiting` / `done` / `error` / `cancelled` / `timeout` / `replaced`。登录方式被管理员关闭时返回 403 |
| `GET /api/douyin/playwright/status` | 轮询浏览器登录：浏览器端检测到 `sessionid` 后，后端把 Cookie 导入 `douyin_sessions`（与协议登录同一存储）并通过协议查询昵称 / 抖音号，返回 `status: "done"` + `account`（`method: "playwright"`）；完成后自动关闭浏览器窗口。重复轮询幂等 |
| `DELETE /api/douyin/playwright` | 取消当前用户的浏览器登录并关闭其浏览器窗口（不会关闭其他用户新开的会话） |
| `POST /api/douyin/sms/send_code` | `{mobile}` 向绑定手机发送抖音登录验证码（`passport/web/send_code`，`type=24`）；返回 `{ok, retry_after, message}`，同一登录会话的 Cookie 保留在内存中供下一步提交复用 |
| `POST /api/douyin/sms/login` | `{mobile,code}` 用短信验证码完成抖音登录（`passport/web/sms_login`）；返回 `{status, description, verify?, account?}`：成功为 `status: "done"` + `account`（`method: "sms"`，会话已保存）；抖音返回 2046 二次验证时为 `status: "verify"`，`verify` 给出可用的二次验证方式（短信或原设备扫码） |
| `GET /api/douyin/sms/login/status` | 轮询短信登录流程：处于二次验证时推进原设备验证二维码并返回最新 `verify`；验证通过后重放触发 2046 的已签名 `sms_login` 请求（`biz_params` + `std_verify_way`，重签 `a_bogus`），抖音放行后保存会话并返回 `status: "done"` + `account` |
| `POST /api/douyin/sms/verify/send_code` | 为停在 2046 的主短信登录发送二次验证短信（lite MFA 表单，`type=3737`）；返回 `{ok, mobile?, retry_after, verify_way, message}` |
| `POST /api/douyin/sms/verify/validate_code` | `{code}` 提交二次验证短信；返回 `{ok, wrong_code, message}`，成功后由 `/douyin/sms/login/status` 完成重放 |
| `POST /api/douyin/sms/verify/qr/start` | 开始（或返回）原设备扫码二次验证二维码，返回最新短信登录快照（`verify.qr`） |
| `GET /api/douyin/sms/verify/qr/image?serial=...` | 主短信登录的二次验证二维码图片（`Cache-Control: no-store`） |
| `GET /api/douyin/chats?limit=100` | 真实抖音聊天列表（按最近消息倒序；`limit` 1–300）：`{chats: [{conversationId, conversationType, conversationShortId, name, avatar?, isGroup, peerUid?, peerSecUid?, lastMessage?, lastMessageTime, lastMessageIndex?, unreadCount, streakDays, streakExpiresAt?, sparkStatus, sparkStatusText?, sparkStatusUntil?}]}`，`streakDays` 为抖音火花天数（重燃中 / 待重燃时为待恢复的原天数，无火花为 0）；`sparkStatus` 为火花状态：`lit` 今日已点亮、`unlit` 今日未点亮（灰火花）、`rekindling` 重燃中、`pending` 待重燃、`none` 无火花，`sparkStatusText` 是抖音原文（如 `重燃中 1/3`、`2 天后消失`），`sparkStatusUntil` 是当前状态窗口结束的毫秒时间戳（通常为次日零点）；直聊昵称经签名的 `im/user/info` 补全，失败保留备注/兜底名 |
| `DELETE /api/douyin` | 断开抖音连接（保留好友、计划与记录） |
| `GET/PUT /api/admin/runtime-settings` | 管理员读取 / 保存运行参数：登录方式开关（`loginMethods`: `qr` / `password` / `sms` / `playwright`，至少保留一种，关闭后对应登录接口返回 403 且 `/api/health` 不再下发该方式）、Playwright 浏览器选项（`playwrightExecutable` / `playwrightHeadless` / `playwrightTimeoutMinutes`）、调度器开关与间隔、好友同步间隔与数量、SSE 心跳与会话检查间隔、前端兜底轮询间隔（或后端在线时可直接通过管理后台「运行参数」页编辑，无需重启后端） |

除抖音登录流程的状态 / 验证接口外，数据变更接口都返回完整的最新用户状态快照，前端（axios）直接用响应替换本地状态。抖音登录流程的接口返回各自的流程快照（二维码 `QrSnapshot`、短信登录 `SmsLoginSnapshot`）。

## 数据与安全

- 密码使用 Argon2id 哈希（并发哈希用信号量限制为 4，避免内存耗尽）；会话令牌 32 字节随机值，数据库只存 SHA-256 摘要。未知邮箱登录也会执行一次等价哈希校验，避免通过响应时间枚举邮箱。
- 认证接口按 IP / 邮箱做固定窗口限流（注册 20 次/10 分钟/IP、5 次/10 分钟/邮箱；登录 30 次/5 分钟/IP、8 次/5 分钟/邮箱；抖音密码登录、短信发送 / 验证与二维码开始按用户限流），超限返回 `429`。
- 所有变更请求（POST/PUT/PATCH/DELETE）带 `Origin` 头时，只接受同 Host 或 `CORS_ORIGINS` 白名单来源，否则返回 `403`；会话 Cookie 为 `HttpOnly; SameSite=Lax`，与 JSON 请求体和 CORS 白名单共同防 CSRF。
- 每个用户的工作区、抖音会话相互隔离；调度器与手动发送 / 重试共用按用户粒度的互斥锁，避免同一计划并发重复发送。发送结果只记录不回写会话，避免与并发重连互相覆盖。
- PostgreSQL 表：`users`（含 `state_json` JSONB 工作区）、`sessions`、`douyin_sessions`（Cookie / 设备 / 账号资料 JSON）。工作区变更在事务内用 `SELECT ... FOR UPDATE` 锁行，并发写入不会互相覆盖。
- 发送要求账号已连接真实抖音会话（扫码 / 密码 / 验证码登录保存 Cookie），未连接时发送会记为失败；真实连接按浏览器顺序调用：先经 sidecar 加密并签名提交 `www.douyin.com/aweme/v1/im/consistency/action/report`（用同一 `client_message_id` 与内容 MD5 登记本次发送），再取 identity security token，最后调用 imapi `v1/message/send`。缺少 action report 时 `message/send` 会返回 `check_code=8610`；action report 失败会直接中止本次发送。
- 火花状态来自会话扩展字段 `a:consecutive_chat_data`（`flame_infos` 按时间窗口给出 `state`：`1` 已点亮、`2` 今日未续/灰、`3` 重燃中或待重燃，配合 `text` / `simplify_text` 区分），缺少时回退到 `a:consecutive_chat`（`天数:开始:截止:…`，按当天是否聊过推断已点亮 / 未点亮，截止时间之后视为无火花）。真实账号的好友默认每 10 分钟由调度器从聊天列表刷新一次（间隔与数量可在管理后台「运行参数」调整）`streak`、`sparkStatus` / `sparkStatusText` / `sparkStatusUntil` 与头像；扫码 / 密码连接真实账号时会清理未绑定真实会话的好友、计划与发送记录。
- 真实聊天列表来自 imapi `v1/message/get_message_by_init`（cmd 2043，游标分页）；前端「新增守护」在真实账号下直接列出聊天，并把 `conversationId` / `conversationShortId` / `conversationType` 写入 `Spark`。发送时若已存短 ID/类型则跳过 inbox 扫描直接取会话票据，旧数据才会回退分页查找。未连接抖音的账号调用聊天接口返回 400。
- 扫码 / 密码 / 验证码登录与发送流程沿用已验证的 web 协议；昵称补全（`aweme/v1/web/im/user/info`）走 sidecar `/sign`，失败只降级显示不阻断列表。
- 短信验证码登录走抖音 Web 登录页的 `passport/web/send_code`（`type=24`）与 `passport/web/sms_login`：注册、扫码、密码、验证码四种方式都由同一个签名 sidecar 生成带 `a_bogus` 的请求；`mobile`/`code` 与密码登录一样在发送前做 XOR-5 混淆，手机号与验证码只用于本次上游请求，不写入日志与会话记录。两个接口可能只返回顶层 `message: "success"` 而没有数值状态码；后端以明确的成功消息或零错误码判定成功（非零错误码优先），并从 `retry_time` / `retry_after` 读取重发间隔。`send_code` 与 `sms_login` 共用同一个内存 Cookie 容器与设备标识（与浏览器登录页一致，验证码与会话绑定），流程 10 分钟过期，提交成功后清理。抖音返回的限流（`error_code=7`）与校验失败原文会透传给前端提示。主登录 `sms_login` 返回 2046 时，后端保留触发该决策的已签名请求（原 passport `sign`/`qs`/nonces）与决策数据，沿用与扫码登录相同的二次验证流程；验证通过后按官方 SDK 的 `isResend` 语义重放该请求（仅把 `biz_params` 与 `std_verify_way` 并入表单并重签 `a_bogus`），成功后保存会话与账号。若验证通过后 60 秒内抖音仍返回 2046，清掉已验证状态并重新给出验证要求。
- 调度器只发送落在 `(上次轮询, 本次轮询]` 区间、计划启用后（`enabledAt` 之后）且当天尚未发过的计划；窗口跨本地午夜时会同时检查前一天与当天的时段。停机或断连期间错过的时刻不会补发，正在发送的计划即使被编辑也会如实记录本次发送。
- `/api/health` 额外返回 `loginMethods`（当前启用的登录方式）与 `playwright`（`{ready, worker, browser, error}`，浏览器登录 worker 是否可用）；前端登录面板据此动态展示可用的登录方式。`playwright.auto_start` 默认开启：后端在需要时用 `node playwright-worker/src/main.js` 拉起 worker（关闭后端时只停止自己拉起的 worker）。
- Playwright 浏览器登录（`playwright-worker/`）只负责登录：worker 用 `playwright-core` 驱动本机 Chrome / Edge 打开抖音首页，用户手动登录；检测到 `sessionid` / `sessionid_ss` 后只把 douyin.com 域的 Cookie 名称、值与域名元数据回传后端，后端导入标准 `douyin_sessions` 存储，因此好友同步、聊天列表与 IM 发送仍然只走协议通道，发送代码不经过浏览器。共享 worker 同一时刻只开一个浏览器，后端按 `startedAt` 绑定会话归属：新会话会替换旧会话（旧用户得到 `replaced`，不会读到他人 Cookie）。worker 地址、自动拉起、默认浏览器路径 / 无头 / 超时在 `config.yml` 的 `playwright` 段，运行期可在管理后台调整登录方式开关与浏览器选项。

## 测试

```powershell
cargo test --all-targets
```

测试数据库由 `config.yml` 的 `database.test_url` 指定。集成测试会在该服务器上为每个测试创建独立 schema，不依赖开发库。`tests/api.rs` 覆盖注册 / 登录 / 登出、会话隔离、工作区、计划与好友增改、立即发送与同日去重、失败发送保留文案、断开 / 重连、签名服务不可用时的错误码、Origin 防护与限流、调度器到期发送 / 不追溯 / 不重复，以及 Playwright 浏览器登录（Mock worker）：Cookie 导入为协议会话、导入后立即发送仍走协议通道、多用户会话替换隔离、后台登录方式开关 403 与 worker 不可用 503。`src/bin/probe.rs` 仍保留为抖音协议调试工具，其开关在 `probe` 段中；`probe send` 与正式发送一样先提交 action report 再发 `message/send`（`dry_run` 只构造不提交，`dump` 会把 report 请求写到 `.probe/last_report_*`）。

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
      mod.rs         # 设备 / Cookie、扫码 / 密码 / 浏览器登录、发送调度
      playwright_login.rs # Playwright 浏览器登录快照与 Cookie → 会话转换
      signer.rs      # 本地签名 sidecar 与 Playwright worker 客户端
      proto.rs       # IM protobuf 封装、聊天列表 / v1/message/send
  bin/probe.rs       # 既有协议探测工具
tests/api.rs         # 集成测试
```

项目根目录另有两个 Node sidecar：

- `signature/`：抖音协议签名服务（`a_bogus` / passport 签名 / ticket-guard / IM 发送签名）。
- `playwright-worker/`：Playwright 浏览器登录 worker（仅登录用，不参与 IM 发送），见 `playwright-worker/README.md`。
