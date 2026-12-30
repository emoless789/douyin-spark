# douyin-fire-signer

`douyin-fire` 的签名 sidecar：在 Node 里运行抖音 Web 官方的 `bdms` 脚本，并集中生成抖音 Web 协议里所有需要计算/模拟的参数，对外暴露一个本机 HTTP 接口，替 Rust 后端把请求准备好。

## 为什么单独一个仓库

抖音 Web 的 `a_bogus` 由混淆过的 JS 安全 SDK（`bdms`）生成，并且会探测 Node/browser 环境。它和同源的 passport 参数（`sign`/`qs`/`account_sdk_source_info`/`s_v_web_id`/`msToken` 等）都来自抖音登录页的同一批 Web SDK 代码，放在一个 Node 进程里维护，SDK 升级时只动这个仓库；Rust 侧只发一次本机 HTTP 请求。

## 运行

需要 Node.js 20+。首次使用先执行 `npm install`（依赖 `yaml` 解析配置）。

```powershell
node src/main.js
# [signer] listening on http://127.0.0.1:8790 bdms=1.0.1.19-fix.01
```

## HTTP 日志

每个请求处理完后向 stdout 输出一行访问日志，前五列与 Rust 后端的 `[HTTP]` 日志格式一致（状态码、耗时、客户端 IP、方法、路径），末尾额外显示本次请求生成的**签名类型**；`/sign` 还会带上被签名的上游请求：

```text
[HTTP] 2026/12/25 - 20:30:12 | 200 |         462µs |       127.0.0.1 | GET     "/healthz" | sign=-
[HTTP] 2026/12/25 - 20:30:12 | 200 |       3.412ms |       127.0.0.1 | POST    "/sign" | sign=bdms-a_bogus target=POST https://www.douyin.com/passport/web/check_qrconnect/
[HTTP] 2026/12/25 - 20:30:12 | 200 |       2.187ms |       127.0.0.1 | POST    "/im/send" | sign=pure-a_bogus+ticket-guard
```

| `sign` 值 | 接口 | 说明 |
|---|---|---|
| `bdms-a_bogus` / `pure-a_bogus` | `POST /sign` | 通用 `a_bogus`：普通抖音域名走 bdms，`imapi.douyin.com/v1/message/*` 走纯 JS 实现 |
| `passport-sign+bdms-a_bogus` | `POST /passport/check_qrconnect` | passport `sign`/`qs` 混淆签名 + bdms `a_bogus` |
| `bdms-a_bogus+ticket-guard` | `POST /passport/identity_token` | bdms `a_bogus` + ticket-guard 请求头 |
| `passport-sign+bdms-a_bogus+ticket-guard` | `POST /passport/password_login` | passport 参数加密/签名 + bdms `a_bogus` + ticket-guard 请求头 |
| `passport-sign+bdms-a_bogus+ticket-guard` | `POST /passport/send_code` | 登录短信验证码请求（`passport/web/send_code`，`type=24`）的 passport 加密/签名 |
| `passport-sign+bdms-a_bogus+ticket-guard` / `passport-replay+bdms-a_bogus` | `POST /passport/sms_login` | 短信验证码登录请求（`passport/web/sms_login`）的 passport 加密/签名；或 2046 二次验证通过后重放原已签名请求 |
| `pure-a_bogus+ticket-guard` | `POST /im/send` | 纯 JS `a_bogus` + ticket-guard 请求头/cookie |
| `aes-gcm+bdms-a_bogus` | `POST /im/report` | AES-256-GCM 加密 body + bdms `a_bogus` |
| `s_v_web_id` / `msToken` / `ticket-guard` | 对应 GET 接口 | 生成设备标识 / 会话 msToken / ticket-guard cookie |
| `-` | 其他 | 未生成签名（`/healthz`、404、鉴权或参数校验失败等） |

`sign` 只在真正开始生成签名时记录，所以 400/401 的失败请求保持 `-`。stdout 是终端时自动带颜色（状态码、方法、签名类型按类别着色），设置 `NO_COLOR=1` 可关闭。

## 配置

所有配置都在 `backend/config.yml` 的 `signer` 段中（与后端共用同一个文件），签名服务启动时读取，**不使用环境变量**。模板见 `backend/config.example.yml`。

