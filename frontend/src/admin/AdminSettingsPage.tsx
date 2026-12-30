import { useEffect, useState } from 'react'
import type { FormEvent } from 'react'
import { Button, Card, Switch, TextField } from '../components/ui'
import type { ToastFn } from '../lib/types'
import { useI18n } from '../lib/i18n'
import type { TranslationKey } from '../lib/i18n'
import { adminApi } from '../lib/adminApi'
import type { RuntimeSettings } from '../lib/adminApi'
import { errorMessage, isUnauthorized } from '../lib/api'
import { ErrorLine, SectionTitle } from './shared'

type NumericKey =
  | 'schedulerIntervalSecs'
  | 'chatSyncIntervalSecs'
  | 'chatSyncLimit'
  | 'sseHeartbeatSecs'
  | 'sseSessionCheckSecs'
  | 'fallbackPollSecs'
  | 'playwrightTimeoutMinutes'

/** Mirrors the backend validation ranges in `app::settings`. */
const RANGES: Record<NumericKey, readonly [number, number]> = {
  schedulerIntervalSecs: [1, 3600],
  chatSyncIntervalSecs: [10, 86_400],
  chatSyncLimit: [1, 1000],
  sseHeartbeatSecs: [5, 300],
  sseSessionCheckSecs: [5, 600],
  fallbackPollSecs: [5, 3600],
  playwrightTimeoutMinutes: [1, 60],
}

const LOGIN_METHOD_FIELDS: Array<{
  key: 'qr' | 'password' | 'sms' | 'playwright'
  labelKey: TranslationKey
  descKey: TranslationKey
}> = [
  { key: 'qr', labelKey: 'admin.settings.loginQr', descKey: 'admin.settings.loginQrDesc' },
  { key: 'password', labelKey: 'admin.settings.loginPassword', descKey: 'admin.settings.loginPasswordDesc' },
  { key: 'sms', labelKey: 'admin.settings.loginSms', descKey: 'admin.settings.loginSmsDesc' },
  { key: 'playwright', labelKey: 'admin.settings.loginPlaywright', descKey: 'admin.settings.loginPlaywrightDesc' },
]

