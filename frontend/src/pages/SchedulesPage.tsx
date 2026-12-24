import { useState } from 'react'
import { CalendarClock, Pencil, Plus, Repeat2, Sparkles } from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import type { AppState, Schedule, Spark, ToastFn } from '../lib/types'
import { describeDays, messageAt, toMinutes } from '../lib/format'
import { useI18n } from '../lib/i18n'
import { fadeUpItem, listItem, staggerContainer } from '../lib/motion'
import { AddSparkModal } from '../components/AddSparkModal'
import { ScheduleModal } from '../components/ScheduleModal'
import {
  Avatar,
  Badge,
  Button,
  Card,
  EmptyState,
  PageHeader,
  Switch,
} from '../components/ui'

export function SchedulesPage({
  state,
  toggleSchedule,
  saveSchedule,
  addSpark,
  toast,
}: {
  state: AppState
  toggleSchedule: (scheduleId: string, enabled?: boolean) => Promise<boolean>
  saveSchedule: (schedule: Schedule) => Promise<boolean>
  addSpark: (spark: Spark, schedule: Schedule) => Promise<boolean>
  toast: ToastFn
}) {
  const { locale, t } = useI18n()
  const { sparks, schedules } = state
  const [addOpen, setAddOpen] = useState(false)
  const [editingId, setEditingId] = useState<string | null>(null)

  const sparkById = new Map(sparks.map((spark) => [spark.id, spark]))
  const ordered = [...schedules].sort((a, b) => toMinutes(a.time) - toMinutes(b.time))
  const enabledCount = schedules.filter((schedule) => schedule.enabled).length

  const editingSpark = sparks.find((spark) => spark.id === editingId) ?? null
  const editingSchedule = editingId
    ? (schedules.find((schedule) => schedule.sparkId === editingId) ?? null)
    : null

  const handleToggle = async (spark: Spark, schedule: Schedule, next: boolean) => {
    if (!(await toggleSchedule(schedule.id, next))) return
    toast(next ? t('toast.autoResumed') : t('toast.autoPaused'), {
      description: next
        ? t('toast.autoResumedNext', {
            name: spark.name,
            days: describeDays(schedule.days, locale),
            time: schedule.time,
          })
        : t('toast.autoPausedDesc', { name: spark.name }),
    })
  }

  const handleAdd = async (spark: Spark, schedule: Schedule) => {
    if (!(await addSpark(spark, schedule))) return
    setAddOpen(false)
    toast(t('toast.guardStarted'), {
      description: t('toast.guardStartedDesc', {
        name: spark.name,
        days: describeDays(schedule.days, locale),
        time: schedule.time,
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

  return (
    <motion.div initial="hidden" animate="show" variants={staggerContainer(0.06)}>
      <motion.div variants={fadeUpItem}>
      <PageHeader
        title={t('schedules.title')}
        subtitle={t('schedules.subtitle')}
        actions={
          <Button variant="brand" iconLeft={<Plus aria-hidden="true" />} onClick={() => setAddOpen(true)}>
            {t('common.addGuard')}
          </Button>
        }
      />
      </motion.div>

      <motion.div variants={fadeUpItem} className="mb-4 flex items-start gap-2.5 rounded-lg bg-accent px-4 py-3 text-[13px] leading-5 text-brand-strong">
        <Sparkles className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
        <p className="m-0">
          {t('schedules.tip')}
        </p>
      </motion.div>

      {ordered.length === 0 ? (
        <EmptyState
          icon={<CalendarClock aria-hidden="true" />}
          title={t('schedules.emptyTitle')}
          description={t('schedules.emptyDesc')}
          action={
            <Button
              variant="brand"
              size="sm"
              iconLeft={<Plus aria-hidden="true" />}
              onClick={() => setAddOpen(true)}
            >
              {t('common.addGuard')}
            </Button>
          }
        />
      ) : (
        <motion.div variants={fadeUpItem}>
        <Card className="overflow-hidden">
          <div className="flex flex-wrap items-center justify-between gap-2 px-5 py-3.5">
            <p className="m-0 text-[13px] font-medium text-foreground">
              {t('schedules.allPlans')}
              <span className="ms-2 font-normal text-muted-foreground">
                {t('schedules.summary', { enabled: enabledCount, total: ordered.length })}
              </span>
            </p>
            <span className="inline-flex items-center gap-1.5 text-[13px] text-muted-foreground">
              <Repeat2 className="size-3.5" aria-hidden="true" />
              {t('schedules.autoRotate')}
            </span>
          </div>
          <motion.ul
            variants={staggerContainer(0.06)}
            className="m-0 list-none divide-y divide-border border-t border-border p-0"
          >
            <AnimatePresence initial={false}>
            {ordered.map((schedule) => {
              const spark = sparkById.get(schedule.sparkId)
              if (!spark) return null
              const nextIndex = schedule.nextIndex % Math.max(schedule.messages.length, 1)
              return (
                <motion.li
                  key={schedule.id}
                  layout
                  variants={listItem}
                  exit={{ opacity: 0, height: 0, transition: { duration: 0.2 } }}
                  className="flex flex-col gap-4 overflow-hidden px-5 py-4 transition-colors duration-150 hover:bg-muted/30 lg:flex-row lg:items-center lg:gap-6"
                >
                  <div className="flex shrink-0 items-baseline gap-2.5 lg:w-[96px] lg:flex-col lg:gap-0.5">
                    <span className="tabular-nums text-[24px] font-medium leading-7 tracking-[-0.03em] text-foreground">
                      {schedule.time}
                    </span>
                    <span className="text-[13px] text-muted-foreground">
                      {describeDays(schedule.days, locale)}
                    </span>
                  </div>

                  <div className="flex min-w-0 flex-1 items-start gap-3">
                    <Avatar name={spark.name} tone={spark.tone} size={40} />
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                        <h2 className="m-0 text-[15px] font-medium text-foreground">{spark.name}</h2>
                        <AnimatePresence initial={false}>
                          {!schedule.enabled && (
                            <motion.span
                              initial={{ opacity: 0, scale: 0.8 }}
                              animate={{ opacity: 1, scale: 1 }}
                              exit={{ opacity: 0, scale: 0.8 }}
                              transition={{ duration: 0.18 }}
                            >
                              <Badge tone="neutral">{t('common.paused')}</Badge>
                            </motion.span>
                          )}
                        </AnimatePresence>
                      </div>
                      <p className="m-0 mt-1 line-clamp-1 text-sm text-secondary-foreground">
                        “{messageAt(schedule)}”
                      </p>
                      <div className="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-[13px] text-muted-foreground">
                        <span className="inline-flex items-center gap-1">
                          <Repeat2 className="size-3.5" aria-hidden="true" />
                          {t('schedules.rotationCount', { count: schedule.messages.length })}
                        </span>
                        <span>
                          {t('schedules.nextItem', { index: nextIndex + 1 })}
                        </span>
                      </div>
                    </div>
                  </div>

                  <div className="flex shrink-0 items-center justify-between gap-3 border-t border-border pt-3 lg:justify-end lg:border-0 lg:pt-0">
                    <div className="flex items-center gap-2">
                      <span className="text-[13px] text-muted-foreground lg:hidden">
                        {schedule.enabled ? t('common.autoSend') : t('common.paused')}
                      </span>
                      <Switch
                        checked={schedule.enabled}
                        onChange={(next) => handleToggle(spark, schedule, next)}
                        label={
                          schedule.enabled
                            ? t('schedules.switchOff', { name: spark.name })
                            : t('schedules.switchOn', { name: spark.name })
                        }
                      />
                    </div>
                    <Button
                      variant="secondary"
                      size="sm"
                      iconLeft={<Pencil aria-hidden="true" />}
                      onClick={() => setEditingId(spark.id)}
                    >
                      {t('schedules.edit')}
                    </Button>
                  </div>
                </motion.li>
              )
            })}
            </AnimatePresence>
          </motion.ul>
        </Card>
        </motion.div>
      )}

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
    </motion.div>
  )
}