| 键 | 默认值 | 说明 |
|---|---|---|
| `signer.host` | `127.0.0.1` | 只监听本机，不要暴露到公网 |
| `signer.port` | `8790` | 监听端口 |
| `signer.token` | 空 | 设置后客户端必须带 `Authorization: Bearer <token>`；后端的 `signer.token` 填同一个值 |
| `signer.guard_key_file` | 空 | 浏览器会话的 ticket-guard 材料 JSON 路径：`private_key_pem`、`ms_token`、`server_cert_pem`（浏览器 `security-sdk/s_sdk_server_cert_key` 里的 X.509 证书）、可选 `ua` / `trusted_timestamp` |
| `signer.ua` | 内置 Chrome/138 UA | 写入 `a_bogus` 与 dtrait 指纹的 UA；为空时若 guard 文件里有 `ua`，会自动采用它 |

`signer.url`（后端访问签名服务的地址，默认 `http://127.0.0.1:8790`）也在同一段中，由后端与 `scripts/live-check.js` 读取。

```powershell
node --test                 # 单元测试
node scripts/live-check.js  # 走真实抖音接口验一次（只创建匿名二维码会话，不涉及账号）
```

## HTTP 接口

所有 POST 接口的请求/响应都是 JSON；设置 `signer.token` 后 POST 需要鉴权。参数校验失败返回 400，鉴权失败 401，请求体超过 64KB 返回 413，签名失败 500，响应形如 `{ "error": "..." }`。

### `GET /healthz`

```json
{ "ok": true, "service": "douyin-fire-signer", "bdms": "1.0.1.19-fix.01", "ua": "Mozilla/5.0 ... Chrome/138.0.0.0 Safari/537.36" }
```

`ua` 是签名时写入指纹的 User-Agent，Rust 侧发请求时必须用同一个 UA。

### `GET /ms_token`

返回当前签名进程（或 guard 文件中的 `ms_token`）使用的 `msToken`，供 Rust 侧构造需要 `msToken` 的签名 URL（如 `im/user/info`）：

```json
{ "ms_token": "<163 字符 base64url>=" }
```

### `GET /s_v_web_id`

生成一份设备标识，也是后续请求里的 `fp` / `verifyFp`。

```json
{ "s_v_web_id": "verify_<base36 毫秒时间戳>_<8>_<4>_4<3>_<89ab><3>_<12>" }
```

格式 `verify_<base36 ms>_<8>_<4>_4<3>_<89ab><3>_<12>`，字符集为 `0-9A-Za-z`。Rust 侧把它持久化到 `.probe/device.json` 并作为 `s_v_web_id` cookie 种下。

### `POST /passport/check_qrconnect`

构造并签名扫码轮询请求：完整浏览器形态的 passport query（`fp`/`verifyFp`、`account_sdk_source_info`、`p_ts`、`p_no`、`biz_trace_id`、passport `sign`/`qs`、`msToken`）+ `a_bogus`，同时返回表单 body。

请求体：

```json
{ "fp": "verify_...", "token": "<get_qrcode 返回的 token>", "next": "https://www.douyin.com" }
```

`next` 可省略。响应：

```json
{ "url": "https://www.douyin.com/passport/web/check_qrconnect/?...&a_bogus=...", "body": "need_logo=false&is_frontier=true&token=..." }
```

`sign` 规则：排除 `sign`/`qs`/`msToken`/`a_bogus` 后，按键名排序取前 10 个 query 键（原始值 `k=v` 用 `&` 连接），接上排序后的 body（同样 `k=v&...`），再接 `&app_key=163e7ce78d58971a41f5b969996d85c2`，整体 SHA-256 小写十六进制。`qs` 是同样 10 个键名逗号串经 `passport_encrypt`（每个 UTF-8 字节 XOR 5，小写 hex，不补零）后的结果。

### `POST /passport/identity_token`

构造并签名 `GET https://www.douyin.com/passport/safe/get_identity_security_token/` 的 URL（`biz_trace_id`、`msToken`、`a_bogus` 都在这里生成）。请求体可选 `cookie`，会作为 `document.cookie` 参与签名。

```json
{ "cookie": "ttwid=..." }
```

响应里的 `biz_trace_id` 需由调用方作为 `x-tt-passport-trace-id` 请求头发回：

```json
{ "url": "https://www.douyin.com/passport/safe/get_identity_security_token/?...&a_bogus=...", "biz_trace_id": "a1b2c3d4" }
```

### `POST /passport/send_code`

构造并签名主登录短信验证码请求：`POST https://www.douyin.com/passport/web/send_code/`（与抖音 Web 登录页 SDK 的 `sendCodeRequest` 一致）。请求体：

```json
{ "mobile": "13800000000", "fp": "verify_...", "cookie": "ttwid=..." }
```

