import { useEffect, useState } from 'react'
import type { FormEvent } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { LogOut } from 'lucide-react'
import { BrandMark, Button, Card, TextField } from '../components/ui'
import { adminApi } from '../lib/adminApi'
import { errorMessage, isUnauthorized } from '../lib/api'
import { AdminOverviewPage } from './AdminOverviewPage'
import { AdminUsersPage } from './AdminUsersPage'
import { AdminEmailPage } from './AdminEmailPage'
import { AdminAuditPage } from './AdminAuditPage'

const TABS = [
  { path: '/admin', label: '概览' },
  { path: '/admin/users', label: '用户' },
  { path: '/admin/email', label: '邮件验证码' },
  { path: '/admin/audit', label: '审计日志' },
] as const

export function AdminApp() {
  const { pathname } = useLocation()
  const navigate = useNavigate()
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
        正在确认管理员身份…
      </main>
    )
  }
  if (admin === null) {
    return <AdminLoginPage onLoggedIn={(name) => setAdmin({ username: name })} />
  }

  const onAuthLost = () => setAdmin(null)
  const active = TABS.reduce<string>(
    (best, tab) =>
      pathname === tab.path || pathname.startsWith(`${tab.path}/`) ? tab.path : best,
    '/admin',
  )

  let page
  if (active === '/admin/users') page = <AdminUsersPage onAuthLost={onAuthLost} />
  else if (active === '/admin/email') page = <AdminEmailPage onAuthLost={onAuthLost} />
  else if (active === '/admin/audit') page = <AdminAuditPage onAuthLost={onAuthLost} />
  else page = <AdminOverviewPage onAuthLost={onAuthLost} />

  return (
    <div className="min-h-dvh bg-background text-foreground">
      <header className="sticky top-0 z-20 border-b border-border bg-card/90 backdrop-blur">
        <div className="mx-auto flex h-14 max-w-[1240px] items-center justify-between gap-4 px-5">
          <div className="flex min-w-0 items-center gap-3">
            <BrandMark size={22} />
            <span className="truncate text-[14px] font-semibold">管理后台</span>
            <span className="hidden truncate text-[12.5px] text-muted-foreground sm:inline">
              {admin.username}
            </span>
          </div>
          <nav className="flex items-center gap-1 overflow-x-auto" aria-label="管理后台导航">
            {TABS.map((tab) => (
              <button
                key={tab.path}
                type="button"
                onClick={() => navigate(tab.path)}
                aria-current={tab.path === active ? 'page' : undefined}
                className={`h-8 cursor-pointer rounded-lg px-3 text-[13px] font-medium whitespace-nowrap transition-colors ${
                  tab.path === active
                    ? 'bg-accent text-foreground'
                    : 'text-muted-foreground hover:bg-accent hover:text-foreground'
                }`}
              >
                {tab.label}
              </button>
            ))}
          </nav>
          <Button
            variant="ghost"
            size="sm"
            onClick={signOut}
            iconLeft={<LogOut aria-hidden="true" />}
          >
            退出
          </Button>
        </div>
      </header>
      <main className="mx-auto max-w-[1240px] px-5 py-6">{page}</main>
    </div>
  )
}

function AdminLoginPage({ onLoggedIn }: { onLoggedIn: (username: string) => void }) {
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
      setError(isUnauthorized(err) ? '用户名或密码不正确' : errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <main className="flex min-h-dvh items-center justify-center bg-background px-5">
      <Card className="w-full max-w-[380px] gap-5 p-6">
        <div className="flex flex-col items-center gap-3">
          <BrandMark size={28} />
          <h1 className="m-0 text-[17px] font-semibold tracking-tight">管理员登录</h1>
        </div>
        <form className="flex flex-col gap-4" onSubmit={submit} noValidate>
          <TextField
            label="管理员账号"
            name="username"
            autoComplete="username"
            value={username}
            disabled={busy}
            onChange={(event) => setUsername(event.target.value)}
          />
          <TextField
            label="密码"
            name="password"
            type="password"
            autoComplete="current-password"
            value={password}
            disabled={busy}
            onChange={(event) => setPassword(event.target.value)}
          />
          {error && (
            <p role="alert" className="m-0 text-[13px] text-destructive">
              {error}
            </p>
          )}
          <Button type="submit" variant="primary" size="lg" loading={busy} disabled={busy}>
            登录
          </Button>
        </form>
        <p className="m-0 text-center text-[12px] text-muted-foreground">
          管理员账号写在后端 config.yml 的 admin 段。
        </p>
      </Card>
    </main>
  )
}
