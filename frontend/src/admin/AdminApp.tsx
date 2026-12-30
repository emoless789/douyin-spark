import { useEffect, useState } from 'react'
import type { FormEvent } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { AnimatePresence, motion } from 'motion/react'
import {
  CalendarClock,
  ClipboardList,
  LayoutDashboard,
  Languages,
  LogOut,
  Mail,
  MonitorSmartphone,
  Moon,
  Send,
  Settings,
  Smartphone,
  Sun,
  Users,
} from 'lucide-react'
import type { LucideIcon } from 'lucide-react'
import { BrandMark, Button, Card, TextField } from '../components/ui'
import { ToastViewport } from '../components/Toast'
import { useToasts } from '../lib/useToasts'
import { useI18n } from '../lib/i18n'
import type { TranslationKey } from '../lib/i18n'
import type { ThemePreference } from '../lib/hooks'
import { adminApi } from '../lib/adminApi'
import { errorMessage, isUnauthorized } from '../lib/api'
import { SPRING_POP, SPRING_SOFT, pageVariants } from '../lib/motion'
import { AdminOverviewPage } from './AdminOverviewPage'
import { AdminUsersPage } from './AdminUsersPage'
import { AdminSchedulesPage } from './AdminSchedulesPage'
import { AdminDeliveriesPage } from './AdminDeliveriesPage'
import { AdminEmailPage } from './AdminEmailPage'
import { AdminAuditPage } from './AdminAuditPage'
import { AdminSettingsPage } from './AdminSettingsPage'

type AdminTab = { path: string; labelKey: TranslationKey; Icon: LucideIcon }

// Sidebar groups. A group without a label renders as a plain block (the overview).
const NAV_GROUPS: ReadonlyArray<{ labelKey?: TranslationKey; tabs: ReadonlyArray<AdminTab> }> = [
  { tabs: [{ path: '/admin', labelKey: 'admin.tab.overview', Icon: LayoutDashboard }] },
  {
    labelKey: 'admin.group.accounts',
    tabs: [
      { path: '/admin/users', labelKey: 'admin.tab.users', Icon: Users },
      { path: '/admin/douyin', labelKey: 'admin.tab.douyin', Icon: Smartphone },
    ],
  },
  {
    labelKey: 'admin.group.tasks',
    tabs: [
      { path: '/admin/schedules', labelKey: 'admin.tab.schedules', Icon: CalendarClock },
      { path: '/admin/deliveries', labelKey: 'admin.tab.deliveries', Icon: Send },
    ],
  },
  {
    labelKey: 'admin.group.system',
    tabs: [
      { path: '/admin/settings', labelKey: 'admin.tab.settings', Icon: Settings },
      { path: '/admin/email', labelKey: 'admin.tab.email', Icon: Mail },
      { path: '/admin/audit', labelKey: 'admin.tab.audit', Icon: ClipboardList },
    ],
  },
]

const TABS: ReadonlyArray<AdminTab> = NAV_GROUPS.flatMap((group) => group.tabs)

interface AdminAppProps {
  themePreference: ThemePreference
  onSetTheme: (next: ThemePreference) => void
}

