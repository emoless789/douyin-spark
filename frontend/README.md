# 火种 · 抖音火花自动值守（用户端）

用户端前端：用户注册 / 登录平台账号，连接自己的抖音账号（扫码、密码、验证码），选择想守住火花的好友，设置每天发送的时间与文案，之后由火种按时送达。

技术栈：React 19、TypeScript、Vite、axios（对接 `../backend` 的 axum API）、Tailwind CSS v4、shadcn/ui 风格组件（cva + tailwind-merge + Radix Switch，图标使用 lucide-react）。

## 视觉方向

- **基底**：参照 Mintlify 登录页的极简单列布局——`#fafafa` 页面底、纯白卡片、1px 描边、极轻阴影（`shadow-xs`），浅色 / 深色两套同等完整，详见 [`DESIGN.md`](./DESIGN.md)。
- **主题色**：`oklch(84.5% 0.143 164.978)`（emerald-400）与 `oklch(70.4% 0.14 182.503)`（teal-500）成对使用——浅色主色取 teal-500、焦点环与渐变起点取 emerald-400，深色主色切换为 emerald-400；主按钮使用纯色主色（不渐变）；品牌标志与 Toast 进度条使用二者渐变，渐变上用深墨绿 `text-teal-950` 保证对比度。
- **产品色**：余烬橙只出现在「火花」语义上（连续天数、火花图标），不扩散为第二个主色。
- **字体**：英文使用 Segoe UI，中文使用微软雅黑（Microsoft YaHei），时间与数字统一 `tabular-nums`；不再加载自托管 Web 字体。
- **国际化**：内置中英文 i18n（`src/lib/i18n.tsx`），语言存于 `localStorage` 的 `spark.locale`，默认跟随浏览器语言；可在侧边栏、登录页、引导页与设置页切换。
- **可访问性**：键盘焦点统一 emerald-400 焦点环（`ring-ring/50`）；弹窗打开时背景 `inert`、Esc 可关闭、焦点陷阱与焦点归还；二维码倒计时不进入 `aria-live`，只播报状态变化。
- **记忆点**：今日值守页顶部的概览卡片，直接给出下一次发送时间、倒计时、收件人、每日文案与今日统计，不加装饰性图表。
- **克制**：一个视图只有一个主按钮；卡片只做一层表面提升；常规动效 ≤ 250ms，并完整响应 `prefers-reduced-motion`。

## 页面与流程

| 路由 / 场景 | 说明 |
|---|---|
| `/` 封面 | 对外首页（不重定向）：品牌主视觉、三项能力、三步流程。未登录显示「立即开始」→ `/login`；已登录显示「进入控制台」，未连接抖音时进入 `#/douyin`。 |
| 未登录 | 登录 / 注册。对齐 Mintlify 登录页的居中单列（386px）：渐变标志、顶部「直接登录 / 立即注册」切换、40px 输入框与禁用态灰色主按钮；支持逐字段校验、密码显隐、忘记密码提示。 |
| 已登录未连接抖音 | 连接引导：扫码 / 密码 / 验证码三种方式，成功后可进入控制台。 |
| `#/today` 今日值守 | 下一次发送时间与倒计时、每日文案预览、今日统计、今日队列（提前发送 / 重试）、连续火花榜、最近动态。 |
| `#/sparks` 火花好友 | 好友卡片：连续天数、下次发送、每日文案；搜索、状态筛选、批量操作、暂停 / 恢复、调整计划、新增守护。 |
| `#/history` 发送记录 | 发送总数、送达率、不同文案统计；状态筛选、失败重试、分页显示更多。 |
| `#/douyin` 抖音账号 | 当前连接的抖音账号（一个火种账号同一时间只能连接一个抖音账号）：连接信息、重新连接、断开确认；不包含平台资料、提醒或外观。侧边栏顶部「账号管理」卡片是进入此页的唯一入口。 |
| `#/settings` 系统设置 | 火种平台 Profile（与抖音账号互相独立的平台登录账号）、首页提醒偏好、语言、深色模式、退出登录。顶栏火种账号入口前往平台 Profile。 |
| 弹窗 | 通用 `Modal`：焦点陷阱、Esc 关闭、遮罩点击关闭、关闭后焦点归还、滚动锁定。移动端导航为抽屉。 |

数据由 axum 后端（PostgreSQL）持久化：新注册账号从空数据开始；主题与语言仍存于 `localStorage`（`theme` / `spark.locale`）。

## 本地运行

先启动后端（需要签名 sidecar，否则启动前检测失败、后端不会启动）：

```powershell
# 可选：真实抖音协议签名 sidecar（默认 127.0.0.1:8790）
node ..\signature\src\main.js

cd ..\backend
cargo run --bin backend        # http://127.0.0.1:8787，仅提供 /api 接口
```

前端开发模式（Vite 把 `/api` 代理到 `http://127.0.0.1:8787`）：

```powershell
cd frontend
npm install
npm run dev                    # http://localhost:5173
```

或构建后用任意静态服务器托管 `dist`，并将 `/api` 反代到后端：

