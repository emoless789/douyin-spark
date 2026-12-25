import {
  ArrowUpRight,
  CalendarClock,
  CircleAlert,
  CircleCheck,
  Plus,
  Send,
  ShieldCheck,
  TrendingUp,
} from 'lucide-react'
import { Link } from 'react-router-dom'
import { motion } from 'motion/react'
import type { AppState, SparkMessage, ToastFn } from '../lib/types'
import {
  buildTodayQueue,
  buildUpcomingQueue,
  dayLabel,
  formatChineseDate,
  formatRelativeTime,
  isSameDay,
  messagePreview,
  pad2,
  shortCountdown,
  upcomingSlots,
} from '../lib/format'
import { useNow } from '../lib/hooks'
import { useI18n } from '../lib/i18n'
import { resolveSparkStatus, sparkFlameColor, sparkStatusMeta } from '../lib/sparkStatus'
import { buttonStyles } from '../lib/styles'
import { cn } from '../lib/utils'
import { fadeUpItem, listItem, staggerContainer } from '../lib/motion'
import { AnimatedNumber } from '../components/AnimatedNumber'
import { MessagePreview } from '../components/MessagePreview'
import {
  Avatar,
  Badge,
  Card,
  EmptyState,
  PageHeader,
  SparkGlyph,
} from '../components/ui'

const LINK =
  'inline-flex cursor-pointer items-center gap-0.5 rounded-sm text-[13px] font-medium text-brand-strong no-underline transition-colors hover:underline hover:underline-offset-2 outline-none focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-3.5'

