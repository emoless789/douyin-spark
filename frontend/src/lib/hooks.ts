import { useEffect, useState } from 'react'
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

function systemTheme(): Theme {
  return typeof window.matchMedia === 'function' && window.matchMedia(DARK_QUERY).matches
    ? 'dark'
    : 'light'
}

function readStoredPreference(): ThemePreference {
  try {
    const stored = window.localStorage.getItem('theme')
    return stored === 'light' || stored === 'dark' || stored === 'system' ? stored : 'system'
  } catch {
    return 'system'
  }
}

export function useTheme() {
  const [preference, setPreference] = useState<ThemePreference>(readStoredPreference)
  const [system, setSystem] = useState<Theme>(systemTheme)
  const theme: Theme = preference === 'system' ? system : preference

  // Track OS light/dark changes live so "system" mode follows the OS immediately.
  useEffect(() => {
    if (typeof window.matchMedia !== 'function') return
    const media = window.matchMedia(DARK_QUERY)
    const onChange = () => setSystem(media.matches ? 'dark' : 'light')
    onChange()
    media.addEventListener('change', onChange)
    return () => media.removeEventListener('change', onChange)
  }, [])

  // Apply the resolved theme to the document.
  useEffect(() => {
    const root = document.documentElement
    root.classList.toggle('dark', theme === 'dark')
    root.classList.toggle('light', theme !== 'dark')
    root.style.colorScheme = theme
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

export const VIEWS: View[] = ['today', 'sparks', 'schedules', 'history', 'douyin', 'settings']

export function parseView(pathname: string): View {
  const segment = pathname.split('/').filter(Boolean)[0]
  return VIEWS.includes(segment as View) ? (segment as View) : 'today'
}
