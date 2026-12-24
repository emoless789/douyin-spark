import { useEffect, useState } from 'react'
import type { FormEvent, ReactNode } from 'react'
import { X } from 'lucide-react'
import { Badge, Button, Card } from '../components/ui'
import { adminApi, fmtRate, fmtTime } from '../lib/adminApi'
import type { AdminDelivery, UserDetail, UserPage, UserRow } from '../lib/adminApi'
import { errorMessage, isUnauthorized } from '../lib/api'
import { describeDays } from '../lib/format'
import { ErrorLine, Pager, SectionTitle, StatTile } from './shared'

const METHOD_LABEL: Record<string, string> = {
  qr: '扫码登录',
  password: '密码登录',
  sms: '验证码登录',
}

const PAGE_SIZE = 20

export function AdminUsersPage({ onAuthLost }: { onAuthLost: () => void }) {
  const [scope, setScope] = useState<'real' | 'all'>('real')
  const [input, setInput] = useState('')
  const [q, setQ] = useState('')
  const [page, setPage] = useState(1)
  const [data, setData] = useState<UserPage | null>(null)
  const [error, setError] = useState('')
  const [selected, setSelected] = useState<string | null>(null)

  const [version, setVersion] = useState(0)

  useEffect(() => {
    let cancelled = false
    adminApi
      .users({ q: q || undefined, scope, page, pageSize: PAGE_SIZE })
      .then((result) => {
        if (cancelled) return
        setData(result)
        setError('')
      })
      .catch((err: unknown) => {
        if (cancelled) return
        if (isUnauthorized(err)) onAuthLost()
        else setError(errorMessage(err))
      })
    return () => {
      cancelled = true
    }
  }, [q, scope, page, version, onAuthLost])

  const search = (event: FormEvent) => {
    event.preventDefault()
    setPage(1)
    setQ(input.trim())
  }

  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="m-0 text-xl font-semibold tracking-tight">用户</h1>
          <p className="mt-1 text-[13px] text-muted-foreground">
            每个注册用户与其绑定的抖音账号一一对应。点击一行查看火种、定时任务和发送记录。
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <select
            aria-label="范围"
            value={scope}
            onChange={(event) => {
              setPage(1)
              setScope(event.target.value as 'real' | 'all')
            }}
            className="h-8 rounded-lg border border-border bg-card px-2 text-[13px] text-foreground"
          >
            <option value="real">仅真实用户</option>
            <option value="all">包含演示账号</option>
          </select>
          <form onSubmit={search} className="flex items-center gap-2" role="search">
            <input
              aria-label="搜索用户"
              value={input}
              onChange={(event) => setInput(event.target.value)}
              placeholder="姓名 / 邮箱 / 抖音昵称 / 抖音号"
              className="h-8 w-64 rounded-lg border border-border bg-card px-3 text-[13px] text-foreground placeholder:text-muted-foreground/70"
            />
            <Button type="submit" variant="outline" size="sm">
              搜索
            </Button>
          </form>
        </div>
      </div>

      <ErrorLine message={error} />

      <Card className="overflow-hidden p-0">
        <div className="overflow-x-auto">
          <table className="w-full min-w-[960px] border-collapse text-left text-[13px]">
            <thead className="bg-muted/50 text-[12px] text-muted-foreground">
              <tr>
                <th className="px-4 py-2.5 font-medium">用户</th>
                <th className="px-4 py-2.5 font-medium">抖音账号</th>
                <th className="px-4 py-2.5 font-medium">火种 / 定时</th>
                <th className="px-4 py-2.5 font-medium">今日发送</th>
                <th className="px-4 py-2.5 font-medium">注册 / 最近登录</th>
                <th className="px-4 py-2.5 font-medium">状态</th>
              </tr>
            </thead>
            <tbody>
              {data?.items.map((row) => (
                <UserTableRow key={row.id} row={row} onOpen={() => setSelected(row.id)} />
              ))}
            </tbody>
          </table>
        </div>
        {data && data.items.length === 0 && (
          <p className="m-0 px-4 py-10 text-center text-[13px] text-muted-foreground">没有符合条件的用户</p>
        )}
        {data && (
          <div className="border-t border-border">
            <Pager page={data.page} pageSize={data.pageSize} total={data.total} onPage={setPage} />
          </div>
        )}
      </Card>

      {selected && (
        <UserDrawer
          userId={selected}
          onClose={() => setSelected(null)}
          onChanged={() => setVersion((v) => v + 1)}
          onAuthLost={onAuthLost}
        />
      )}
    </div>
  )
}