export function TodayPage({
  state,
  sendNow,
  retryDelivery,
  toast,
}: {
  state: AppState
  sendNow: (scheduleId: string) => Promise<boolean>
  retryDelivery: (deliveryId: string) => Promise<boolean>
  toast: ToastFn
}) {
  const now = useNow(1000)
  const { locale, t } = useI18n()
  const { sparks, schedules, history } = state
  const user = state.user!

  const enabled = schedules.filter((schedule) => schedule.enabled)
  const queue = buildUpcomingQueue(schedules, sparks, history, now)
  const todayQueue = buildTodayQueue(schedules, sparks, history, now)
  const upcoming = upcomingSlots(schedules, sparks, now, history)
  const next = upcoming[0] ?? null
  const pendingCount = todayQueue.filter((item) => item.status === 'pending').length
  const failedCount = todayQueue.filter((item) => item.status === 'failed').length
  const unresolvedFailures = history.filter((item) => item.status === 'failed').length
  const sortedSparks = [...sparks].sort((a, b) => b.streak - a.streak)
  const sparkById = new Map(sparks.map((spark) => [spark.id, spark]))
  const recentHistory = [...history].sort((a, b) => b.sentAt - a.sentAt).slice(0, 4)
  const dateLabel = formatChineseDate(new Date(now), locale)
  const allDoneToday = todayQueue.length > 0 && pendingCount === 0 && failedCount === 0
  const statusLine =
    failedCount > 0 && state.prefs.notifyFailure
      ? t('today.statusFailed', { count: failedCount })
      : unresolvedFailures > 0 && state.prefs.notifyFailure
        ? t('today.statusHistoryFailed', { count: unresolvedFailures })
        : allDoneToday && state.prefs.notifySummary
          ? t('today.statusAllDone')
          : enabled.length === 0
            ? t('today.statusNoEnabled')
            : t('today.statusNormal')

  const handleSendNow = async (scheduleId: string, sparkName: string, message: SparkMessage) => {
    if (await sendNow(scheduleId)) {
      toast(t('today.toastEarly'), {
        description: t('today.toastEarlyDesc', { name: sparkName, message: messagePreview(message) }),
      })
    }
  }

  const handleRetry = async (deliveryId: string, sparkName: string) => {
    if (await retryDelivery(deliveryId)) {
      toast(t('toast.resent'), { description: t('toast.resentDesc', { name: sparkName }) })
    }
  }

  const totalCount = history.length
  const successCount = history.filter((item) => item.status === 'sent').length
  const totalFailedCount = totalCount - successCount
  const successRate = totalCount > 0 ? (successCount / totalCount) * 100 : null
  const todayHistory = history.filter((item) => isSameDay(item.sentAt, now))
  const todaySuccessCount = todayHistory.filter((item) => item.status === 'sent').length
  const todayFailedCount = todayHistory.length - todaySuccessCount
  const metrics = [
    {
      label: t('today.metricRate'),
      value: successRate === null ? '—' : `${Number(successRate.toFixed(1))}%`,
      sub:
        totalCount > 0
          ? t('today.metricRateSub', { total: totalCount })
          : t('today.metricRateSubEmpty'),
      icon: TrendingUp,
      tone: 'text-brand-strong',
      bar: successRate,
    },
    {
      label: t('today.metricTotal'),
      value: totalCount,
      sub: t('today.metricToday', { count: todayHistory.length }),
      icon: Send,
      tone: 'text-muted-foreground',
      bar: null,
    },
    {
      label: t('today.metricSuccess'),
      value: successCount,
      sub: t('today.metricToday', { count: todaySuccessCount }),
      icon: CircleCheck,
      tone: 'text-success',
      bar: null,
    },
    {
      label: t('today.metricFailed'),
      value: totalFailedCount,
      sub: t('today.metricToday', { count: todayFailedCount }),
      icon: CircleAlert,
      tone: 'text-destructive',
      bar: null,
    },
  ]

  return (
    <motion.div initial="hidden" animate="show" variants={staggerContainer(0.06)}>
      <motion.div variants={fadeUpItem}>
        <PageHeader
          title={t('today.title', { name: user.name })}
          subtitle={t('today.subtitle', { date: dateLabel, status: statusLine })}
          actions={
            <>
              <Link to="/schedules" className={`${buttonStyles('secondary', 'base')} no-underline`}>
                <CalendarClock aria-hidden="true" />
                {t('common.managePlan')}
              </Link>
              <Link to="/sparks" className={`${buttonStyles('brand', 'base')} no-underline`}>
                <Plus aria-hidden="true" />
                {t('common.addGuard')}
              </Link>
            </>
          }
        />
      </motion.div>

      <motion.div
        variants={staggerContainer(0.06)}
        className="mt-5 grid gap-4 sm:grid-cols-2 xl:grid-cols-4"
      >
        {metrics.map((metric) => {
          const Icon = metric.icon
          const percent = typeof metric.value === 'string' && metric.value.endsWith('%')
          const numeric =
            typeof metric.value === 'number'
              ? metric.value
              : percent
                ? Number.parseFloat(metric.value)
                : Number.NaN
          const decimals = Number.isInteger(numeric) ? 0 : 1
          return (
            <motion.div
              key={metric.label}
              variants={listItem}
              whileHover={{ y: -3 }}
              transition={{ type: 'spring', duration: 0.32, bounce: 0.22 }}
            >
              <Card className="h-full p-5">
                <div className="flex items-center justify-between gap-2">
                  <p className="m-0 text-[13px] font-medium text-muted-foreground">{metric.label}</p>
                  <Icon className={cn('size-4', metric.tone)} aria-hidden="true" />
                </div>
                <p className="m-0 mt-2 text-2xl leading-8 font-semibold tracking-tight text-foreground tabular-nums">
                  {Number.isFinite(numeric) ? (
                    <AnimatedNumber value={numeric} decimals={decimals} suffix={percent ? '%' : ''} />
                  ) : (
                    metric.value
                  )}
                </p>
                {metric.bar !== null && (
                  <div className="mt-2.5 h-1.5 w-full overflow-hidden rounded-full bg-muted">
                    <motion.div
                      className="h-full rounded-full bg-brand-emerald"
                      initial={{ width: 0 }}
                      animate={{ width: `${Math.min(100, Math.max(0, metric.bar))}%` }}
                      transition={{ type: 'spring', duration: 0.9, bounce: 0.12 }}
                    />
                  </div>
                )}
                <p className="m-0 mt-2 text-[12.5px] leading-4 text-muted-foreground">{metric.sub}</p>
              </Card>
            </motion.div>
          )
        })}
      </motion.div>

      <motion.div variants={fadeUpItem} className="mt-5">
        <Card as="section" className="p-5">
          <div>
            {next ? (
              <div className="min-w-0">
                <div className="flex flex-wrap items-center gap-2">
                  <h2 className="m-0 text-[13px] font-medium text-muted-foreground">{t('today.nextTitle')}</h2>
                  <Badge tone="neutral">{dayLabel(next.at.getTime(), now, locale)}</Badge>
                </div>

                <div className="mt-2 flex flex-wrap items-baseline gap-x-3 gap-y-1">
                  <p className="m-0 text-3xl leading-none font-semibold tracking-tight text-foreground tabular-nums">
                    {pad2(next.at.getHours())}:{pad2(next.at.getMinutes())}
                  </p>
                  <p className="m-0 text-[13px] text-muted-foreground">
                    {t('today.inCountdown')}{' '}
                    <span className="font-medium text-foreground tabular-nums">
                      {shortCountdown(next.at.getTime() - now)}
                    </span>
                  </p>
                </div>

                <p className="m-0 mt-2 truncate text-sm text-foreground">
                  <MessagePreview message={next.message} />
                </p>

                <div className="mt-2 flex flex-wrap items-center gap-x-2.5 gap-y-1.5 text-[13px] text-muted-foreground">
                  <span className="inline-flex items-center gap-1.5">
                    <Avatar name={next.spark.name} tone={next.spark.tone} size={28} src={next.spark.avatar} />
                    <span>
                      {t('today.toFriend')} <span className="font-medium text-foreground">{next.spark.name}</span>
                    </span>
                  </span>
                  <span className="h-3 w-px bg-border" aria-hidden="true" />
                  <span>
                    {t('today.rotation', {
                      current: (next.schedule.nextIndex % next.schedule.messages.length) + 1,
                      total: next.schedule.messages.length,
                    })}
                  </span>
                </div>

                <div className="mt-4 flex flex-wrap items-center gap-2">
                  {isSameDay(next.at.getTime(), now) && (
                    <button
                      type="button"
                      className={buttonStyles('brand', 'base')}
                      onClick={() => handleSendNow(next.schedule.id, next.spark.name, next.message)}
                    >
                      <Send aria-hidden="true" />
                      {t('today.sendEarly')}
                    </button>
                  )}
                  <Link
                    to="/schedules"
                    className={`${buttonStyles('secondary', 'base')} no-underline`}
                  >
                    {t('common.adjustPlan')}
                  </Link>
                </div>
              </div>
            ) : (
              <div className="min-w-0">
                <h2 className="m-0 text-[13px] font-medium text-muted-foreground">{t('today.nextTitle')}</h2>
                <p className="m-0 mt-2 text-base font-semibold text-foreground">{t('today.pausedTitle')}</p>
                <p className="m-0 mt-1 text-[13px] text-muted-foreground">
                  {t('today.pausedDesc')}
                </p>
                <div className="mt-4 flex flex-wrap gap-2">
                  <Link to="/sparks" className={`${buttonStyles('brand', 'base')} no-underline`}>
                    {t('today.goResume')}
                  </Link>
                  <Link to="/schedules" className={`${buttonStyles('secondary', 'base')} no-underline`}>
                    {t('today.viewAllPlans')}
                  </Link>
                </div>
              </div>
            )}

          </div>
        </Card>
      </motion.div>

      <motion.div
        variants={staggerContainer(0.08)}
        className="mt-5 grid items-start gap-5 xl:grid-cols-[minmax(0,1.55fr)_minmax(300px,0.85fr)]"
      >
        <motion.div variants={fadeUpItem}>
        <Card className="overflow-hidden">
          <div className="flex flex-wrap items-start justify-between gap-3 px-5 pb-4 pt-5">
            <div>
              <h2 className="m-0 text-base font-semibold tracking-tight text-foreground">{t('today.queueTitle')}</h2>
              <p className="m-0 mt-0.5 text-[13px] text-muted-foreground">
                {queue.length > 0
                  ? t('today.queueSubtitle', { count: queue.length })
                  : t('today.queueEmpty')}
              </p>
            </div>
            <Link to="/history" className={LINK}>
              {t('today.viewHistory')}
              <ArrowUpRight aria-hidden="true" />
            </Link>
          </div>

          {queue.length === 0 ? (
            <div className="px-5 pb-5">
              <EmptyState
                icon={<CalendarClock aria-hidden="true" />}
                title={t('today.emptyTitle')}
                description={t('today.emptyDesc')}
                action={
                  <Link to="/schedules" className={`${buttonStyles('secondary', 'sm')} no-underline`}>
                    {t('today.emptyAction')}
                  </Link>
                }
              />
            </div>
          ) : (
            <motion.ul
              variants={staggerContainer(0.05)}
              className="m-0 list-none divide-y divide-border border-t border-border p-0"
            >
              {queue.map((item) => (
                <motion.li
                  key={`${item.schedule.id}-${item.at.getTime()}`}
                  variants={listItem}
                  className="flex items-center gap-3 px-5 py-3.5 transition-colors duration-150 hover:bg-muted/40"
                >
                  <div className="flex w-12 shrink-0 flex-col">
                    <span className="tabular-nums text-sm font-medium text-foreground">
                      {pad2(item.at.getHours())}:{pad2(item.at.getMinutes())}
                    </span>
                    {!isSameDay(item.at.getTime(), now) && (
                      <span className="text-[11px] leading-4 text-muted-foreground">
                        {dayLabel(item.at.getTime(), now, locale)}
                      </span>
                    )}
                  </div>
                  <Avatar name={item.spark.name} tone={item.spark.tone} size={36} src={item.spark.avatar} />
                  <div className="min-w-0 flex-1">
                    <p className="m-0 truncate text-sm font-medium text-foreground">{item.spark.name}</p>
                    <p className="m-0 mt-0.5 truncate text-[13px] text-secondary-foreground">
                      <MessagePreview message={item.message} />
                    </p>
                  </div>

                  {item.status === 'pending' &&
                    (isSameDay(item.at.getTime(), now) ? (
                      <ButtonSend
                        sparkName={item.spark.name}
                        onClick={() => handleSendNow(item.schedule.id, item.spark.name, item.message)}
                      />
                    ) : (
                      <Badge tone="neutral" className="shrink-0">
                        {t('today.queued')}
                      </Badge>
                    ))}
                  {item.status === 'sent' && (
                    <Badge tone="success" className="shrink-0 [&_svg]:size-3.5">
                      <CircleCheck aria-hidden="true" />
                      {t('common.sent')}
                    </Badge>
                  )}
                  {item.status === 'failed' && (
                    <div className="flex shrink-0 items-center gap-1.5">
                      <Badge tone="danger" className="hidden sm:inline-flex">
                        {t('common.failed')}
                      </Badge>
                      <button
                        type="button"
                        onClick={() => {
                          if (item.delivery) handleRetry(item.delivery.id, item.spark.name)
                        }}
                        className={buttonStyles('destructive', 'sm')}
                      >
                        {t('common.retry')}
                      </button>
                    </div>
                  )}
                </motion.li>
              ))}
            </motion.ul>
          )}
        </Card>
        </motion.div>

        <motion.div variants={fadeUpItem} className="flex flex-col gap-5">
          <Card className="p-5">
            <div className="flex items-start justify-between gap-3">
              <div>
                <h2 className="m-0 text-base font-semibold tracking-tight text-foreground">{t('today.streakTitle')}</h2>
                <p className="m-0 mt-0.5 text-[13px] text-muted-foreground">{t('today.streakSubtitle')}</p>
              </div>
              <Link to="/sparks" className={LINK}>
                {t('today.all')}
                <ArrowUpRight aria-hidden="true" />
              </Link>
            </div>
            <motion.ul
              variants={staggerContainer(0.05, 0.1)}
              className="m-0 mt-3 list-none divide-y divide-border p-0"
            >
              {sortedSparks.map((spark) => {
                const sparkStatus = resolveSparkStatus(spark, now)
                const meta = sparkStatusMeta(sparkStatus, spark.sparkStatusText, t)
                return (
                <motion.li
                  key={spark.id}
                  variants={listItem}
                  className="flex items-center gap-3 py-2.5 first:pt-1 last:pb-0"
                >
                  <Avatar name={spark.name} tone={spark.tone} size={32} src={spark.avatar} />
                  <div className="min-w-0 flex-1">
                    <p className="m-0 truncate text-[13px] font-medium text-foreground">{spark.name}</p>
                    <div className="mt-0.5">
                      <Badge tone={meta.tone} dot={meta.dot}>
                        {meta.label}
                      </Badge>
                    </div>
                  </div>
                  <span className="inline-flex shrink-0 items-baseline gap-1 text-[13px] font-medium text-foreground">
                    <SparkGlyph className={cn('size-3.5 translate-y-0.5', sparkFlameColor(sparkStatus))} />
                    <span className="tabular-nums">{spark.streak}</span>
                    <span className="text-[12px] font-normal text-muted-foreground">{t('today.daysUnit')}</span>
                  </span>
                </motion.li>
                )
              })}
            </motion.ul>
          </Card>

          <Card className="p-5">
            <div className="flex items-start justify-between gap-3">
              <h2 className="m-0 text-base font-semibold tracking-tight text-foreground">{t('today.recentTitle')}</h2>
              <Link to="/history" className={LINK}>
                {t('today.records')}
                <ArrowUpRight aria-hidden="true" />
              </Link>
            </div>
            {recentHistory.length === 0 ? (
              <p className="m-0 mt-3 text-[13px] text-muted-foreground">{t('today.noHistory')}</p>
            ) : (
              <motion.ul
                variants={staggerContainer(0.05, 0.1)}
                className="m-0 mt-3 list-none divide-y divide-border p-0"
              >
                {recentHistory.map((item) => {
                  const spark = sparkById.get(item.sparkId)
                  const sent = item.status === 'sent'
                  return (
                    <motion.li key={item.id} variants={listItem} className="flex gap-2.5 py-3 first:pt-1 last:pb-0">
                      <span
                        className={`mt-0.5 flex size-6 shrink-0 items-center justify-center rounded-full ${
                          sent
                            ? 'bg-success/10 text-success'
                            : 'bg-destructive/10 text-destructive'
                        }`}
                      >
                        {sent ? (
                          <CircleCheck className="size-3.5" aria-hidden="true" />
                        ) : (
                          <CircleAlert className="size-3.5" aria-hidden="true" />
                        )}
                      </span>
                      <div className="min-w-0 flex-1">
                        <p className="m-0 text-[13px] font-medium text-foreground">
                          {sent
                            ? t('today.deliveredTo', { name: spark?.name ?? t('common.friend') })
                            : t('today.failedTo', { name: spark?.name ?? t('common.friend') })}
                        </p>
                        <p className="m-0 mt-0.5 truncate text-[13px] text-secondary-foreground">
                          <MessagePreview message={item.message} />
                        </p>
                        <p className="m-0 mt-1 text-[12px] leading-4 text-muted-foreground">
                          {formatRelativeTime(item.sentAt, now, locale)}
                        </p>
                      </div>
                    </motion.li>
                  )
                })}
              </motion.ul>
            )}
          </Card>

          <div className="flex items-start gap-2.5 rounded-xl bg-muted/50 px-4 py-3.5 text-[13px] leading-5 text-secondary-foreground shadow-xs">
            <ShieldCheck className="mt-0.5 size-4 shrink-0 text-brand-strong" aria-hidden="true" />
            <p className="m-0">
              {t('today.note')}
            </p>
          </div>
        </motion.div>
      </motion.div>
    </motion.div>
  )
}

function ButtonSend({ sparkName, onClick }: { sparkName: string; onClick: () => void }) {
  const { t } = useI18n()
  return (
    <button
      type="button"
      aria-label={t('today.sendEarlyAria', { name: sparkName })}
      onClick={onClick}
      className="inline-flex h-8 shrink-0 cursor-pointer items-center justify-center gap-1.5 rounded-lg border border-border bg-card px-2.5 text-[13px] font-medium text-foreground shadow-xs transition-[color,background-color,border-color,transform] duration-150 ease-out outline-none hover:bg-accent active:scale-[0.97] focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-3.5 [&_svg]:text-muted-foreground"
    >
      <Send aria-hidden="true" />
      <span className="hidden sm:inline">{t('today.sendNow')}</span>
    </button>
  )
}
