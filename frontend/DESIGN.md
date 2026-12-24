# DESIGN.md — 火种前端设计规范 · Tailwind CSS v4 + shadcn/ui 版

> **适用范围**：`frontend/`（React 19 + Vite + TypeScript + **Tailwind CSS v4** + shadcn/ui 风格组件）
> **样式入口**：`frontend/src/styles/index.css`（唯一需要 import 的样式文件，已内置 `@import "tailwindcss"`、主题令牌、深色变体与动画关键帧）。
> **组件配置**：`frontend/components.json` 与 `tsconfig.app.json` / `vite.config.ts` 的 `@/*` 别名保持 shadcn CLI 兼容，可以继续用 `npx shadcn@latest add <component>` 追加组件。

---

## 一、视觉方向

- **基底**：中性灰阶（`background` ≈ `#fafafa` / 深色 `#0a0a0a`）+ 纯白卡片 + 1px 描边 + 极轻阴影（`shadow-xs`），与 Mintlify 登录页一致——单列居中、留白充足、控件小而紧凑。
- **交互控件黑白主色**：`primary` 浅色取近黑 `oklch(0.205 0 0)`、深色取近白 `oklch(0.985 0 0)`，`primary-foreground` 相反。
  - **主按钮**：纯色 `bg-primary` + `text-primary-foreground`，不使用渐变；开关、选中态与步骤指示同样使用 `primary`，保持黑白一致。
- **主题色成对使用**（品牌标志、链接、Toast 进度条与状态强调）：
  - `brand-emerald` = `oklch(76.5% 0.177 163.223)`（Tailwind `emerald-400`）
  - `brand-teal` = `oklch(70.4% 0.14 182.503)`（Tailwind `teal-500`）
  - **浅色 / 深色**：`ring` 取 emerald-400。
  - **渐变**：`bg-linear-to-r from-brand-emerald to-brand-teal` 只用于品牌标志与 Toast 进度条；渐变上的文字统一用深墨绿 `text-teal-950`（对比度 > 7:1），不使用白字。今日值守的概览卡片与其他卡片一致：纯白底、1px 描边，只展示时间、倒计时、收件人、文案与统计数字，不使用渐变或装饰图表。
  - 可读链接 / 品牌文字统一用 `text-brand-strong`（浅色 teal-700、深色 teal-400）。
- **状态色**：`success` / `warning` / `info` / `destructive` 用于徽章与提示，一律 `bg-*/10` 低饱和底 + `text-*` 文字；`ember`（余烬橙）只表达「火花」语义（连续天数、SparkGlyph）。
- **字体**：界面正文 Inter Variable + Noto Sans SC Variable，标题用 sans 600 字重 + 轻微负字距；`font-serif` 仍保留给信笺式长文案按需使用。时间与数字统一 `tabular-nums`。
- **可访问性**：焦点统一 `focus-visible:ring-2 focus-visible:ring-ring/35`（输入框更轻：`ring-ring/25`）；错误态 `aria-invalid` 触发 `border-destructive ring-destructive/20`；弹窗打开时背景 `inert`、Esc 关闭、焦点陷阱与归还；`prefers-reduced-motion` 由 Tailwind 的 `motion-reduce:` 与全局动画降级覆盖。

---

## 二、令牌速查

令牌定义在 `src/styles/index.css` 的 `:root` / `.dark`，经 `@theme inline` 暴露为工具类：

| 类别 | Tailwind 类 | 用途 |
|---|---|---|
| 表面 | `bg-background` / `bg-card` / `bg-popover` / `bg-sidebar` / `bg-muted` | 页面底 / 卡片 / 浮层 / 侧栏 / 次级填充 |
| 文字 | `text-foreground` / `text-secondary-foreground` / `text-muted-foreground` | 强调 / 正文 / 辅助 |
| 主色 | `bg-primary` `text-primary-foreground`（黑白） | 主按钮、开关、选中态 |
| 品牌 | `text-brand-strong`、`from-brand-emerald to-brand-teal` | 链接、品牌标志、Toast 进度条、焦点环 |
| 强调 | `bg-accent` `text-accent-foreground` | 悬停、选中、次级高亮（薄荷绿淡底） |
| 状态 | `text-success` `text-warning` `text-info` `text-destructive` `text-ember` | 状态与火花 |
| 描边 | `border-border` / `border-input` / `divide-border` | 卡片、输入、分隔 |
| 圆角 | `rounded-sm/md/lg/xl/2xl` | 徽章 / 控件 / 按钮输入 / 卡片 / 弹窗 |

