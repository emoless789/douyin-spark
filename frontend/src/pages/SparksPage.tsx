import { useState } from 'react'
import {
  Clock3,
  Pencil,
  Plus,
  Search,
  Send,
  Sparkles,
  UsersRound,
  X,
} from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import type { AppState, Schedule, Spark, SparkStatus, ToastFn } from '../lib/types'
import {
  dayLabel,
  describeDays,
  messageAt,
  messagePreview,
  nextSendForSchedule,
  pad2,
} from '../lib/format'
import { useNow } from '../lib/hooks'
import { useI18n } from '../lib/i18n'
import {
  SPARK_STATUS_ORDER,
  resolveSparkStatus,
  sparkFlameColor,
  sparkStatusMeta,
} from '../lib/sparkStatus'
import { cn } from '../lib/utils'
import { EASE_OUT, SPRING_POP, fadeUpItem, staggerContainer } from '../lib/motion'
import { AddSparkModal } from '../components/AddSparkModal'
import { MessagePreview } from '../components/MessagePreview'
import { ScheduleModal } from '../components/ScheduleModal'
import {
  Avatar,
  Badge,
  Button,
  Card,
  EmptyState,
  PageHeader,
  SparkGlyph,
  Switch,
} from '../components/ui'

type Filter = 'all' | 'active' | 'paused'

