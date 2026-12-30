import { useState } from 'react'
import type { FormEvent } from 'react'
import type { Schedule, Spark, SparkMessage } from '../lib/types'
import { isMessageEmpty, isValidTime } from '../lib/format'
import { useI18n } from '../lib/i18n'
import { MessageEditor } from './MessageEditor'
import { Modal } from './Modal'
import { TimePicker } from './TimePicker'
import { Avatar, Button, Switch } from './ui'

interface FormErrors {
  time?: string
  message?: string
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
  const [message, setMessage] = useState<SparkMessage>(schedule.message)
  const [enabled, setEnabled] = useState(schedule.enabled)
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
      ...schedule,
      time,
      message: typeof message === 'string' ? message.trim() : message,
      enabled,
    })
  }

  return (
    <form id="schedule-edit-form" className="flex flex-col gap-4" onSubmit={handleSubmit} noValidate>
      <div className="flex flex-wrap items-end gap-3">
        <div className="shrink-0">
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

        <div className="flex min-w-0 flex-1 items-center gap-2 rounded-md bg-muted/50 py-1.5 pr-2 pl-1.5 shadow-xs">
          <Avatar name={spark.name} tone={spark.tone} size={26} src={spark.avatar} />
          <div className="min-w-0 flex-1">
            <p className="m-0 truncate text-[13px] font-medium text-foreground">{spark.name}</p>
          </div>
          <div className="flex shrink-0 items-center gap-1.5">
            <span className="text-xs font-medium text-secondary-foreground">{t('common.autoSend')}</span>
            <Switch
              checked={enabled}
              onChange={setEnabled}
              label={t('schedule.autoSendTo', { name: spark.name })}
            />
          </div>
        </div>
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
