import { useEffect, useRef, useState } from 'react'
import { animate, useReducedMotion } from 'motion/react'
import { EASE_OUT } from '../lib/motion'

/**
 * 数字滚动：值变化时用弹簧缓动从旧值过渡到新值。
 * 减少动态效果时直接显示最终值。
 */
export function AnimatedNumber({
  value,
  decimals = 0,
  suffix = '',
  className,
}: {
  value: number
  decimals?: number
  suffix?: string
  className?: string
}) {
  const reduce = useReducedMotion()
  const [display, setDisplay] = useState(value)
  const previous = useRef(value)

  useEffect(() => {
    const from = previous.current
    previous.current = value
    if (reduce || from === value) {
      setDisplay(value)
      return
    }
    const controls = animate(from, value, {
      duration: 0.75,
      ease: EASE_OUT,
      onUpdate: (latest) => setDisplay(latest),
    })
    return () => controls.stop()
  }, [value, reduce])

  const text = Number.isFinite(display)
    ? display.toLocaleString('en-US', {
        minimumFractionDigits: decimals,
        maximumFractionDigits: decimals,
      })
    : String(value)

  return (
    <span className={className}>
      {text}
      {suffix}
    </span>
  )
}
