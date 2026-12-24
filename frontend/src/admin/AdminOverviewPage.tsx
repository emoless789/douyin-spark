import { useEffect, useState } from 'react'
import { Card } from '../components/ui'
import { adminApi, fmtRate } from '../lib/adminApi'
import type { AdminOverview, DailyPoint, DailyStats } from '../lib/adminApi'
import { errorMessage, isUnauthorized } from '../lib/api'
import { ErrorLine, SectionTitle, StatTile } from './shared'

export function AdminOverviewPage({ onAuthLost }: { onAuthLost: () => void }) {
  const [overview, setOverview] = useState<AdminOverview | null>(null)
  const [daily, setDaily] = useState<DailyStats | null>(null)
  const [error, setError] = useState('')
  const [version, setVersion] = useState(0)

  useEffect(() => {
    let cancelled = false
    Promise.all([adminApi.overview(), adminApi.daily(30)])
      .then(([o, d]) => {
        if (cancelled) return
        setOverview(o)
        setDaily(d)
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
  }, [version, onAuthLost])

  if (!overview || !daily) {
    return (
      <div className="flex flex-col gap-4">
        <ErrorLine message={error} />
        {!error && <p className="text-[13px] text-muted-foreground">加载中…</p>}
      </div>
    )
  }

  const u = overview.users
  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-end justify-between gap-2">
        <div>
          <h1 className="m-0 text-xl font-semibold tracking-tight">概览</h1>
          <p className="mt-1 text-[13px] text-muted-foreground">{overview.note}</p>
        </div>
        <button
          type="button"
          onClick={() => setVersion((v) => v + 1)}
          className="h-8 cursor-pointer rounded-lg border border-border bg-card px-3 text-[13px] text-foreground hover:bg-accent"
        >
          刷新
        </button>
      </div>
      <ErrorLine message={error} />

      <section>
        <SectionTitle aside={`时区 UTC${formatOffset(overview.timezoneOffsetMinutes)}`}>发送情况</SectionTitle>
        <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
          <StatTile
            label="今日发送数"
            value={overview.today.sends}
            hint={`成功 ${overview.today.sent} · 失败 ${overview.today.failed}`}
          />
          <StatTile
            label="今日成功率"
            value={fmtRate(overview.today.successRate)}
            hint={overview.today.sends === 0 ? '今天还没有发送' : '按发送记录计算'}
          />
          <StatTile
            label="近 7 天发送"
            value={overview.last7Days.sends}
            hint={`成功率 ${fmtRate(overview.last7Days.successRate)}`}
          />
          <StatTile
            label="近 30 天发送"
            value={overview.last30Days.sends}
            hint={`成功率 ${fmtRate(overview.last30Days.successRate)}`}
          />
        </div>
      </section>

      <section>
        <SectionTitle>账号与任务</SectionTitle>
        <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
          <StatTile
            label="注册用户"
            value={u.total}
            hint={`累计注册 ${u.registeredTotal}（含已删除）`}
          />
          <StatTile
            label="注册量"
            value={u.registeredToday}
            hint={`近 7 天 ${u.registeredLast7Days} · 近 30 天 ${u.registeredLast30Days}`}
          />
          <StatTile
            label="已连接抖音账号"
            value={u.douyinConnected}
            hint={`已停用账号 ${u.disabled}`}
          />
          <StatTile label="火种账号（好友）" value={overview.sparks} hint="所有用户的火种联系人" />
          <StatTile
            label="定时任务"
            value={overview.schedules.total}
            hint={`已启用 ${overview.schedules.enabled}`}
          />
        </div>
      </section>

      <section>
        <SectionTitle aside="最近 30 天，按服务器本地日期">每日发送</SectionTitle>
        <Card className="p-4">
          <DayBars series={daily.series} />
          <div className="mt-3 flex flex-wrap gap-4 text-[12.5px] text-muted-foreground">
            <Legend className="bg-primary" label="成功" />
            <Legend className="bg-destructive/70" label="失败" />
          </div>
        </Card>
      </section>

      <section>
        <SectionTitle aside="最近 30 天">每日注册</SectionTitle>
        <Card className="p-4">
          <RegistrationBars series={daily.series} />
        </Card>
      </section>
    </div>
  )
}

function formatOffset(minutes: number): string {
  const sign = minutes < 0 ? '-' : '+'
  const abs = Math.abs(minutes)
  const hh = String(Math.floor(abs / 60)).padStart(2, '0')
  const mm = String(abs % 60).padStart(2, '0')
  return `${sign}${hh}:${mm}`
}

function Legend({ className, label }: { className: string; label: string }) {
  return (
    <span className="inline-flex items-center gap-1.5">
      <span className={`inline-block size-2.5 rounded-sm ${className}`} aria-hidden="true" />
      {label}
    </span>
  )
}

function shortDate(date: string): string {
  return date.slice(5)
}

function DayBars({ series }: { series: DailyPoint[] }) {
  const max = Math.max(1, ...series.map((p) => p.sends))
  return (
    <div>
      <div className="flex h-44 items-end gap-[3px]" role="img" aria-label="每日发送柱状图">
        {series.map((point) => {
          const total = point.sends
          const sentH = (point.sent / max) * 100
          const failedH = (point.failed / max) * 100
          return (
            <div
              key={point.date}
              className="flex h-full flex-1 flex-col justify-end"
              title={`${point.date}：发送 ${total}，成功 ${point.sent}，失败 ${point.failed}，成功率 ${fmtRate(point.successRate)}`}
            >
              <div className="flex flex-col justify-end overflow-hidden rounded-t-sm" style={{ height: `${Math.max(total ? 3 : 0, sentH + failedH)}%` }}>
                {point.failed > 0 && <div className="bg-destructive/70" style={{ height: `${failedH > 0 ? (failedH / Math.max(sentH + failedH, 1)) * 100 : 0}%` }} />}
                {point.sent > 0 && <div className="flex-1 bg-primary" />}
              </div>
            </div>
          )
        })}
      </div>
      <div className="mt-2 flex justify-between text-[11px] text-muted-foreground tabular-nums">
        <span>{series[0] ? shortDate(series[0].date) : ''}</span>
        <span>{series.length > 0 ? shortDate(series[Math.floor(series.length / 2)].date) : ''}</span>
        <span>{series.length > 0 ? shortDate(series[series.length - 1].date) : ''}</span>
      </div>
    </div>
  )
}

function RegistrationBars({ series }: { series: DailyPoint[] }) {
  const max = Math.max(1, ...series.map((p) => p.registrations))
  const total = series.reduce((sum, p) => sum + p.registrations, 0)
  return (
    <div>
      <div className="flex h-28 items-end gap-[3px]" role="img" aria-label="每日注册柱状图">
        {series.map((point) => (
          <div
            key={point.date}
            className="flex h-full flex-1 flex-col justify-end"
            title={`${point.date}：注册 ${point.registrations}`}
          >
            <div
              className="rounded-t-sm bg-foreground/60"
              style={{ height: `${point.registrations ? Math.max(4, (point.registrations / max) * 100) : 0}%` }}
            />
          </div>
        ))}
      </div>
      <div className="mt-2 text-[12.5px] text-muted-foreground">30 天合计 {total} 人</div>
    </div>
  )
}
