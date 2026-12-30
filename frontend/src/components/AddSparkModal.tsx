import { useEffect, useState } from 'react'
import type { FormEvent } from 'react'
import {
  Check,
  MessageSquareText,
  UsersRound,
} from 'lucide-react'
import type {
  DouyinAccount,
  Schedule,
  Spark,
  SparkMessage,
  SparkStatus,
  SparkTone,
} from '../lib/types'
import { api, errorMessage } from '../lib/api'
import type { DouyinChat } from '../lib/api'
import { isMessageEmpty, isValidTime, nowMs, uid } from '../lib/format'
import { useI18n } from '../lib/i18n'
import { resolveSparkStatus, sparkStatusMeta } from '../lib/sparkStatus'
import { MessageEditor } from './MessageEditor'
import { Modal } from './Modal'
import { TimePicker } from './TimePicker'
import { Avatar, Badge, Button, SparkGlyph, Spinner } from './ui'

const CHAT_TONES: SparkTone[] = ['moss', 'sky', 'clay', 'plum', 'teal', 'stone']

export interface NewSparkEntry {
  spark: Spark
  schedule: Schedule
}

interface SparkCandidateOption {
  key: string
  name: string
  douyinId: string
  tone: SparkTone
  conversationId?: string
  conversationShortId?: string
  conversationType?: number
  avatar?: string
  isGroup?: boolean
  preview?: string
  alreadyAdded?: boolean
  streak?: number
  sparkStatus?: SparkStatus
  sparkStatusText?: string
  sparkStatusUntil?: number
}

function StreakBadge({ candidate }: { candidate: SparkCandidateOption }) {
  const { t } = useI18n()
  if (!candidate.conversationId || candidate.streak === undefined) return null
  const status = resolveSparkStatus(candidate, nowMs())
  if (status) {
    const meta = sparkStatusMeta(status, candidate.sparkStatusText, t)
    return (
      <Badge tone={meta.tone} dot={meta.dot} className="px-1.5 py-0.5 text-[11px]">
        {meta.label}
      </Badge>
    )
  }
  const streak = candidate.streak
  const active = streak > 0
  return (
    <span
      className={`inline-flex shrink-0 items-center gap-0.5 rounded-sm px-1.5 py-0.5 text-[11px] font-medium tabular-nums ${
        active ? 'bg-ember/10 text-ember' : 'bg-muted text-muted-foreground'
      }`}
    >
      {active && <SparkGlyph className="size-3" />}
      {active ? t('addSpark.streakDays', { days: streak }) : t('addSpark.noStreak')}
    </span>
  )
}

