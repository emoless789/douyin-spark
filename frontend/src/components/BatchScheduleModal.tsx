import { useState } from 'react'
import type { FormEvent } from 'react'
import { Sparkles } from 'lucide-react'
import type { Schedule, Spark, SparkMessage } from '../lib/types'
import { isMessageEmpty, isValidTime } from '../lib/format'
import { useI18n } from '../lib/i18n'
import { MessageEditor } from './MessageEditor'
import { Modal } from './Modal'
import { TimePicker } from './TimePicker'
import { Avatar, Button, Switch } from './ui'

export interface BatchScheduleDraft {
  time: string
  message: SparkMessage
  enabled: boolean
}

interface FormErrors {
  time?: string
  message?: string
}

/**
 * Batch version of the schedule editor: one time / message / enabled setting
 * applied to every selected friend. Mount it with a fresh `key` each time it
 * opens so the form starts from the seed schedule.
 */
export function BatchScheduleModal({
  onClose,
  sparks,
  seed,
  saving = false,
  onSave,
}: {
  onClose: () => void
  sparks: Spark[]
  seed: Schedule
  saving?: boolean
  onSave: (draft: BatchScheduleDraft) => void
}) {
  const { t } = useI18n()
  const [time, setTime] = useState(seed.time)
  const [message, setMessage] = useState<SparkMessage>(seed.message)
  const [enabled, setEnabled] = useState(seed.enabled)
  const [errors, setErrors] = useState<FormErrors>({})
  const [submitted, setSubmitted] = useState(false)

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault()
    setSubmitted(true)
    const nextErrors: FormErrors = {}
    if (!isValidTime(time)) nextErrors.time = t('schedule.errTime')
    if (isMessageEmpty(message)) {
      nextErrors.message = t('schedule.errMessageEmpty')
    } else if (typeof message === 'string' && message.trim().length > 200) {
      nextErrors.message = t('schedule.errMessageLong')
    }
    setErrors(nextErrors)
    if (Object.keys(nextErrors).length > 0) {
      event.currentTarget.scrollIntoView({ block: 'start' })
      return
    }
    onSave({
      time,
      message: typeof message === 'string' ? message.trim() : message,
      enabled,
    })
  }

  const preview = sparks.slice(0, 5)

  return (
    <Modal
      open
      onClose={() => {
        if (!saving) onClose()
      }}
      dismissible={!saving}
      title={t('sparks.batchEditTitle')}
      description={t('sparks.batchEditDesc', { count: sparks.length })}
      size="lg"
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={saving}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="brand"
            type="submit"
            form="batch-schedule-form"
            loading={saving}
            iconLeft={<Sparkles aria-hidden="true" />}
          >
            {t('sparks.batchEditApply', { count: sparks.length })}
          </Button>
        </>
      }
    >
      <form id="batch-schedule-form" className="flex flex-col gap-4" onSubmit={handleSubmit} noValidate>
        <div className="flex items-center gap-3 rounded-lg bg-muted/50 p-3 shadow-xs">
          <div className="flex shrink-0 -space-x-1.5" aria-hidden="true">
            {preview.map((spark) => (
              <Avatar
                key={spark.id}
                name={spark.name}
                tone={spark.tone}
                size={28}
                src={spark.avatar}
                className="ring-2 ring-card"
              />
            ))}
          </div>
          <p className="m-0 min-w-0 flex-1 truncate text-[13px] text-secondary-foreground">
            {sparks.map((spark) => spark.name).join('、')}
          </p>
          <div className="flex shrink-0 items-center gap-2">
            <span className="text-[13px] font-medium text-secondary-foreground">
              {t('common.autoSend')}
            </span>
            <Switch
              checked={enabled}
              onChange={setEnabled}
              label={t('sparks.batchEditAutoSend', { count: sparks.length })}
            />
          </div>
        </div>

        <div className="sm:max-w-[176px]">
          <TimePicker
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
          <div>
            <p className="m-0 text-sm font-medium text-secondary-foreground">
              {t('schedule.messageLabel')}
            </p>
          </div>
          <MessageEditor
            value={message}
            onChange={(next) => {
              setMessage(next)
              if (errors.message) setErrors((prev) => ({ ...prev, message: undefined }))
            }}
            ariaInvalid={submitted && Boolean(errors.message)}
            ariaLabel={t('schedule.messageLabel')}
            placeholder={t('schedule.placeholder')}
          />
          {errors.message && (
            <p role="alert" className="m-0 text-[13px] text-destructive">
              {errors.message}
            </p>
          )}
        </div>

        <p className="m-0 text-[13px] leading-5 text-muted-foreground">
          {t('schedule.footer')}
        </p>
      </form>
    </Modal>
  )
}