export function SparksPage({
  state,
  toggleSchedule,
  saveSchedule,
  addSparks,
  sendNow,
  toast,
}: {
  state: AppState
  toggleSchedule: (scheduleId: string, enabled?: boolean) => Promise<boolean>
  saveSchedule: (schedule: Schedule) => Promise<boolean>
  addSparks: (entries: Array<{ spark: Spark; schedule: Schedule }>) => Promise<boolean>
  sendNow: (scheduleId: string) => Promise<boolean>
  toast: ToastFn
}) {
  const now = useNow(30_000)
  const { locale, t } = useI18n()
  const { sparks, schedules, history } = state
  const [filter, setFilter] = useState<Filter>('all')
  const [statusFilter, setStatusFilter] = useState<SparkStatus | 'all'>('all')
  const [query, setQuery] = useState('')
  const [addOpen, setAddOpen] = useState(false)
  const [editingId, setEditingId] = useState<string | null>(null)
  const [sendingId, setSendingId] = useState<string | null>(null)

  const scheduleBySpark = new Map(schedules.map((schedule) => [schedule.sparkId, schedule]))
  const activeCount = sparks.filter((spark) => scheduleBySpark.get(spark.id)?.enabled).length
  const pausedCount = sparks.length - activeCount

  const counts: Record<Filter, number> = {
    all: sparks.length,
    active: activeCount,
    paused: pausedCount,
  }
  const statusCounts: Record<SparkStatus, number> = {
    lit: 0,
    unlit: 0,
    rekindling: 0,
    pending: 0,
    none: 0,
  }
  for (const spark of sparks) {
    const status = resolveSparkStatus(spark, now)
    if (status) statusCounts[status] += 1
  }
  const FILTERS: Array<{ id: Filter; label: string }> = [
    { id: 'all', label: t('sparks.filterAll') },
    { id: 'active', label: t('sparks.filterActive') },
    { id: 'paused', label: t('sparks.filterPaused') },
  ]

  const normalizedQuery = query.trim().toLowerCase()
  const visible = sparks.filter((spark) => {
    const schedule = scheduleBySpark.get(spark.id)
    const enabled = Boolean(schedule?.enabled)
    if (filter === 'active' && !enabled) return false
    if (filter === 'paused' && enabled) return false
    if (statusFilter !== 'all' && resolveSparkStatus(spark, now) !== statusFilter) return false
    if (!normalizedQuery) return true
    return spark.name.toLowerCase().includes(normalizedQuery)
  })

  const editingSpark = sparks.find((spark) => spark.id === editingId) ?? null
  const editingSchedule = editingId
    ? (schedules.find((schedule) => schedule.sparkId === editingId) ?? null)
    : null

  const handleToggle = async (spark: Spark, schedule: Schedule, next: boolean) => {
    if (!(await toggleSchedule(schedule.id, next))) return
    if (next) {
      toast(t('toast.autoResumed'), {
        description: t('toast.autoResumedNext', {
          name: spark.name,
          days: describeDays(schedule.days, locale),
          time: schedule.time,
        }),
      })
    } else {
      toast(t('toast.autoPaused'), {
        description: t('toast.autoPausedDesc', { name: spark.name }),
      })
    }
  }

  const handleSendNow = async (spark: Spark, schedule: Schedule) => {
    if (schedule.messages.length === 0) {
      toast(t('sparks.sendNowEmpty'))
      return
    }
    const message = messageAt(schedule)
    setSendingId(schedule.id)
    try {
      if (await sendNow(schedule.id)) {
        toast(t('sparks.sendNowToast'), {
          description: t('sparks.sendNowToastDesc', {
            name: spark.name,
            message: messagePreview(message),
          }),
        })
      }
    } finally {
      setSendingId(null)
    }
  }

  const handleAdd = async (entries: Array<{ spark: Spark; schedule: Schedule }>) => {
    if (entries.length === 0 || !(await addSparks(entries))) return
    setAddOpen(false)
    const first = entries[0]
    if (entries.length === 1) {
      toast(t('toast.guardStarted'), {
        description: t('toast.guardStartedDesc', {
          name: first.spark.name,
          days: describeDays(first.schedule.days, locale),
          time: first.schedule.time,
        }),
      })
      return
    }
    toast(t('toast.guardStartedMulti', { count: entries.length }), {
      description: t('toast.guardStartedMultiDesc', {
        count: entries.length,
        days: describeDays(first.schedule.days, locale),
        time: first.schedule.time,
      }),
    })
  }

  const handleSave = async (next: Schedule) => {
    const spark = sparks.find((item) => item.id === next.sparkId)
    if (!(await saveSchedule(next))) return
    setEditingId(null)
    toast(t('toast.planSaved'), {
      description: t('toast.planSavedDesc', {
        name: spark?.name ?? t('common.friend'),
        days: describeDays(next.days, locale),
        time: next.time,
        pausedSuffix: next.enabled ? '' : t('toast.pausedSuffix'),
      }),
    })
  }

  const resetFilters = () => {
    setFilter('all')
    setStatusFilter('all')
    setQuery('')
  }

  return (
    <div>
      <motion.div initial="hidden" animate="show" variants={staggerContainer(0.05)}>
      <motion.div variants={fadeUpItem}>
      <PageHeader
        title={t('sparks.title')}
        actions={
          <Button variant="brand" iconLeft={<Plus aria-hidden="true" />} onClick={() => setAddOpen(true)}>
            {t('common.addGuard')}
          </Button>
        }
      />
      </motion.div>

      <motion.div variants={fadeUpItem} className="flex flex-col gap-3 pb-4 sm:flex-row sm:items-center sm:justify-between">
        <div role="group" aria-label={t('sparks.filterAria')} className="flex w-fit max-w-full gap-px overflow-x-auto rounded-lg bg-muted p-0.5">
          {FILTERS.map((item) => {
            const active = filter === item.id
            return (
              <button
                key={item.id}
                type="button"
                aria-pressed={active}
                onClick={() => setFilter(item.id)}
                className={`relative inline-flex h-7 shrink-0 cursor-pointer items-center gap-1.5 rounded-md px-2.5 text-[13px] font-medium transition-colors duration-200 ease-out outline-none focus-visible:ring-2 focus-visible:ring-ring/35 ${
                  active
                    ? 'text-foreground'
                    : 'text-secondary-foreground hover:text-foreground'
                }`}
              >
                {active && (
                  <motion.span
                    layoutId="sparks-filter-pill"
                    className="absolute inset-0 -z-10 rounded-md bg-card shadow-xs"
                    transition={SPRING_POP}
                    aria-hidden="true"
                  />
                )}
                {item.label}
                <span className="tabular-nums text-[12px] text-secondary-foreground">{counts[item.id]}</span>
              </button>
            )
          })}
        </div>

        <div className="relative flex min-h-8 w-full items-center rounded-md bg-muted/50 shadow-xs transition-shadow duration-150 focus-within:border-ring focus-within:ring-2 focus-within:ring-ring/35 sm:w-[236px]">
          <Search className="pointer-events-none ms-2.5 size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
          <input
            type="search"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t('sparks.searchPlaceholder')}
            aria-label={t('sparks.searchPlaceholder')}
            className="min-w-0 flex-1 rounded-[inherit] border-0 bg-transparent py-1.5 ps-2 pe-2 text-sm text-foreground outline-none placeholder:text-muted-foreground"
          />
          {query && (
            <button
              type="button"
              aria-label={t('sparks.clearSearch')}
              onClick={() => setQuery('')}
              className="me-1 inline-flex size-6 shrink-0 cursor-pointer items-center justify-center rounded-sm text-muted-foreground transition-colors hover:bg-accent outline-none focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-3.5"
            >
              <X aria-hidden="true" />
            </button>
          )}
        </div>
      </motion.div>

      <motion.div
        variants={fadeUpItem}
        role="group"
        aria-label={t('sparks.statusFilterAria')}
        className="flex flex-wrap items-center gap-1.5 pb-4"
      >
        {SPARK_STATUS_ORDER.map((status) => {
          const meta = sparkStatusMeta(status, undefined, t)
          const active = statusFilter === status
          return (
            <button
              key={status}
              type="button"
              aria-pressed={active}
              onClick={() => setStatusFilter(active ? 'all' : status)}
              className={cn(
                'cursor-pointer rounded-full outline-none transition-transform duration-150 hover:-translate-y-px focus-visible:ring-2 focus-visible:ring-ring/35',
                active && 'ring-2 ring-ring/60 ring-offset-1 ring-offset-background',
              )}
            >
              <Badge tone={meta.tone} dot={meta.dot} className="px-2 py-0.5 text-[12px]">
                {meta.label}
                <span className="ms-0.5 tabular-nums opacity-70">{statusCounts[status]}</span>
              </Badge>
            </button>
          )
        })}
      </motion.div>

      {visible.length === 0 ? (
        <EmptyState
          icon={normalizedQuery ? <Search aria-hidden="true" /> : <UsersRound aria-hidden="true" />}
          title={normalizedQuery ? t('sparks.emptySearchTitle') : t('sparks.emptyGroupTitle')}
          description={
            normalizedQuery
              ? t('sparks.emptySearchDesc', { query: query.trim() })
              : t('sparks.emptyGroupDesc')
          }
          action={
            <div className="flex flex-wrap justify-center gap-2">
              <Button variant="secondary" size="sm" onClick={resetFilters}>
                {t('sparks.clearFilters')}
              </Button>
              <Button
                variant="brand"
                size="sm"
                iconLeft={<Plus aria-hidden="true" />}
                onClick={() => setAddOpen(true)}
              >
                {t('common.addGuard')}
              </Button>
            </div>
          }
        />
      ) : (
        <motion.div layout className="grid gap-3 md:grid-cols-2 xl:grid-cols-3 2xl:grid-cols-4">
          <AnimatePresence mode="popLayout" initial={false}>
          {visible.map((spark, index) => {
            const schedule = scheduleBySpark.get(spark.id)
            if (!schedule) return null
            const enabled = schedule.enabled
            const next = enabled ? nextSendForSchedule(schedule, history, now) : null
            const today = new Date(now).getDay()
            const restingToday = enabled && !schedule.days.includes(today)
            const sparkStatus = resolveSparkStatus(spark, now)
            const sparkMeta = sparkStatusMeta(sparkStatus, spark.sparkStatusText, t)
            const scheduleBadge = !enabled
              ? { label: t('sparks.statusPaused'), tone: 'neutral' as const, dot: false }
              : restingToday
                ? { label: t('sparks.statusResting'), tone: 'info' as const, dot: false }
                : null
            const flameMotion =
              sparkStatus === 'lit'
                ? {
                    animate: { scale: [1, 1.14, 0.96, 1], rotate: [0, 7, -4, 0] },
                    transition: { duration: 2.8, repeat: Infinity, ease: 'easeInOut' as const },
                  }
                : sparkStatus === 'rekindling'
                  ? {
                      animate: { scale: [1, 1.1, 1], rotate: 0 },
                      transition: { duration: 1.8, repeat: Infinity, ease: 'easeInOut' as const },
                    }
                  : { animate: { scale: 1, rotate: 0 }, transition: { duration: 0.2 } }

            return (
              <motion.div
                key={spark.id}
                layout
                className="h-full"
                initial={{ opacity: 0, y: 14, scale: 0.98 }}
                animate={{
                  opacity: 1,
                  y: 0,
                  scale: 1,
                  transition: {
                    duration: 0.34,
                    ease: EASE_OUT,
                    delay: Math.min(index, 8) * 0.04,
                  },
                }}
                exit={{ opacity: 0, scale: 0.96, transition: { duration: 0.16, ease: 'easeIn' } }}
                whileHover={{ y: -3, transition: { type: 'spring', duration: 0.3, bounce: 0.25 } }}
              >
              <Card
                as="article"
                className="flex h-full flex-col p-3.5 @container transition-shadow duration-200 hover:shadow-md"
              >
                <div className="flex items-center gap-2.5">
                  <Avatar name={spark.name} tone={spark.tone} size={34} src={spark.avatar} />
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5">
                      <h2 className="m-0 truncate text-[15px] font-semibold leading-5 tracking-[-0.01em] text-foreground">
                        {spark.name}
                      </h2>
                      <Badge tone={sparkMeta.tone} dot={sparkMeta.dot}>
                        {sparkMeta.label}
                      </Badge>
                      {scheduleBadge && (
                        <Badge tone={scheduleBadge.tone} dot={scheduleBadge.dot}>
                          {scheduleBadge.label}
                        </Badge>
                      )}
                    </div>
                  </div>
                  <Switch
                    checked={enabled}
                    onChange={(nextValue) => handleToggle(spark, schedule, nextValue)}
                    label={
                      enabled
                        ? t('sparks.switchOff', { name: spark.name })
                        : t('sparks.switchOn', { name: spark.name })
                    }
                  />
                </div>

                <div className="mt-3 flex items-end justify-between gap-2">
                  <div className="flex items-center gap-1.5">
                    <motion.span
                      className="inline-flex"
                      animate={flameMotion.animate}
                      transition={flameMotion.transition}
                      aria-hidden="true"
                    >
                      <SparkGlyph className={cn('size-4', sparkFlameColor(sparkStatus))} />
                    </motion.span>
                    <span className="tabular-nums text-[26px] font-medium leading-none tracking-[-0.04em] text-foreground">
                      {spark.streak === 0 ? t('sparks.newBadge') : spark.streak}
                    </span>
                    <span className="pb-0.5 text-[12px] text-secondary-foreground">
                      {spark.streak === 0 ? t('sparks.startGuarding') : t('sparks.daysStreak')}
                    </span>
                  </div>
                  <div className="text-right text-[12px] text-muted-foreground">
                    {enabled && next ? (
                      <>
                        <span className="block text-[11px]">{t('sparks.nextSend')}</span>
                        <span className="mt-0.5 block tabular-nums font-medium text-foreground">
                          {dayLabel(next.getTime(), now, locale)} {pad2(next.getHours())}:{pad2(next.getMinutes())}
                        </span>
                      </>
                    ) : enabled ? (
                      <span>{t('sparks.noDays')}</span>
                    ) : (
                      <span>{t('sparks.autoPaused')}</span>
                    )}
                  </div>
                </div>

                <div className="mb-3 mt-3 rounded-md bg-muted px-2.5 py-2">
                  <div className="flex items-center justify-between gap-2 text-[11px] text-secondary-foreground">
                    <span className="inline-flex items-center gap-1">
                      <Sparkles className="size-3" aria-hidden="true" />
                      {t('sparks.nextMessage')}
                    </span>
                    <span className="tabular-nums">{t('sparks.rotationCount', { count: schedule.messages.length })}</span>
                  </div>
                  <p className="m-0 mt-0.5 line-clamp-2 text-[13px] leading-[18px] text-secondary-foreground">
                    <MessagePreview message={messageAt(schedule)} />
                  </p>
                </div>

                <div className="mt-auto flex flex-wrap items-center justify-between gap-x-2 gap-y-2 border-t border-border pt-2.5">
                  <span className="inline-flex min-w-0 items-center gap-1.5 text-[12px] text-muted-foreground">
                    <Clock3 className="size-3.5 shrink-0" aria-hidden="true" />
                    <span className="truncate">
                      {describeDays(schedule.days, locale)} · {schedule.time}
                    </span>
                  </span>
                  <div className="flex shrink-0 items-center gap-1 @max-[340px]:grid @max-[340px]:w-full @max-[340px]:grid-cols-2">
                    <Button
                      variant="secondary"
                      size="sm"
                      loading={sendingId === schedule.id}
                      disabled={sendingId !== null}
                      aria-label={t('sparks.sendNowAria', { name: spark.name })}
                      iconLeft={<Send aria-hidden="true" />}
                      onClick={() => handleSendNow(spark, schedule)}
                    >
                      {t('sparks.sendNow')}
                    </Button>
                    <Button
                      variant="ghost"
                      size="sm"
                      iconLeft={<Pencil aria-hidden="true" />}
                      onClick={() => setEditingId(spark.id)}
                    >
                      {t('common.adjustPlan')}
                    </Button>
                  </div>
                </div>
              </Card>
              </motion.div>
            )
          })}
          </AnimatePresence>
        </motion.div>
      )}

      </motion.div>

      <AddSparkModal
        open={addOpen}
        onClose={() => setAddOpen(false)}
        sparks={sparks}
        douyin={state.douyin}
        onAdd={handleAdd}
      />
      <ScheduleModal
        open={editingId !== null}
        onClose={() => setEditingId(null)}
        spark={editingSpark}
        schedule={editingSchedule}
        onSave={handleSave}
      />
    </div>
  )
}