function UserTableRow({ row, onOpen }: { row: UserRow; onOpen: () => void }) {
  const status = row.disabled ? (
    <Badge tone="danger">已停用</Badge>
  ) : row.isDemo ? (
    <Badge tone="neutral">演示</Badge>
  ) : (
    <Badge tone="success">正常</Badge>
  )
  return (
    <tr
      onClick={onOpen}
      className="cursor-pointer border-t border-border align-top transition-colors hover:bg-accent/50"
    >
      <td className="px-4 py-3">
        <div className="font-medium text-foreground">{row.name}</div>
        <div className="mt-0.5 text-[12px] text-muted-foreground">{row.email}</div>
      </td>
      <td className="px-4 py-3">
        {row.douyin ? (
          <>
            <div className="font-medium text-foreground">{row.douyin.nickname}</div>
            <div className="mt-0.5 text-[12px] text-muted-foreground">
              抖音号 {row.douyin.douyinId} · {METHOD_LABEL[row.douyin.method] ?? row.douyin.method}
              {row.douyin.isDemo ? ' · 模拟连接' : ''}
            </div>
          </>
        ) : (
          <span className="text-muted-foreground">未连接</span>
        )}
      </td>
      <td className="px-4 py-3 tabular-nums">
        <div>{row.sparkCount} 位火种</div>
        <div className="mt-0.5 text-[12px] text-muted-foreground">
          {row.scheduleEnabled}/{row.scheduleCount} 个定时任务启用
        </div>
      </td>
      <td className="px-4 py-3 tabular-nums">
        <div>
          {row.today.sent}/{row.today.sends}
        </div>
        <div className="mt-0.5 text-[12px] text-muted-foreground">成功率 {fmtRate(row.today.successRate)}</div>
      </td>
      <td className="px-4 py-3 text-[12.5px] text-muted-foreground tabular-nums">
        <div>注册 {fmtTime(row.createdAt)}</div>
        <div className="mt-0.5">登录 {fmtTime(row.lastLoginAt)}</div>
      </td>
      <td className="px-4 py-3">{status}</td>
    </tr>
  )
}

