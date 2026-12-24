import { useEffect, useState } from 'react'
import type { FormEvent } from 'react'
import { Button, Card, Switch, TextField } from '../components/ui'
import { adminApi } from '../lib/adminApi'
import type { EmailSettings } from '../lib/adminApi'
import { errorMessage, isUnauthorized } from '../lib/api'
import { ErrorLine, SectionTitle } from './shared'

type HeaderRow = { name: string; value: string }

const TEXTAREA =
  'w-full rounded-lg border border-border bg-card px-3 py-2 font-mono text-[12.5px] text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/35'

export function AdminEmailPage({ onAuthLost }: { onAuthLost: () => void }) {
  const [form, setForm] = useState<EmailSettings | null>(null)
  const [headers, setHeaders] = useState<HeaderRow[]>([])
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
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
        {!error && <p className="text-[13px] text-muted-foreground">加载中…</p>}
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
    setError('')
    setNotice('')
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
      setNotice('已保存。新配置立即生效。')
    } catch (err) {
      if (isUnauthorized(err)) onAuthLost()
      else setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  const sendTest = async () => {
    setBusy(true)
    setError('')
    setNotice('')
    try {
      await adminApi.testEmail(testTo.trim())
      setNotice(`测试邮件已发送到 ${testTo.trim()}（使用已保存的配置）`)
    } catch (err) {
      if (isUnauthorized(err)) onAuthLost()
      else setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <form className="flex flex-col gap-6" onSubmit={save}>
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="m-0 text-xl font-semibold tracking-tight">邮件验证码</h1>
          <p className="mt-1 max-w-[70ch] text-[13px] text-muted-foreground">
            注册时向邮箱发送 6 位验证码。可以接入任意提供「发送邮件 HTTP 接口」的服务，也可以直接使用 SMTP。
            密钥保存在服务器，页面上只显示掩码；保留掩码不修改即可沿用原值。
          </p>
        </div>
        <Button type="submit" variant="primary" loading={busy} disabled={busy}>
          保存配置
        </Button>
      </div>

      <ErrorLine message={error} />
      {notice && (
        <p role="status" className="m-0 rounded-lg border border-success/20 bg-success/10 px-3 py-2 text-[13px] text-success">
          {notice}
        </p>
      )}

      <section className="flex flex-col gap-3">
        <SectionTitle>基础设置</SectionTitle>
        <Card className="flex flex-col gap-4 p-4">
          <div className="flex items-center justify-between gap-4">
            <div>
              <div className="text-[13.5px] font-medium">开启验证码发送</div>
              <div className="text-[12.5px] text-muted-foreground">关闭时不发送验证码，注册流程与之前一致。</div>
            </div>
            <Switch checked={form.enabled} onChange={(v) => patch({ enabled: v })} label="开启验证码发送" />
          </div>
          <div className="flex items-center justify-between gap-4">
            <div>
              <div className="text-[13.5px] font-medium">注册必须输入验证码</div>
              <div className="text-[12.5px] text-muted-foreground">需要先开启发送；建议先用下方「测试发送」确认通道可用。</div>
            </div>
            <Switch
              checked={form.requireCode}
              onChange={(v) => patch({ requireCode: v })}
              label="注册必须输入验证码"
            />
          </div>
          <div className="grid gap-4 sm:grid-cols-3">
            <TextField
              label="有效期（分钟）"
              type="number"
              min={1}
              max={30}
              value={form.codeTtlMinutes}
              onChange={(e) => patch({ codeTtlMinutes: Number(e.target.value) || 0 })}
            />
            <TextField
              label="邮件标题"
              value={form.subject}
              onChange={(e) => patch({ subject: e.target.value })}
              containerClassName="sm:col-span-2"
            />
          </div>
        </Card>
      </section>

      <section className="flex flex-col gap-3">
        <SectionTitle>发送通道</SectionTitle>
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
              {p === 'http' ? 'HTTP 接口' : 'SMTP'}
            </button>
          ))}
        </div>

        {form.provider === 'http' ? (
          <Card className="flex flex-col gap-4 p-4">
            <div className="grid gap-4 sm:grid-cols-[120px_1fr]">
              <label className="flex flex-col gap-2 text-[13px]">
                <span className="font-medium">请求方法</span>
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
                label="接口地址"
                placeholder="https://mail.example.com/api/send"
                value={form.http.url}
                onChange={(e) => patchHttp({ url: e.target.value })}
              />
            </div>

            <div className="flex flex-col gap-2">
              <div className="flex items-center justify-between">
                <span className="text-[13px] font-medium">请求头</span>
                <button
                  type="button"
                  onClick={() => setHeaders([...headers, { name: '', value: '' }])}
                  className="cursor-pointer text-[12.5px] text-foreground underline underline-offset-4"
                >
                  添加请求头
                </button>
              </div>
              {headers.length === 0 && <p className="m-0 text-[12.5px] text-muted-foreground">没有请求头</p>}
              {headers.map((row, index) => (
                <div key={index} className="grid gap-2 sm:grid-cols-[1fr_2fr_auto]">
                  <input
                    aria-label="请求头名称"
                    value={row.name}
                    placeholder="Authorization"
                    onChange={(e) =>
                      setHeaders(headers.map((h, i) => (i === index ? { ...h, name: e.target.value } : h)))
                    }
                    className="h-9 rounded-lg border border-border bg-card px-3 text-[13px] text-foreground"
                  />
                  <input
                    aria-label="请求头取值"
                    value={row.value}
                    placeholder="Bearer xxxx"
                    onChange={(e) =>
                      setHeaders(headers.map((h, i) => (i === index ? { ...h, value: e.target.value } : h)))
                    }
                    className="h-9 rounded-lg border border-border bg-card px-3 text-[13px] text-foreground"
                  />
                  <button
                    type="button"
                    onClick={() => setHeaders(headers.filter((_, i) => i !== index))}
                    className="h-9 cursor-pointer rounded-lg px-3 text-[13px] text-muted-foreground hover:bg-accent hover:text-foreground"
                  >
                    删除
                  </button>
                </div>
              ))}
            </div>

            <label className="flex flex-col gap-2 text-[13px]">
              <span className="font-medium">请求体模板</span>
              <textarea
                rows={5}
                value={form.http.body}
                onChange={(e) => patchHttp({ body: e.target.value })}
                className={TEXTAREA}
              />
              <span className="text-[12px] text-muted-foreground">
                可用占位符：<code>{'{{to}}'}</code> 收件人、<code>{'{{code}}'}</code> 验证码、<code>{'{{ttl}}'}</code> 有效分钟数、
                <code>{'{{subject}}'}</code> 标题、<code>{'{{html_json}}'}</code> 内置 HTML 邮件（已转义为 JSON 字符串内容，适合放在 JSON 模板里）、
                <code>{'{{html}}'}</code> 原始 HTML（非 JSON 格式的接口使用）。占位符会原样替换，请确保模板是合法的 JSON 或你的接口所需格式。
              </span>
            </label>
          </Card>
        ) : (
          <Card className="grid gap-4 p-4 sm:grid-cols-2">
            <TextField label="SMTP 服务器" placeholder="smtp.example.com" value={form.smtp.host} onChange={(e) => patchSmtp({ host: e.target.value })} />
            <TextField
              label="端口"
              type="number"
              value={form.smtp.port}
              onChange={(e) => patchSmtp({ port: Number(e.target.value) || 0 })}
            />
            <label className="flex flex-col gap-2 text-[13px]">
              <span className="font-medium">加密方式</span>
              <select
                value={form.smtp.tls}
                onChange={(e) => patchSmtp({ tls: e.target.value as EmailSettings['smtp']['tls'] })}
                className="h-9 rounded-lg border border-border bg-card px-2 text-foreground"
              >
                <option value="tls">SSL/TLS（常见 465 端口）</option>
                <option value="starttls">STARTTLS（常见 587 端口）</option>
                <option value="none">不加密（仅内网）</option>
              </select>
            </label>
            <TextField label="发件人" placeholder="验证码 <noreply@example.com>" value={form.smtp.from} onChange={(e) => patchSmtp({ from: e.target.value })} />
            <TextField label="用户名" value={form.smtp.username} onChange={(e) => patchSmtp({ username: e.target.value })} />
            <TextField label="密码" type="password" value={form.smtp.password} onChange={(e) => patchSmtp({ password: e.target.value })} />
          </Card>
        )}
      </section>

      <section className="flex flex-col gap-3">
        <SectionTitle>测试发送</SectionTitle>
        <Card className="flex flex-col gap-3 p-4 sm:flex-row sm:items-end">
          <TextField
            containerClassName="flex-1"
            label="收件邮箱"
            type="email"
            placeholder="ops@example.com"
            value={testTo}
            onChange={(e) => setTestTo(e.target.value)}
          />
          <Button variant="outline" disabled={busy || !testTo.trim()} onClick={sendTest}>
            发送测试邮件
          </Button>
        </Card>
        <p className="m-0 text-[12px] text-muted-foreground">测试使用已保存的配置，请先点击「保存配置」。</p>
      </section>
    </form>
  )
}
