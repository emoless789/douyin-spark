import { useEffect, useState } from 'react'
import { Card } from '../components/ui'
import { useI18n } from '../lib/i18n'
import type { TranslationKey } from '../lib/i18n'
import { adminApi, fmtTime } from '../lib/adminApi'
import type { AuditPage } from '../lib/adminApi'
import { errorMessage, isUnauthorized } from '../lib/api'
import { ErrorLine, Pager } from './shared'

const ACTION_KEY: Record<string, TranslationKey> = {
  'admin.login': 'admin.audit.act.adminLogin',
  'admin.login_failed': 'admin.audit.act.adminLoginFailed',
  'user.disable': 'admin.audit.act.userDisable',
  'user.enable': 'admin.audit.act.userEnable',
  'user.reset_password': 'admin.audit.act.userResetPassword',
  'user.revoke_sessions': 'admin.audit.act.userRevokeSessions',
  'schedule.toggle': 'admin.audit.act.scheduleToggle',
  'email.update': 'admin.audit.act.emailUpdate',
  'email.test': 'admin.audit.act.emailTest',
  'settings.update': 'admin.audit.act.settingsUpdate',
}

const PAGE_SIZE = 50

export function AdminAuditPage({ onAuthLost }: { onAuthLost: () => void }) {
  const { t, locale } = useI18n()
  const [page, setPage] = useState(1)
  const [data, setData] = useState<AuditPage | null>(null)
  const [error, setError] = useState('')

  useEffect(() => {
    let cancelled = false
    adminApi
      .audit(page, PAGE_SIZE)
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
  }, [page, onAuthLost])

  return (
    <div className="flex flex-col gap-5">
      <div>
        <h1 className="m-0 text-xl font-semibold tracking-tight">{t('admin.audit.title')}</h1>
        <p className="mt-1 text-[13px] text-muted-foreground">{t('admin.audit.desc')}</p>
      </div>
      <ErrorLine message={error} />
      <Card className="overflow-hidden p-0">
        <div className="overflow-x-auto">
          <table className="w-full min-w-[760px] border-collapse text-left text-[13px]">
            <thead className="bg-muted/50 text-[12px] text-muted-foreground">
              <tr>
                <th className="px-4 py-2.5 font-medium">{t('admin.audit.colTime')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.audit.colActor')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.audit.colAction')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.audit.colTarget')}</th>
                <th className="px-4 py-2.5 font-medium">{t('admin.audit.colDetail')}</th>
              </tr>
            </thead>
            <tbody>
              {data?.items.map((item) => (
                <tr key={item.id} className="border-t border-border align-top">
                  <td className="px-4 py-2.5 whitespace-nowrap text-muted-foreground tabular-nums">{fmtTime(item.at, locale)}</td>
                  <td className="px-4 py-2.5">{item.actor}</td>
                  <td className="px-4 py-2.5 whitespace-nowrap">
                    {ACTION_KEY[item.action] ? t(ACTION_KEY[item.action]) : item.action}
                  </td>
                  <td className="px-4 py-2.5 font-mono text-[12px] text-muted-foreground break-all">{item.target || '—'}</td>
                  <td className="px-4 py-2.5 text-[12.5px] text-muted-foreground break-all">{item.detail || '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {data && data.items.length === 0 && (
          <p className="m-0 px-4 py-10 text-center text-[13px] text-muted-foreground">{t('admin.audit.empty')}</p>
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
