import { useState } from 'react'
import type { FormEvent } from 'react'
import { Plus, Trash2 } from 'lucide-react'
import type { Schedule, Spark, SparkMessage } from '../lib/types'
import { isMessageEmpty, isValidTime, uid } from '../lib/format'
import { useI18n } from '../lib/i18n'
import { MessageEditor } from './MessageEditor'
import { Modal } from './Modal'
import { TimeField } from './TimeField'
import { Avatar, Button, Switch } from './ui'

interface MessageDraft {
  /** Stable key so removing an item keeps each editor's local state aligned. */
  key: string
  message: SparkMessage
}

/** 火花每天都要续，发送日固定为每天。 */
const EVERY_DAY = [0, 1, 2, 3, 4, 5, 6]

interface FormErrors {
  time?: string
  messages?: string
}

function ScheduleForm({
  spark,
  schedule,
  onSave,
}: {
  spark: Spark
  schedule: Schedule
  onSave: (next: Schedule) => void
}) {
  const { t } = useI18n()
  const [time, setTime] = useState(schedule.time)
  const [messages, setMessages] = useState<MessageDraft[]>(() =>
    (schedule.messages.length > 0 ? schedule.messages : ['']).map((message) => ({
      key: uid('message'),
      message,
    })),
  )
  const [enabled, setEnabled] = useState(schedule.enabled)
  const [errors, setErrors] = useState<FormErrors>({})
  const [submitted, setSubmitted] = useState(false)

  const updateMessage = (index: number, value: SparkMessage) => {
    setMessages((current) =>
      current.map((item, itemIndex) =>
        itemIndex === index ? { ...item, message: value } : item,
      ),
    )
    if (errors.messages) setErrors((prev) => ({ ...prev, messages: undefined }))
  }

  const addMessage = () => {
    if (messages.length >= 12) return
    setMessages((current) => [...current, { key: uid('message'), message: '' }])
  }

  const removeMessage = (index: number) => {
    if (messages.length <= 1) return
    setMessages((current) => current.filter((_, itemIndex) => itemIndex !== index))
  }

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault()
    setSubmitted(true)
    const nextErrors: FormErrors = {}
    if (!isValidTime(time)) nextErrors.time = t('schedule.errTime')
    if (messages.length === 0 || messages.some((item) => isMessageEmpty(item.message))) {
      nextErrors.messages = t('schedule.errMessagesEmpty')
    } else if (
      messages.some(
        (item) => typeof item.message === 'string' && item.message.trim().length > 200,
      )
    ) {
      nextErrors.messages = t('schedule.errMessagesLong')
    }
    setErrors(nextErrors)
    if (Object.keys(nextErrors).length > 0) {
      event.currentTarget.scrollIntoView({ block: 'start' })
      return
    }
    onSave({
      ...schedule,
      time,
      days: EVERY_DAY,
      messages: messages.map((item) =>
        typeof item.message === 'string' ? item.message.trim() : item.message,
      ),
      enabled,
    })
  }

  return (
    <form id="schedule-edit-form" className="flex flex-col gap-4" onSubmit={handleSubmit} noValidate>
      <div className="flex items-center gap-3 rounded-lg bg-muted/50 p-3 shadow-xs">
        <Avatar name={spark.name} tone={spark.tone} size={36} src={spark.avatar} />
        <div className="min-w-0 flex-1">
          <p className="m-0 truncate text-sm font-medium text-foreground">{spark.name}</p>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          <span className="text-[13px] font-medium text-secondary-foreground">{t('common.autoSend')}</span>
          <Switch
            checked={enabled}
            onChange={setEnabled}
            label={t('schedule.autoSendTo', { name: spark.name })}
          />
        </div>
      </div>

      <div className="sm:max-w-[176px]">
        <TimeField
          label={t('schedule.timeLabel')}
          value={time}
          onChange={(next) => {
            setTime(next)
            if (errors.time) setErrors((prev) => ({ ...prev, time: undefined }))
          }}
          error={errors.time}
        />
      </div>

      <div className="flex flex-col gap-2">
        <div className="flex items-center justify-between gap-3">
          <div>
            <p className="m-0 text-sm font-medium text-secondary-foreground">{t('schedule.rotation')}</p>
            <p className="m-0 text-[13px] text-muted-foreground">
              {t('schedule.rotationHint', { count: messages.length })}
            </p>
          </div>
          <Button
            variant="secondary"
            size="sm"
            iconLeft={<Plus aria-hidden="true" />}
            onClick={addMessage}
            disabled={messages.length >= 12}
          >
            {t('schedule.addOne')}
          </Button>
        </div>

        <ul className="m-0 flex list-none flex-col gap-2 p-0">
          {messages.map((item, index) => {
            const empty = submitted && isMessageEmpty(item.message)
            return (
              <li key={item.key} className="flex items-start gap-2">
                <span className="mt-2.5 w-5 shrink-0 text-center tabular-nums text-[12px] font-medium text-muted-foreground">
                  {String(index + 1).padStart(2, '0')}
                </span>
                <div className="min-w-0 flex-1">
                  <MessageEditor
                    compact
                    value={item.message}
                    onChange={(next) => updateMessage(index, next)}
                    ariaLabel={t('schedule.messageAria', { index: index + 1 })}
                    ariaInvalid={empty}
                    placeholder={t('schedule.placeholder')}
                  />
                </div>
                <button
                  type="button"
                  aria-label={t('schedule.deleteAria', { index: index + 1 })}
                  disabled={messages.length <= 1}
                  onClick={() => removeMessage(index)}
                  className="mt-6 inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-sm text-muted-foreground transition-colors hover:bg-accent hover:text-destructive outline-none focus-visible:ring-2 focus-visible:ring-ring/35 disabled:cursor-not-allowed disabled:opacity-35 [&_svg]:size-4"
                >
                  <Trash2 aria-hidden="true" />
                </button>
              </li>
            )
          })}
        </ul>
        {errors.messages && (
          <p role="alert" className="m-0 text-[13px] text-destructive">
            {errors.messages}
          </p>
        )}
      </div>

      <p className="m-0 text-[13px] leading-5 text-muted-foreground">
        {t('schedule.footer')}
      </p>
    </form>
  )
}

export function ScheduleModal({
  open,
  onClose,
  spark,
  schedule,
  onSave,
}: {
  open: boolean
  onClose: () => void
  spark: Spark | null
  schedule: Schedule | null
  onSave: (next: Schedule) => void
}) {
  const { t } = useI18n()
  if (!spark || !schedule) return null
  return (
    <Modal
      open={open}
      onClose={onClose}
      title={t('schedule.title', { name: spark.name })}
      description={t('schedule.description')}
      size="lg"
      footer={
        <>
          <Button variant="secondary" onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button variant="brand" type="submit" form="schedule-edit-form">
            {t('schedule.save')}
          </Button>
        </>
      }
    >
      <ScheduleForm spark={spark} schedule={schedule} onSave={onSave} />
    </Modal>
  )
}