export function AdminApp({ themePreference, onSetTheme }: AdminAppProps) {
  const { t } = useI18n()
  const { pathname } = useLocation()
  const navigate = useNavigate()
  const { toasts, toast, dismissToast } = useToasts()
  // undefined while checking the session, null when signed out.
  const [admin, setAdmin] = useState<{ username: string } | null | undefined>(undefined)

  useEffect(() => {
    let cancelled = false
    adminApi
      .me()
      .then((me) => {
        if (!cancelled) setAdmin(me)
      })
      .catch(() => {
        if (!cancelled) setAdmin(null)
      })
    return () => {
      cancelled = true
    }
  }, [])

  const signOut = async () => {
    try {
      await adminApi.logout()
    } catch {
      // The local session is dropped either way.
    }
    setAdmin(null)
  }

  if (admin === undefined) {
    return (
      <main className="flex min-h-dvh items-center justify-center bg-background text-[13px] text-muted-foreground">
        {t('admin.checking')}
      </main>
    )
  }
  if (admin === null) {
    return (
      <AdminLoginPage
        onLoggedIn={(name) => setAdmin({ username: name })}
        themePreference={themePreference}
        onSetTheme={onSetTheme}
      />
    )
  }

  const onAuthLost = () => setAdmin(null)
  const active = TABS.reduce<string>(
    (best, tab) =>
      pathname === tab.path || pathname.startsWith(`${tab.path}/`) ? tab.path : best,
    '/admin',
  )

  let page
  if (active === '/admin/users') page = <AdminUsersPage key="spark" onAuthLost={onAuthLost} />
  else if (active === '/admin/douyin')
    page = <AdminUsersPage key="douyin" mode="douyin" onAuthLost={onAuthLost} />
  else if (active === '/admin/schedules') page = <AdminSchedulesPage onAuthLost={onAuthLost} />
  else if (active === '/admin/deliveries') page = <AdminDeliveriesPage onAuthLost={onAuthLost} />
  else if (active === '/admin/email')
    page = (
      <AdminEmailPage
        view={pathname.startsWith('/admin/email/logs') ? 'logs' : 'config'}
        onAuthLost={onAuthLost}
        toast={toast}
      />
    )

  else if (active === '/admin/audit') page = <AdminAuditPage onAuthLost={onAuthLost} />
  else if (active === '/admin/settings')
    page = <AdminSettingsPage onAuthLost={onAuthLost} toast={toast} />
  else page = <AdminOverviewPage onAuthLost={onAuthLost} />

  return (
    <div className="flex min-h-dvh flex-col bg-background text-foreground md:flex-row">
      <aside className="flex flex-col gap-4 border-b border-border bg-card p-4 md:sticky md:top-0 md:h-dvh md:w-56 md:shrink-0 md:border-r md:border-b-0">
        <div className="flex min-w-0 items-center gap-3">
          <BrandMark size={22} />
          <div className="flex min-w-0 flex-col">
            <span className="truncate text-[14px] font-semibold">{t('admin.brand')}</span>
            <span className="truncate text-[12.5px] text-muted-foreground">{admin.username}</span>
          </div>
        </div>
        <nav
          className="flex gap-4 overflow-x-auto md:flex-col md:gap-3 md:overflow-visible"
          aria-label={t('admin.nav')}
        >
          {NAV_GROUPS.map((group, groupIndex) => (
            <div key={groupIndex} className="flex shrink-0 gap-1 md:flex-col">
              {group.labelKey && (
                <span className="hidden px-2.5 pt-3 pb-1 text-[12px] font-medium text-muted-foreground md:block">
                  {t(group.labelKey)}
                </span>
              )}
              {group.tabs.map(({ path, labelKey, Icon }) => (
                <button
                  key={path}
                  type="button"
                  onClick={() => navigate(path)}
                  aria-current={path === active ? 'page' : undefined}
                  className={`relative isolate flex h-8 shrink-0 cursor-pointer items-center gap-2 rounded-md px-2.5 text-left text-[13.5px] font-medium whitespace-nowrap transition-colors duration-200 ease-out ${
                    path === active
                      ? 'text-foreground'
                      : 'text-muted-foreground hover:bg-accent hover:text-foreground'
                  }`}
                >
                  {path === active && (
                    <motion.span
                      layoutId="admin-nav-pill"
                      className="absolute inset-0 -z-10 rounded-md bg-accent"
                      transition={SPRING_SOFT}
                      aria-hidden="true"
                    />
                  )}
                  <Icon aria-hidden="true" className="size-3.5 shrink-0" />
                  {t(labelKey)}
                </button>
              ))}
            </div>
          ))}
        </nav>
        <div className="flex flex-col gap-2 md:mt-auto">
          <AdminPrefs preference={themePreference} onSetTheme={onSetTheme} />
          <div>
            <Button
              variant="ghost"
              size="sm"
              onClick={signOut}
              iconLeft={<LogOut aria-hidden="true" />}
            >
              {t('admin.signOut')}
            </Button>
          </div>
        </div>
      </aside>
      <main className="mx-auto w-full max-w-[2000px] min-w-0 flex-1 px-5 py-8 md:px-10">
        <AnimatePresence mode="wait" initial={false}>
          <motion.div key={active} variants={pageVariants} initial="initial" animate="animate" exit="exit">
            {page}
          </motion.div>
        </AnimatePresence>
      </main>
      <ToastViewport toasts={toasts} onDismiss={dismissToast} />
    </div>
  )
}

