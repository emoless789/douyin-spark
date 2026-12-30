import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { KeyboardEvent, PointerEvent as ReactPointerEvent } from 'react'
import { createPortal } from 'react-dom'
import { AnimatePresence, motion } from 'motion/react'
import { Clock3 } from 'lucide-react'
import { cn } from '../lib/utils'
import { useI18n } from '../lib/i18n'

const ITEM_HEIGHT = 36
/** 程序化滚动后忽略滚动事件的时间，避免与用户滚动互相打架。 */
const SYNC_WINDOW_MS = 420
const SNAP_DELAY_MS = 110
/** 鼠标滚轮累计多少像素才前进一步。 */
const WHEEL_THRESHOLD = 24
/** 滚轮两次步进之间的最小间隔，避免一次滚动跳过多项。 */
const WHEEL_LOCK_MS = 110
const PANEL_GAP = 8
const VIEWPORT_MARGIN = 8
const FALLBACK_PANEL = { width: 136, height: 196 }

const pad = (value: number) => String(value).padStart(2, '0')

function parseTime(value: string): { hour: number; minute: number } {
  const [rawHour = '', rawMinute = ''] = value.split(':')
  const hour = Number(rawHour)
  const minute = Number(rawMinute)
  return {
    hour: Number.isInteger(hour) ? Math.min(23, Math.max(0, hour)) : 0,
    minute: Number.isInteger(minute) ? Math.min(59, Math.max(0, minute)) : 0,
  }
}

interface WheelOption {
  key: string
  label: string
}

const HOUR_OPTIONS: WheelOption[] = Array.from({ length: 24 }, (_, hour) => ({
  key: String(hour),
  label: pad(hour),
}))
const MINUTE_OPTIONS: WheelOption[] = Array.from({ length: 60 }, (_, minute) => ({
  key: String(minute),
  label: pad(minute),
}))

