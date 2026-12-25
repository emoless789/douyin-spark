import type { Delivery, Schedule, Spark, SparkMessage, StickerMessage } from './types'
import { translate } from './i18n'
import type { Locale, TranslationKey } from './i18n'

const MONTHS_EN = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
]
export const WEEKDAYS_MON_FIRST = [1, 2, 3, 4, 5, 6, 0] as const

function weekdayName(day: number, locale: Locale): string {
  return translate(locale, `weekday.${day}` as TranslationKey)
}

function monthName(monthIndex: number, locale: Locale): string {
  return locale === 'zh' ? String(monthIndex + 1) : MONTHS_EN[monthIndex]
}

function monthDay(date: Date, locale: Locale): string {
  return translate(locale, 'date.monthDay', {
    month: monthName(date.getMonth(), locale),
    day: date.getDate(),
  })
}

export function pad2(value: number): string {
  return String(value).padStart(2, '0')
}

/** Wrapper so event handlers can read the clock without tripping render-purity lint rules. */
export function nowMs(): number {
  return Date.now()
}

export function toMinutes(time: string): number {
  const [hours, minutes] = time.split(':').map(Number)
  return (hours || 0) * 60 + (minutes || 0)
}

export function timeLabel(time: string): string {
  return time.slice(0, 5)
}

export function dateKey(date: Date): string {
  return `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`
}

export function isSameDay(a: number | Date, b: number | Date): boolean {
  return dateKey(new Date(a)) === dateKey(new Date(b))
}

export function formatChineseDate(date: Date, locale: Locale = 'zh'): string {
  return translate(locale, 'date.monthDayWeekday', {
    month: monthName(date.getMonth(), locale),
    day: date.getDate(),
    weekday: weekdayName(date.getDay(), locale),
  })
}

export function formatShortDate(date: Date, locale: Locale = 'zh'): string {
  return monthDay(date, locale)
}

export function greeting(date: Date, locale: Locale = 'zh'): string {
  const hour = date.getHours()
  if (hour < 5) return translate(locale, 'greeting.late')
  if (hour < 11) return translate(locale, 'greeting.morning')
  if (hour < 13) return translate(locale, 'greeting.noon')
  if (hour < 18) return translate(locale, 'greeting.afternoon')
  return translate(locale, 'greeting.evening')
}

function stamp(date: Date, today: Date, locale: Locale): string {
  const hm = `${pad2(date.getHours())}:${pad2(date.getMinutes())}`
  if (isSameDay(date, today)) return translate(locale, 'date.todayTime', { time: hm })
  const yesterday = new Date(today)
  yesterday.setDate(today.getDate() - 1)
  if (isSameDay(date, yesterday)) return translate(locale, 'date.yesterdayTime', { time: hm })
  return translate(locale, 'date.monthDayTime', {
    month: monthName(date.getMonth(), locale),
    day: date.getDate(),
    time: hm,
  })
}

export function formatRelativeTime(
  timestamp: number,
  now: number,
  locale: Locale = 'zh',
): string {
  return stamp(new Date(timestamp), new Date(now), locale)
}

export function formatSentStamp(
  timestamp: number,
  now: number,
  locale: Locale = 'zh',
): string {
  return stamp(new Date(timestamp), new Date(now), locale)
}

export function formatCountdown(ms: number, locale: Locale = 'zh'): string {
  const total = Math.max(0, Math.floor(ms / 1000))
  const hours = Math.floor(total / 3600)
  const minutes = Math.floor((total % 3600) / 60)
  const seconds = total % 60
  if (hours > 0) {
    return translate(locale, 'countdown.hours', {
      hours: pad2(hours),
      minutes: pad2(minutes),
      seconds: pad2(seconds),
    })
  }
  return translate(locale, 'countdown.minutes', {
    minutes: pad2(minutes),
    seconds: pad2(seconds),
  })
}

export function shortCountdown(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000))
  const hours = Math.floor(total / 3600)
  const minutes = Math.floor((total % 3600) / 60)
  const seconds = total % 60
  if (hours > 0) return `${pad2(hours)}:${pad2(minutes)}:${pad2(seconds)}`
  return `${pad2(minutes)}:${pad2(seconds)}`
}

export function daysSince(startedAt: number, now: number): number {
  const start = new Date(startedAt)
  start.setHours(0, 0, 0, 0)
  const today = new Date(now)
  today.setHours(0, 0, 0, 0)
  return Math.max(1, Math.round((today.getTime() - start.getTime()) / 86_400_000) + 1)
}

export function todaySlot(schedule: Schedule, now: number): Date | null {
  const date = new Date(now)
  if (!schedule.days.includes(date.getDay())) return null
  const [hours, minutes] = schedule.time.split(':').map(Number)
  date.setHours(hours || 0, minutes || 0, 0, 0)
  return date
}

