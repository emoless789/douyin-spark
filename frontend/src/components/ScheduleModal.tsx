import { useState } from 'react'
import type { FormEvent } from 'react'
import { Plus, Trash2 } from 'lucide-react'
import type { Schedule, Spark } from '../lib/types'
import {
  describeDays,
  isValidTime,
  WEEKDAYS_MON_FIRST,
  weekdayLabel,
} from '../lib/format'
import { useI18n } from '../lib/i18n'
import { Modal } from './Modal'
import { TimeField } from './TimeField'
import { Avatar, Button, Switch } from './ui'

interface FormErrors {
  time?: string
  days?: string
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
  const { locale, t } = useI18n()
  const [time, setTime] = useState(schedule.time)
  const [days, setDays] = useState<number[]>(schedule.days)
  const [messages, setMessages] = useState<string[]>(
    schedule.messages.length > 0 ? schedule.messages : [''],
  )
  const [enabled, setEnabled] = useState(schedule.enabled)
  const [errors, setErrors] = useState<FormErrors>({})
  const [submitted, setSubmitted] = useState(false)

  const toggleDay = (day: number) => {
    setDays((current) =>
      current.includes(day) ? current.filter((value) => value !== day) : [...current, day],
    )
    if (errors.days) setErrors((prev) => ({ ...prev, days: undefined }))
  }

  const updateMessage = (index: number, value: string) => {
    setMessages((current) => current.map((item, itemIndex) => (itemIndex === index ? value : item)))
    if (errors.messages) setErrors((prev) => ({ ...prev, messages: undefined }))
  }

  const addMessage = () => {
    if (messages.length >= 12) return
    setMessages((current) => [...current, ''])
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
    if (days.length === 0) nextErrors.days = t('schedule.errDays')
    if (messages.length === 0 || messages.some((message) => !message.trim())) {
      nextErrors.messages = t('schedule.errMessagesEmpty')
    } else if (messages.some((message) => message.trim().length > 200)) {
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
      days: [...days].sort((a, b) => a - b),
      messages: messages.map((message) => message.trim()),
      enabled,
    })
  }

  return (
    <form id="schedule-edit-form" className="flex flex-col gap-4" onSubmit={handleSubmit} noValidate>
      <div className="flex items-center gap-3 rounded-lg bg-muted/50 p-3 shadow-xs">
        <Avatar name={spark.name} tone={spark.tone} size={36} />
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

      <div className="grid gap-4 sm:grid-cols-[176px_minmax(0,1fr)] sm:items-start">
        <TimeField
          label={t('schedule.timeLabel')}
          value={time}
          onChange={(next) => {
            setTime(next)
            if (errors.time) setErrors((prev) => ({ ...prev, time: undefined }))
          }}
          error={errors.time}
        />

        <div className="flex min-w-0 flex-col gap-1.5">
          <div className="flex items-center justify-between gap-2">
            <span className="text-sm font-medium text-secondary-foreground" id="days-label">
              {t('schedule.daysLabel')}
            </span>
            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={() => {
                  setDays([0, 1, 2, 3, 4, 5, 6])
                  setErrors((prev) => ({ ...prev, days: undefined }))
                }}
                className="cursor-pointer rounded-sm px-1.5 py-0.5 text-[12.5px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/35"
              >
                {t('schedule.everyDay')}
              </button>
              <button
                type="button"
                onClick={() => {
                  setDays([1, 2, 3, 4, 5])
                  setErrors((prev) => ({ ...prev, days: undefined }))
                }}
                className="cursor-pointer rounded-sm px-1.5 py-0.5 text-[12.5px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/35"
              >
                {t('schedule.weekdays')}
              </button>
            </div>
          </div>
          <div
            role="group"
            aria-labelledby="days-label"
            className={`grid grid-cols-7 gap-1 rounded-md bg-muted/50 p-1 shadow-xs ${
              errors.days ? 'border-destructive ring-[3px] ring-destructive/20' : ''
            }`}
          >
            {WEEKDAYS_MON_FIRST.map((day) => {
              const active = days.includes(day)
              return (
                <button
                  key={day}
                  type="button"
                  aria-label={t('schedule.dayAria', { day: weekdayLabel(day, locale) })}
                  aria-pressed={active}
                  onClick={() => toggleDay(day)}
                  className={`h-7 cursor-pointer rounded-sm text-[13px] font-medium transition-colors duration-150 ease-out outline-none focus-visible:ring-2 focus-visible:ring-ring/35 ${
                    active
                      ? 'bg-primary text-primary-foreground'
                      : 'text-secondary-foreground hover:bg-accent'
                  }`}
                >
                  {weekdayLabel(day, locale)}
                </button>
              )
            })}
          </div>
          {errors.days ? (
            <p role="alert" className="m-0 text-[13px] text-destructive">
              {errors.days}
            </p>
          ) : (
            <p className="m-0 text-[13px] text-muted-foreground">
              {t('schedule.selectedDays', { days: describeDays(days, locale) })}
            </p>
          )}
        </div>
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
          {messages.map((message, index) => {
            const empty = submitted && message.trim().length === 0
            return (
              <li key={index} className="flex items-start gap-2">
                <span className="mt-2.5 w-5 shrink-0 text-center tabular-nums text-[12px] font-medium text-muted-foreground">
                  {String(index + 1).padStart(2, '0')}
                </span>
                <div className="min-w-0 flex-1">
                  <textarea
                    value={message}
                    rows={2}
                    maxLength={200}
                    aria-label={t('schedule.messageAria', { index: index + 1 })}
                    aria-invalid={empty || undefined}
                    placeholder={t('schedule.placeholder')}
                    onChange={(event) => updateMessage(index, event.target.value)}
                    className={`block min-h-[60px] w-full resize-y rounded-md border-0 px-2.5 py-2 text-sm leading-5 text-foreground shadow-xs outline-none transition-shadow duration-150 placeholder:text-muted-foreground focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/35 ${
                      empty
                        ? 'bg-muted/50 border-destructive ring-[3px] ring-destructive/20'
                        : 'bg-muted/50 hover:bg-accent'
                    }`}
                  />
                  <div className="mt-1 flex items-center justify-between gap-2">
                    <span
                      role={empty ? 'alert' : undefined}
                      className={`text-[12px] leading-4 ${
                        empty ? 'text-destructive' : 'text-muted-foreground'
                      }`}
                    >
                      {empty ? t('schedule.emptyItem') : t('schedule.trimHint')}
                    </span>
                    <span className="tabular-nums text-[12px] leading-4 text-muted-foreground">
                      {message.length} / 200
                    </span>
                  </div>
                </div>
                <button
                  type="button"
                  aria-label={t('schedule.deleteAria', { index: index + 1 })}
                  disabled={messages.length <= 1}
                  onClick={() => removeMessage(index)}
                  className="mt-1.5 inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-sm text-muted-foreground transition-colors hover:bg-accent hover:text-destructive outline-none focus-visible:ring-2 focus-visible:ring-ring/35 disabled:cursor-not-allowed disabled:opacity-35 [&_svg]:size-4"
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
