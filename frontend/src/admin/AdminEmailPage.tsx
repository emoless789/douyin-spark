import { useEffect, useState } from 'react'
import type { FormEvent } from 'react'
import { useNavigate } from 'react-router-dom'
import { motion } from 'motion/react'
import { Button, Card, Switch, TextField } from '../components/ui'
import { SPRING_SOFT } from '../lib/motion'
import type { ToastFn } from '../lib/types'
import { useI18n } from '../lib/i18n'
import type { TranslationKey } from '../lib/i18n'
import { adminApi } from '../lib/adminApi'
import type { EmailSettings } from '../lib/adminApi'
import { errorMessage, isUnauthorized } from '../lib/api'
import { ErrorLine, SectionTitle } from './shared'
import { AdminEmailLogsPage } from './AdminEmailLogsPage'

type HeaderRow = { name: string; value: string }

const TEXTAREA =
  'w-full rounded-lg border border-border bg-card px-3 py-2 font-mono text-[12.5px] text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/35'

const PLACEHOLDERS: Array<[string, TranslationKey]> = [
  ['{{to}}', 'admin.email.phTo'],
  ['{{code}}', 'admin.email.phCode'],
  ['{{ttl}}', 'admin.email.phTtl'],
  ['{{subject}}', 'admin.email.phSubject'],
  ['{{html_json}}', 'admin.email.phHtmlJson'],
  ['{{html}}', 'admin.email.phHtml'],
]

/**
 * The 邮件验证码 page: one title, then two sub-views (settings and send log)
 * switched by a segmented control. Each view has its own URL.
 */
export function AdminEmailPage({
  view,
  onAuthLost,
  toast,
}: {
  view: 'config' | 'logs'
  onAuthLost: () => void
  toast: ToastFn
}) {
  const { t } = useI18n()
  const navigate = useNavigate()
  const views = [
    { id: 'config', path: '/admin/email', label: t('admin.email.viewConfig') },
    { id: 'logs', path: '/admin/email/logs', label: t('admin.tab.emailLogs') },
  ] as const

  return (
    <div className="flex flex-col gap-5">
      <div>
        <h1 className="m-0 text-[18px] leading-tight font-semibold tracking-tight">{t('admin.email.title')}</h1>
        <p className="mt-1 max-w-[70ch] text-[13px] leading-5 text-muted-foreground">
          {t(view === 'logs' ? 'admin.emailLogs.desc' : 'admin.email.desc')}
        </p>
      </div>

      <div className="flex gap-4 border-b border-border">
        {views.map((item) => (
          <button
            key={item.id}
            type="button"
            onClick={() => navigate(item.path)}
            aria-pressed={view === item.id}
            className={`relative -mb-px cursor-pointer pb-2 text-[13px] font-medium transition-colors duration-200 ${
              view === item.id ? 'text-foreground' : 'text-muted-foreground hover:text-foreground'
            }`}
          >
            {item.label}
            {view === item.id && (
              <motion.span
                layoutId="admin-email-tab"
                className="absolute inset-x-0 -bottom-px h-0.5 rounded-full bg-foreground"
                transition={SPRING_SOFT}
                aria-hidden="true"
              />
            )}
          </button>
        ))}
      </div>

      {view === 'logs' ? (
        <AdminEmailLogsPage onAuthLost={onAuthLost} />
      ) : (
        <EmailConfigForm onAuthLost={onAuthLost} toast={toast} />
      )}
    </div>
  )
}

