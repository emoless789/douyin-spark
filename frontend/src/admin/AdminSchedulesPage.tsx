import { useEffect, useState } from 'react'
import type { FormEvent } from 'react'
import { Badge, Button, Card } from '../components/ui'
import { useI18n } from '../lib/i18n'
import type { TranslationKey } from '../lib/i18n'
import { adminApi, fmtTime } from '../lib/adminApi'
import type { AdminSchedulePage } from '../lib/adminApi'
import { errorMessage, isUnauthorized } from '../lib/api'
import { messagePreview } from '../lib/format'
import { ErrorLine, Pager } from './shared'

type Filter = 'all' | 'enabled' | 'paused'

const FILTERS: ReadonlyArray<[Filter, TranslationKey]> = [
  ['all', 'admin.schedules.filterAll'],
  ['enabled', 'admin.schedules.filterEnabled'],
  ['paused', 'admin.schedules.filterPaused'],
]

const PAGE_SIZE = 50

export function AdminSchedulesPage({ onAuthLost }: { onAuthLost: () => void }) {
  const { t, locale } = useI18n()
  const [input, setInput] = useState('')
  const [q, setQ] = useState('')
  const [filter, setFilter] = useState<Filter>('all')
  const [page, setPage] = useState(1)
  const [data, setData] = useState<AdminSchedulePage | null>(null)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const [busyKey, setBusyKey] = useState<string | null>(null)
  const [version, setVersion] = useState(0)

  useEffect(() => {
    let cancelled = false
    adminApi
      .schedules({
        q: q || undefined,
        enabled: filter === 'all' ? undefined : filter,
        page,
        pageSize: PAGE_SIZE,
      })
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
  }, [q, filter, page, version, onAuthLost])

  const search = (event: FormEvent) => {
    event.preventDefault()
    setPage(1)
    setQ(input.trim())
  }

  const changeFilter = (next: Filter) => {
    setFilter(next)
    setPage(1)
  }

  const toggle = async (userId: string, scheduleId: string, enabled: boolean) => {
    const key = `${userId}/${scheduleId}`
    setBusyKey(key)
    setError('')
    setNotice('')
    try {
      await adminApi.toggleSchedule(userId, scheduleId, enabled)
      setNotice(t(enabled ? 'admin.schedules.noticeResumed' : 'admin.schedules.noticePaused'))
      setVersion((v) => v + 1)
    } catch (err) {
      if (isUnauthorized(err)) onAuthLost()
      else setError(errorMessage(err))
    } finally {
      setBusyKey(null)
    }
  }

  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="m-0 text-xl font-semibold tracking-tight">{t('admin.schedules.title')}</h1>
          <p className="mt-1 text-[13px] text-muted-foreground">{t('admin.schedules.desc')}</p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <form onSubmit={search} className="flex items-center gap-2" role="search">
            <input
              aria-label={t('admin.schedules.searchPlaceholder')}
              value={input}
              onChange={(event) => setInput(event.target.value)}
              placeholder={t('admin.schedules.searchPlaceholder')}
              className="h-8 w-72 rounded-lg border border-border bg-card px-3 text-[13px] text-foreground placeholder:text-muted-foreground/70"
            />
            <Button type="submit" variant="outline" size="sm" className="h-8">
              {t('admin.search')}
            </Button>
          </form>
          <Button variant="outline" size="sm" className="h-8" onClick={() => setVersion((v) => v + 1)}>
            {t('admin.refresh')}
          </Button>
        </div>
      </div>

      <div className="inline-flex w-fit gap-1 rounded-lg border border-border bg-muted/40 p-0.5">
        {FILTERS.map(([id, labelKey]) => (
          <button
            key={id}
            type="button"
            onClick={() => changeFilter(id)}
            aria-pressed={filter === id}
            className={`h-7 cursor-pointer rounded-md px-3 text-[13px] font-medium ${
              filter === id ? 'bg-card text-foreground shadow-xs' : 'text-muted-foreground hover:text-foreground'
            }`}
          >
            {t(labelKey)}
          </button>
        ))}
      </div>

      <ErrorLine message={error} />
      {notice && (
        <p role="status" className="m-0 rounded-lg border border-success/20 bg-success/10 px-3 py-2 text-[13px] text-success">
          {notice}
        </p>
      )}

      <Card className="overflow-hidden p-0">
        <div className="overflow-x-auto">
          <table className="w-full min-w-[1280px] border-collapse text-left text-[13px]">
            <thead className="bg-muted/50 text-[12px] text-muted-foreground">
              <tr>
                <th className="px-4 py-2.5 font-medium">{t('admin.schedules.colUser')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.schedules.colDouyin')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.schedules.colSpark')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.schedules.colTime')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.schedules.colMessage')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.schedules.colStatus')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.schedules.colDelivery')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.schedules.colLifecycle')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.schedules.colAction')}</th>
              </tr>
            </thead>
            <tbody>
              {data?.items.map((row) => {
                const key = `${row.userId}/${row.id}`
                return (
                  <tr key={key} className="border-t border-border align-top">
                    <td className="px-4 py-2.5">
                      <div className="flex items-center gap-1.5 font-medium text-foreground">
                        <span>{row.userName}</span>
                        {row.userDisabled && <Badge tone="danger">{t('admin.status.disabled')}</Badge>}
                      </div>
                      <div className="mt-0.5 text-[12px] text-muted-foreground">{row.userEmail}</div>
                      <div className="mt-0.5 font-mono text-[11px] text-muted-foreground/80 break-all">
                        {row.userId}
                      </div>
                    </td>
                    <td className="px-4 py-2.5">
                      {row.douyinNickname ? (
                        <>
                          <div className="text-foreground">{row.douyinNickname}</div>
                          <div className="mt-0.5 text-[12px] text-muted-foreground">{row.douyinId || '—'}</div>
                        </>
                      ) : (
                        <span className="text-muted-foreground">{t('admin.users.notConnected')}</span>
                      )}
                    </td>
                    <td className="px-4 py-2.5">
                      <div className="text-foreground">{row.sparkName ?? row.sparkId}</div>
                      <div className="mt-0.5 font-mono text-[11px] text-muted-foreground/80 break-all">
                        {row.sparkId}
                      </div>
                    </td>
                    <td className="px-4 py-2.5 font-mono text-[14px] whitespace-nowrap text-foreground tabular-nums">
                      {row.time || '—'}
                    </td>
                    <td className="max-w-[320px] px-4 py-2.5">
                      <div className="break-words whitespace-pre-wrap text-foreground">
                        {messagePreview(row.message) || '—'}
                      </div>
                    </td>
                    <td className="px-4 py-2.5">
                      {row.enabled ? (
                        <Badge tone="success">{t('admin.schedules.enabled')}</Badge>
                      ) : (
                        <Badge tone="neutral">{t('admin.schedules.paused')}</Badge>
                      )}
                    </td>
                    <td className="px-4 py-2.5 whitespace-nowrap tabular-nums">
                      <div className="text-foreground">
                        {t('admin.schedules.deliveryLine', {
                          sent: row.delivery.sent,
                          total: row.delivery.total,
                        })}
                      </div>
                      {row.delivery.failed > 0 && (
                        <div className="mt-0.5 text-[12px] text-destructive">
                          {t('admin.schedules.deliveryFailed', { failed: row.delivery.failed })}
                        </div>
                      )}
                      <div className="mt-0.5 text-[12px] text-muted-foreground">
                        {row.delivery.lastSentAt
                          ? t('admin.schedules.lastDelivery', {
                              time: fmtTime(row.delivery.lastSentAt, locale),
                              status:
                                row.delivery.lastStatus === 'sent'
                                  ? t('admin.schedules.enabled')
                                  : row.delivery.lastStatus || '—',
                            })
                          : t('admin.schedules.noDelivery')}
                      </div>
                    </td>
                    <td className="px-4 py-2.5 text-[12px] whitespace-nowrap text-muted-foreground tabular-nums">
                      <div>{t('admin.schedules.createdAt', { time: fmtTime(row.createdAt, locale) })}</div>
                      <div className="mt-0.5">
                        {t('admin.schedules.enabledAt', { time: fmtTime(row.enabledAt, locale) })}
                      </div>
                      <div className="mt-1 font-mono text-[11px] break-all">{row.id}</div>
                    </td>
                    <td className="px-4 py-2.5">
                      <Button
                        variant="outline"
                        size="sm"
                        disabled={busyKey === key}
                        onClick={() => toggle(row.userId, row.id, !row.enabled)}
                      >
                        {row.enabled ? t('admin.schedules.pause') : t('admin.schedules.resume')}
                      </Button>
                    </td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
        {data && data.items.length === 0 && (
          <p className="m-0 px-4 py-10 text-center text-[13px] text-muted-foreground">
            {t('admin.schedules.empty')}
          </p>
        )}
        {data && (
          <div className="border-t border-border">
            <Pager page={data.page} pageSize={data.pageSize} total={data.total} onPage={setPage} />
          </div>
        )}
      </Card>
    </div>
  )
}