/** Next scheduled occurrence strictly after `now`, honouring the weekday selection. */
export function nextOccurrence(schedule: Schedule, now: number): Date | null {
  if (!schedule.enabled || schedule.days.length === 0) return null
  const [hours, minutes] = schedule.time.split(':').map(Number)
  for (let offset = 0; offset <= 7; offset += 1) {
    const date = new Date(now)
    date.setDate(date.getDate() + offset)
    if (!schedule.days.includes(date.getDay())) continue
    date.setHours(hours || 0, minutes || 0, 0, 0)
    if (date.getTime() > now) return date
  }
  return null
}

export interface UpcomingSlot {
  schedule: Schedule
  spark: Spark
  at: Date
  message: SparkMessage
}

function endOfToday(now: number): number {
  const date = new Date(now)
  date.setHours(23, 59, 59, 999)
  return date.getTime()
}

/**
 * Next send for a plan, taking today's history into account: once today's
 * occurrence exists (scheduled, sent early, or retried), the next one is on a
 * later day.
 */
export function nextSendForSchedule(
  schedule: Schedule,
  history: Delivery[],
  now: number,
): Date | null {
  if (!schedule.enabled) return null
  const deliveredToday = history.some(
    (delivery) =>
      delivery.scheduleId === schedule.id && isSameDay(delivery.scheduledFor, now),
  )
  return nextOccurrence(schedule, deliveredToday ? endOfToday(now) : now)
}

export function upcomingSlots(
  schedules: Schedule[],
  sparks: Spark[],
  now: number,
  history: Delivery[] = [],
): UpcomingSlot[] {
  const sparkById = new Map(sparks.map((spark) => [spark.id, spark]))
  const slots: UpcomingSlot[] = []
  for (const schedule of schedules) {
    if (!schedule.enabled) continue
    const spark = sparkById.get(schedule.sparkId)
    const at = nextSendForSchedule(schedule, history, now)
    if (!spark || !at) continue
    slots.push({ schedule, spark, at, message: messageAt(schedule) })
  }
  return slots.sort((a, b) => a.at.getTime() - b.at.getTime())
}

export function dayLabel(timestamp: number, now: number, locale: Locale = 'zh'): string {
  if (isSameDay(timestamp, now)) return translate(locale, 'date.today')
  const date = new Date(timestamp)
  const tomorrow = new Date(now)
  tomorrow.setDate(tomorrow.getDate() + 1)
  if (isSameDay(date, tomorrow)) return translate(locale, 'date.tomorrow')
  return formatChineseDate(date, locale)
}

export function isStickerMessage(message: SparkMessage): message is StickerMessage {
  return typeof message === 'object' && message !== null && message.kind === 'sticker'
}

/** One-line text form of a message (used in toasts, admin tables and stats keys). */
export function messagePreview(message: SparkMessage): string {
  if (isStickerMessage(message)) {
    return message.name ? `[表情] ${message.name}` : '[表情]'
  }
  return message
}

export function isMessageEmpty(message: SparkMessage): boolean {
  return isStickerMessage(message)
    ? !message.stickerId || !message.url
    : message.trim().length === 0
}

export function messageKey(message: SparkMessage): string {
  return isStickerMessage(message)
    ? `sticker:${message.stickerId}:${message.url}`
    : `text:${message}`
}

export function messageAt(schedule: Schedule, index = schedule.nextIndex): SparkMessage {
  if (schedule.messages.length === 0) return ''
  return schedule.messages[((index % schedule.messages.length) + schedule.messages.length) % schedule.messages.length]
}

export function describeDays(days: number[], locale: Locale = 'zh'): string {
  const sorted = [...days].sort((a, b) => a - b)
  if (sorted.length === 7) return translate(locale, 'days.everyDay')
  if (sorted.length === 5 && [1, 2, 3, 4, 5].every((day) => sorted.includes(day))) {
    return translate(locale, 'days.workdays')
  }
  if (sorted.length === 2 && sorted.includes(0) && sorted.includes(6)) {
    return translate(locale, 'days.weekends')
  }
  if (sorted.length === 0) return translate(locale, 'days.none')
  return [...WEEKDAYS_MON_FIRST]
    .filter((day) => sorted.includes(day))
    .map((day) => weekdayName(day, locale))
    .join(translate(locale, 'days.separator'))
}

export function describeDaysCompact(days: number[], locale: Locale = 'zh'): string {
  if (days.length === 7) return translate(locale, 'days.everyDay')
  if (days.length === 5 && [1, 2, 3, 4, 5].every((day) => days.includes(day))) {
    return translate(locale, 'days.workdays')
  }
  return describeDays(days, locale)
}