```powershell
npm run build                  # 输出到 frontend/dist
```

```powershell
npm run lint
npm run build
```

首次体验直接注册账号 → 连接抖音 → 进入控制台。仅签名 sidecar 可用时连接页显示真实扫码、密码或验证码登录。

## 与后端对接（axios）

`src/lib/api.ts` 用 axios（`withCredentials: true`）封装所有接口：

- 认证：`POST /api/auth/register`、`/login` 由后端设置 HttpOnly 会话 Cookie `hz_session`；`POST /api/auth/logout` 清除。
- 用户状态：`GET /api/state` 初始化，并通过 `GET /api/events`（SSE）在服务端数据变化时收到 `state` 事件后重新拉取；`PATCH /api/state/profile`、`/prefs`；`POST /api/sparks/batch`、`/sparks/batch/delete`；`PUT /api/schedules/{id}`、`/schedules/batch`；`POST /api/schedules/{id}/toggle`、`/send`、`/schedules/batch/toggle`、`/schedules/batch/send`；`POST /api/deliveries/{id}/retry`。每个变更接口返回完整的最新 `AppState`。SSE 不可用时回退到兜底轮询（间隔由后端下发的 `fallbackPollSecs` 决定，默认 60 秒）。
- 抖音连接：`GET /api/health` 判断签名 sidecar 是否可用；真实扫码 `POST /api/douyin/qr` → 轮询 `GET /api/douyin/qr/status` → 图片 `GET /api/douyin/qr/image`；密码登录 `POST /api/douyin/password`；验证码登录 `POST /api/douyin/sms/send_code`（`{mobile}`）→ `POST /api/douyin/sms/login`（`{mobile, code}`），若该接口返回 `status: "verify"`（抖音 2046 二次验证），面板切换到身份验证视图：短信方式调用 `POST /api/douyin/sms/verify/send_code` / `POST /api/douyin/sms/verify/validate_code`，原设备扫码调用 `POST /api/douyin/sms/verify/qr/start` 与 `GET /api/douyin/sms/verify/qr/image`，同时每 1.5s 轮询 `GET /api/douyin/sms/login/status`，`status: "done"` 时用返回的 `account` 完成连接；扫码登录的 2046 二次验证界面与短信登录共用；断开 `DELETE /api/douyin`。
- 开发代理：`vite.config.ts` 将 `/api` 代理到 `frontend.proxy_target`（默认 `http://127.0.0.1:8787`）。如前后端不同源，可在 `backend/config.yml` 的 `frontend.api_base_url` 中填写绝对地址（例如 `https://api.example.com/api`），同时保证会话 Cookie 可随请求发送。前端配置统一写在 `backend/config.yml` 的 `frontend` 段，不使用环境变量或 `.env` 文件。

## 前端数据边界

- 账号、抖音连接、好友、计划、发送记录与偏好全部由后端 PostgreSQL 持久化；`src/lib/useAppState.ts` 只缓存服务端返回的 `AppState`，变更后用服务端响应替换本地状态，并监听 `/api/events` 的 `state` / `session` 事件做同步与登出。
- 自动发送由后端调度器执行（默认每 15 秒检查一次，可在管理后台「运行参数」调整；只发送刚跨过时刻且当天尚未发过的计划）；前端通过 SSE 事件收到结果，页面关闭期间到期的计划仍会发送。
- 新增守护的候选好友来自真实抖音聊天列表（需先连接抖音账号）；向没有 `conversationId` 的联系人发送会记录为失败。
- 发送经签名 sidecar 调用 imapi `v1/message/send`；未连接抖音的账号发送会记为失败。验证码（SMS）登录与扫码、密码登录共用同一套抖音会话；手机号可预填 `frontend.douyin_sms_mobile`（见 `backend/config.example.yml`），登录成功后也会记住上次使用的号码。

## 目录

```
src/
  App.tsx                     # 封面 / 登录 → 连接 → 应用壳的路由与编排、Toast
  pages/                      # Cover、Auth、Onboarding、Today、Sparks、History、Settings
  components/
    ConnectPanel.tsx          # 扫码 / 密码 / 验证码连接
    ScheduleModal.tsx         # 计划编辑（时间、每日文案）；BatchScheduleModal 为批量版
    AddSparkModal.tsx         # 新增守护
    TimeField.tsx             # 24 小时制时间选择
    Modal.tsx / Toast.tsx / AppShell.tsx / ui.tsx
  components/ui/              # shadcn 风格基础组件（Button / Input / Label / Badge / Switch / Textarea）
  lib/
    types.ts / format.ts      # 类型、时间与队列计算
    api.ts                    # axios 客户端与全部后端接口
    useAppState.ts            # 服务端用户状态、SSE 推送同步与动作
    utils.ts                  # cn()（clsx + tailwind-merge）
    hooks.ts / styles.ts      # 主题、时钟、hash 路由、cva 按钮样式
  styles/
    index.css                 # 唯一 Tailwind v4 入口：主题令牌、深色变体、动画关键帧与 base 层
components.json               # shadcn CLI 配置（new-york / neutral / CSS 变量）
```