export function AdminSettingsPage({
  onAuthLost,
  toast,
}: {
  onAuthLost: () => void
  toast: ToastFn
}) {
  const { t } = useI18n()
  const [form, setForm] = useState<RuntimeSettings | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    let cancelled = false
    adminApi
      .runtimeSettings()
      .then((settings) => {
        if (!cancelled) setForm(settings)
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

  const patch = (next: Partial<RuntimeSettings>) => setForm({ ...form, ...next })

  const save = async (event?: FormEvent) => {
    event?.preventDefault()
    setBusy(true)
    try {
      const saved = await adminApi.saveRuntimeSettings(form)
      setForm(saved)
      toast(t('admin.settings.saved'))
    } catch (err) {
      if (isUnauthorized(err)) onAuthLost()
      else toast(errorMessage(err), { tone: 'error' })
    } finally {
      setBusy(false)
    }
  }

  const numberField = (
    key: NumericKey,
    labelKey: TranslationKey,
    hintKey: TranslationKey,
  ) => {
    const [min, max] = RANGES[key]
    return (
      <TextField
        label={t(labelKey)}
        type="number"
        min={min}
        max={max}
        step={1}
        value={form[key]}
        hint={t(hintKey, { min, max })}
        onChange={(e) => patch({ [key]: Number(e.target.value) || 0 })}
      />
    )
  }

  return (
    <div className="flex flex-col gap-5">
      <div>
        <h1 className="m-0 text-[18px] leading-tight font-semibold tracking-tight">
          {t('admin.settings.title')}
        </h1>
        <p className="mt-1 max-w-[70ch] text-[13px] leading-5 text-muted-foreground">
          {t('admin.settings.desc')}
        </p>
      </div>

      <form
        className="flex w-full max-w-[820px] flex-col gap-5"
        onSubmit={save}
      >
        <div className="flex justify-end">
          <Button type="submit" variant="primary" size="sm" loading={busy} disabled={busy}>
            {t('admin.settings.save')}
          </Button>
        </div>

        <section className="flex min-w-0 flex-col gap-2">
          <SectionTitle>{t('admin.settings.loginMethods')}</SectionTitle>
          <Card className="flex flex-col gap-4 p-3.5 shadow-none">
            <p className="m-0 text-[12.5px] leading-5 text-muted-foreground">
              {t('admin.settings.loginMethodsHint')}
            </p>
            {LOGIN_METHOD_FIELDS.map(({ key, labelKey, descKey }) => (
              <div key={key} className="flex items-start justify-between gap-4">
                <div className="min-w-0">
                  <div className="text-[13.5px] font-medium">{t(labelKey)}</div>
                  <div className="text-[12.5px] leading-5 text-muted-foreground">
                    {t(descKey)}
                  </div>
                </div>
                <Switch
                  checked={form.loginMethods[key]}
                  onChange={(v) =>
                    patch({ loginMethods: { ...form.loginMethods, [key]: v } })
                  }
                  label={t(labelKey)}
                />
              </div>
            ))}
          </Card>
        </section>

        <section className="flex min-w-0 flex-col gap-2">
          <SectionTitle>{t('admin.settings.playwrightTitle')}</SectionTitle>
          <Card className="flex flex-col gap-4 p-3.5 shadow-none">
            <div className="flex items-start justify-between gap-4">
              <div className="min-w-0">
                <div className="text-[13.5px] font-medium">
                  {t('admin.settings.playwrightHeadless')}
                </div>
                <div className="text-[12.5px] leading-5 text-muted-foreground">
                  {t('admin.settings.playwrightHeadlessDesc')}
                </div>
              </div>
              <Switch
                checked={form.playwrightHeadless}
                onChange={(v) => patch({ playwrightHeadless: v })}
                label={t('admin.settings.playwrightHeadless')}
              />
            </div>
            <TextField
              label={t('admin.settings.playwrightExecutable')}
              value={form.playwrightExecutable}
              placeholder="C:\Program Files\Google\Chrome\Application\chrome.exe"
              hint={t('admin.settings.playwrightExecutableHint')}
              onChange={(e) => patch({ playwrightExecutable: e.target.value })}
            />
            {numberField(
              'playwrightTimeoutMinutes',
              'admin.settings.playwrightTimeout',
              'admin.settings.playwrightTimeoutHint',
            )}
          </Card>
        </section>

        <section className="flex min-w-0 flex-col gap-2">
          <SectionTitle>{t('admin.settings.scheduler')}</SectionTitle>
          <Card className="flex flex-col gap-4 p-3.5 shadow-none">
            <div className="flex items-start justify-between gap-4">
              <div className="min-w-0">
                <div className="text-[13.5px] font-medium">
                  {t('admin.settings.schedulerEnabled')}
                </div>
                <div className="text-[12.5px] leading-5 text-muted-foreground">
                  {t('admin.settings.schedulerEnabledDesc')}
                </div>
              </div>
              <Switch
                checked={form.schedulerEnabled}
                onChange={(v) => patch({ schedulerEnabled: v })}
                label={t('admin.settings.schedulerEnabled')}
              />
            </div>
            {numberField(
              'schedulerIntervalSecs',
              'admin.settings.schedulerInterval',
              'admin.settings.schedulerIntervalHint',
            )}
          </Card>
        </section>

        <section className="flex min-w-0 flex-col gap-2">
          <SectionTitle>{t('admin.settings.chatSync')}</SectionTitle>
          <Card className="grid gap-4 p-4 sm:grid-cols-2">
            {numberField(
              'chatSyncIntervalSecs',
              'admin.settings.chatSyncInterval',
              'admin.settings.chatSyncIntervalHint',
            )}
            {numberField(
              'chatSyncLimit',
              'admin.settings.chatSyncLimit',
              'admin.settings.chatSyncLimitHint',
            )}
          </Card>
        </section>

        <section className="flex min-w-0 flex-col gap-2">
          <SectionTitle>{t('admin.settings.realtime')}</SectionTitle>
          <Card className="grid gap-4 p-4 sm:grid-cols-2">
            {numberField(
              'sseHeartbeatSecs',
              'admin.settings.sseHeartbeat',
              'admin.settings.sseHeartbeatHint',
            )}
            {numberField(
              'sseSessionCheckSecs',
              'admin.settings.sseSessionCheck',
              'admin.settings.sseSessionCheckHint',
            )}
            {numberField(
              'fallbackPollSecs',
              'admin.settings.fallbackPoll',
              'admin.settings.fallbackPollHint',
            )}
          </Card>
        </section>
      </form>
    </div>
  )
}
