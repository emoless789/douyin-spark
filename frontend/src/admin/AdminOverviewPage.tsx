import { useEffect, useState } from 'react'
import { motion } from 'motion/react'
import { Card } from '../components/ui'
import { useI18n } from '../lib/i18n'
import { EASE_OUT, listItem, staggerContainer } from '../lib/motion'
import { adminApi, fmtRate } from '../lib/adminApi'
import type { AdminOverview, DailyPoint, DailyStats } from '../lib/adminApi'
import { errorMessage, isUnauthorized } from '../lib/api'
import { ErrorLine, SectionTitle, StatTile } from './shared'

export function AdminOverviewPage({ onAuthLost }: { onAuthLost: () => void }) {
  const { t } = useI18n()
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
        {!error && <p className="text-[13px] text-muted-foreground">{t('admin.loading')}</p>}
      </div>
    )
  }

  const u = overview.users
  return (
    <motion.div
      className="flex flex-col gap-6"
      initial="hidden"
      animate="show"
      variants={staggerContainer(0.07)}
    >
      <motion.div variants={listItem} className="flex flex-wrap items-end justify-between gap-2">
        <div>
          <h1 className="m-0 text-xl font-semibold tracking-tight">{t('admin.overview.title')}</h1>
          <p className="mt-1 text-[13px] text-muted-foreground">{overview.note}</p>
        </div>
        <button
          type="button"
          onClick={() => setVersion((v) => v + 1)}
          className="h-8 cursor-pointer rounded-lg border border-border bg-card px-3 text-[13px] text-foreground transition-colors hover:bg-accent"
        >
          {t('admin.refresh')}
        </button>
      </motion.div>
      <ErrorLine message={error} />

      <motion.section variants={listItem}>
        <SectionTitle aside={t('admin.overview.tzAside', { offset: formatOffset(overview.timezoneOffsetMinutes) })}>
          {t('admin.overview.sendsSection')}
        </SectionTitle>
        <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
          <StatTile
            label={t('admin.overview.todaySends')}
            value={overview.today.sends}
            hint={t('admin.overview.todayHint', { sent: overview.today.sent, failed: overview.today.failed })}
          />
          <StatTile
            label={t('admin.overview.todayRate')}
            value={fmtRate(overview.today.successRate)}
            hint={
              overview.today.sends === 0
                ? t('admin.overview.noSendsToday')
                : t('admin.overview.basedOnRecords')
            }
          />
          <StatTile
            label={t('admin.overview.last7Sends')}
            value={overview.last7Days.sends}
            hint={t('admin.overview.rateHint', { rate: fmtRate(overview.last7Days.successRate) })}
          />
          <StatTile
            label={t('admin.overview.last30Sends')}
            value={overview.last30Days.sends}
            hint={t('admin.overview.rateHint', { rate: fmtRate(overview.last30Days.successRate) })}
          />
        </div>
      </motion.section>

      <motion.section variants={listItem}>
        <SectionTitle>{t('admin.overview.accountsSection')}</SectionTitle>
        <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
          <StatTile
            label={t('admin.overview.registeredUsers')}
            value={u.total}
            hint={t('admin.overview.registeredHint', { total: u.registeredTotal })}
          />
          <StatTile
            label={t('admin.overview.registrations')}
            value={u.registeredToday}
            hint={t('admin.overview.registrationsHint', {
              last7: u.registeredLast7Days,
              last30: u.registeredLast30Days,
            })}
          />
          <StatTile
            label={t('admin.overview.douyinConnected')}
            value={u.douyinConnected}
            hint={t('admin.overview.disabledAccounts', { count: u.disabled })}
          />
          <StatTile
            label={t('admin.overview.sparkContacts')}
            value={overview.sparks}
            hint={t('admin.overview.sparkContactsHint')}
          />
          <StatTile
            label={t('admin.overview.schedules')}
            value={overview.schedules.total}
            hint={t('admin.overview.enabledCount', { count: overview.schedules.enabled })}
          />
        </div>
      </motion.section>

      <motion.section variants={listItem}>
        <SectionTitle aside={t('admin.overview.dailyAside')}>{t('admin.overview.dailySection')}</SectionTitle>
        <Card className="p-4">
          <DayBars series={daily.series} />
          <div className="mt-3 flex flex-wrap gap-4 text-[12.5px] text-muted-foreground">
            <Legend className="bg-primary" label={t('admin.overview.legendSent')} />
            <Legend className="bg-destructive/70" label={t('admin.overview.legendFailed')} />
          </div>
        </Card>
      </motion.section>

      <motion.section variants={listItem}>
        <SectionTitle aside={t('admin.overview.last30Aside')}>{t('admin.overview.registrationsSection')}</SectionTitle>
        <Card className="p-4">
          <RegistrationBars series={daily.series} />
        </Card>
      </motion.section>
    </motion.div>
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
  const { t } = useI18n()
  const max = Math.max(1, ...series.map((p) => p.sends))
  return (
    <div>
      <div className="flex h-44 items-end gap-[3px]" role="img" aria-label={t('admin.overview.sendsChart')}>
        {series.map((point, index) => {
          const total = point.sends
          const sentH = (point.sent / max) * 100
          const failedH = (point.failed / max) * 100
          return (
            <div
              key={point.date}
              className="flex h-full flex-1 flex-col justify-end"
              title={t('admin.overview.dayTipSends', {
                date: point.date,
                total,
                sent: point.sent,
                failed: point.failed,
                rate: fmtRate(point.successRate),
              })}
            >
              <motion.div
                className="flex flex-col justify-end overflow-hidden rounded-t-sm"
                style={{ height: `${Math.max(total ? 3 : 0, sentH + failedH)}%`, transformOrigin: 'bottom' }}
                initial={{ scaleY: 0 }}
                animate={{ scaleY: 1 }}
                transition={{ duration: 0.5, ease: EASE_OUT, delay: index * 0.012 }}
              >
                {point.failed > 0 && <div className="bg-destructive/70" style={{ height: `${failedH > 0 ? (failedH / Math.max(sentH + failedH, 1)) * 100 : 0}%` }} />}
                {point.sent > 0 && <div className="flex-1 bg-primary" />}
              </motion.div>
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
  const { t } = useI18n()
  const max = Math.max(1, ...series.map((p) => p.registrations))
  const total = series.reduce((sum, p) => sum + p.registrations, 0)
  return (
    <div>
      <div className="flex h-28 items-end gap-[3px]" role="img" aria-label={t('admin.overview.registrationsChart')}>
        {series.map((point, index) => (
          <div
            key={point.date}
            className="flex h-full flex-1 flex-col justify-end"
            title={t('admin.overview.dayTipRegistrations', { date: point.date, count: point.registrations })}
          >
            <motion.div
              className="rounded-t-sm bg-foreground/60"
              style={{
                height: `${point.registrations ? Math.max(4, (point.registrations / max) * 100) : 0}%`,
                transformOrigin: 'bottom',
              }}
              initial={{ scaleY: 0 }}
              animate={{ scaleY: 1 }}
              transition={{ duration: 0.5, ease: EASE_OUT, delay: index * 0.012 }}
            />
          </div>
        ))}
      </div>
      <div className="mt-2 text-[12.5px] text-muted-foreground">{t('admin.overview.registrationTotal', { count: total })}</div>
    </div>
  )
}