function AddSparkForm({
  candidates,
  loading,
  loadError,
  onRetry,
  isReal,
  onAdd,
}: {
  candidates: SparkCandidateOption[]
  loading: boolean
  loadError: string
  onRetry: () => void
  isReal: boolean
  onAdd: (entries: NewSparkEntry[]) => void
}) {
  const { t } = useI18n()
  const [selectedKeys, setSelectedKeys] = useState<string[]>([])
  const [time, setTime] = useState('21:30')
  const [message, setMessage] = useState<SparkMessage>('')
  const [errors, setErrors] = useState<{ friend?: string; time?: string; message?: string }>({})
  const selected = candidates.filter(
    (candidate) => !candidate.alreadyAdded && selectedKeys.includes(candidate.key),
  )

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault()
    const nextErrors: typeof errors = {}
    if (selected.length === 0) nextErrors.friend = t('addSpark.errFriend')
    if (!isValidTime(time)) nextErrors.time = t('addSpark.errTime')
    if (isMessageEmpty(message)) nextErrors.message = t('addSpark.errMessage')
    setErrors(nextErrors)
    if (Object.keys(nextErrors).length > 0 || selected.length === 0) {
      event.currentTarget.scrollIntoView({ block: 'start' })
      return
    }

    const now = nowMs()
    const trimmedMessage = typeof message === 'string' ? message.trim() : message
    const entries: NewSparkEntry[] = selected.map((candidate) => {
      const spark: Spark = {
        id: uid('spark'),
        name: candidate.name,
        douyinId: candidate.douyinId,
        tone: candidate.tone,
        streak: candidate.conversationId ? (candidate.streak ?? 0) : 0,
        ...(candidate.conversationId && candidate.sparkStatus
          ? { sparkStatus: candidate.sparkStatus }
          : {}),
        ...(candidate.conversationId && candidate.sparkStatusText
          ? { sparkStatusText: candidate.sparkStatusText }
          : {}),
        ...(candidate.conversationId && candidate.sparkStatusUntil
          ? { sparkStatusUntil: candidate.sparkStatusUntil }
          : {}),
        ...(candidate.avatar ? { avatar: candidate.avatar } : {}),
        ...(candidate.conversationId ? { conversationId: candidate.conversationId } : {}),
        ...(candidate.conversationShortId
          ? { conversationShortId: candidate.conversationShortId }
          : {}),
        ...(candidate.conversationType ? { conversationType: candidate.conversationType } : {}),
      }
      const schedule: Schedule = {
        id: uid('schedule'),
        sparkId: spark.id,
        time,
        message: trimmedMessage,
        enabled: true,
        createdAt: now,
        enabledAt: now,
      }
      return { spark, schedule }
    })
    onAdd(entries)
  }

  return (
    <form id="add-spark-form" className="flex flex-col gap-5" onSubmit={handleSubmit} noValidate>
      <fieldset className="m-0 flex min-w-0 flex-col gap-2 border-0 p-0">
        <legend className="mb-1.5 p-0 text-sm font-medium text-secondary-foreground">
          {t('addSpark.chooseFriend')}
          <span className="ms-1.5 text-[13px] font-normal text-muted-foreground">
            {t('addSpark.fromAccount')}
          </span>
          {selectedKeys.length > 0 && (
            <span className="ms-2 inline-flex items-center rounded-sm bg-accent px-1.5 py-0.5 text-[12px] font-medium text-secondary-foreground">
              {t('addSpark.selectedCount', { count: selectedKeys.length })}
            </span>
          )}
        </legend>
        {loading ? (
          <div className="flex items-center justify-center gap-2 rounded-lg bg-muted/50 px-4 py-6 text-[13px] text-muted-foreground shadow-xs">
            <Spinner className="size-4" />
            {t('addSpark.loading')}
          </div>
        ) : loadError ? (
          <div
            role="alert"
            className="flex flex-col items-center gap-2 rounded-lg bg-destructive/10 px-4 py-4 text-center text-[13px] text-destructive"
          >
            <span>{t('addSpark.loadError', { error: loadError })}</span>
            <Button type="button" variant="secondary" size="sm" onClick={onRetry}>
              {t('addSpark.retry')}
            </Button>
          </div>
        ) : candidates.length === 0 ? (
          <div className="rounded-lg bg-muted/50 px-4 py-5 text-center text-[13px] text-muted-foreground shadow-xs">
            {isReal ? t('addSpark.emptyChats') : t('addSpark.allAdded')}
          </div>
        ) : (
          <>
          <div className="max-h-[264px] overflow-y-auto overscroll-contain rounded-lg border border-border bg-card p-2 shadow-xs">
            <div role="group" aria-label={t('addSpark.checkgroup')} className="grid grid-cols-2 gap-2">
              {candidates.map((candidate) => {
              const locked = Boolean(candidate.alreadyAdded)
              const active = locked || selectedKeys.includes(candidate.key)
              return (
                <button
                  key={candidate.key}
                  type="button"
                  role="checkbox"
                  aria-checked={active}
                  aria-disabled={locked || undefined}
                  disabled={locked}
                  title={locked ? t('addSpark.alreadyAdded') : undefined}
                  onClick={() => {
                    if (locked) return
                    setSelectedKeys((current) =>
                      current.includes(candidate.key)
                        ? current.filter((key) => key !== candidate.key)
                        : [...current, candidate.key],
                    )
                    if (errors.friend) setErrors((prev) => ({ ...prev, friend: undefined }))
                  }}
                  className={`flex h-15 items-center gap-2.5 rounded-lg border px-2.5 text-left transition-colors duration-150 ease-out outline-none focus-visible:ring-2 focus-visible:ring-ring/35 ${
                    locked
                      ? 'cursor-not-allowed border-transparent bg-muted/40 text-muted-foreground'
                      : active
                        ? 'cursor-pointer border-brand-teal/50 bg-accent'
                        : 'cursor-pointer border-transparent bg-muted/50 hover:bg-accent/70'
                  }`}
                >
                  <span className={locked ? 'opacity-50 grayscale' : undefined}>
                    <Avatar name={candidate.name} tone={candidate.tone} size={32} src={candidate.avatar} />
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="flex items-center gap-1.5">
                      <span
                        className={`block truncate text-sm font-medium ${
                          locked ? 'text-muted-foreground' : 'text-foreground'
                        }`}
                      >
                        {candidate.name}
                      </span>
                      {candidate.isGroup && (
                        <span className="inline-flex shrink-0 items-center gap-0.5 rounded-sm bg-muted px-1.5 py-0.5 text-[11px] font-medium text-muted-foreground">
                          <UsersRound className="size-3" aria-hidden="true" />
                          {t('addSpark.groupTag')}
                        </span>
                      )}
                      {locked && (
                        <span className="inline-flex shrink-0 items-center rounded-sm bg-muted px-1.5 py-0.5 text-[11px] font-medium text-muted-foreground">
                          {t('addSpark.alreadyAdded')}
                        </span>
                      )}
                      <StreakBadge candidate={candidate} />
                    </span>
                    {candidate.preview && (
                      <span
                        className={`mt-0.5 block truncate text-[12px] ${
                          locked ? 'text-muted-foreground/70' : 'text-muted-foreground'
                        }`}
                      >
                        {candidate.preview}
                      </span>
                    )}
                  </span>
                  <span
                    className={`flex size-4 shrink-0 items-center justify-center rounded-[4px] transition-colors ${
                      locked
                        ? 'bg-muted-foreground/35 text-card/80'
                        : active
                          ? 'bg-primary text-primary-foreground'
                          : 'border border-border bg-card text-transparent'
                    }`}
                    aria-hidden="true"
                  >
                    <Check className="size-3" strokeWidth={2.5} />
                  </span>
                </button>
              )
                  })}
                </div>
              </div>
          {candidates.length > 0 && candidates.every((candidate) => candidate.alreadyAdded) && (
            <p className="m-0 text-[13px] text-muted-foreground">
              {t('addSpark.allAlreadyAdded')}
            </p>
          )}
          </>
        )}
        {errors.friend && (
          <p role="alert" className="m-0 text-[13px] text-destructive">
            {errors.friend}
          </p>
        )}
      </fieldset>

      <TimePicker
        label={t('addSpark.timeLabel')}
        value={time}
        onChange={(next) => {
          setTime(next)
          if (errors.time) setErrors((prev) => ({ ...prev, time: undefined }))
        }}
        error={errors.time}
      />

      <div className="flex flex-col gap-2">
        <div>
          <label htmlFor="first-message" className="block text-sm font-medium text-secondary-foreground">
            {t('addSpark.messageLabel')}
          </label>
          <p className="m-0 text-[13px] text-muted-foreground">
            {t('addSpark.messageHint')}
          </p>
        </div>

        <MessageEditor
          id="first-message"
          value={message}
          onChange={(next) => {
            setMessage(next)
            if (errors.message) setErrors((prev) => ({ ...prev, message: undefined }))
          }}
          ariaInvalid={Boolean(errors.message)}
          placeholder={t('addSpark.placeholder')}
          hint={t('schedule.trimHint')}
        />
        {errors.message && (
          <p role="alert" className="m-0 flex items-center gap-1.5 text-[13px] text-destructive">
            <MessageSquareText className="size-4 shrink-0" aria-hidden="true" />
            {errors.message}
          </p>
        )}
      </div>
    </form>
  )
}

