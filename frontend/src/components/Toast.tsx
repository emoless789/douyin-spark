import { CircleAlert, CircleCheck, Info, X } from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import { useI18n } from '../lib/i18n'
import { EASE_IN, SPRING_POP } from '../lib/motion'

export interface ToastItem {
  id: string
  title: string
  description?: string
  tone?: 'success' | 'error' | 'info'
}

export function ToastViewport({
  toasts,
  onDismiss,
}: {
  toasts: ToastItem[]
  onDismiss: (id: string) => void
}) {
  const { t } = useI18n()
  return (
    <div
      aria-live="polite"
      aria-atomic="false"
      className="pointer-events-none fixed bottom-[max(1rem,env(safe-area-inset-bottom))] right-[max(1rem,env(safe-area-inset-right))] z-[100] flex w-[min(360px,calc(100vw-2rem))] flex-col gap-2"
    >
      <AnimatePresence initial={false}>
        {toasts.map((item) => {
        const tone = item.tone ?? 'success'
        const Icon = tone === 'error' ? CircleAlert : tone === 'info' ? Info : CircleCheck
        const iconColor =
          tone === 'error'
            ? 'text-destructive'
            : tone === 'info'
              ? 'text-muted-foreground'
              : 'text-success'
        return (
          <motion.div
            key={item.id}
            layout
            role="status"
            className="pointer-events-auto relative overflow-hidden rounded-xl bg-popover text-foreground shadow-lg"
            initial={{ opacity: 0, y: 18, scale: 0.95 }}
            animate={{ opacity: 1, y: 0, scale: 1, transition: SPRING_POP }}
            exit={{
              opacity: 0,
              x: 28,
              scale: 0.96,
              transition: { duration: 0.2, ease: EASE_IN },
            }}
          >
            <div className="flex items-start gap-2.5 py-3 pe-2 ps-3">
              <span className={`mt-0.5 flex shrink-0 ${iconColor}`}>
                <Icon className="size-4" aria-hidden="true" />
              </span>
              <div className="min-w-0 flex-1">
                <p className="m-0 text-sm font-medium text-foreground">{item.title}</p>
                {item.description && (
                  <p className="m-0 mt-0.5 text-[13px] leading-5 text-secondary-foreground">
                    {item.description}
                  </p>
                )}
              </div>
              <button
                type="button"
                aria-label={t('toast.dismiss')}
                onClick={() => onDismiss(item.id)}
                className="inline-flex size-6 shrink-0 cursor-pointer items-center justify-center rounded-sm text-muted-foreground transition-colors hover:bg-accent outline-none focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-3.5"
              >
                <X aria-hidden="true" />
              </button>
            </div>
            <span
              className="absolute inset-x-0 bottom-0 h-0.5 origin-left animate-toast-progress bg-linear-to-r from-brand-emerald to-brand-teal"
              style={{ animationDuration: '3800ms' }}
              aria-hidden="true"
            />
          </motion.div>
        )
        })}
      </AnimatePresence>
    </div>
  )
}