function WheelColumn({
  options,
  value,
  onSelect,
  ariaLabel,
  className,
}: {
  options: WheelOption[]
  value: string
  onSelect: (key: string) => void
  ariaLabel: string
  className?: string
}) {
  const found = options.findIndex((option) => option.key === value)
  const selectedIndex = found >= 0 ? found : 0
  const colRef = useRef<HTMLDivElement>(null)
  const syncing = useRef(false)
  const syncTimer = useRef<number | undefined>(undefined)
  const snapTimer = useRef<number | undefined>(undefined)
  const wheelAccum = useRef(0)
  const wheelLock = useRef(0)
  const wheelHandlerRef = useRef<(event: WheelEvent) => void>(() => {})
  const dragging = useRef(false)
  const dragPointerId = useRef<number | null>(null)
  const dragStartY = useRef(0)
  const dragStartTop = useRef(0)
  const dragMoved = useRef(false)
  const suppressClick = useRef(false)
  const lastTouchAt = useRef(0)
  const latest = useRef({ selectedIndex, onSelect })
  useEffect(() => {
    latest.current = { selectedIndex, onSelect }
  })

  const scrollToIndex = useCallback((index: number) => {
    const el = colRef.current
    if (!el) return
    syncing.current = true
    window.clearTimeout(syncTimer.current)
    el.scrollTo({ top: index * ITEM_HEIGHT, behavior: 'smooth' })
    syncTimer.current = window.setTimeout(() => {
      syncing.current = false
    }, SYNC_WINDOW_MS)
  }, [])

  // 首次挂载时直接定位到当前值（不做动画）。
  useEffect(() => {
    const el = colRef.current
    if (!el) return
    el.scrollTop = latest.current.selectedIndex * ITEM_HEIGHT
    return () => {
      window.clearTimeout(syncTimer.current)
      window.clearTimeout(snapTimer.current)
    }
  }, [])

  // 值由外部改变时同步滚动位置。
  useEffect(() => {
    const el = colRef.current
    if (!el) return
    if (Math.round(el.scrollTop / ITEM_HEIGHT) === selectedIndex) return
    scrollToIndex(selectedIndex)
  }, [selectedIndex, scrollToIndex])

  const beginUserScroll = () => {
    syncing.current = false
    window.clearTimeout(syncTimer.current)
  }

  const commitScroll = () => {
    const el = colRef.current
    if (!el) return
    const index = Math.min(options.length - 1, Math.max(0, Math.round(el.scrollTop / ITEM_HEIGHT)))
    scrollToIndex(index)
    if (index !== latest.current.selectedIndex) {
      latest.current.onSelect(options[index].key)
    }
  }

  const handleScroll = () => {
    if (syncing.current || dragging.current) return
    window.clearTimeout(snapTimer.current)
    snapTimer.current = window.setTimeout(commitScroll, SNAP_DELAY_MS)
  }

  // 鼠标按住拖动滚动（触屏交给浏览器原生滚动）。
  const handlePointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    // 触屏 / 触摸板轻点后会补发一次模拟鼠标事件，忽略它们。
    if (event.pointerType === 'touch' || performance.now() - lastTouchAt.current < 600) return
    if (event.button !== 0) return
    const el = colRef.current
    if (!el) return
    beginUserScroll()
    window.clearTimeout(snapTimer.current)
    dragging.current = true
    dragPointerId.current = event.pointerId
    dragStartY.current = event.clientY
    dragStartTop.current = el.scrollTop
    dragMoved.current = false
    suppressClick.current = false
    // 拖动期间关掉吸附，避免每一帧都被弹回最近的选项。
    el.style.scrollSnapType = 'none'
  }

  const handlePointerMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (!dragging.current || event.pointerId !== dragPointerId.current) return
    const el = colRef.current
    if (!el) return
    const deltaY = event.clientY - dragStartY.current
    if (!dragMoved.current) {
      if (Math.abs(deltaY) < 3) return
      dragMoved.current = true
      el.setPointerCapture(event.pointerId)
    }
    event.preventDefault()
    el.scrollTop = dragStartTop.current - deltaY
  }

  const endDrag = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (!dragging.current || event.pointerId !== dragPointerId.current) return
    const el = colRef.current
    dragging.current = false
    dragPointerId.current = null
    if (el?.hasPointerCapture(event.pointerId)) {
      el.releasePointerCapture(event.pointerId)
    }
    if (el) el.style.scrollSnapType = ''
    if (dragMoved.current) {
      suppressClick.current = true
      dragMoved.current = false
      commitScroll()
    }
  }
  const endDragRef = useRef(endDrag)
  useEffect(() => {
    endDragRef.current = endDrag
  })
  // pointerup 可能落在列外，挂到 window 上保证拖动能正常结束。
  useEffect(() => {
    const listener = (event: Event) => endDragRef.current(event as unknown as ReactPointerEvent<HTMLDivElement>)
    window.addEventListener('pointerup', listener)
    window.addEventListener('pointercancel', listener)
    return () => {
      window.removeEventListener('pointerup', listener)
      window.removeEventListener('pointercancel', listener)
    }
  }, [])

  const pick = (rawIndex: number) => {
    const index = Math.min(options.length - 1, Math.max(0, rawIndex))
    const option = options[index]
    if (!option) return
    if (index !== latest.current.selectedIndex) {
      latest.current.onSelect(option.key)
    }
    scrollToIndex(index)
  }

  const handleWheel = (event: WheelEvent) => {
    const unit =
      event.deltaMode === 1 ? ITEM_HEIGHT : event.deltaMode === 2 ? ITEM_HEIGHT * 5 : 1
    const delta = event.deltaY * unit
    if (!delta) return
    event.preventDefault()
    beginUserScroll()
    const now = performance.now()
    if (now < wheelLock.current) return
    if (wheelAccum.current !== 0 && Math.sign(wheelAccum.current) !== Math.sign(delta)) {
      wheelAccum.current = 0
    }
    wheelAccum.current += delta
    if (Math.abs(wheelAccum.current) < WHEEL_THRESHOLD) return
    const direction = wheelAccum.current > 0 ? 1 : -1
    wheelAccum.current = 0
    wheelLock.current = now + WHEEL_LOCK_MS
    pick(latest.current.selectedIndex + direction)
  }
  useEffect(() => {
    wheelHandlerRef.current = handleWheel
  })

  // 原生监听 wheel 才能 preventDefault，让滚轮一格只走一项。
  useEffect(() => {
    const el = colRef.current
    if (!el) return
    const listener = (event: WheelEvent) => wheelHandlerRef.current(event)
    el.addEventListener('wheel', listener, { passive: false })
    return () => el.removeEventListener('wheel', listener)
  }, [])

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return
    event.preventDefault()
    const delta = event.key === 'ArrowDown' ? 1 : -1
    pick(selectedIndex + delta)
  }

  return (
    <div
      ref={colRef}
      role="listbox"
      aria-label={ariaLabel}
      tabIndex={0}
      onScroll={handleScroll}
      onTouchStart={() => {
        lastTouchAt.current = performance.now()
        beginUserScroll()
      }}
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={endDrag}
      onPointerCancel={endDrag}
      onKeyDown={handleKeyDown}
      className={cn(
        'relative z-1 h-[180px] cursor-grab snap-y snap-mandatory overflow-y-auto py-[72px] outline-none select-none active:cursor-grabbing',
        '[scrollbar-width:none] [&::-webkit-scrollbar]:hidden',
        '[mask-image:linear-gradient(to_bottom,transparent_0%,#000_30%,#000_70%,transparent_100%)]',
        'focus-visible:rounded-lg focus-visible:ring-2 focus-visible:ring-ring/35',
        className,
      )}
    >
      {options.map((option, index) => {
        const active = index === selectedIndex
        return (
          <div
            key={option.key}
            role="option"
            aria-selected={active}
            onClick={() => {
              if (suppressClick.current) {
                suppressClick.current = false
                return
              }
              pick(index)
            }}
            className={cn(
              'flex h-9 shrink-0 cursor-pointer snap-center snap-always items-center justify-center px-2 tabular-nums transition-colors',
              active
                ? 'text-[16px] font-semibold text-foreground'
                : 'text-[14px] text-muted-foreground hover:text-secondary-foreground',
            )}
          >
            {option.label}
          </div>
        )
      })}
    </div>
  )
}

