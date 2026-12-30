import { useEffect, useId, useRef, useState } from 'react'
import type { KeyboardEvent, ReactNode } from 'react'
import { AnimatePresence, motion } from 'motion/react'
import { Check, ChevronDown } from 'lucide-react'
import { cn } from '../../lib/utils'

export interface DropdownOption<T extends string> {
  value: T
  label: string
  icon?: ReactNode
}

interface DropdownMenuProps<T extends string> {
  options: Array<DropdownOption<T>>
  value: T
  onSelect: (value: T) => void
  /** Visible label on the trigger button. */
  triggerLabel: ReactNode
  triggerIcon?: ReactNode
  ariaLabel: string
  triggerClassName?: string
  menuClassName?: string
  side?: 'top' | 'bottom'
  align?: 'start' | 'end'
}

/**
 * Click-to-open single-select dropdown. The trigger only toggles the menu;
 * choosing an option applies the value and closes it. Supports Escape,
 * outside click and arrow-key navigation between options.
 */
export function DropdownMenu<T extends string>({
  options,
  value,
  onSelect,
  triggerLabel,
  triggerIcon,
  ariaLabel,
  triggerClassName,
  menuClassName,
  side = 'bottom',
  align = 'end',
}: DropdownMenuProps<T>) {
  const [open, setOpen] = useState(false)
  const rootRef = useRef<HTMLDivElement>(null)
  const triggerRef = useRef<HTMLButtonElement>(null)
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([])
  const latest = useRef({ options, value })
  const menuId = useId()

  useEffect(() => {
    latest.current = { options, value }
  })

  const close = (restoreFocus = false) => {
    setOpen(false)
    if (restoreFocus) triggerRef.current?.focus()
  }

  useEffect(() => {
    if (!open) return
    const onPointerDown = (event: PointerEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false)
    }
    document.addEventListener('pointerdown', onPointerDown)
    return () => document.removeEventListener('pointerdown', onPointerDown)
  }, [open])

  useEffect(() => {
    if (!open) return
    const { options: currentOptions, value: currentValue } = latest.current
    const index = Math.max(
      0,
      currentOptions.findIndex((option) => option.value === currentValue),
    )
    itemRefs.current[index]?.focus()
  }, [open])

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!open) return
    if (event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      close(true)
      return
    }
    if (event.key === 'Tab') {
      setOpen(false)
      return
    }
    if (
      event.key !== 'ArrowDown' &&
      event.key !== 'ArrowUp' &&
      event.key !== 'Home' &&
      event.key !== 'End'
    ) {
      return
    }
    event.preventDefault()
    const items = itemRefs.current.filter((item): item is HTMLButtonElement => item !== null)
    if (items.length === 0) return
    const current = items.indexOf(document.activeElement as HTMLButtonElement)
    let next: number
    if (event.key === 'ArrowDown') next = (current + 1) % items.length
    else if (event.key === 'ArrowUp') next = (current - 1 + items.length) % items.length
    else if (event.key === 'Home') next = 0
    else next = items.length - 1
    items[next]?.focus()
  }

  return (
    <div ref={rootRef} className="relative" onKeyDown={onKeyDown}>
      <button
        ref={triggerRef}
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        aria-label={ariaLabel}
        onClick={() => setOpen((current) => !current)}
        className={triggerClassName}
      >
        {triggerIcon}
        <span>{triggerLabel}</span>
        <ChevronDown
          className={cn(
            'ml-auto transition-transform duration-150',
            open && 'rotate-180',
          )}
          aria-hidden="true"
        />
      </button>
      <AnimatePresence>
        {open && (
          <motion.div
            id={menuId}
            role="menu"
            aria-label={ariaLabel}
            initial={{ opacity: 0, y: side === 'bottom' ? -4 : 4, scale: 0.98 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: side === 'bottom' ? -4 : 4, scale: 0.98 }}
            transition={{ duration: 0.14, ease: [0.16, 1, 0.3, 1] }}
            className={cn(
              'absolute z-50 min-w-[168px] rounded-lg border border-border bg-popover p-1 text-popover-foreground shadow-lg outline-none',
              side === 'bottom' ? 'top-full mt-1.5' : 'bottom-full mb-1.5',
              align === 'end' ? 'right-0' : 'left-0',
              menuClassName,
            )}
          >
            {options.map((option, index) => {
              const selected = option.value === value
              return (
                <button
                  key={option.value}
                  ref={(element) => {
                    itemRefs.current[index] = element
                  }}
                  type="button"
                  role="menuitemradio"
                  aria-checked={selected}
                  tabIndex={-1}
                  onClick={() => {
                    onSelect(option.value)
                    close(true)
                  }}
                  className={cn(
                    'flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-left text-[13px] font-medium outline-none transition-colors [&_svg]:size-4 [&_svg]:shrink-0',
                    selected
                      ? 'bg-accent text-foreground'
                      : 'text-secondary-foreground hover:bg-accent hover:text-foreground',
                  )}
                >
                  {option.icon}
                  <span className="flex-1">{option.label}</span>
                  {selected && (
                    <Check className="text-brand-strong" aria-hidden="true" />
                  )}
                </button>
              )
            })}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  )
}