export function AddSparkModal({
  open,
  onClose,
  sparks,
  douyin,
  onAdd,
}: {
  open: boolean
  onClose: () => void
  sparks: Spark[]
  douyin: DouyinAccount | null
  onAdd: (entries: NewSparkEntry[]) => void
}) {
  const { t } = useI18n()
  const isReal = Boolean(douyin)
  const [reloadKey, setReloadKey] = useState(0)
  const requestKey = isReal && open ? `${douyin?.connectedAt ?? 0}:${reloadKey}` : ''
  const [result, setResult] = useState<{
    key: string
    chats?: DouyinChat[]
    error?: string
  } | null>(null)
  const current = requestKey && result?.key === requestKey ? result : null
  const loading = Boolean(requestKey) && !current
  const loadError = current?.error ?? ''
  const chats = current?.chats ?? null

  useEffect(() => {
    if (!requestKey) return
    let alive = true
    api
      .douyinChats(100)
      .then((response) => {
        if (alive) setResult({ key: requestKey, chats: response.chats })
      })
      .catch((error) => {
        if (alive) setResult({ key: requestKey, error: errorMessage(error) })
      })
    return () => {
      alive = false
    }
  }, [requestKey])

  if (!open) return null

  const existingConversations = new Set(
    sparks.map((spark) => spark.conversationId).filter(Boolean),
  )

  const candidates: SparkCandidateOption[] = isReal
    ? (chats ?? []).map((chat, index) => ({
        key: chat.conversationId,
        name: chat.name || t('addSpark.groupTag'),
        douyinId: chat.peerUid ?? '',
        tone: CHAT_TONES[index % CHAT_TONES.length],
        conversationId: chat.conversationId,
        conversationShortId: chat.conversationShortId,
        conversationType: chat.conversationType,
        avatar: chat.avatar,
        isGroup: chat.isGroup,
        preview: chat.lastMessage,
        alreadyAdded: existingConversations.has(chat.conversationId),
        streak: chat.streakDays,
        sparkStatus: chat.sparkStatus,
        sparkStatusText: chat.sparkStatusText,
        sparkStatusUntil: chat.sparkStatusUntil,
      }))
    : []

  const hasCandidates = isReal
    ? !loading && !loadError && candidates.some((candidate) => !candidate.alreadyAdded)
    : candidates.length > 0

  return (
    <Modal
      open={open}
      onClose={onClose}
      title={t('addSpark.title')}
      description={t('addSpark.description')}
      size="lg"
      footer={
        <>
          <Button variant="secondary" onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="brand"
            type="submit"
            form="add-spark-form"
            iconLeft={<SparkGlyph className="size-4" />}
            disabled={!hasCandidates}
          >
            {t('addSpark.submit')}
          </Button>
        </>
      }
    >
      <AddSparkForm
        key={`${requestKey}:${current ? (current.error ? 'err' : 'ok') : 'loading'}`}
        candidates={candidates}
        loading={loading}
        loadError={loadError}
        onRetry={() => setReloadKey((value) => value + 1)}
        isReal={isReal}
        onAdd={onAdd}
      />
    </Modal>
  )
}