/** 24 小时制双列滚轮时间选择（时 / 分），弹层锚定在选择按钮下方。 */
export function TimePicker({
  label,
  value,
  onChange,
  error,
}: {
  label: string
  value: string
  onChange: (next: string) => void
  error?: string
}) {
  const { t } = useI18n()
  const [open, setOpen] = useState(false)
  const triggerRef = useRef<HTMLButtonElement>(null)
  const panelRef = useRef<HTMLDivElement>(null)
  const [pos, setPos] = useState<{ top: number; left: number } | null>(null)

  const { hour, minute } = parseTime(value)
  const display = `${pad(hour)}:${pad(minute)}`

  const updatePosition = useCallback(() => {
    const trigger = triggerRef.current
    if (!trigger) return
    const rect = trigger.getBoundingClientRect()
    const panelW = panelRef.current?.offsetWidth ?? FALLBACK_PANEL.width
    const panelH = panelRef.current?.offsetHeight ?? FALLBACK_PANEL.height
    const spaceBelow = window.innerHeight - rect.bottom - PANEL_GAP - VIEWPORT_MARGIN
    const spaceAbove = rect.top - PANEL_GAP - VIEWPORT_MARGIN
    const placeAbove = spaceBelow < panelH && spaceAbove > spaceBelow
    const top = placeAbove ? rect.top - panelH - PANEL_GAP : rect.bottom + PANEL_GAP
    const left = Math.min(
      Math.max(VIEWPORT_MARGIN, rect.left),
      window.innerWidth - panelW - VIEWPORT_MARGIN,
    )
    setPos((prev) =>
      prev && Math.abs(prev.top - top) < 0.5 && Math.abs(prev.left - left) < 0.5
        ? prev
        : { top, left },
    )
  }, [])

  useLayoutEffect(() => {
    if (open) updatePosition()
  }, [open, updatePosition])

  useEffect(() => {
    if (!open) return
    const handlePointerDown = (event: PointerEvent) => {
      const target = event.target as Node
      if (triggerRef.current?.contains(target)) return
      if (panelRef.current?.contains(target)) return
      setOpen(false)
    }
    const handleKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key !== 'Escape') return
      // 捕获阶段拦下 Esc，避免连同外层弹窗一起关闭。
      event.stopPropagation()
      setOpen(false)
      triggerRef.current?.focus()
    }
    const handleScroll = (event: Event) => {
      if (panelRef.current?.contains(event.target as Node)) return
      updatePosition()
    }
    document.addEventListener('pointerdown', handlePointerDown, true)
    document.addEventListener('keydown', handleKeyDown, true)
    window.addEventListener('resize', updatePosition)
    window.addEventListener('scroll', handleScroll, true)
    return () => {
      document.removeEventListener('pointerdown', handlePointerDown, true)
      document.removeEventListener('keydown', handleKeyDown, true)
      window.removeEventListener('resize', updatePosition)
      window.removeEventListener('scroll', handleScroll, true)
    }
  }, [open, updatePosition])

  const applyTime = (next: string) => {
    if (next !== value) onChange(next)
  }

  return (
    <div className="flex flex-col gap-1.5">
      <span className="text-[13px] leading-none font-medium text-foreground">{label}</span>
      <button
        ref={triggerRef}
        type="button"
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => setOpen((prev) => !prev)}
        className={cn(
          'inline-flex h-9 w-fit items-center gap-2 rounded-lg border bg-card px-3 text-sm font-medium tabular-nums text-foreground shadow-xs transition-[border-color,box-shadow] duration-150 outline-none dark:bg-input/30',
          open
            ? 'border-ring ring-2 ring-ring/35'
            : 'border-input hover:border-ring/60 focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/35',
          error && !open && 'border-destructive ring-[3px] ring-destructive/20',
        )}
      >
        <Clock3 className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
        <span>{display}</span>
      </button>
      {error && (
        <p role="alert" className="m-0 text-[13px] text-destructive">
          {error}
        </p>
      )}

      {createPortal(
        <AnimatePresence>
          {open && (
            <motion.div
              ref={panelRef}
              role="dialog"
              aria-label={label}
              style={{ top: pos?.top ?? -9999, left: pos?.left ?? -9999 }}
              initial={{ opacity: 0, y: -4, scale: 0.97 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: -4, scale: 0.97 }}
              transition={{ duration: 0.16, ease: 'easeOut' }}
              className="fixed z-[100] rounded-xl border border-border bg-popover p-2 text-popover-foreground shadow-[0_16px_40px_-12px_rgba(0,0,0,0.55)]"
            >
              <div className="relative flex items-center justify-center gap-1">
                <div
                  aria-hidden="true"
                  className="pointer-events-none absolute inset-x-0 top-[72px] h-9 rounded-lg bg-foreground/[0.06]"
                />
                <WheelColumn
                  options={HOUR_OPTIONS}
                  value={String(hour)}
                  onSelect={(key) => applyTime(`${pad(Number(key))}:${pad(minute)}`)}
                  ariaLabel={t('time.hourAria')}
                  className="w-[60px]"
                />
                <span
                  aria-hidden="true"
                  className="relative z-1 w-3 text-center text-[15px] font-semibold text-muted-foreground"
                >
                  :
                </span>
                <WheelColumn
                  options={MINUTE_OPTIONS}
                  value={String(minute)}
                  onSelect={(key) => applyTime(`${pad(hour)}:${pad(Number(key))}`)}
                  ariaLabel={t('time.minuteAria')}
                  className="w-[60px]"
                />
              </div>
            </motion.div>
          )}
        </AnimatePresence>,
        document.body,
      )}
    </div>
  )
}