function UserDrawer({
  userId,
  onClose,
  onChanged,
  onAuthLost,
}: {
  userId: string
  onClose: () => void
  onChanged: () => void
  onAuthLost: () => void
}) {
  const [detail, setDetail] = useState<UserDetail | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState('')
  const [tempPassword, setTempPassword] = useState<string | null>(null)

  const [version, setVersion] = useState(0)

  useEffect(() => {
    let cancelled = false
    adminApi
      .userDetail(userId)
      .then((result) => {
        if (cancelled) return
        setDetail(result)
        setError('')
      })
      .catch((err: unknown) => {
        if (cancelled) return
        if (isUnauthorized(err)) onAuthLost()
        else setError(errorMessage(err))
      })
    return () => {
      cancelled = true
    }
  }, [userId, version, onAuthLost])

  const run = async (action: () => Promise<string | void>) => {
    setBusy(true)
    setError('')
    setNotice('')
    try {
      const message = await action()
      if (message) setNotice(message)
      setVersion((v) => v + 1)
      onChanged()
    } catch (err) {
      if (isUnauthorized(err)) onAuthLost()
      else setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  if (!detail) {
    return (
      <Shell onClose={onClose}>
        <ErrorLine message={error} />
        {!error && <p className="text-[13px] text-muted-foreground">加载中…</p>}
      </Shell>
    )
  }

  const { user, douyin, stats } = detail
  const sparkName = (id: string) => detail.sparks.find((s) => s.id === id)?.name ?? '已删除的好友'

  return (
    <Shell onClose={onClose}>
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 className="m-0 truncate text-[17px] font-semibold tracking-tight">{user.name}</h2>
          <p className="mt-1 truncate text-[12.5px] text-muted-foreground">{user.email}</p>
          <p className="mt-1 text-[12px] text-muted-foreground tabular-nums">
            注册 {fmtTime(user.createdAt)} · 最近登录 {fmtTime(user.lastLoginAt)}
          </p>
        </div>
        <button
          type="button"
          aria-label="关闭"
          onClick={onClose}
          className="inline-flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <X aria-hidden="true" className="size-4" />
        </button>
      </div>

      <ErrorLine message={error} />
      {notice && (
        <p role="status" className="m-0 rounded-lg border border-success/20 bg-success/10 px-3 py-2 text-[13px] text-success">
          {notice}
        </p>
      )}

      <section className="flex flex-col gap-2">
        <SectionTitle>账号配对</SectionTitle>
        <Card className="p-4 text-[13px]">
          {douyin ? (
            <dl className="grid grid-cols-[88px_1fr] gap-y-2 gap-x-3 m-0">
              <dt className="text-muted-foreground">抖音昵称</dt>
              <dd className="m-0 text-foreground">{douyin.nickname}</dd>
              <dt className="text-muted-foreground">抖音号</dt>
              <dd className="m-0 text-foreground">{douyin.douyinId}</dd>
              <dt className="text-muted-foreground">连接方式</dt>
              <dd className="m-0 text-foreground">
                {METHOD_LABEL[douyin.method] ?? douyin.method}
                {douyin.isDemo ? '（模拟连接，不发送真实消息）' : ''}
              </dd>
              <dt className="text-muted-foreground">连接时间</dt>
              <dd className="m-0 text-foreground tabular-nums">{fmtTime(douyin.connectedAt)}</dd>
              <dt className="text-muted-foreground">登录凭证</dt>
              <dd className="m-0 text-foreground">{user.hasCookies ? '已保存（不可在后台查看）' : '未保存'}</dd>
            </dl>
          ) : (
            <p className="m-0 text-muted-foreground">该用户还没有连接抖音账号。</p>
          )}
        </Card>
      </section>

      <section className="flex flex-col gap-2">
        <SectionTitle>发送统计</SectionTitle>
        <div className="grid grid-cols-3 gap-3">
          <StatTile label="今日" value={`${stats.today.sent}/${stats.today.sends}`} hint={fmtRate(stats.today.successRate)} />
          <StatTile label="近 7 天" value={`${stats.last7Days.sent}/${stats.last7Days.sends}`} hint={fmtRate(stats.last7Days.successRate)} />
          <StatTile label="近 30 天" value={`${stats.last30Days.sent}/${stats.last30Days.sends}`} hint={fmtRate(stats.last30Days.successRate)} />
        </div>
      </section>

      <section className="flex flex-col gap-2">
        <SectionTitle>操作</SectionTitle>
        <div className="flex flex-wrap gap-2">
          <Button
            variant={user.disabled ? 'outline' : 'destructive'}
            size="sm"
            disabled={busy}
            onClick={() => {
              const next = !user.disabled
              if (next && !window.confirm(`停用 ${user.name}？其所有登录会话会立即失效，定时任务不再发送。`)) return
              run(async () => {
                await adminApi.setDisabled(userId, next)
                return next ? '已停用账号' : '已启用账号'
              })
            }}
          >
            {user.disabled ? '启用账号' : '停用账号'}
          </Button>
          <Button
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => {
              if (!window.confirm(`为 ${user.name} 重置密码？旧密码会立即失效。`)) return
              run(async () => {
                const result = await adminApi.resetPassword(userId)
                setTempPassword(result.tempPassword)
                return `已重置密码，并撤销 ${result.revokedSessions} 个登录会话`
              })
            }}
          >
            重置密码
          </Button>
          <Button
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() =>
              run(async () => {
                const result = await adminApi.revokeSessions(userId)
                return `已撤销 ${result.revokedSessions} 个登录会话`
              })
            }
          >
            撤销所有会话
          </Button>
        </div>
        {tempPassword && (
          <div className="rounded-lg border border-border bg-muted/40 p-3 text-[13px]">
            <div className="text-muted-foreground">新的临时密码（只显示这一次，请私下转交用户）</div>
            <code className="mt-1 block font-mono text-[15px] tracking-wider text-foreground select-all">
              {tempPassword}
            </code>
          </div>
        )}
      </section>

      <section className="flex flex-col gap-2">
        <SectionTitle aside={`${detail.sparks.length} 位`}>火种账号（好友）</SectionTitle>
        <Card className="divide-y divide-border">
          {detail.sparks.length === 0 && (
            <p className="m-0 p-4 text-[13px] text-muted-foreground">还没有火种账号</p>
          )}
          {detail.sparks.map((spark) => (
            <div key={spark.id} className="flex items-center justify-between gap-3 px-4 py-2.5 text-[13px]">
              <span className="font-medium text-foreground">{spark.name}</span>
              <span className="text-[12px] text-muted-foreground tabular-nums">
                抖音号 {spark.douyinId || '—'} · 连续 {spark.streak} 天
              </span>
            </div>
          ))}
        </Card>
      </section>

      <section className="flex flex-col gap-2">
        <SectionTitle aside={`${detail.schedules.filter((s) => s.enabled).length}/${detail.schedules.length} 启用`}>
          定时任务
        </SectionTitle>
        <Card className="divide-y divide-border">
          {detail.schedules.length === 0 && (
            <p className="m-0 p-4 text-[13px] text-muted-foreground">还没有定时任务</p>
          )}
          {detail.schedules.map((schedule) => (
            <div key={schedule.id} className="flex items-center justify-between gap-3 px-4 py-2.5 text-[13px]">
              <div className="min-w-0">
                <div className="truncate font-medium text-foreground">{sparkName(schedule.sparkId)}</div>
                <div className="mt-0.5 text-[12px] text-muted-foreground tabular-nums">
                  {schedule.time} · {describeDays(schedule.days)} · {schedule.messages.length} 条文案
                </div>
              </div>
              <Button
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() =>
                  run(async () => {
                    await adminApi.toggleSchedule(userId, schedule.id, !schedule.enabled)
                    return schedule.enabled ? '已暂停定时任务' : '已启用定时任务'
                  })
                }
              >
                {schedule.enabled ? '暂停' : '启用'}
              </Button>
            </div>
          ))}
        </Card>
      </section>

      <section className="flex flex-col gap-2">
        <SectionTitle aside="最近 200 条">发送记录</SectionTitle>
        <Card className="divide-y divide-border">
          {detail.deliveries.length === 0 && (
            <p className="m-0 p-4 text-[13px] text-muted-foreground">还没有发送记录</p>
          )}
          {detail.deliveries.map((delivery) => (
            <DeliveryLine key={delivery.id} delivery={delivery} spark={sparkName(delivery.sparkId)} />
          ))}
        </Card>
      </section>
    </Shell>
  )
}