/** Appearance (system / light / dark) and language controls shared by the sidebar and login page. */
function AdminPrefs({
  preference,
  onSetTheme,
}: {
  preference: ThemePreference
  onSetTheme: (next: ThemePreference) => void
}) {
  const { locale, toggleLocale, t } = useI18n()
  const options = [
    { id: 'system', label: t('settings.appearanceSystem'), Icon: MonitorSmartphone },
    { id: 'light', label: t('settings.appearanceLight'), Icon: Sun },
    { id: 'dark', label: t('settings.appearanceDark'), Icon: Moon },
  ] as const

  return (
    <div className="flex flex-col gap-2">
      <div
        role="radiogroup"
        aria-label={t('settings.appearance')}
        className="grid grid-cols-3 gap-0.5 rounded-lg border border-border bg-muted/40 p-0.5"
      >
        {options.map(({ id, label, Icon }) => {
          const selected = preference === id
          return (
            <button
              key={id}
              type="button"
              role="radio"
              aria-checked={selected}
              aria-label={label}
              title={label}
              onClick={() => onSetTheme(id)}
              className={`inline-flex h-7 cursor-pointer items-center justify-center rounded-md transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring/35 ${
                selected ? 'bg-card text-foreground shadow-xs' : 'text-muted-foreground hover:text-foreground'
              }`}
            >
              <Icon aria-hidden="true" className="size-3.5" />
            </button>
          )
        })}
      </div>
      <button
        type="button"
        aria-label={t('common.switchLanguage')}
        onClick={toggleLocale}
        className="inline-flex h-9 cursor-pointer items-center gap-2 rounded-lg px-3 text-[14px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/35"
      >
        <Languages aria-hidden="true" className="size-4" />
        {locale === 'zh' ? 'English' : '中文'}
      </button>
    </div>
  )
}

function AdminLoginPage({
  onLoggedIn,
  themePreference,
  onSetTheme,
}: {
  onLoggedIn: (username: string) => void
  themePreference: ThemePreference
  onSetTheme: (next: ThemePreference) => void
}) {
  const { t } = useI18n()
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (busy || !username.trim() || !password) return
    setBusy(true)
    setError('')
    try {
      const me = await adminApi.login(username.trim(), password)
      onLoggedIn(me.username)
    } catch (err) {
      setError(isUnauthorized(err) ? t('admin.login.invalid') : errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <main className="flex min-h-dvh items-center justify-center bg-background px-5">
      <div className="fixed top-3 right-3 w-40">
        <AdminPrefs preference={themePreference} onSetTheme={onSetTheme} />
      </div>
      <motion.div
        className="w-full max-w-[420px]"
        initial={{ opacity: 0, y: 16, scale: 0.96 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        transition={SPRING_POP}
      >
      <Card className="w-full gap-4 p-6 shadow-none">
        <div className="flex flex-col items-start gap-2.5">
          <BrandMark size={22} />
          <h1 className="m-0 text-[15px] leading-tight font-semibold tracking-tight">{t('admin.login.title')}</h1>
        </div>
        <form className="flex flex-col gap-3" onSubmit={submit} noValidate>
          <TextField
            label={t('admin.login.username')}
            name="username"
            autoComplete="username"
            value={username}
            disabled={busy}
            className="h-8"
            onChange={(event) => setUsername(event.target.value)}
          />
          <TextField
            label={t('admin.login.password')}
            name="password"
            type="password"
            autoComplete="current-password"
            value={password}
            disabled={busy}
            className="h-8"
            onChange={(event) => setPassword(event.target.value)}
          />
          {error && (
            <p role="alert" className="m-0 text-[12.5px] text-destructive">
              {error}
            </p>
          )}
          <Button type="submit" variant="primary" size="base" loading={busy} disabled={busy} className="mt-1 h-8 w-full">
            {t('admin.login.submit')}
          </Button>
        </form>
        <p className="m-0 border-t border-border pt-3 text-[12px] leading-5 text-muted-foreground">{t('admin.login.hint')}</p>
      </Card>
      </motion.div>
    </main>
  )
}
