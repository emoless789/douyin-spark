import { useState } from 'react'
import {
  CircleAlert,
  CircleCheck,
  History,
  ReceiptText,
  Repeat2,
  Send,
} from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import type { AppState, Delivery } from '../lib/types'
import { deliveryStats, formatSentStamp } from '../lib/format'
import { useNow } from '../lib/hooks'
import { useI18n } from '../lib/i18n'
import { EASE_OUT, fadeUpItem, listItem, staggerContainer } from '../lib/motion'
import { AnimatedNumber } from '../components/AnimatedNumber'
import { DeliveryDetailModal } from '../components/DeliveryDetailModal'
import { MessagePreview } from '../components/MessagePreview'
import {
  Avatar,
  Badge,
  Button,
  Card,
  EmptyState,
  PageHeader,
} from '../components/ui'

type Filter = 'all' | 'sent' | 'failed'
const PAGE_SIZE = 12

export function HistoryPage({ state }: { state: AppState }) {
  const now = useNow(60_000)
  const { locale, t } = useI18n()
  const { history, sparks, schedules } = state
  const [filter, setFilter] = useState<Filter>('all')
  const [visibleCount, setVisibleCount] = useState(PAGE_SIZE)
  const [detail, setDetail] = useState<Delivery | null>(null)

  const sparkById = new Map(sparks.map((spark) => [spark.id, spark]))
  const scheduleById = new Map(schedules.map((schedule) => [schedule.id, schedule]))
  const sorted = [...history].sort((a, b) => b.sentAt - a.sentAt)
  const stats = deliveryStats(sorted)
  const counts: Record<Filter, number> = {
    all: sorted.length,
    sent: stats.sent,
    failed: stats.failed,
  }
  const FILTERS: Array<{ id: Filter; label: string }> = [
    { id: 'all', label: t('history.filterAll') },
    { id: 'sent', label: t('history.filterSent') },
    { id: 'failed', label: t('history.filterFailed') },
  ]

  const filtered = sorted.filter((item) => {
    if (filter === 'sent') return item.status === 'sent'
    if (filter === 'failed') return item.status === 'failed'
    return true
  })
  const visible = filtered.slice(0, visibleCount)

  const changeFilter = (next: Filter) => {
    setFilter(next)
    setVisibleCount(PAGE_SIZE)
  }

  const summary = [
    {
      label: t('history.total'),
      value: stats.total,
      unit: t('history.unit'),
      hint: t('history.totalHint'),
      icon: Send,
    },
    {
      label: t('history.rate'),
      value: stats.rate,
      unit: '%',
      hint: t('history.rateHint', { sent: stats.sent, failed: stats.failed }),
      icon: CircleCheck,
    },
    {
      label: t('history.distinct'),
      value: stats.distinctMessages,
      unit: t('history.unit'),
      hint: t('history.distinctHint'),
      icon: Repeat2,
    },
  ]

  return (
    <motion.div initial="hidden" animate="show" variants={staggerContainer(0.06)}>
      <motion.div variants={fadeUpItem}>
      <PageHeader
        title={t('history.title')}
        subtitle={t('history.subtitle')}
      />
      </motion.div>

      <motion.div variants={staggerContainer(0.06)} className="grid gap-4 sm:grid-cols-3">
        {summary.map((item) => {
          const Icon = item.icon
          return (
            <motion.div
              key={item.label}
              variants={listItem}
              whileHover={{ y: -3 }}
              transition={{ type: 'spring', duration: 0.32, bounce: 0.22 }}
            >
              <Card className="h-full p-4">
                <div className="flex items-start justify-between gap-3">
                  <p className="m-0 text-[13px] font-medium text-muted-foreground">{item.label}</p>
                  <Icon className="size-4 text-muted-foreground/70" aria-hidden="true" />
                </div>
                <p className="m-0 mt-2 flex items-baseline gap-1">
                  <AnimatedNumber
                    value={item.value}
                    className="tabular-nums text-[28px] font-medium leading-8 tracking-[-0.03em] text-foreground"
                  />
                  <span className="text-[13px] text-muted-foreground">{item.unit}</span>
                </p>
                <p className="m-0 mt-1 text-[13px] text-muted-foreground">{item.hint}</p>
              </Card>
            </motion.div>
          )
        })}
      </motion.div>

      <motion.div variants={fadeUpItem} className="mt-5 flex flex-wrap items-center justify-between gap-3 pb-3">
        <div
          role="group"
          aria-label={t('history.filterAria')}
          className="inline-flex w-fit max-w-full gap-px overflow-x-auto rounded-lg bg-muted p-0.5"
        >
          {FILTERS.map((item) => {
            const active = filter === item.id
            return (
              <button
                key={item.id}
                type="button"
                aria-pressed={active}
                onClick={() => changeFilter(item.id)}
                className={`relative inline-flex h-7 shrink-0 cursor-pointer items-center gap-1.5 rounded-md px-2.5 text-[13px] font-medium transition-colors duration-200 ease-out outline-none focus-visible:ring-2 focus-visible:ring-ring/35 ${
                  active
                    ? 'text-foreground'
                    : 'text-secondary-foreground hover:text-foreground'
                }`}
              >
                {active && (
                  <motion.span
                    layoutId="history-filter-pill"
                    className="absolute inset-0 -z-10 rounded-md bg-card shadow-xs"
                    transition={{ type: 'spring', duration: 0.35, bounce: 0.2 }}
                    aria-hidden="true"
                  />
                )}
                {item.label}
                <span className="tabular-nums text-[12px] text-secondary-foreground">{counts[item.id]}</span>
              </button>
            )
          })}
        </div>
        <p className="m-0 text-[13px] text-muted-foreground">
          {t('history.count', { count: filtered.length })}
        </p>
      </motion.div>

      {filtered.length === 0 ? (
        <EmptyState
          icon={<History aria-hidden="true" />}
          title={
            filter === 'failed'
              ? t('history.emptyFailedTitle')
              : filter === 'sent'
                ? t('history.emptySentTitle')
                : t('history.emptyAllTitle')
          }
          description={
            filter === 'failed' ? t('history.emptyFailedDesc') : t('history.emptyDesc')
          }
          action={
            filter !== 'all' ? (
              <Button variant="secondary" size="sm" onClick={() => changeFilter('all')}>
                {t('history.viewAll')}
              </Button>
            ) : undefined
          }
        />
      ) : (
        <motion.div variants={fadeUpItem}>
        <Card className="overflow-hidden">
          <div className="hidden items-center gap-4 border-b border-border px-5 py-2.5 text-xs font-medium text-muted-foreground md:grid md:grid-cols-[124px_132px_minmax(0,1fr)_88px_minmax(0,180px)_112px]">
            <span>{t('history.colTime')}</span>
            <span>{t('history.colFriend')}</span>
            <span>{t('history.colMessage')}</span>
            <span>{t('history.colStatus')}</span>
            <span>{t('history.colRemark')}</span>
            <span className="text-right">{t('history.colDetail')}</span>
          </div>
          <AnimatePresence initial={false} mode="popLayout">
          <motion.ul layout className="m-0 list-none p-0">
            {visible.map((item, index) => {
              const spark = sparkById.get(item.sparkId)
              const sent = item.status === 'sent'
              return (
                <motion.li
                  key={item.id}
                  layout
                  initial={{ opacity: 0, y: 10 }}
                  animate={{
                    opacity: 1,
                    y: 0,
                    transition: { duration: 0.3, ease: EASE_OUT, delay: Math.min(index, 10) * 0.03 },
                  }}
                  exit={{ opacity: 0, transition: { duration: 0.14 } }}
                  className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-2 border-t border-border px-4 py-3.5 transition-colors duration-150 first:border-t-0 hover:bg-muted/30 md:grid-cols-[124px_132px_minmax(0,1fr)_88px_minmax(0,180px)_112px] md:gap-4 md:px-5"
                >
                  <span className="col-start-1 row-start-1 text-[13px] text-muted-foreground tabular-nums md:col-auto md:row-auto">
                    {formatSentStamp(item.sentAt, now, locale)}
                  </span>

                  <span className="col-span-2 row-start-2 flex min-w-0 items-center gap-2 md:col-span-1 md:row-auto">
                    <Avatar
                      name={spark?.name ?? t('history.avatarFallback')}
                      tone={spark?.tone ?? 'stone'}
                      size={28}
                      src={spark?.avatar}
                    />
                    <span className="truncate text-sm font-medium text-foreground">
                      {spark?.name ?? t('common.friend')}
                    </span>
                  </span>

                  <div className="col-span-2 row-start-3 min-w-0 md:col-span-1 md:row-auto">
                    <p className="m-0 text-sm leading-5 text-secondary-foreground">
                      <MessagePreview message={item.message} />
                    </p>
                  </div>

                  <span className="col-start-2 row-start-1 justify-self-end md:col-auto md:row-auto md:justify-self-start">
                    <Badge
                      tone={sent ? 'success' : 'danger'}
                      className="[&_svg]:size-3.5"
                    >
                      {sent ? (
                        <CircleCheck aria-hidden="true" />
                      ) : (
                        <CircleAlert aria-hidden="true" />
                      )}
                      {sent ? t('common.sent') : t('history.statusFailed')}
                    </Badge>
                  </span>

                  <span className="col-span-2 row-start-4 min-w-0 md:col-span-1 md:row-auto">
                    {!sent && item.error && (
                      <span
                        title={item.error}
                        className="block truncate text-[13px] leading-5 text-destructive"
                      >
                        {item.error}
                      </span>
                    )}
                  </span>

                  <span className="col-span-2 row-start-5 flex justify-end md:col-span-1 md:row-auto">
                    <Button
                      variant="ghost"
                      size="sm"
                      iconLeft={<ReceiptText aria-hidden="true" />}
                      onClick={() => setDetail(item)}
                    >
                      {t('history.colDetail')}
                    </Button>
                  </span>
                </motion.li>
              )
            })}
          </motion.ul>
          </AnimatePresence>

          {visible.length < filtered.length && (
            <div className="flex justify-center border-t border-border px-5 py-3.5">
              <Button
                variant="secondary"
                size="sm"
                onClick={() => setVisibleCount((count) => count + PAGE_SIZE)}
              >
                {t('history.showMore', { count: filtered.length - visible.length })}
              </Button>
            </div>
          )}
        </Card>
        </motion.div>
      )}

      <DeliveryDetailModal
        delivery={detail}
        spark={detail ? sparkById.get(detail.sparkId) : undefined}
        schedule={detail ? scheduleById.get(detail.scheduleId) : undefined}
        onClose={() => setDetail(null)}
      />
    </motion.div>
  )
}
