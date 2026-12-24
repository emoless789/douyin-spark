import { useId, useState } from 'react'
import type { CSSProperties, InputHTMLAttributes, ReactNode } from 'react'
import { Eye, EyeOff, LoaderCircle } from 'lucide-react'
import type { SparkTone } from '../lib/types'
import { cn } from '../lib/utils'
import { useI18n } from '../lib/i18n'
import { Button } from './ui/button'
import { Badge } from './ui/badge'
import type { BadgeTone } from './ui/badge'
import { Input } from './ui/input'
import { Label } from './ui/label'
import { RadixSwitch } from './ui/switch'

export { Button, Badge }
export type { BadgeTone }

/* -------------------------------------------------------------------------- */
/*  Spinner / loading                                                         */
/* -------------------------------------------------------------------------- */

export function Spinner({ className }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 16 16"
      fill="none"
      aria-hidden="true"
      className={cn('size-4 shrink-0 text-muted-foreground', className)}
    >
      <path
        strokeWidth="1.5"
        className="stroke-muted-foreground/25"
        d="M14.1667 8C14.1667 11.4057 11.4058 14.1666 8 14.1666C4.5943 14.1666 1.8333 11.4057 1.8333 8C1.8333 4.5942 4.5943 1.8333 8 1.8333C11.4058 1.8333 14.1667 4.5942 14.1667 8Z"
      />
      <g className="origin-center animate-spinner-linear">
        <g className="origin-center animate-spinner-ease">
          <circle
            cx="8"
            cy="8"
            r="6.16667"
            pathLength={100}
            strokeDasharray="32 999"
            strokeLinecap="round"
            strokeWidth="1.5"
            className="origin-center animate-spinner-arc stroke-current"
          />
        </g>
      </g>
    </svg>
  )
}

