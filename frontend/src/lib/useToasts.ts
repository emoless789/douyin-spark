import { useCallback, useEffect, useRef, useState } from 'react'
import type { ToastItem } from '../components/Toast'
import { uid } from './format'
import type { ToastFn } from './types'

/** Toast queue shared by the dashboard and the admin console. Keeps the newest three, each shown for 3.8s. */
export function useToasts() {
  const [toasts, setToasts] = useState<ToastItem[]>([])
  const timers = useRef(new Map<string, number>())

  const dismissToast = useCallback((id: string) => {
    setToasts((current) => current.filter((item) => item.id !== id))
    const timer = timers.current.get(id)
    if (timer) {
      window.clearTimeout(timer)
      timers.current.delete(id)
    }
  }, [])

  const toast = useCallback<ToastFn>((title, options) => {
    const id = uid('toast')
    setToasts((current) => [
      ...current.slice(-2),
      { id, title, description: options?.description, tone: options?.tone },
    ])
    const timer = window.setTimeout(() => {
      setToasts((current) => current.filter((item) => item.id !== id))
      timers.current.delete(id)
    }, 3800)
    timers.current.set(id, timer)
  }, [])

  useEffect(() => {
    const pending = timers.current
    return () => {
      pending.forEach((timer) => window.clearTimeout(timer))
      pending.clear()
    }
  }, [])

  return { toasts, toast, dismissToast }
}