---

## 三、组件约定（`src/components/ui/`）

| 文件 | 说明 |
|---|---|
| `ui/button.tsx` + `lib/styles.ts` | `buttonVariants`（cva）：`brand`（纯色主 CTA，等同 `bg-primary`）、`primary`、`secondary`（白底描边）、`outline`、`tertiary`、`ghost`、`destructive`、`link`；尺寸 `sm` / `base` / `lg` / `icon`，`Button` 组件兼容 `loading`、`square`、`iconLeft/Right`。 |
| `ui/input.tsx` / `ui/label.tsx` | shadcn 风格输入框与标签；`TextField`（`components/ui.tsx`）负责组合标签、前置/后置图标、错误与提示。 |
| `ui/switch.tsx` | 基于 `@radix-ui/react-switch`，`checked` 态为 `bg-primary`。 |
| `ui/badge.tsx` | 圆角胶囊徽章，支持 `neutral / brand / success / warning / danger / info / ember` 与 `dot`。 |
| `ui/card.tsx` | `Textarea`（多行文案输入）。 |

`src/components/ui.tsx` 是统一出口：转出 `Button`、`Badge`，并提供 `Card`、`PageHeader`、`EmptyState`、`Avatar`、`BrandMark`、`SparkGlyph`、`Spinner`、`TextField`、`PasswordToggle`、`Switch` 等应用级组件。

---

## 四、登录页（对照参考图）

- 单列居中，列宽 `max-w-[386px]`，顶部留白 `clamp(56px, 15vh, 140px)`，背景 `bg-background`。
- 从上到下：40px 渐变 `BrandMark` → 19px 标题 → 14px 副标题（内联下划线切换注册/登录）→ 三枚 38px 高、白底描边的 `secondary` 按钮 → `或` 分隔线 → 标签 + 40px 输入框 → 38px 主按钮（无输入时灰色禁用 `bg-neutral-400`）→ 13px 条款说明 → 帮助链接。
- 忘记密码、主题切换均可用；错误提示用 12.5px `text-destructive`，焦点环为 emerald-400。

---

## 五、Do / Don't

- ✅ 只用 Tailwind v4 工具类与 `index.css` 里的主题令牌；新增语义令牌先写进 `:root` / `.dark` 再映射到 `@theme inline`。
- ✅ 渐变仅限品牌标志与 Toast 进度条；主按钮用 `brand` 或 `primary`，一个视图只保留一个主 CTA。
- ✅ 状态一律补齐 hover / focus-visible / active / disabled / aria-invalid。
- ✅ 常规动效 `duration-150 ease-out`，弹层/抽屉/Toast 用 `animate-modal-in` / `animate-drawer-in` / `animate-toast-in` + `motion-reduce:` 降级。
- ❌ 不写死 hex / 命名色（如 `bg-[#14b8a6]`）；只通过令牌与内置调色板表达颜色。
- ❌ 不使用自定义 `app.css` 组件类或 CSS 变量式内联样式；需要复用就抽成组件或 `@utility`。

---

## 六、动效（motion）

- 统一使用 `motion/react`（`motion` 包），根节点已包 `<MotionConfig reducedMotion="user">`，系统开启「减少动态效果」时 transform 动画自动降级。
- 共享变体与缓动在 `src/lib/motion.ts`：`pageVariants`、`fadeUpItem`、`listItem`、`staggerContainer`、`SPRING_SOFT`、`SPRING_POP`、`EASE_OUT`、`EASE_IN`。
- 页面切换由 `AppShell` 的 `AnimatePresence mode="wait"` 负责；Modal / 移动抽屉 / Toast 使用 `AnimatePresence` 做进入与退出；侧栏当前项、筛选分段控件用 `layoutId` 做滑动指示条。
- 列表与卡片用 `variants={staggerContainer()}` 容器 + `variants={listItem}` 子项做错峰入场；数字统计用 `AnimatedNumber` 滚动。
- 注意：同一元素不要同时使用 CSS `animate-*` 关键帧与 motion 的 `initial/animate`，二者会争抢 `transform`。
