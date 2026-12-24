import { useCallback, useEffect, useRef, useState } from 'react'
import type { ReactNode } from 'react'
import { Navigate, useLocation, useNavigate } from 'react-router-dom'
import { MotionConfig } from 'motion/react'
import type { ToastFn, View } from './lib/types'
import { uid } from './lib/format'
import { useI18n } from './lib/i18n'
import { parseView, useTheme } from './lib/hooks'
import { useWorkspace } from './lib/useWorkspace'
import type { AuthInput } from './lib/useWorkspace'
import { AppShell } from './components/AppShell'
import { ToastViewport } from './components/Toast'
import type { ToastItem } from './components/Toast'
import { Spinner } from './components/ui'
import { AuthPage } from './pages/AuthPage'
import { TodayPage } from './pages/TodayPage'
import { SparksPage } from './pages/SparksPage'
import { SchedulesPage } from './pages/SchedulesPage'
import { HistoryPage } from './pages/HistoryPage'
import { SettingsPage } from './pages/SettingsPage'
import { DouyinAccountPage } from './pages/DouyinAccountPage'
import { CoverPage } from './pages/CoverPage'
import { AdminApp } from './admin/AdminApp'

export default function App() {
  const { locale } = useI18n()
  const { pathname, hash } = useLocation()
  const navigate = useNavigate()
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

  const toast = useCallback<ToastFn>(
    (title, options) => {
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
    },
    [],
  )

  const workspace = useWorkspace(locale, {
    onError: (message) => toast(message, { tone: 'error' }),
  })
  const { state } = workspace
  const view: View = parseView(pathname)
  const { theme, preference, toggleTheme, setTheme } = useTheme()

  useEffect(() => {
    const currentTimers = timers.current
    return () => {
      currentTimers.forEach((timer) => window.clearTimeout(timer))
      currentTimers.clear()
    }
  }, [])

  useEffect(() => {
    // Hash links scroll to their own section inside the page instead.
    if (hash) return
    window.scrollTo({ top: 0, behavior: 'auto' })
  }, [pathname, hash])

  const handleLogin = async (input: AuthInput) => {
    await workspace.login(input)
    if (pathname !== '/today') navigate('/today')
  }

  const handleLogout = async () => {
    await workspace.logout()
    if (pathname !== '/today') navigate('/today')
  }

  const handleDeleteAccount = async (password: string) => {
    await workspace.deleteAccount(password)
    if (pathname !== '/today') navigate('/today')
  }

  // The admin console has its own cookie and never reads the user workspace.
  if (pathname === '/admin' || pathname.startsWith('/admin/')) {
    return (
      <MotionConfig reducedMotion="user">
        <AdminApp />
      </MotionConfig>
    )
  }

  if (workspace.loading) {
    return (
      <>
        <main
          className="flex min-h-dvh items-center justify-center bg-background"
          aria-busy="true"
        >
          <Spinner className="size-5 text-muted-foreground" />
        </main>
        <ToastViewport toasts={toasts} onDismiss={dismissToast} />
      </>
    )
  }

  // The root path is a public cover page; it never redirects into the app shell.
  if (pathname === '/') {
    return (
      <MotionConfig reducedMotion="user">
        <CoverPage
          signedIn={Boolean(state.user)}
          hasDouyin={Boolean(state.douyin)}
          theme={theme}
          onToggleTheme={toggleTheme}
        />
        <ToastViewport toasts={toasts} onDismiss={dismissToast} />
      </MotionConfig>
    )
  }

  if (state.user && state.douyin && pathname !== `/${view}`) {
    return <Navigate to={`/${view}`} replace />
  }

  // Without a Douyin account, only the account page (where it can be connected)
  // and settings are meaningful; everything else sends the user there. The
  // dashboard shell stays on screen, so disconnecting never leaves it.
  if (state.user && !state.douyin && view !== 'douyin' && view !== 'settings') {
    return <Navigate to="/douyin" replace />
  }

  let content: ReactNode

  if (!state.user) {
    content = (
      <AuthPage
        onLogin={handleLogin}
        theme={theme}
        onToggleTheme={toggleTheme}
      />
    )
  } else {
    let page: ReactNode
    switch (view) {
      case 'sparks':
        page = (
          <SparksPage
            state={state}
            toggleSchedule={workspace.toggleSchedule}
            saveSchedule={workspace.saveSchedule}
            addSpark={workspace.addSpark}
            toast={toast}
          />
        )
        break
      case 'schedules':
        page = (
          <SchedulesPage
            state={state}
            toggleSchedule={workspace.toggleSchedule}
            saveSchedule={workspace.saveSchedule}
            addSpark={workspace.addSpark}
            toast={toast}
          />
        )
        break
      case 'history':
        page = (
          <HistoryPage
            state={state}
            retryDelivery={workspace.retryDelivery}
            toast={toast}
          />
        )
        break
      case 'douyin':
        page = (
          <DouyinAccountPage
            state={state}
            connectDouyin={workspace.connectDouyin}
            disconnectDouyin={workspace.disconnectDouyin}
            toast={toast}
          />
        )
        break
      case 'settings':
        page = (
          <SettingsPage
            state={state}
            theme={preference}
            onSetTheme={setTheme}
            updateUser={workspace.updateUser}
            setPref={workspace.setPref}
            logout={handleLogout}
            changePassword={workspace.changePassword}
            deleteAccount={handleDeleteAccount}
            toast={toast}
          />
        )
        break
      case 'today':
      default:
        page = (
          <TodayPage
            state={state}
            sendNow={workspace.sendNow}
            retryDelivery={workspace.retryDelivery}
            toast={toast}
          />
        )
    }

    content = (
      <AppShell
        view={view}
        user={state.user}
        douyin={state.douyin}
        theme={theme}
        onToggleTheme={toggleTheme}
        onLogout={handleLogout}
      >
        {page}
      </AppShell>
    )
  }

  return (
    <MotionConfig reducedMotion="user">
      {content}
      <ToastViewport toasts={toasts} onDismiss={dismissToast} />
    </MotionConfig>
  )
}
