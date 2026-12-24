import type { HTMLAttributes, ReactNode } from 'react'
import { cn } from '../../lib/utils'

export type BadgeTone = 'neutral' | 'brand' | 'success' | 'warning' | 'danger' | 'info' | 'ember'

const BADGE_TONES: Record<BadgeTone, string> = {
  neutral: 'border-border bg-muted text-secondary-foreground',
  brand: 'border-brand-teal/25 bg-accent text-accent-foreground',
  success: 'border-success/20 bg-success/10 text-success',
  warning: 'border-warning/20 bg-warning/10 text-warning',
  danger: 'border-destructive/20 bg-destructive/10 text-destructive',
  info: 'border-info/20 bg-info/10 text-info',
  ember: 'border-ember/20 bg-ember/10 text-ember',
}

export function Badge({
  tone = 'neutral',
  dot = false,
  children,
  className = '',
  ...rest
}: {
  tone?: BadgeTone
  dot?: boolean
  children: ReactNode
} & HTMLAttributes<HTMLSpanElement>) {
  return (
    <span
      data-slot="badge"
      className={cn(
        'inline-flex w-fit shrink-0 items-center gap-1 rounded-full border px-1.5 py-px text-[11.5px] leading-4 font-medium whitespace-nowrap align-middle',
        BADGE_TONES[tone],
        className,
      )}
      {...rest}
    >
      {dot && <span className="size-1.5 shrink-0 rounded-full bg-current" aria-hidden="true" />}
      {children}
    </span>
  )
}

export function Separator({ className, ...props }: HTMLAttributes<HTMLDivElement>) {
  return (
    <div
      role="separator"
      className={cn('h-px w-full shrink-0 bg-border', className)}
      {...props}
    />
  )
}
