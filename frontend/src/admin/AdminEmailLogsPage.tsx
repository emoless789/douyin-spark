import { useEffect, useState } from 'react'
import { Card } from '../components/ui'
import { useI18n } from '../lib/i18n'
import type { TranslationKey } from '../lib/i18n'
import { adminApi, fmtTime } from '../lib/adminApi'
import type { EmailLogPage } from '../lib/adminApi'
import { errorMessage, isUnauthorized } from '../lib/api'
import { ErrorLine, Pager } from './shared'

type StatusFilter = 'all' | 'sent' | 'failed'

const FILTERS: ReadonlyArray<[StatusFilter, TranslationKey]> = [
  ['all', 'admin.emailLogs.filterAll'],
  ['sent', 'admin.emailLogs.statusSent'],
  ['failed', 'admin.emailLogs.statusFailed'],
]

const PURPOSE_KEY: Record<string, TranslationKey> = {
  register: 'admin.emailLogs.purposeRegister',
  email_change: 'admin.emailLogs.purposeChangeEmail',
  test: 'admin.emailLogs.purposeTest',
}

const CHANNEL_KEY: Record<string, TranslationKey> = {
  http: 'admin.email.channelHttp',
  smtp: 'admin.email.channelSmtp',
}

const PAGE_SIZE = 50

export function AdminEmailLogsPage({ onAuthLost }: { onAuthLost: () => void }) {
  const { t, locale } = useI18n()
  const [filter, setFilter] = useState<StatusFilter>('all')
  const [page, setPage] = useState(1)
  const [data, setData] = useState<EmailLogPage | null>(null)
  const [error, setError] = useState('')

  useEffect(() => {
    let cancelled = false
    adminApi
      .emailLogs({ status: filter, page, pageSize: PAGE_SIZE })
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
  }, [filter, page, onAuthLost])

  const changeFilter = (next: StatusFilter) => {
    setFilter(next)
    setPage(1)
  }

  return (
    <div className="flex flex-col gap-3">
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
      <Card className="overflow-hidden p-0 shadow-none">
        <div className="overflow-x-auto">
          <table className="w-full min-w-[900px] border-collapse text-left text-[13px]">
            <thead className="bg-muted/50 text-[12px] text-muted-foreground">
              <tr>
                <th className="px-4 py-2.5 font-medium">{t('admin.emailLogs.colTime')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.emailLogs.colPurpose')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.emailLogs.colRecipient')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.emailLogs.colChannel')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.emailLogs.colStatus')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.emailLogs.colError')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.emailLogs.colIp')}</th>
              </tr>
            </thead>
            <tbody>
              {data?.items.map((item) => {
                const sent = item.status === 'sent'
                return (
                  <tr key={item.id} className="border-t border-border align-top">
                    <td className="px-4 py-2.5 whitespace-nowrap text-muted-foreground tabular-nums">
                      {fmtTime(item.at, locale)}
                    </td>
                    <td className="px-4 py-2.5 whitespace-nowrap">
                      {PURPOSE_KEY[item.purpose] ? t(PURPOSE_KEY[item.purpose]) : item.purpose}
                    </td>
                    <td className="px-4 py-2.5 font-mono text-[12px] break-all">{item.recipient}</td>
                    <td className="px-4 py-2.5 whitespace-nowrap">
                      {CHANNEL_KEY[item.provider] ? t(CHANNEL_KEY[item.provider]) : item.provider}
                    </td>
                    <td className="px-4 py-2.5">
                      <span
                        className={`inline-flex rounded-md px-2 py-0.5 text-[12px] font-medium whitespace-nowrap ${
                          sent ? 'bg-muted text-foreground' : 'bg-destructive/10 text-destructive'
                        }`}
                      >
                        {sent ? t('admin.emailLogs.statusSent') : t('admin.emailLogs.statusFailed')}
                      </span>
                    </td>
                    <td className="px-4 py-2.5 text-[12.5px] break-all text-destructive">{item.error || '—'}</td>
                    <td className="px-4 py-2.5 font-mono text-[12px] whitespace-nowrap text-muted-foreground">
                      {item.ip || '—'}
                    </td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
        {data && data.items.length === 0 && (
          <p className="m-0 px-4 py-10 text-center text-[13px] text-muted-foreground">{t('admin.emailLogs.empty')}</p>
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
