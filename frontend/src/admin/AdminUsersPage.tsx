import { useEffect, useState } from 'react'
import type { FormEvent, ReactNode } from 'react'
import { AnimatePresence, motion } from 'motion/react'
import { X } from 'lucide-react'
import { Badge, Button, Card } from '../components/ui'
import { useI18n } from '../lib/i18n'
import type { Translate } from '../lib/i18n'
import { EASE_IN, EASE_OUT, SPRING_SOFT } from '../lib/motion'
import { adminApi, fmtRate, fmtTime } from '../lib/adminApi'
import type { AdminDelivery, UserDetail, UserPage, UserRow } from '../lib/adminApi'
import { errorMessage, isUnauthorized } from '../lib/api'
import { describeDays, messagePreview } from '../lib/format'
import { ErrorLine, Pager, SectionTitle, StatTile } from './shared'

const PAGE_SIZE = 20

function methodLabel(t: Translate, method: string): string {
  if (method === 'qr') return t('admin.method.qr')
  if (method === 'password') return t('admin.method.password')
  if (method === 'sms') return t('admin.method.sms')
  return method
}

export function AdminUsersPage({
  onAuthLost,
  mode = 'spark',
}: {
  onAuthLost: () => void
  /** `spark` lists platform users; `douyin` lists the connected Douyin accounts. */
  mode?: 'spark' | 'douyin'
}) {
  const { t } = useI18n()
  const douyinMode = mode === 'douyin'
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
      .users({ q: q || undefined, douyin: douyinMode, page, pageSize: PAGE_SIZE })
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
  }, [q, page, version, douyinMode, onAuthLost])

  const search = (event: FormEvent) => {
    event.preventDefault()
    setPage(1)
    setQ(input.trim())
  }

  const headers = douyinMode
    ? [
        t('admin.users.colDouyin'),
        t('admin.douyin.colLinked'),
        t('admin.users.colToday'),
        t('admin.douyin.colConnected'),
        t('admin.users.colStatus'),
      ]
    : [
        t('admin.users.colUser'),
        t('admin.users.colDouyin'),
        t('admin.users.colSparks'),
        t('admin.users.colToday'),
        t('admin.users.colDates'),
        t('admin.users.colStatus'),
      ]

  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="m-0 text-xl font-semibold tracking-tight">
            {t(douyinMode ? 'admin.douyin.title' : 'admin.users.title')}
          </h1>
          <p className="mt-1 text-[13px] text-muted-foreground">
            {t(douyinMode ? 'admin.douyin.desc' : 'admin.users.desc')}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <form onSubmit={search} className="flex items-center gap-2" role="search">
            <input
              aria-label={t('admin.users.searchLabel')}
              value={input}
              onChange={(event) => setInput(event.target.value)}
              placeholder={t('admin.users.searchPlaceholder')}
              className="h-8 w-64 rounded-lg border border-border bg-card px-3 text-[13px] text-foreground placeholder:text-muted-foreground/70"
            />
            <Button type="submit" variant="outline" size="sm" className="h-8">
              {t('admin.search')}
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
                {headers.map((header) => (
                  <th key={header} className="px-4 py-2.5 font-medium">
                    {header}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {data?.items.map((row) => (
                <UserTableRow key={row.id} row={row} douyinMode={douyinMode} onOpen={() => setSelected(row.id)} />
              ))}
            </tbody>
          </table>
        </div>
        {data && data.items.length === 0 && (
          <p className="m-0 px-4 py-10 text-center text-[13px] text-muted-foreground">{t('admin.users.empty')}</p>
        )}
        {data && (
          <div className="border-t border-border">
            <Pager page={data.page} pageSize={data.pageSize} total={data.total} onPage={setPage} />
          </div>
        )}
      </Card>

      <AnimatePresence>
        {selected && (
          <UserDrawer
            key="user-drawer"
            userId={selected}
            onClose={() => setSelected(null)}
            onChanged={() => setVersion((v) => v + 1)}
            onAuthLost={onAuthLost}
          />
        )}
      </AnimatePresence>
    </div>
  )
}

function UserTableRow({
  row,
  douyinMode,
  onOpen,
}: {
  row: UserRow
  douyinMode: boolean
  onOpen: () => void
}) {
  const { t, locale } = useI18n()
  const status = row.disabled ? (
    <Badge tone="danger">{t('admin.status.disabled')}</Badge>
  ) : (
    <Badge tone="success">{t('admin.status.active')}</Badge>
  )
  const userCell = (
    <>
      <div className="font-medium text-foreground">{row.name}</div>
      <div className="mt-0.5 text-[12px] text-muted-foreground">{row.email}</div>
    </>
  )
  const douyinCell = row.douyin ? (
    <>
      <div className="font-medium text-foreground">{row.douyin.nickname}</div>
      <div className="mt-0.5 text-[12px] text-muted-foreground">
        {t('admin.users.douyinLine', {
          douyinId: row.douyin.douyinId,
          method: methodLabel(t, row.douyin.method),
        })}
      </div>
    </>
  ) : (
    <span className="text-muted-foreground">{t('admin.users.notConnected')}</span>
  )
  const todayCell = (
    <>
      <div>
        {row.today.sent}/{row.today.sends}
      </div>
      <div className="mt-0.5 text-[12px] text-muted-foreground">
        {t('admin.users.successRate', { rate: fmtRate(row.today.successRate) })}
      </div>
    </>
  )

  return (
    <tr
      onClick={onOpen}
      className="cursor-pointer border-t border-border align-top transition-colors hover:bg-accent/50"
    >
      {douyinMode ? (
        <>
          <td className="px-4 py-3">{douyinCell}</td>
          <td className="px-4 py-3">{userCell}</td>
          <td className="px-4 py-3 tabular-nums">{todayCell}</td>
          <td className="px-4 py-3 text-[12.5px] text-muted-foreground tabular-nums">
            {fmtTime(row.douyin?.connectedAt, locale)}
          </td>
          <td className="px-4 py-3">{status}</td>
        </>
      ) : (
        <>
          <td className="px-4 py-3">{userCell}</td>
          <td className="px-4 py-3">{douyinCell}</td>
          <td className="px-4 py-3 tabular-nums">
            <div>{t('admin.users.sparkCount', { count: row.sparkCount })}</div>
            <div className="mt-0.5 text-[12px] text-muted-foreground">
              {t('admin.users.scheduleEnabled', { enabled: row.scheduleEnabled, total: row.scheduleCount })}
            </div>
          </td>
          <td className="px-4 py-3 tabular-nums">{todayCell}</td>
          <td className="px-4 py-3 text-[12.5px] text-muted-foreground tabular-nums">
            <div>{t('admin.users.joined', { time: fmtTime(row.createdAt, locale) })}</div>
            <div className="mt-0.5">{t('admin.users.lastLogin', { time: fmtTime(row.lastLoginAt, locale) })}</div>
          </td>
          <td className="px-4 py-3">{status}</td>
        </>
      )}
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
  const { t, locale } = useI18n()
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
      <Shell onClose={onClose} label={t('admin.drawer.label')} closeLabel={t('admin.drawer.closeDetail')}>
        <ErrorLine message={error} />
        {!error && <p className="text-[13px] text-muted-foreground">{t('admin.loading')}</p>}
      </Shell>
    )
  }

  const { user, douyin, stats } = detail
  const sparkName = (id: string) =>
    detail.sparks.find((s) => s.id === id)?.name ?? t('admin.drawer.deletedSpark')

  return (
    <Shell onClose={onClose} label={t('admin.drawer.label')} closeLabel={t('admin.drawer.closeDetail')}>
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 className="m-0 truncate text-[17px] font-semibold tracking-tight">{user.name}</h2>
          <p className="mt-1 truncate text-[12.5px] text-muted-foreground">{user.email}</p>
          <p className="mt-1 text-[12px] text-muted-foreground tabular-nums">
            {t('admin.drawer.dates', {
              created: fmtTime(user.createdAt, locale),
              login: fmtTime(user.lastLoginAt, locale),
            })}
          </p>
        </div>
        <button
          type="button"
          aria-label={t('common.close')}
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
        <SectionTitle>{t('admin.drawer.pairing')}</SectionTitle>
        <Card className="p-4 text-[13px]">
          {douyin ? (
            <dl className="grid grid-cols-[88px_1fr] gap-y-2 gap-x-3 m-0">
              <dt className="text-muted-foreground">{t('admin.drawer.nickname')}</dt>
              <dd className="m-0 text-foreground">{douyin.nickname}</dd>
              <dt className="text-muted-foreground">{t('admin.drawer.douyinId')}</dt>
              <dd className="m-0 text-foreground">{douyin.douyinId}</dd>
              <dt className="text-muted-foreground">{t('admin.drawer.method')}</dt>
              <dd className="m-0 text-foreground">
                {methodLabel(t, douyin.method)}
              </dd>
              <dt className="text-muted-foreground">{t('admin.drawer.connectedAt')}</dt>
              <dd className="m-0 text-foreground tabular-nums">{fmtTime(douyin.connectedAt, locale)}</dd>
              <dt className="text-muted-foreground">{t('admin.drawer.credentials')}</dt>
              <dd className="m-0 text-foreground">
                {user.hasCookies ? t('admin.drawer.credentialsSaved') : t('admin.drawer.credentialsNone')}
              </dd>
            </dl>
          ) : (
            <p className="m-0 text-muted-foreground">{t('admin.drawer.noDouyin')}</p>
          )}
        </Card>
      </section>

      <section className="flex flex-col gap-2">
        <SectionTitle>{t('admin.drawer.sendStats')}</SectionTitle>
        <div className="grid grid-cols-3 gap-3">
          <StatTile
            label={t('admin.drawer.today')}
            value={`${stats.today.sent}/${stats.today.sends}`}
            hint={fmtRate(stats.today.successRate)}
          />
          <StatTile
            label={t('admin.drawer.last7')}
            value={`${stats.last7Days.sent}/${stats.last7Days.sends}`}
            hint={fmtRate(stats.last7Days.successRate)}
          />
          <StatTile
            label={t('admin.drawer.last30')}
            value={`${stats.last30Days.sent}/${stats.last30Days.sends}`}
            hint={fmtRate(stats.last30Days.successRate)}
          />
        </div>
      </section>

      <section className="flex flex-col gap-2">
        <SectionTitle>{t('admin.drawer.actions')}</SectionTitle>
        <div className="flex flex-wrap gap-2">
          <Button
            variant={user.disabled ? 'outline' : 'destructive'}
            size="sm"
            disabled={busy}
            onClick={() => {
              const next = !user.disabled
              if (next && !window.confirm(t('admin.drawer.confirmDisable', { name: user.name }))) return
              run(async () => {
                await adminApi.setDisabled(userId, next)
                return next ? t('admin.drawer.noticeDisabled') : t('admin.drawer.noticeEnabled')
              })
            }}
          >
            {user.disabled ? t('admin.drawer.enable') : t('admin.drawer.disable')}
          </Button>
          <Button
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => {
              if (!window.confirm(t('admin.drawer.confirmReset', { name: user.name }))) return
              run(async () => {
                const result = await adminApi.resetPassword(userId)
                setTempPassword(result.tempPassword)
                return t('admin.drawer.noticeReset', { count: result.revokedSessions })
              })
            }}
          >
            {t('admin.drawer.resetPassword')}
          </Button>
          <Button
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() =>
              run(async () => {
                const result = await adminApi.revokeSessions(userId)
                return t('admin.drawer.noticeRevoked', { count: result.revokedSessions })
              })
            }
          >
            {t('admin.drawer.revokeAll')}
          </Button>
        </div>
        {tempPassword && (
          <div className="rounded-lg border border-border bg-muted/40 p-3 text-[13px]">
            <div className="text-muted-foreground">{t('admin.drawer.tempPassword')}</div>
            <code className="mt-1 block font-mono text-[15px] tracking-wider text-foreground select-all">
              {tempPassword}
            </code>
          </div>
        )}
      </section>

      <section className="flex flex-col gap-2">
        <SectionTitle aside={t('admin.drawer.sparksAside', { count: detail.sparks.length })}>
          {t('admin.drawer.sparks')}
        </SectionTitle>
        <Card className="divide-y divide-border">
          {detail.sparks.length === 0 && (
            <p className="m-0 p-4 text-[13px] text-muted-foreground">{t('admin.drawer.noSparks')}</p>
          )}
          {detail.sparks.map((spark) => (
            <div key={spark.id} className="flex items-center justify-between gap-3 px-4 py-2.5 text-[13px]">
              <span className="font-medium text-foreground">{spark.name}</span>
              <span className="text-[12px] text-muted-foreground tabular-nums">
                {t('admin.drawer.sparkLine', { douyinId: spark.douyinId || '—', streak: spark.streak })}
              </span>
            </div>
          ))}
        </Card>
      </section>

      <section className="flex flex-col gap-2">
        <SectionTitle
          aside={t('admin.drawer.schedulesAside', {
            enabled: detail.schedules.filter((s) => s.enabled).length,
            total: detail.schedules.length,
          })}
        >
          {t('admin.drawer.schedules')}
        </SectionTitle>
        <Card className="divide-y divide-border">
          {detail.schedules.length === 0 && (
            <p className="m-0 p-4 text-[13px] text-muted-foreground">{t('admin.drawer.noSchedules')}</p>
          )}
          {detail.schedules.map((schedule) => (
            <div key={schedule.id} className="flex items-center justify-between gap-3 px-4 py-2.5 text-[13px]">
              <div className="min-w-0">
                <div className="truncate font-medium text-foreground">{sparkName(schedule.sparkId)}</div>
                <div className="mt-0.5 text-[12px] text-muted-foreground tabular-nums">
                  {t('admin.drawer.scheduleLine', {
                    time: schedule.time,
                    days: describeDays(schedule.days, locale),
                    count: schedule.messages.length,
                  })}
                </div>
              </div>
              <Button
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() =>
                  run(async () => {
                    await adminApi.toggleSchedule(userId, schedule.id, !schedule.enabled)
                    return schedule.enabled ? t('admin.drawer.noticePaused') : t('admin.drawer.noticeResumed')
                  })
                }
              >
                {schedule.enabled ? t('admin.drawer.pause') : t('admin.drawer.resume')}
              </Button>
            </div>
          ))}
        </Card>
      </section>

      <section className="flex flex-col gap-2">
        <SectionTitle aside={t('admin.drawer.deliveriesAside')}>{t('admin.drawer.deliveries')}</SectionTitle>
        <Card className="divide-y divide-border">
          {detail.deliveries.length === 0 && (
            <p className="m-0 p-4 text-[13px] text-muted-foreground">{t('admin.drawer.noDeliveries')}</p>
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
  const { t, locale } = useI18n()
  return (
    <div className="flex flex-col gap-1 px-4 py-2.5 text-[13px]">
      <div className="flex items-center justify-between gap-3">
        <span className="min-w-0 truncate font-medium text-foreground">{spark}</span>
        {delivery.status === 'sent' ? (
          <Badge tone="success">{t('admin.drawer.delivered')}</Badge>
        ) : (
          <Badge tone="danger">{t('admin.drawer.failed')}</Badge>
        )}
      </div>
      <div className="text-[12px] text-muted-foreground tabular-nums">{fmtTime(delivery.sentAt, locale)}</div>
      <div className="truncate text-[12.5px] text-muted-foreground">{messagePreview(delivery.message)}</div>
      {delivery.error && <div className="text-[12px] text-destructive">{delivery.error}</div>}
    </div>
  )
}

function Shell({
  children,
  onClose,
  label,
  closeLabel,
}: {
  children: ReactNode
  onClose: () => void
  label: string
  closeLabel: string
}) {
  return (
    <motion.div
      className="fixed inset-0 z-40 flex justify-end"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1, transition: { duration: 0.2, ease: EASE_OUT } }}
      exit={{ opacity: 0, transition: { duration: 0.16, ease: EASE_IN } }}
    >
      <motion.button
        type="button"
        aria-label={closeLabel}
        onClick={onClose}
        className="absolute inset-0 cursor-default bg-foreground/20"
      />
      <motion.aside
        role="dialog"
        aria-modal="true"
        aria-label={label}
        className="relative flex h-full w-full max-w-[600px] flex-col gap-5 overflow-y-auto border-l border-border bg-card p-6 shadow-lg"
        initial={{ x: '100%' }}
        animate={{ x: 0, transition: SPRING_SOFT }}
        exit={{ x: '100%', transition: { duration: 0.2, ease: EASE_IN } }}
      >
        {children}
      </motion.aside>
    </motion.div>
  )
}
