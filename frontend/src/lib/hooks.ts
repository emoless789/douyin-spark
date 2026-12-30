import { useEffect, useRef, useState } from 'react'
import type { View } from './types'

export function useNow(intervalMs = 1000): number {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), intervalMs)
    return () => window.clearInterval(timer)
  }, [intervalMs])
  return now
}

export type Theme = 'light' | 'dark'
export type ThemePreference = Theme | 'system'

const DARK_QUERY = '(prefers-color-scheme: dark)'
// Safety net for OS/browser combinations that switch the system color mode
// without delivering a live `change` event on the media query (for example a
// scheduled dark mode or a third-party theme tool). Reading the query twice a
// second costs nothing and never re-renders unless the result actually changed.
const SYSTEM_THEME_POLL_MS = 500

function darkMedia(): MediaQueryList | null {
  return typeof window !== 'undefined' && typeof window.matchMedia === 'function'
    ? window.matchMedia(DARK_QUERY)
    : null
}

function systemTheme(): Theme {
  return darkMedia()?.matches ? 'dark' : 'light'
}

function readStoredPreference(): ThemePreference {
  try {
    const stored = window.localStorage.getItem('theme')
    return stored === 'light' || stored === 'dark' || stored === 'system' ? stored : 'system'
  } catch {
    return 'system'
  }
}

function applyDocumentTheme(theme: Theme) {
  const root = document.documentElement
  root.classList.toggle('dark', theme === 'dark')
  root.classList.toggle('light', theme !== 'dark')
  root.style.colorScheme = theme
}

export function useTheme() {
  const [preference, setPreference] = useState<ThemePreference>(readStoredPreference)
  const [system, setSystem] = useState<Theme>(systemTheme)
  const systemRef = useRef<Theme>(system)
  const theme: Theme = preference === 'system' ? system : preference

  // Follow the OS light/dark setting in real time: the media-query `change`
  // event is the primary path, with focus/visibility re-checks and a light poll
  // as fallbacks so the page never lags behind the system color mode.
  useEffect(() => {
    const sync = () => {
      const next = systemTheme()
      if (systemRef.current === next) return
      systemRef.current = next
      setSystem(next)
    }
    sync()

    const media = darkMedia()
    const onMediaChange = () => sync()
    media?.addEventListener('change', onMediaChange)

    window.addEventListener('focus', sync)
    window.addEventListener('pageshow', sync)
    document.addEventListener('visibilitychange', sync)
    const timer = window.setInterval(sync, SYSTEM_THEME_POLL_MS)

    return () => {
      media?.removeEventListener('change', onMediaChange)
      window.removeEventListener('focus', sync)
      window.removeEventListener('pageshow', sync)
      document.removeEventListener('visibilitychange', sync)
      window.clearInterval(timer)
    }
  }, [])

  // Keep other open tabs in step when the appearance is changed in one of them.
  useEffect(() => {
    const onStorage = (event: StorageEvent) => {
      if (event.key !== null && event.key !== 'theme') return
      setPreference(readStoredPreference())
    }
    window.addEventListener('storage', onStorage)
    return () => window.removeEventListener('storage', onStorage)
  }, [])

  // Apply the resolved theme to the document.
  useEffect(() => {
    applyDocumentTheme(theme)
  }, [theme])

  const chooseTheme = (next: ThemePreference) => {
    setPreference(next)
    try {
      window.localStorage.setItem('theme', next)
    } catch {
      // Ignore storage failures; the chosen preference still applies for this session.
    }
  }

  const toggleTheme = () => chooseTheme(theme === 'dark' ? 'light' : 'dark')
  return { theme, preference, toggleTheme, setTheme: chooseTheme }
}

export const VIEWS: View[] = ['today', 'sparks', 'history', 'douyin', 'settings']

export function parseView(pathname: string): View {
  const segment = pathname.split('/').filter(Boolean)[0]
  return VIEWS.includes(segment as View) ? (segment as View) : 'today'
}
