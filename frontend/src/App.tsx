import { useEffect } from 'react'
import type { ReactNode } from 'react'
import { Navigate, useLocation, useNavigate } from 'react-router-dom'
import { MotionConfig } from 'motion/react'
import type { View } from './lib/types'
import { useI18n } from './lib/i18n'
import { parseView, useTheme } from './lib/hooks'
import { useAppState } from './lib/useAppState'
import type { AuthInput } from './lib/useAppState'
import { AppShell } from './components/AppShell'
import { ToastViewport } from './components/Toast'
import { useToasts } from './lib/useToasts'
import { Spinner } from './components/ui'
import { AuthPage } from './pages/AuthPage'
import { TodayPage } from './pages/TodayPage'
import { SparksPage } from './pages/SparksPage'
import { HistoryPage } from './pages/HistoryPage'
import { SettingsPage } from './pages/SettingsPage'
import { DouyinAccountPage } from './pages/DouyinAccountPage'
import { CoverPage } from './pages/CoverPage'
import { AdminApp } from './admin/AdminApp'

export default function App() {
  const { locale, t } = useI18n()
  const { pathname, hash } = useLocation()
  const navigate = useNavigate()
  const { toasts, toast, dismissToast } = useToasts()

  const appState = useAppState(locale, {
    onError: (message) => toast(message, { tone: 'error' }),
  })
  const { state } = appState
  const view: View = parseView(pathname)
  const { theme, preference, toggleTheme, setTheme } = useTheme()

  useEffect(() => {
    // Hash links scroll to their own section inside the page instead.
    if (hash) return
    window.scrollTo({ top: 0, behavior: 'auto' })
  }, [pathname, hash])

  const handleLogin = async (input: AuthInput) => {
    await appState.login(input)
    navigate('/today', { replace: true })
  }

  const handleLogout = async () => {
    await appState.logout()
    navigate('/login', { replace: true })
  }

  const handleDeleteAccount = async (password: string) => {
    await appState.deleteAccount(password)
    navigate('/login', { replace: true })
  }

  const handleRequireDouyin = () => {
    toast(t('account.connectRequired'), {
      description: t('account.connectRequiredDesc'),
      tone: 'info',
    })
  }

  // The admin console has its own cookie and never reads the user appState.
  if (pathname === '/admin' || pathname.startsWith('/admin/')) {
    return (
      <MotionConfig reducedMotion="user">
        <AdminApp themePreference={preference} onSetTheme={setTheme} />
      </MotionConfig>
    )
  }

  if (appState.loading) {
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

  // Signed-out visitors are always sent to /login, whichever app page they
  // opened; /login is the only page that renders the auth form.
  if (!state.user) {
    if (pathname !== '/login') return <Navigate to="/login" replace />
    return (
      <MotionConfig reducedMotion="user">
        <AuthPage
          onLogin={handleLogin}
          onNotify={toast}
          theme={theme}
          onToggleTheme={toggleTheme}
        />
        <ToastViewport toasts={toasts} onDismiss={dismissToast} />
      </MotionConfig>
    )
  }

  // A signed-in user has no business on /login; send them into the app.
  if (pathname === '/login') {
    return <Navigate to={state.douyin ? '/today' : '/douyin'} replace />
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
  let page: ReactNode
  switch (view) {
    case 'sparks':
      page = (
        <SparksPage
          state={state}
          toggleSchedule={appState.toggleSchedule}
          toggleSchedules={appState.toggleSchedules}
          saveSchedule={appState.saveSchedule}
          saveSchedules={appState.saveSchedules}
          addSparks={appState.addSparks}
          sendNow={appState.sendNow}
          sendNowBatch={appState.sendNowBatch}
          deleteSparks={appState.deleteSparks}
          toast={toast}
        />
      )
      break
    case 'history':
      page = <HistoryPage state={state} />
      break
    case 'douyin':
      page = (
        <DouyinAccountPage
          state={state}
          connectDouyin={appState.connectDouyin}
          disconnectDouyin={appState.disconnectDouyin}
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
          updateUser={appState.updateUser}
          setPref={appState.setPref}
          logout={handleLogout}
          changePassword={appState.changePassword}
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
          sendNow={appState.sendNow}
          retryDelivery={appState.retryDelivery}
          toast={toast}
        />
      )
  }

  content = (
    <AppShell
      view={view}
      user={state.user}
      douyin={state.douyin}
      themePreference={preference}
      onSetTheme={setTheme}
      onLogout={handleLogout}
      onRequireDouyin={handleRequireDouyin}
    >
      {page}
    </AppShell>
  )

  return (
    <MotionConfig reducedMotion="user">
      {content}
      <ToastViewport toasts={toasts} onDismiss={dismissToast} />
    </MotionConfig>
  )
}
