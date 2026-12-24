import { useEffect, useState } from 'react'
import type { FormEvent } from 'react'
import {
  Check,
  MessageSquareText,
  Sparkles,
  UsersRound,
} from 'lucide-react'
import type { DouyinAccount, Schedule, Spark, SparkTone } from '../lib/types'
import { api, errorMessage } from '../lib/api'
import type { DouyinChat } from '../lib/api'
import { allDays, sparkCandidates } from '../lib/seed'
import { isValidTime, nowMs, uid } from '../lib/format'
import { useI18n } from '../lib/i18n'
import { Modal } from './Modal'
import { TimeField } from './TimeField'
import { Avatar, Button, SparkGlyph, Spinner } from './ui'

const TEMPLATES = [
  { label: 'addSpark.templateNight', text: 'addSpark.templateNightText' },
  { label: 'addSpark.templateMorning', text: 'addSpark.templateMorningText' },
  { label: 'addSpark.templateDaily', text: 'addSpark.templateDailyText' },
  { label: 'addSpark.templateShare', text: 'addSpark.templateShareText' },
] as const

const CHAT_TONES: SparkTone[] = ['moss', 'sky', 'clay', 'plum', 'teal', 'stone']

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
  streak?: number
}

function StreakBadge({ candidate }: { candidate: SparkCandidateOption }) {
  const { t } = useI18n()
  if (!candidate.conversationId || candidate.streak === undefined) return null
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
  onAdd: (spark: Spark, schedule: Schedule) => void
}) {
  const { t } = useI18n()
  const [selectedKey, setSelectedKey] = useState('')
  const [time, setTime] = useState('21:30')
  const [message, setMessage] = useState('')
  const [errors, setErrors] = useState<{ friend?: string; time?: string; message?: string }>({})
  const selected = candidates.find((candidate) => candidate.key === selectedKey) ?? null

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault()
    const nextErrors: typeof errors = {}
    if (!selected) nextErrors.friend = t('addSpark.errFriend')
    if (!isValidTime(time)) nextErrors.time = t('addSpark.errTime')
    if (!message.trim()) nextErrors.message = t('addSpark.errMessage')
    setErrors(nextErrors)
    if (Object.keys(nextErrors).length > 0 || !selected) {
      event.currentTarget.scrollIntoView({ block: 'start' })
      return
    }

    const now = nowMs()
    const spark: Spark = {
      id: uid('spark'),
      name: selected.name,
      douyinId: selected.douyinId,
      tone: selected.tone,
      streak: selected.conversationId ? (selected.streak ?? 0) : 0,
      ...(selected.avatar ? { avatar: selected.avatar } : {}),
      ...(selected.conversationId ? { conversationId: selected.conversationId } : {}),
      ...(selected.conversationShortId
        ? { conversationShortId: selected.conversationShortId }
        : {}),
      ...(selected.conversationType ? { conversationType: selected.conversationType } : {}),
    }
    const schedule: Schedule = {
      id: uid('schedule'),
      sparkId: spark.id,
      time,
      days: allDays(),
      messages: [message.trim()],
      enabled: true,
      nextIndex: 0,
      createdAt: now,
      enabledAt: now,
    }
    onAdd(spark, schedule)
  }

  return (
    <form id="add-spark-form" className="flex flex-col gap-5" onSubmit={handleSubmit} noValidate>
      <fieldset className="m-0 flex min-w-0 flex-col gap-2 border-0 p-0">
        <legend className="mb-1.5 p-0 text-sm font-medium text-secondary-foreground">
          {t('addSpark.chooseFriend')}
          <span className="ms-1.5 text-[13px] font-normal text-muted-foreground">
            {t('addSpark.fromAccount')}
          </span>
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
          <div className="max-h-[264px] overflow-y-auto overscroll-contain rounded-lg border border-border bg-card p-2 shadow-xs">
            <div role="radiogroup" aria-label={t('addSpark.radiogroup')} className="grid grid-cols-2 gap-2">
              {candidates.map((candidate) => {
              const active = selectedKey === candidate.key
              return (
                <button
                  key={candidate.key}
                  type="button"
                  role="radio"
                  aria-checked={active}
                  onClick={() => {
                    // Tapping the selected friend again clears the choice.
                    setSelectedKey(active ? '' : candidate.key)
                    if (errors.friend) setErrors((prev) => ({ ...prev, friend: undefined }))
                  }}
                  className={`flex h-15 cursor-pointer items-center gap-2.5 rounded-lg border px-2.5 text-left transition-colors duration-150 ease-out outline-none focus-visible:ring-2 focus-visible:ring-ring/35 ${
                    active
                      ? 'border-brand-teal/50 bg-accent'
                      : 'border-transparent bg-muted/50 hover:bg-accent/70'
                  }`}
                >
                  {candidate.avatar ? (
                    <img
                      src={candidate.avatar}
                      alt=""
                      loading="lazy"
                      referrerPolicy="no-referrer"
                      className="size-8 shrink-0 rounded-full bg-muted object-cover"
                    />
                  ) : (
                    <Avatar name={candidate.name} tone={candidate.tone} size={32} />
                  )}
                  <span className="min-w-0 flex-1">
                    <span className="flex items-center gap-1.5">
                      <span className="block truncate text-sm font-medium text-foreground">
                        {candidate.name}
                      </span>
                      {candidate.isGroup && (
                        <span className="inline-flex shrink-0 items-center gap-0.5 rounded-sm bg-muted px-1.5 py-0.5 text-[11px] font-medium text-muted-foreground">
                          <UsersRound className="size-3" aria-hidden="true" />
                          {t('addSpark.groupTag')}
                        </span>
                      )}
                      <StreakBadge candidate={candidate} />
                    </span>
                    {candidate.preview && (
                      <span className="mt-0.5 block truncate text-[12px] text-muted-foreground">
                        {candidate.preview}
                      </span>
                    )}
                  </span>
                  <span
                    className={`flex size-4 shrink-0 items-center justify-center rounded-[4px] transition-colors ${
                      active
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
        )}
        {errors.friend && (
          <p role="alert" className="m-0 text-[13px] text-destructive">
            {errors.friend}
          </p>
        )}
      </fieldset>

      <TimeField
        label={t('addSpark.timeLabel')}
        value={time}
        onChange={(next) => {
          setTime(next)
          if (errors.time) setErrors((prev) => ({ ...prev, time: undefined }))
        }}
        hint={t('addSpark.timeHint')}
        error={errors.time}
      />

      <div className="flex flex-col gap-2">
        <div className="flex items-end justify-between gap-3">
          <div>
            <label htmlFor="first-message" className="block text-sm font-medium text-secondary-foreground">
              {t('addSpark.messageLabel')}
            </label>
            <p className="m-0 text-[13px] text-muted-foreground">
              {t('addSpark.messageHint')}
            </p>
          </div>
          <span className="tabular-nums text-[12px] text-muted-foreground">{message.length} / 200</span>
        </div>

        <div className="flex flex-wrap gap-1.5">
          {TEMPLATES.map((template) => (
            <button
              key={template.label}
              type="button"
              onClick={() => {
                setMessage(t(template.text))
                if (errors.message) setErrors((prev) => ({ ...prev, message: undefined }))
              }}
              className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-sm bg-muted px-2 text-[13px] font-medium text-secondary-foreground transition-colors hover:bg-accent hover:text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/35"
            >
              <Sparkles className="size-3 text-muted-foreground" aria-hidden="true" />
              {t(template.label)}
            </button>
          ))}
        </div>

        <textarea
          id="first-message"
          value={message}
          rows={3}
          maxLength={200}
          aria-invalid={errors.message ? true : undefined}
          placeholder={t('addSpark.placeholder')}
          onChange={(event) => {
            setMessage(event.target.value)
            if (errors.message) setErrors((prev) => ({ ...prev, message: undefined }))
          }}
          className={`block min-h-[84px] w-full resize-y rounded-md border-0 bg-muted/50 px-2.5 py-2 text-sm leading-5 text-foreground shadow-xs outline-none transition-shadow duration-150 placeholder:text-muted-foreground hover:bg-accent focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/35 ${
            errors.message ? 'border-destructive ring-[3px] ring-destructive/20' : ''
          }`}
        />
        {errors.message && (
          <p role="alert" className="m-0 flex items-center gap-1.5 text-[13px] text-destructive">
            <MessageSquareText className="size-4 shrink-0" aria-hidden="true" />
            {errors.message}
          </p>
        )}
      </div>

      <p className="m-0 text-[13px] leading-5 text-muted-foreground">
        {isReal ? t('addSpark.realNote') : t('addSpark.footerNote')}
      </p>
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
  onAdd: (spark: Spark, schedule: Schedule) => void
}) {
  const { locale, t } = useI18n()
  const isReal = Boolean(douyin && !douyin.isDemo)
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

  const existingNames = new Set(sparks.map((spark) => spark.name))
  const existingIds = new Set(sparks.map((spark) => spark.douyinId).filter(Boolean))
  const existingConversations = new Set(
    sparks.map((spark) => spark.conversationId).filter(Boolean),
  )

  const candidates: SparkCandidateOption[] = isReal
    ? (chats ?? [])
        .filter((chat) => !existingConversations.has(chat.conversationId))
        .map((chat, index) => ({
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
          streak: chat.streakDays,
        }))
    : sparkCandidates(locale)
        .filter(
          (candidate) =>
            !existingNames.has(candidate.name) && !existingIds.has(candidate.douyinId),
        )
        .map((candidate) => ({
          key: `seed-${candidate.douyinId}`,
          name: candidate.name,
          douyinId: candidate.douyinId,
          tone: candidate.tone,
        }))

  const hasCandidates = isReal
    ? !loading && !loadError && candidates.length > 0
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
