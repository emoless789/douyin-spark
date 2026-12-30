import { useEffect, useState } from 'react'
import type { FormEvent } from 'react'
import { Badge, Button, Card } from '../components/ui'
import { useI18n } from '../lib/i18n'
import type { TranslationKey } from '../lib/i18n'
import { adminApi, fmtTime } from '../lib/adminApi'
import type { AdminDeliveryPage } from '../lib/adminApi'
import { errorMessage, isUnauthorized } from '../lib/api'
import { messagePreview } from '../lib/format'
import { ErrorLine, Pager } from './shared'

type StatusFilter = 'all' | 'sent' | 'failed'

const FILTERS: ReadonlyArray<[StatusFilter, TranslationKey]> = [
  ['all', 'admin.deliveries.filterAll'],
  ['sent', 'admin.deliveries.filterSent'],
  ['failed', 'admin.deliveries.filterFailed'],
]

const PAGE_SIZE = 50

export function AdminDeliveriesPage({ onAuthLost }: { onAuthLost: () => void }) {
  const { t, locale } = useI18n()
  const [input, setInput] = useState('')
  const [q, setQ] = useState('')
  const [filter, setFilter] = useState<StatusFilter>('all')
  const [page, setPage] = useState(1)
  const [data, setData] = useState<AdminDeliveryPage | null>(null)
  const [error, setError] = useState('')
  const [version, setVersion] = useState(0)

  useEffect(() => {
    let cancelled = false
    adminApi
      .deliveries({
        q: q || undefined,
        status: filter === 'all' ? undefined : filter,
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

  const changeFilter = (next: StatusFilter) => {
    setFilter(next)
    setPage(1)
  }

  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="m-0 text-xl font-semibold tracking-tight">{t('admin.deliveries.title')}</h1>
          <p className="mt-1 text-[13px] text-muted-foreground">{t('admin.deliveries.desc')}</p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <form onSubmit={search} className="flex items-center gap-2" role="search">
            <input
              aria-label={t('admin.deliveries.searchPlaceholder')}
              value={input}
              onChange={(event) => setInput(event.target.value)}
              placeholder={t('admin.deliveries.searchPlaceholder')}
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

      <Card className="overflow-hidden p-0">
        <div className="overflow-x-auto">
          <table className="w-full min-w-[1200px] border-collapse text-left text-[13px]">
            <thead className="bg-muted/50 text-[12px] text-muted-foreground">
              <tr>
                <th className="px-4 py-2.5 font-medium">{t('admin.deliveries.colSentAt')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.deliveries.colScheduledFor')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.deliveries.colUser')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.deliveries.colSpark')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.deliveries.colMessage')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.deliveries.colStatus')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.deliveries.colError')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.deliveries.colIds')}</th>
              </tr>
            </thead>
            <tbody>
              {data?.items.map((row) => {
                const sent = row.status === 'sent'
                return (
                  <tr key={row.id} className="border-t border-border align-top">
                    <td className="px-4 py-2.5 text-[12.5px] whitespace-nowrap text-foreground tabular-nums">
                      {fmtTime(row.sentAt, locale)}
                    </td>
                    <td className="px-4 py-2.5 text-[12.5px] whitespace-nowrap text-muted-foreground tabular-nums">
                      {fmtTime(row.scheduledFor, locale)}
                    </td>
                    <td className="px-4 py-2.5">
                      {row.userName || row.userEmail ? (
                        <>
                          <div className="font-medium text-foreground">{row.userName || '—'}</div>
                          <div className="mt-0.5 text-[12px] text-muted-foreground">{row.userEmail}</div>
                        </>
                      ) : (
                        <span className="text-muted-foreground">{t('admin.deliveries.deletedUser')}</span>
                      )}
                      {row.userId && (
                        <div className="mt-0.5 font-mono text-[11px] text-muted-foreground/80 break-all">
                          {row.userId}
                        </div>
                      )}
                    </td>
                    <td className="px-4 py-2.5">
                      <div className="text-foreground">{row.sparkName ?? row.sparkId ?? '—'}</div>
                      {row.sparkName && (
                        <div className="mt-0.5 font-mono text-[11px] text-muted-foreground/80 break-all">
                          {row.sparkId}
                        </div>
                      )}
                    </td>
                    <td className="max-w-[360px] px-4 py-2.5">
                      <div className="break-words whitespace-pre-wrap text-foreground">
                        {messagePreview(row.message) || '—'}
                      </div>
                    </td>
                    <td className="px-4 py-2.5">
                      {sent ? (
                        <Badge tone="success">{t('admin.deliveries.sent')}</Badge>
                      ) : (
                        <Badge tone="danger">{t('admin.deliveries.failed')}</Badge>
                      )}
                    </td>
                    <td className="max-w-[240px] px-4 py-2.5 text-[12.5px] break-words text-destructive">
                      {row.error || '—'}
                    </td>
                    <td className="px-4 py-2.5 font-mono text-[11px] break-all text-muted-foreground">
                      <div>{row.id}</div>
                      <div className="mt-0.5">{row.scheduleId || '—'}</div>
                    </td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
        {data && data.items.length === 0 && (
          <p className="m-0 px-4 py-10 text-center text-[13px] text-muted-foreground">
            {t('admin.deliveries.empty')}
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
