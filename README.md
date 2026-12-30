# 火种 · 抖音火花自动值守（douyin-fire）

用户连接自己的抖音账号后，选择想守住火花的好友、设置每天的发送时间与文案，由火种按时自动送达。

## 目录结构

| 目录 | 说明 |
|---|---|
| [`backend/`](backend/README.md) | Rust 后端（axum + PostgreSQL + tokio）：账号会话、工作区数据、定时发送、管理后台 API |
| [`frontend/`](frontend/README.md) | 用户端前端（React 19 + TypeScript + Vite）；管理后台同样位于此处 |
| [`playwright-worker/`](playwright-worker/README.md) | Playwright 浏览器登录 worker：用户在真实浏览器中登录，仅回传 Cookie |
| [`signature/`](signature/README.md) | 抖音协议签名 sidecar（Node）：生成 `a_bogus`、`msToken` 等协议参数，后端启动时会检测它是否可用 |

## 快速开始

1. 启动签名 sidecar：`cd signature && npm install && node src/main.js`（默认 `http://127.0.0.1:8790`）。
2. 准备 PostgreSQL，复制 `backend/config.example.yml` 为 `backend/config.yml` 并按需修改（所有配置都在该文件中，`config.yml` 不会被提交）。
3. 启动后端：`cd backend && cargo run --bin backend`（默认 `http://127.0.0.1:8787`）。
4. 启动前端：`cd frontend && npm install && npm run dev`（默认 `http://localhost:5173`）。

各模块的详细运行方式见对应目录的 README。