`mobile` 必须是 11 位大陆手机号，`fp` 必填，`cookie` 可选（会参与 `a_bogus` 计算）。`mobile` 与 `type=24` 用 passport XOR-5 混淆（`mobile`/`type` 两个字段），`is6Digits=1`、`mix_mode=1`、`fixed_mix_mode=1`。响应同密码登录：`{ "url", "body", "headers" }`；`headers` 是 ticket-guard 请求头，需要和 `content-type: application/x-www-form-urlencoded` 一起发给返回的 `url`。

### `POST /passport/sms_login`

构造并签名主登录短信验证码提交请求：`POST https://www.douyin.com/passport/web/sms_login/`（与 SDK 的 `smsLoginRequest` 一致）。请求体：

```json
{ "mobile": "13800000000", "code": "123456", "fp": "verify_...", "cookie": "ttwid=..." }
```

`code` 必须为 6 位数字。表单字段：`service=https://www.douyin.com`、`mix_mode=1`、`mobile`/`code`（XOR-5 混淆）、`fixed_mix_mode=1`。响应同 `/passport/send_code`。`send_code` 与 `sms_login` 必须由调用方用同一个 Cookie 容器依次发送（抖音把验证码与会话绑定）。

该接口也接受 `replay` 对象重放触发 2046 的原已签名请求（官方 SDK 的 `isResend` 语义）：原 query 中的 passport `sign`/`qs`/nonces 保持不变，仅把 `biz_params` 与完成后的 `std_verify_way` 追加到表单并重签 `a_bogus`，`headers` 为刷新后的 ticket-guard 请求头：

```json
{
  "replay": {
    "url": "https://www.douyin.com/passport/web/sms_login/?...",
    "body": "service=...",
    "verify_way": "mobile_sms_verify",
    "biz_params": { "passport_mfa_retry_tag": "1" }
  },
  "cookie": "ttwid=..."
}
```

### `POST /im/send`

构造并签名 `POST https://imapi.douyin.com/v1/message/send` 的 URL（`verifyFp`、`fp`、`msToken`、`a_bogus`）。protobuf body 以 base64 传入，sidecar 会把精确字节交给 bdms 签名。

```json
{ "fp": "verify_...", "body_b64": "<protobuf base64>", "cookie": "ttwid=...", "timestamp": 1798010000 }
```

`timestamp`（可选，Unix 秒）是 ticket-guard `bd-ticket-guard-client-data` 里的签名时间；调用方有服务端校时结果时应传入。若 `cookie` 里带 `bd_ticket_guard_server_data`，ECDH 的对端必须是浏览器缓存的服务端证书公钥（`server_cert_pem`，CN=ecies-server），而不是 `server_data.client_cert`（那是客户端自己的公钥）。缺少 `server_cert_pem` 时接口会直接返回 500，避免带错签名把会话打挂。

响应：`{ "url": "https://imapi.douyin.com/v1/message/send?..." }`。

### `POST /im/report`

发送前一致性上报（`POST https://www.douyin.com/aweme/v1/im/consistency/action/report`）：把本次消息的 `client_msg_id`、内容 MD5、会话与消息类型加密后登记到服务端，必须在 `message/send` 之前提交且两边的 `client_message_id` 与内容完全一致（缺少这一步时发送会返回 `send_status=3 / raw_check_code=2 / status_code=8610`）。本接口生成加密后的 body 并签名 report URL，后端把返回的 body 原样 POST 到返回的 url。

请求体（`uid`、`conversation_short_id` 用字符串，避免 u64 在 JS 中丢精度；`content` 是 `message/send` 字段 4 的原始 content 字符串）：

```json
{
  "base": "https://www.douyin.com",
  "fp": "verify_...",
  "uid": "2511699079608468",
  "conversation_id": "0:1:53127236531:2511699079608468",
  "conversation_short_id": "7531349477538447872",
  "client_message_id": "<uuid>",
  "content": "{\"aweType\":700,...}",
  "message_type": 7,
  "access_key": "可选，覆盖默认页面 key",
  "action_time_ms": 1797265970833,
  "cookie": "ttwid=..."
}
```

加密：明文是单元素 JSON 数组 `[{"action_time":<ms>,"action_type":"send_message","action_params":{"conv_id":...,"conv_short_id":...,"client_msg_id":...,"content_md5":"<md5 hex>","msg_type":...}}]`；密钥为 `md5(access_key + "#" + uid)` 的 32 个 ASCII 十六进制字符，AES-256-GCM、12 字节随机 IV、无 AAD，`payload = base64(iv || ciphertext || tag)`；body 为 `{"access_key":"...","payload":"..."}`。默认 `access_key` 抓自聊天页（`VZcz8scZJMw3EQmQ5vvVoxPXiodEysQx`），前端改版后可用 `douyin.im_report_access_key` 覆盖。

