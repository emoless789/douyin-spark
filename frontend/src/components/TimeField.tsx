import { useId } from 'react'
import { Clock3 } from 'lucide-react'
import { useI18n } from '../lib/i18n'

function formatDigits(raw: string): string {
  const digits = raw.replace(/\D/g, '').slice(0, 4)
  if (digits.length <= 2) return digits
  // "930" is more likely 9:30 than 93:0.
  if (digits.length === 3 && Number(digits.slice(0, 2)) > 23) {
    return `${digits[0]}:${digits.slice(1)}`
  }
  return `${digits.slice(0, 2)}:${digits.slice(2)}`
}

function formatWithColon(raw: string): string {
  const [hourPart = '', minutePart = ''] = raw.split(':')
  const hour = hourPart.replace(/\D/g, '').slice(0, 2)
  const minute = minutePart.replace(/\D/g, '').slice(0, 2)
  return `${hour}:${minute}`
}

function padTime(time: string): string {
  const [hour = '', minute = ''] = time.split(':')
  if (!hour && !minute) return ''
  return `${hour.padStart(2, '0')}:${minute.padEnd(2, '0')}`
}

/** 24-hour time field entered from the keyboard ("HH:MM"). */
export function TimeField({
  label,
  value,
  onChange,
  error,
  hint,
}: {
  label: string
  value: string
  onChange: (next: string) => void
  error?: string
  hint?: string
}) {
  const { t } = useI18n()
  const labelId = useId()

  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <span id={labelId} className="text-[13px] leading-none font-medium text-foreground">
        {label}
      </span>
      <div
        className={`inline-flex w-fit items-center gap-1.5 rounded-lg border bg-card px-2 py-1 shadow-xs transition-[border-color,box-shadow] duration-150 focus-within:border-ring focus-within:ring-2 focus-within:ring-ring/35 dark:bg-input/30 ${
          error ? 'border-destructive ring-[3px] ring-destructive/20' : 'border-input'
        }`}
      >
        <Clock3 className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
        <input
          type="text"
          inputMode="numeric"
          autoComplete="off"
          aria-label={t('time.inputAria')}
          placeholder="21:30"
          maxLength={5}
          value={value}
          onChange={(event) => {
            const raw = event.target.value
            onChange(raw.includes(':') ? formatWithColon(raw) : formatDigits(raw))
          }}
          onBlur={(event) => {
            const next = padTime(event.target.value)
            if (next !== value) onChange(next)
          }}
          className="h-6 w-12 appearance-none border-0 bg-transparent p-0 text-center text-sm font-medium tabular-nums tracking-wide text-foreground outline-none placeholder:font-normal placeholder:text-muted-foreground"
        />
      </div>
      {error ? (
        <p role="alert" className="m-0 text-[13px] text-destructive">
          {error}
        </p>
      ) : hint ? (
        <p className="m-0 text-[13px] text-muted-foreground">{hint}</p>
      ) : null}
    </div>
  )
}