export function LoadingBlock({ label }: { label?: string }) {
  const { t } = useI18n()
  return (
    <div className="flex items-center justify-center gap-2 py-8 text-[13px] text-muted-foreground">
      <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />
      {label ?? t('loading.default')}
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/*  Card & empty state                                                        */
/* -------------------------------------------------------------------------- */

export function Card({
  children,
  className = '',
  as: Tag = 'section',
}: {
  children: ReactNode
  className?: string
  as?: 'section' | 'div' | 'article'
}) {
  return (
    <Tag
      data-slot="card"
      className={cn(
        'flex flex-col rounded-xl border border-border bg-card text-card-foreground shadow-xs',
        className,
      )}
    >
      {children}
    </Tag>
  )
}

export function PageHeader({
  title,
  subtitle,
  actions,
}: {
  title: ReactNode
  subtitle?: ReactNode
  actions?: ReactNode
}) {
  return (
    <header className="flex flex-wrap items-end justify-between gap-3 pb-5">
      <div className="min-w-0">
        <h1 className="m-0 text-xl leading-tight font-semibold tracking-tight text-foreground sm:text-[22px]">
          {title}
        </h1>
        {subtitle && (
          <p className="mt-1 max-w-[62ch] text-[13px] text-muted-foreground">{subtitle}</p>
        )}
      </div>
      {actions && <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div>}
    </header>
  )
}

export function EmptyState({
  icon,
  title,
  description,
  action,
}: {
  icon: ReactNode
  title: string
  description: string
  action?: ReactNode
}) {
  return (
    <div className="flex flex-col items-center justify-center gap-2.5 rounded-xl border border-dashed border-border bg-card px-5 py-8 text-center">
      <span className="flex size-9 items-center justify-center rounded-lg bg-accent text-accent-foreground [&_svg]:size-4">
        {icon}
      </span>
      <div>
        <p className="m-0 text-sm font-medium text-foreground">{title}</p>
        <p className="mx-auto mt-1 max-w-96 text-[13px] text-muted-foreground">{description}</p>
      </div>
      {action}
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/*  Brand & avatars                                                           */
/* -------------------------------------------------------------------------- */

/**
 * 火种标志：昼夜圆环围住一簇火焰，焰心是亮米白的火种，环口飘出一粒余烬。
 * 透明底，圆环略加粗，保证 26–40 px 下依然清晰。
 */
export function BrandMark({
  size = 32,
  className,
}: {
  size?: number
  className?: string
}) {
  const id = useId()
  const ringId = `${id}-ring`
  const flameId = `${id}-flame`
  const coreId = `${id}-core`
  const emberId = `${id}-ember`
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 256 256"
      fill="none"
      aria-hidden="true"
      className={cn('shrink-0', className)}
    >
      <defs>
        <linearGradient id={ringId} x1="207" y1="37" x2="49" y2="219" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="#FF9A3E" />
          <stop offset=".16" stopColor="#FFB04F" />
          <stop offset=".36" stopColor="#FFC978" />
          <stop offset=".56" stopColor="#6FDCC4" />
          <stop offset=".8" stopColor="#3FCFB6" />
          <stop offset="1" stopColor="#1FB39C" />
        </linearGradient>
        <linearGradient id={flameId} x1="130" y1="64" x2="130" y2="194" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="#FFC46B" />
          <stop offset=".55" stopColor="#FF9F4E" />
          <stop offset="1" stopColor="#FF7F3A" />
        </linearGradient>
        <linearGradient id={coreId} x1="130" y1="136" x2="130" y2="186" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="#FFF3D6" />
          <stop offset="1" stopColor="#FFE0A6" />
        </linearGradient>
        <linearGradient id={emberId} x1="172" y1="48" x2="200" y2="78" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="#FFB65C" />
          <stop offset="1" stopColor="#FF7A35" />
        </linearGradient>
      </defs>
      <circle
        cx="128"
        cy="128"
        r="88"
        stroke={`url(#${ringId})`}
        strokeWidth="18"
        strokeLinecap="round"
        strokeDasharray="433.12 119.8"
        strokeDashoffset="15.36"
      />
      <path
        d="M129 154.7C146.3 129.1 129 94.05 94.3 68C94.3 94.05 77 102.7 77 128.7A52 60.7 0 1 0 181 128.7C181 114.1 168 102.5 168 94.05C157.1 105.8 146.3 120.4 129 154.7Z"
        fill={`url(#${flameId})`}
      />
      <path
        d="M129 136C132 149 148 158 148 170C148 179 139 184 129 184C119 184 110 179 110 170C110 158 126 149 129 136Z"
        fill={`url(#${coreId})`}
      />
      <circle cx="185.7" cy="61.6" r="17" fill={`url(#${emberId})`} />
    </svg>
  )
}

export function SparkGlyph({
  className = 'size-4',
  style,
}: {
  className?: string
  style?: CSSProperties
}) {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="currentColor"
      aria-hidden="true"
      className={className}
      style={style}
    >
      <path d="M12 1.8c.65 5 3.55 7.9 8.55 8.55-5 .65-7.9 3.55-8.55 8.55-.65-5-3.55-7.9-8.55-8.55 5-.65 7.9-3.55 8.55-8.55Z" />
    </svg>
  )
}

const AVATAR_TONES: Record<SparkTone, string> = {
  moss: 'bg-emerald-100 text-emerald-800 dark:bg-emerald-400/15 dark:text-emerald-300',
  sky: 'bg-sky-100 text-sky-800 dark:bg-sky-400/15 dark:text-sky-300',
  clay: 'bg-orange-100 text-orange-800 dark:bg-orange-400/15 dark:text-orange-300',
  plum: 'bg-fuchsia-100 text-fuchsia-800 dark:bg-fuchsia-400/15 dark:text-fuchsia-300',
  teal: 'bg-teal-100 text-teal-800 dark:bg-teal-400/15 dark:text-teal-300',
  stone: 'bg-neutral-200 text-neutral-700 dark:bg-neutral-700 dark:text-neutral-200',
}

const AVATAR_SIZES: Record<number, string> = {
  28: 'size-7 text-[12px]',
  32: 'size-8 text-[13px]',
  36: 'size-9 text-sm',
  40: 'size-10 text-[15px]',
  44: 'size-11 text-base',
  48: 'size-12 text-[17px]',
  56: 'size-14 text-xl',
  64: 'size-16 text-[22px]',
}

export function Avatar({
  name,
  tone,
  size = 40,
  className = '',
  src,
}: {
  name: string
  tone: SparkTone
  size?: number
  className?: string
  /** Optional picture; falls back to the name initial if it fails to load. */
  src?: string
}) {
  const [failed, setFailed] = useState(false)
  const sizeClass = AVATAR_SIZES[size] ?? 'size-10 text-[15px]'

  if (src && !failed) {
    return (
      <img
        src={src}
        alt=""
        aria-hidden="true"
        referrerPolicy="no-referrer"
        onError={() => setFailed(true)}
        className={cn('inline-flex shrink-0 rounded-full object-cover select-none', sizeClass, className)}
      />
    )
  }

  return (
    <span
      aria-hidden="true"
      className={cn(
        'inline-flex shrink-0 items-center justify-center rounded-full font-medium tracking-[-0.01em] select-none',
        AVATAR_TONES[tone],
        sizeClass,
        className,
      )}
    >
      {name.slice(0, 1)}
    </span>
  )
}

/* -------------------------------------------------------------------------- */
/*  Form controls                                                             */
/* -------------------------------------------------------------------------- */

export function TextField({
  label,
  hint,
  error,
  leading,
  trailing,
  labelAccessory,
  containerClassName = '',
  className = '',
  id,
  ...rest
}: {
  label: string
  hint?: string
  error?: string
  leading?: ReactNode
  trailing?: ReactNode
  labelAccessory?: ReactNode
  containerClassName?: string
} & InputHTMLAttributes<HTMLInputElement>) {
  const generatedId = useId()
  const inputId = id ?? generatedId
  const messageId = `${inputId}-message`
  return (
    <div className={cn('flex min-w-0 flex-col gap-2', containerClassName)}>
      <div className="flex items-center justify-between gap-2">
        <Label htmlFor={inputId}>{label}</Label>
        {labelAccessory}
      </div>
      <div className="relative">
        {leading && (
          <span className="pointer-events-none absolute inset-y-0 start-0 flex w-9 items-center justify-center text-muted-foreground [&_svg]:size-4">
            {leading}
          </span>
        )}
        <Input
          id={inputId}
          aria-invalid={error ? true : undefined}
          aria-describedby={error || hint ? messageId : undefined}
          className={cn(leading && 'ps-9', trailing && 'pe-9', className)}
          {...rest}
        />
        {trailing && (
          <span className="absolute inset-y-0 end-1 flex items-center">{trailing}</span>
        )}
      </div>
      {(error || hint) && (
        <p
          id={messageId}
          role={error ? 'alert' : undefined}
          className={cn(
            'm-0 text-[13px] leading-5',
            error ? 'text-destructive' : 'text-muted-foreground',
          )}
        >
          {error || hint}
        </p>
      )}
    </div>
  )
}

export function PasswordToggle({
  shown,
  onToggle,
}: {
  shown: boolean
  onToggle: () => void
}) {
  const { t } = useI18n()
  return (
    <button
      type="button"
      aria-label={shown ? t('password.hide') : t('password.show')}
      aria-pressed={shown}
      onClick={onToggle}
      className="inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground outline-none transition-colors hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-4"
    >
      {shown ? <EyeOff aria-hidden="true" /> : <Eye aria-hidden="true" />}
    </button>
  )
}

/* -------------------------------------------------------------------------- */
/*  Switch（基于 Radix，保留 checked / onChange 接口）                        */
/* -------------------------------------------------------------------------- */

export function Switch({
  checked,
  onChange,
  label,
  disabled = false,
}: {
  checked: boolean
  onChange: (next: boolean) => void
  label: string
  disabled?: boolean
}) {
  return (
    <RadixSwitch
      checked={checked}
      onCheckedChange={onChange}
      aria-label={label}
      disabled={disabled}
    />
  )
}