响应：`{ "url": "https://www.douyin.com/aweme/v1/im/consistency/action/report?...&a_bogus=...", "body": "<加密后的 JSON body>" }`。

### `POST /sign`

通用 `a_bogus` 签名：给任意 `https://*.douyin.com/...` 请求追加 `a_bogus`。路径需落在 `src/emulation/signer.js` 的 `SIGN_PATHS` 里，否则返回 500。

```json
{
  "url": "https://www.douyin.com/passport/web/check_qrconnect/?...",
  "method": "POST",
  "body": "token=...&is_new_login=1",
  "headers": { "Content-Type": "application/x-www-form-urlencoded" },
  "cookie": "ttwid=..."
}
```

- `method`、`body`、`headers`、`cookie` 都可省略；需要和 Rust 实际发出的请求保持一致，签名会把它们算进去。
- `body` 与 `body_b64`（二进制 body 的 base64，如 protobuf）二选一。
- 响应：`{ "url": "<追加了 a_bogus 的完整 URL>", "a_bogus": "<解码后的签名>" }`。直接用返回的 `url` 发请求即可。

## 结构

```
vendor/bdms-1.0.1.19-fix.01.js   官方 bdms，未修改，来源和校验值见 vendor/README.md
src/config.js                    读取 backend/config.yml 的 signer 段（HTTP 层与算法层共用）
src/main.js                      入口与 HTTP 层：监听、鉴权、JSON 读写、参数校验和路由
src/http/
  access_log.js                  HTTP 访问日志（与控制台彩色输出）
src/emulation/                   模拟算法层：浏览器环境、签名算法与抖音协议参数
  shim.js                        browser 全局垫片（navigator/document/screen/XHR 等）并加载 bdms
  signer.js                      bdms.init + sign()：驱动假 XHR 拿到带 a_bogus 的 URL；imapi /v1/message/* 改走纯 JS a_bogus
  abogus.js                      纯 JS a_bogus（bdms 1.0.1.19 载荷布局），固定为有头聊天页抓到的 pageId/环境字段，供私信发送接口使用
  dtrait.js                      设备特征 blob
  ticket_guard.js                bd-ticket-guard 头与 cookie 签名
  douyin.js                      passport 参数（passport_encrypt / sign / qs / sdk info /
                                 s_v_web_id / msToken）与各协议请求构造
scripts/live-check.js            通过本服务真实请求 get_qrcode + check_qrconnect
test/sign.test.js                node:test 单元测试（bdms 签名）
test/douyin.test.js              node:test 单元测试（参数生成与请求构造）
```

依赖方向只有一条：`main.js` → `emulation/*` → `config.js`，算法层不依赖 HTTP 层。

## 已验证的事实（2026-12-23）

- 官方未修改的 `bdms 1.0.1.19-fix.01` 在 Node 24 + 垫片下可直接初始化并签名，无需补丁。
- 生成规则：`GET /passport/web/get_qrcode/` 不需要签名；`POST /passport/web/check_qrconnect/` 必须带 `a_bogus`，否则返回 `error_code=4031`。
- 带本服务签名的 `check_qrconnect` 返回 `error_code=0, status=new`，不需要 cookie。
- 浏览器形态的 `check_qrconnect` 还需 `fp`/`verifyFp`、`account_sdk_source_info`、passport `sign`/`qs`、`msToken` 等参数；只有最小参数 + `a_bogus` 时扫码后确认会返回 `2156`。
- `a_bogus` 每次不同（含随机熵），服务端校验通过。
- 原先由 Rust 原生计算的 `sign`、`qs`、`account_sdk_source_info`、`s_v_web_id` 已迁入本仓库，Rust 侧不再持有这些算法与 `sha2` 依赖。

## 注意

- `bdms` 会探测 `global`/`process`/`Error.stack`，垫片在加载后隐藏了这些 Node 全局并伪造了 stack；因此 `src/emulation/signer.js`、`src/main.js` 都在加载垫片前先保存了 `process` 引用，后续代码不要直接用全局 `process`。
- `vendor/` 里的脚本版权归字节跳动所有，仅用于本项目的协议签名，不要再分发。
- 只给本机 Rust 服务调用，默认绑定 `127.0.0.1`。