export function weekdayLabel(day: number, locale: Locale = 'zh'): string {
  if (locale === 'zh') return translate('zh', `weekdayShort.${day}` as TranslationKey)
  return weekdayName(day, locale)
}

/**
 * Plans that actually have a role today: already delivered, or still waiting for
 * a future slot within the current plan version. Resting days and plans enabled
 * after their slot has passed are excluded.
 */
export function schedulesActiveToday(
  schedules: Schedule[],
  history: Delivery[],
  now: number,
): Schedule[] {
  const today = new Date(now).getDay()
  return schedules.filter((schedule) => {
    if (!schedule.enabled || !schedule.days.includes(today)) return false
    const deliveredToday = history.some(
      (item) => item.scheduleId === schedule.id && isSameDay(item.scheduledFor, now),
    )
    if (deliveredToday) return true
    const slot = todaySlot(schedule, now)
    return Boolean(slot && slot.getTime() > now && slot.getTime() > schedule.enabledAt)
  })
}

export interface QueueItem {
  schedule: Schedule
  spark: Spark
  at: Date
  message: SparkMessage
  status: 'sent' | 'failed' | 'pending'
  delivery?: Delivery
}

/** Today's timeline: explicit deliveries first, plus enabled plans still waiting for their slot. */
export function buildTodayQueue(
  schedules: Schedule[],
  sparks: Spark[],
  history: Delivery[],
  now: number,
): QueueItem[] {
  const sparkById = new Map(sparks.map((spark) => [spark.id, spark]))
  const items: QueueItem[] = []
  for (const schedule of schedules) {
    const spark = sparkById.get(schedule.sparkId)
    if (!spark) continue
    // A delivery belongs to the day it was scheduled for, not the day a retry happened.
    const todaysDeliveries = history
      .filter(
        (delivery) =>
          delivery.scheduleId === schedule.id && isSameDay(delivery.scheduledFor, now),
      )
      .sort((a, b) => b.sentAt - a.sentAt)
    const latest = todaysDeliveries[0]
    if (latest) {
      items.push({
        schedule,
        spark,
        at: new Date(latest.scheduledFor),
        message: latest.message,
        status: latest.status,
        delivery: latest,
      })
      continue
    }
    if (!schedule.enabled) continue
    const slot = todaySlot(schedule, now)
    if (slot && slot.getTime() > now) {
      items.push({
        schedule,
        spark,
        at: slot,
        message: messageAt(schedule),
        status: 'pending',
      })
    }
  }
  return items.sort((a, b) => a.at.getTime() - b.at.getTime())
}

/** Rolling window used by the overview queue. */
export const UPCOMING_QUEUE_WINDOW_MS = 24 * 60 * 60 * 1000

/**
 * Next 24 hours: the next send of every enabled plan whose occurrence falls
 * inside the rolling window (which may span today and tomorrow).
 */
export function buildUpcomingQueue(
  schedules: Schedule[],
  sparks: Spark[],
  history: Delivery[],
  now: number,
  windowMs = UPCOMING_QUEUE_WINDOW_MS,
): QueueItem[] {
  const sparkById = new Map(sparks.map((spark) => [spark.id, spark]))
  const until = now + windowMs
  const items: QueueItem[] = []
  for (const schedule of schedules) {
    if (!schedule.enabled) continue
    const spark = sparkById.get(schedule.sparkId)
    if (!spark) continue
    const at = nextSendForSchedule(schedule, history, now)
    if (!at || at.getTime() <= now || at.getTime() > until) continue
    items.push({
      schedule,
      spark,
      at,
      message: messageAt(schedule),
      status: 'pending',
    })
  }
  return items.sort((a, b) => a.at.getTime() - b.at.getTime())
}

export function deliveryStats(history: Delivery[]) {
  const sent = history.filter((item) => item.status === 'sent').length
  const failed = history.filter((item) => item.status === 'failed').length
  const total = sent + failed
  const rate = total === 0 ? 100 : Math.round((sent / total) * 100)
  const distinctMessages = new Set(history.map((item) => messageKey(item.message))).size
  return { sent, failed, total, rate, distinctMessages }
}

export function maskDouyinId(id: string): string {
  if (id.length <= 7) return id
  return `${id.slice(0, 5)}••${id.slice(-3)}`
}

export function uid(prefix: string): string {
  return `${prefix}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`
}

export function clamp(value: string, max: number): string {
  return value.slice(0, max)
}

export function isValidTime(time: string): boolean {
  return /^([01]\d|2[0-3]):[0-5]\d$/.test(time)
}