function EmailConfigForm({
  onAuthLost,
  toast,
}: {
  onAuthLost: () => void
  toast: ToastFn
}) {
  const { t, locale } = useI18n()
  const [form, setForm] = useState<EmailSettings | null>(null)
  const [headers, setHeaders] = useState<HeaderRow[]>([])
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [testTo, setTestTo] = useState('')

  useEffect(() => {
    let cancelled = false
    adminApi
      .emailSettings()
      .then((settings) => {
        if (cancelled) return
        setForm(settings)
        setHeaders(Object.entries(settings.http.headers).map(([name, value]) => ({ name, value })))
      })
      .catch((err: unknown) => {
        if (cancelled) return
        if (isUnauthorized(err)) onAuthLost()
        else setError(errorMessage(err))
      })
    return () => {
      cancelled = true
    }
  }, [onAuthLost])

  if (!form) {
    return (
      <div className="flex flex-col gap-4">
        <ErrorLine message={error} />
        {!error && <p className="text-[13px] text-muted-foreground">{t('admin.loading')}</p>}
      </div>
    )
  }

  const patch = (next: Partial<EmailSettings>) => setForm({ ...form, ...next })
  const patchHttp = (next: Partial<EmailSettings['http']>) =>
    setForm({ ...form, http: { ...form.http, ...next } })
  const patchSmtp = (next: Partial<EmailSettings['smtp']>) =>
    setForm({ ...form, smtp: { ...form.smtp, ...next } })

  const save = async (event?: FormEvent) => {
    event?.preventDefault()
    setBusy(true)
    try {
      const payload: EmailSettings = {
        ...form,
        http: {
          ...form.http,
          headers: Object.fromEntries(
            headers.filter((h) => h.name.trim()).map((h) => [h.name.trim(), h.value]),
          ),
        },
      }
      const saved = await adminApi.saveEmailSettings(payload)
      setForm(saved)
      setHeaders(Object.entries(saved.http.headers).map(([name, value]) => ({ name, value })))
      toast(t('admin.email.saved'))
    } catch (err) {
      if (isUnauthorized(err)) onAuthLost()
      else toast(errorMessage(err), { tone: 'error' })
    } finally {
      setBusy(false)
    }
  }

  const sendTest = async () => {
    setBusy(true)
    try {
      await adminApi.testEmail(testTo.trim())
      toast(t('admin.email.testSent', { to: testTo.trim() }))
    } catch (err) {
      if (isUnauthorized(err)) onAuthLost()
      else toast(errorMessage(err), { tone: 'error' })
    } finally {
      setBusy(false)
    }
  }

  const listSeparator = locale === 'en' ? ', ' : '、'

  // Wide screens: a narrow settings column on the right, the channel and test
  // form on the left. Narrow screens: a single column in the same order.
  // The form is capped so inputs keep a readable width on large monitors.
  return (
    <form
      className="grid w-full max-w-[1040px] items-start gap-5 xl:grid-cols-[minmax(0,1fr)_300px]"
      onSubmit={save}
    >
      <div className="flex justify-end max-xl:order-first xl:col-span-2 xl:row-start-1">
        <Button type="submit" variant="primary" size="sm" loading={busy} disabled={busy}>
          {t('admin.email.save')}
        </Button>
      </div>

      <section className="flex min-w-0 flex-col gap-2 max-xl:order-first xl:col-start-2 xl:row-start-2">
        <SectionTitle>{t('admin.email.basics')}</SectionTitle>
        <Card className="flex flex-col gap-4 p-3.5 shadow-none">
          <div className="flex items-start justify-between gap-4">
            <div className="min-w-0">
              <div className="text-[13.5px] font-medium">{t('admin.email.enableSending')}</div>
              <div className="text-[12.5px] leading-5 text-muted-foreground">
                {t('admin.email.enableSendingDesc')}
              </div>
            </div>
            <Switch
              checked={form.enabled}
              onChange={(v) => patch({ enabled: v })}
              label={t('admin.email.enableSending')}
            />
          </div>
          <TextField
            label={t('admin.email.ttl')}
            type="number"
            min={1}
            max={30}
            value={form.codeTtlMinutes}
            onChange={(e) => patch({ codeTtlMinutes: Number(e.target.value) || 0 })}
          />
          <TextField
            label={t('admin.email.subject')}
            value={form.subject}
            onChange={(e) => patch({ subject: e.target.value })}
          />
        </Card>
      </section>

      <div className="flex min-w-0 flex-col gap-5 xl:col-start-1 xl:row-start-2">
        <section className="flex min-w-0 flex-col gap-3">
          <SectionTitle>{t('admin.email.channel')}</SectionTitle>
          <div className="inline-flex w-fit gap-1 rounded-lg border border-border bg-muted/40 p-1">
            {(['http', 'smtp'] as const).map((p) => (
              <button
                key={p}
                type="button"
                onClick={() => patch({ provider: p })}
                aria-pressed={form.provider === p}
                className={`h-7 cursor-pointer rounded-md px-3 text-[13px] font-medium ${
                  form.provider === p ? 'bg-card text-foreground shadow-xs' : 'text-muted-foreground hover:text-foreground'
                }`}
              >
                {p === 'http' ? t('admin.email.channelHttp') : t('admin.email.channelSmtp')}
              </button>
            ))}
          </div>

          {form.provider === 'http' ? (
            <Card className="flex flex-col gap-4 p-4">
              <div className="grid gap-4 sm:grid-cols-[120px_minmax(0,1fr)]">
                <label className="flex flex-col gap-2 text-[13px]">
                  <span className="font-medium">{t('admin.email.method')}</span>
                  <select
                    value={form.http.method}
                    onChange={(e) => patchHttp({ method: e.target.value })}
                    className="h-9 rounded-lg border border-border bg-card px-2 text-foreground"
                  >
                    <option>POST</option>
                    <option>PUT</option>
                    <option>GET</option>
                  </select>
                </label>
                <TextField
                  label={t('admin.email.endpoint')}
                  placeholder="https://mail.example.com/api/send"
                  value={form.http.url}
                  onChange={(e) => patchHttp({ url: e.target.value })}
                />
              </div>

              <div className="flex flex-col gap-2">
                <div className="flex items-center justify-between">
                  <span className="text-[13px] font-medium">{t('admin.email.headers')}</span>
                  <button
                    type="button"
                    onClick={() => setHeaders([...headers, { name: '', value: '' }])}
                    className="cursor-pointer text-[12.5px] text-foreground underline underline-offset-4"
                  >
                    {t('admin.email.addHeader')}
                  </button>
                </div>
                {headers.length === 0 && (
                  <p className="m-0 text-[12.5px] text-muted-foreground">{t('admin.email.noHeaders')}</p>
                )}
                {headers.map((row, index) => (
                  <div key={index} className="grid gap-2 sm:grid-cols-[minmax(0,1fr)_minmax(0,2fr)_auto]">
                    <input
                      aria-label={t('admin.email.headerName')}
                      value={row.name}
                      placeholder="Authorization"
                      onChange={(e) =>
                        setHeaders(headers.map((h, i) => (i === index ? { ...h, name: e.target.value } : h)))
                      }
                      className="h-9 min-w-0 rounded-lg border border-border bg-card px-3 text-[13px] text-foreground"
                    />
                    <input
                      aria-label={t('admin.email.headerValue')}
                      value={row.value}
                      placeholder="Bearer xxxx"
                      onChange={(e) =>
                        setHeaders(headers.map((h, i) => (i === index ? { ...h, value: e.target.value } : h)))
                      }
                      className="h-9 min-w-0 rounded-lg border border-border bg-card px-3 text-[13px] text-foreground"
                    />
                    <button
                      type="button"
                      onClick={() => setHeaders(headers.filter((_, i) => i !== index))}
                      className="h-9 cursor-pointer rounded-lg px-3 text-[13px] text-muted-foreground hover:bg-accent hover:text-foreground"
                    >
                      {t('admin.delete')}
                    </button>
                  </div>
                ))}
              </div>

              <label className="flex flex-col gap-2 text-[13px]">
                <span className="font-medium">{t('admin.email.bodyTemplate')}</span>
                <textarea
                  rows={5}
                  value={form.http.body}
                  onChange={(e) => patchHttp({ body: e.target.value })}
                  className={TEXTAREA}
                />
                <span className="text-[12px] leading-5 text-muted-foreground">
                  {t('admin.email.placeholdersIntro')}{' '}
                  {PLACEHOLDERS.map(([token, key], index) => (
                    <span key={token}>
                      {index > 0 && listSeparator}
                      <code>{token}</code> {t(key)}
                    </span>
                  ))}
                  <span className="mt-1 block">{t('admin.email.placeholdersNote')}</span>
                </span>
              </label>
            </Card>
          ) : (
            <Card className="grid gap-4 p-4 sm:grid-cols-2">
              <TextField
                label={t('admin.email.smtpHost')}
                placeholder="smtp.example.com"
                value={form.smtp.host}
                onChange={(e) => patchSmtp({ host: e.target.value })}
              />
              <TextField
                label={t('admin.email.port')}
                type="number"
                value={form.smtp.port}
                onChange={(e) => patchSmtp({ port: Number(e.target.value) || 0 })}
              />
              <label className="flex flex-col gap-2 text-[13px]">
                <span className="font-medium">{t('admin.email.encryption')}</span>
                <select
                  value={form.smtp.tls}
                  onChange={(e) => patchSmtp({ tls: e.target.value as EmailSettings['smtp']['tls'] })}
                  className="h-9 rounded-lg border border-border bg-card px-2 text-foreground"
                >
                  <option value="tls">{t('admin.email.tlsSsl')}</option>
                  <option value="starttls">{t('admin.email.tlsStarttls')}</option>
                  <option value="none">{t('admin.email.tlsNone')}</option>
                </select>
              </label>
              <TextField
                label={t('admin.email.from')}
                placeholder={t('admin.email.fromPlaceholder')}
                value={form.smtp.from}
                onChange={(e) => patchSmtp({ from: e.target.value })}
              />
              <TextField
                label={t('admin.email.username')}
                value={form.smtp.username}
                onChange={(e) => patchSmtp({ username: e.target.value })}
              />
              <TextField
                label={t('admin.email.password')}
                type="password"
                value={form.smtp.password}
                onChange={(e) => patchSmtp({ password: e.target.value })}
              />
            </Card>
          )}
        </section>

        <section className="flex min-w-0 flex-col gap-3">
          <SectionTitle>{t('admin.email.testSection')}</SectionTitle>
          <Card className="flex flex-col gap-3 p-4 sm:flex-row sm:items-end">
            <TextField
              containerClassName="min-w-0 flex-1"
              label={t('admin.email.testTo')}
              type="email"
              placeholder="ops@example.com"
              value={testTo}
              onChange={(e) => setTestTo(e.target.value)}
            />
            <Button variant="outline" disabled={busy || !testTo.trim()} onClick={sendTest}>
              {t('admin.email.sendTest')}
            </Button>
          </Card>
          <p className="m-0 text-[12px] text-muted-foreground">{t('admin.email.testHint')}</p>
        </section>
      </div>
    </form>
  )
}
