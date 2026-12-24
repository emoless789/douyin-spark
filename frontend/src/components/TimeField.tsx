import { useId } from 'react'
import { ChevronDown, Clock3 } from 'lucide-react'
import { pad2 } from '../lib/format'
import { useI18n } from '../lib/i18n'

const HOURS = Array.from({ length: 24 }, (_, hour) => pad2(hour))
const MINUTES = Array.from({ length: 60 }, (_, minute) => pad2(minute))

const SEGMENT_CLASS =
  'h-7 cursor-pointer appearance-none rounded-md bg-muted/60 ps-2.5 pe-6 text-center text-sm font-medium tabular-nums text-foreground outline-none transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring/35'

/** 24-hour time picker with the same input surface as TextField. */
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
  const [hour = '00', minute = '00'] = value.split(':')
  const safeHour = HOURS.includes(hour) ? hour : '00'
  const safeMinute = MINUTES.includes(minute) ? minute : '00'

  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <span id={labelId} className="text-[13px] leading-none font-medium text-foreground">
        {label}
      </span>
      <div
        role="group"
        aria-labelledby={labelId}
        className={`flex h-9 w-full items-center gap-2 rounded-lg border bg-card px-2.5 shadow-xs transition-[border-color,box-shadow] duration-150 focus-within:border-ring focus-within:ring-2 focus-within:ring-ring/35 dark:bg-input/30 ${
          error ? 'border-destructive ring-[3px] ring-destructive/20' : 'border-input'
        }`}
      >
        <Clock3 className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
        <div className="relative">
          <select
            aria-label={t('time.hourAria')}
            value={safeHour}
            onChange={(event) => onChange(`${event.target.value}:${safeMinute}`)}
            className={`${SEGMENT_CLASS} w-14`}
          >
            {HOURS.map((hourOption) => (
              <option key={hourOption} value={hourOption}>
                {hourOption}
              </option>
            ))}
          </select>
          <ChevronDown
            className="pointer-events-none absolute end-1.5 top-1/2 size-3 -translate-y-1/2 text-muted-foreground"
            aria-hidden="true"
          />
        </div>
        <span className="text-sm font-medium text-muted-foreground" aria-hidden="true">
          :
        </span>
        <div className="relative">
          <select
            aria-label={t('time.minuteAria')}
            value={safeMinute}
            onChange={(event) => onChange(`${safeHour}:${event.target.value}`)}
            className={`${SEGMENT_CLASS} w-14`}
          >
            {MINUTES.map((minuteOption) => (
              <option key={minuteOption} value={minuteOption}>
                {minuteOption}
              </option>
            ))}
          </select>
          <ChevronDown
            className="pointer-events-none absolute end-1.5 top-1/2 size-3 -translate-y-1/2 text-muted-foreground"
            aria-hidden="true"
          />
        </div>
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
