import type { BadgeTone } from '../components/ui/badge'
import type { Translate } from './i18n'
import type { SparkStatus } from './types'

export interface SparkStatusMeta {
  /** `undefined` while the first chat-list sync has not happened yet. */
  status: SparkStatus | undefined
  label: string
  tone: BadgeTone
  dot: boolean
}

/** The status fields a spark carries from the Douyin chat list. */
export interface SparkStatusFields {
  sparkStatus?: SparkStatus
  sparkStatusText?: string
  sparkStatusUntil?: number
}

/**
 * Douyin's `flame_infos` windows end at local midnight. Between midnight and
 * the next chat-list sync, a flame that was lit today turns gray (unlit) and
 * an unlit streak moves on to 待重燃, mirroring what Douyin shows.
 */
export function effectiveSparkStatus(
  status: SparkStatus | undefined,
  until: number | undefined,
  now: number,
): SparkStatus | undefined {
  if (!status) return undefined
  if (until !== undefined && now >= until) {
    if (status === 'lit') return 'unlit'
    if (status === 'unlit') return 'pending'
  }
  return status
}

export function resolveSparkStatus(spark: SparkStatusFields, now: number): SparkStatus | undefined {
  return effectiveSparkStatus(spark.sparkStatus, spark.sparkStatusUntil, now)
}

/**
 * Turns the synced status (plus Douyin's own copy such as `重燃中 2/3` or
 * `3 天后消失`) into localized badge copy, keeping the progress numbers.
 */
export function sparkStatusMeta(
  status: SparkStatus | undefined,
  text: string | undefined,
  t: Translate,
): SparkStatusMeta {
  switch (status) {
    case 'lit':
      return { status, label: t('sparks.sparkStatus.lit'), tone: 'success', dot: true }
    case 'unlit':
      return { status, label: t('sparks.sparkStatus.unlit'), tone: 'warning', dot: true }
    case 'rekindling': {
      const progress = /(\d+)\s*\/\s*(\d+)/.exec(text ?? '')
      return {
        status,
        label: progress
          ? t('sparks.sparkStatus.rekindlingProgress', { done: progress[1], total: progress[2] })
          : t('sparks.sparkStatus.rekindling'),
        tone: 'info',
        dot: true,
      }
    }
    case 'pending': {
      const days = /(\d+)/.exec(text ?? '')
      return {
        status,
        label: days
          ? t('sparks.sparkStatus.pendingWithDetail', {
              detail: t('sparks.sparkStatus.pendingDetail', { days: days[1] }),
            })
          : t('sparks.sparkStatus.pending'),
        tone: 'danger',
        dot: true,
      }
    }
    case 'none':
      return { status, label: t('sparks.sparkStatus.none'), tone: 'neutral', dot: false }
    default:
      return { status: undefined, label: t('sparks.sparkStatus.syncing'), tone: 'neutral', dot: false }
  }
}

/** Flame glyph colour: orange when lit, gray when unlit/none, blue while rekindling, red when pending. */
export function sparkFlameColor(status: SparkStatus | undefined): string {
  switch (status) {
    case 'lit':
      return 'text-ember'
    case 'rekindling':
      return 'text-info'
    case 'pending':
      return 'text-destructive'
    case 'unlit':
      return 'text-muted-foreground'
    default:
      return 'text-muted-foreground/50'
  }
}

export const SPARK_STATUS_ORDER: SparkStatus[] = ['lit', 'unlit', 'rekindling', 'pending', 'none']