function DeliveryLine({ delivery, spark }: { delivery: AdminDelivery; spark: string }) {
  return (
    <div className="flex flex-col gap-1 px-4 py-2.5 text-[13px]">
      <div className="flex items-center justify-between gap-3">
        <span className="min-w-0 truncate font-medium text-foreground">{spark}</span>
        {delivery.status === 'sent' ? (
          <Badge tone="success">成功</Badge>
        ) : (
          <Badge tone="danger">失败</Badge>
        )}
      </div>
      <div className="text-[12px] text-muted-foreground tabular-nums">{fmtTime(delivery.sentAt)}</div>
      <div className="truncate text-[12.5px] text-muted-foreground">{delivery.message}</div>
      {delivery.error && <div className="text-[12px] text-destructive">{delivery.error}</div>}
    </div>
  )
}

function Shell({ children, onClose }: { children: ReactNode; onClose: () => void }) {
  return (
    <div className="fixed inset-0 z-40 flex justify-end">
      <button
        type="button"
        aria-label="关闭详情"
        onClick={onClose}
        className="absolute inset-0 cursor-default bg-foreground/20"
      />
      <aside
        role="dialog"
        aria-modal="true"
        aria-label="用户详情"
        className="relative flex h-full w-full max-w-[600px] flex-col gap-5 overflow-y-auto border-l border-border bg-card p-6 shadow-lg"
      >
        {children}
      </aside>
    </div>
  )
}
