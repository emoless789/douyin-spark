import type { ReactNode } from 'react'
import { motion } from 'motion/react'
import { Card } from '../components/ui'
import { AnimatedNumber } from '../components/AnimatedNumber'
import { useI18n } from '../lib/i18n'
export function StatTile({
  label,
  value,
  hint,
}: {
  label: string
  value: ReactNode
  hint?: ReactNode
}) {
  return (
    <motion.div
      whileHover={{ y: -3 }}
      transition={{ type: 'spring', duration: 0.32, bounce: 0.22 }}
      className="h-full"
    >
      <Card className="h-full p-4">
        <div className="text-[12.5px] text-muted-foreground">{label}</div>
        <div className="mt-2 text-[26px] leading-none font-semibold tracking-tight text-foreground tabular-nums">
          {typeof value === 'number' ? <AnimatedNumber value={value} /> : value}
        </div>
        {hint && <div className="mt-2 text-[12.5px] text-muted-foreground">{hint}</div>}
      </Card>
    </motion.div>
  )
}

export function SectionTitle({ children, aside }: { children: ReactNode; aside?: ReactNode }) {
  return (
    <div className="mb-2 flex flex-wrap items-end justify-between gap-2">
      <h2 className="m-0 text-[13.5px] font-semibold tracking-tight text-foreground">{children}</h2>
      {aside && <div className="text-[12.5px] text-muted-foreground">{aside}</div>}
    </div>
  )
}

export function ErrorLine({ message }: { message: string }) {
  if (!message) return null
  return (
    <p role="alert" className="m-0 rounded-lg border border-destructive/20 bg-destructive/10 px-3 py-2 text-[13px] text-destructive">
      {message}
    </p>
  )
}

export function Pager({
  page,
  pageSize,
  total,
  onPage,
}: {
  page: number
  pageSize: number
  total: number
  onPage: (next: number) => void
}) {
  const { t } = useI18n()
  const pages = Math.max(1, Math.ceil(total / pageSize))
  return (
    <div className="flex items-center justify-between gap-3 px-4 py-3 text-[13px] text-muted-foreground">
      <span>{t('admin.pager.summary', { total, page, pages })}</span>
      <div className="flex gap-2">
        <button
          type="button"
          disabled={page <= 1}
          onClick={() => onPage(page - 1)}
          className="h-7 cursor-pointer rounded-md border border-border bg-card px-2.5 text-foreground disabled:cursor-not-allowed disabled:opacity-50"
        >
          {t('admin.pager.prev')}
        </button>
        <button
          type="button"
          disabled={page >= pages}
          onClick={() => onPage(page + 1)}
          className="h-7 cursor-pointer rounded-md border border-border bg-card px-2.5 text-foreground disabled:cursor-not-allowed disabled:opacity-50"
        >
          {t('admin.pager.next')}
        </button>
      </div>
    </div>
  )
}
