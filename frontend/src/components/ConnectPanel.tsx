import { useCallback, useEffect, useRef, useState } from 'react'
import type { FormEvent, KeyboardEvent } from 'react'
import {
  Check,
  CircleAlert,
  KeyRound,
  LockKeyhole,
  MessageSquareText,
  QrCode,
  RefreshCw,
  ShieldCheck,
  UserRound,
} from 'lucide-react'
import type { DouyinAccount, DouyinLoginMethod } from '../lib/types'
import { nowMs } from '../lib/format'
import { useI18n } from '../lib/i18n'
import type { TranslationKey } from '../lib/i18n'
import { api, errorMessage } from '../lib/api'
import type { QrStatus } from '../lib/api'
import { Avatar, Badge, Button, PasswordToggle, Spinner, TextField } from './ui'

const METHOD_TABS: Array<{
  id: DouyinLoginMethod
  labelKey: TranslationKey
  icon: typeof QrCode
}> = [
  { id: 'qr', labelKey: 'connect.tabQr', icon: QrCode },
  { id: 'password', labelKey: 'connect.tabPassword', icon: KeyRound },
  { id: 'sms', labelKey: 'connect.tabSms', icon: MessageSquareText },
]

type QrPhase = 'loading' | 'waiting' | 'scanned' | 'confirming' | 'expired' | 'error'
type ConnectMode = 'checking' | 'real' | 'offline'

const QR_COPY: Record<QrPhase, { labelKey: TranslationKey; tone: string }> = {
  loading: { labelKey: 'connect.qrLoading', tone: 'bg-muted-foreground/70' },
  waiting: { labelKey: 'connect.qrWaiting', tone: 'bg-primary' },
  scanned: { labelKey: 'connect.qrScanned', tone: 'bg-warning' },
  confirming: { labelKey: 'connect.qrConfirming', tone: 'bg-info' },
  expired: { labelKey: 'connect.qrExpired', tone: 'bg-warning' },
  error: { labelKey: 'connect.qrError', tone: 'bg-destructive' },
}

function InlineError({ message }: { message: string }) {
  return (
    <div
      role="alert"
      className="flex items-start gap-2 rounded-lg bg-destructive/10 px-3 py-2.5 text-[13px] text-destructive"
    >
      <CircleAlert className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
      <span>{message}</span>
    </div>
  )
}

/** Reports whether the signer sidecar is running, so real Douyin login can be used. */
function useConnectMode() {
  const [mode, setMode] = useState<ConnectMode>('checking')
  const [nonce, setNonce] = useState(0)
  useEffect(() => {
    let alive = true
    api
      .health()
      .then((health) => {
        if (!alive) return
        setMode(health.signer ? 'real' : 'offline')
      })
      .catch(() => {
        if (alive) setMode('offline')
      })
    return () => {
      alive = false
    }
  }, [nonce])
  return {
    mode,
    recheck: () => {
      setMode('checking')
      setNonce((value) => value + 1)
    },
  }
}

/* -------------------------------------------------------------------------- */
/*  QR login — real backend                                                   */
/* -------------------------------------------------------------------------- */

function RealQrLogin({ onAuth }: { onAuth: (account: DouyinAccount) => void }) {
  const { t } = useI18n()
  const tRef = useRef(t)
  useEffect(() => {
    tRef.current = t
  }, [t])
  const onAuthRef = useRef(onAuth)
  useEffect(() => {
    onAuthRef.current = onAuth
  }, [onAuth])

  const [refreshKey, setRefreshKey] = useState(0)
  const [phase, setPhase] = useState<QrPhase>('loading')
  const [qrSrc, setQrSrc] = useState('')
  const [expiresAt, setExpiresAt] = useState(() => nowMs() + 60_000)
  const [secondsLeft, setSecondsLeft] = useState(60)
  const [errorMsg, setErrorMsg] = useState('')

  const apply = useCallback((snapshot: QrStatus) => {
    const expiresAtMs =
      typeof snapshot.expires_at === 'number' && snapshot.expires_at > 0
        ? snapshot.expires_at * 1000
        : null
    if (expiresAtMs !== null) setExpiresAt(expiresAtMs)
    if (snapshot.qr_serial) setQrSrc(api.qrImageUrl(snapshot.qr_serial))
    const pastLocalExpiry = expiresAtMs !== null && expiresAtMs <= Date.now()
    switch (snapshot.status) {
      case 'new':
      case 'loading':
        setPhase((current) =>
          current === 'expired' || pastLocalExpiry ? 'expired' : 'waiting',
        )
        break
      case 'scanned':
        setPhase((current) =>
          current === 'expired' || pastLocalExpiry ? 'expired' : 'scanned',
        )
        break
      case 'confirmed':
        setPhase('confirming')
        break
      case 'done':
        if (snapshot.account) {
          setPhase('confirming')
          onAuthRef.current(snapshot.account)
        } else {
          setPhase('error')
          setErrorMsg(tRef.current('connect.errBridge'))
        }
        break
      case 'expired':
        setPhase('expired')
        break
      case 'error':
      case 'timeout':
        setPhase('error')
        setErrorMsg(snapshot.description || tRef.current('connect.errBridge'))
        break
      default:
        setPhase('waiting')
    }
  }, [])

  useEffect(() => {
    let cancelled = false
    let timer = 0

    const poll = async () => {
      try {
        const snapshot = await api.qrStatus()
        if (cancelled) return
        apply(snapshot)
        if (snapshot.status === 'done' || snapshot.status === 'error' || snapshot.status === 'timeout' || snapshot.status === 'expired') {
          return
        }
        timer = window.setTimeout(poll, 1200)
      } catch (error) {
        if (cancelled) return
        setPhase('error')
        setErrorMsg(errorMessage(error))
      }
    }

    api
      .qrStart()
      .then((snapshot) => {
        if (cancelled) return
        apply(snapshot)
        timer = window.setTimeout(poll, 1200)
      })
      .catch((error) => {
        if (cancelled) return
        setPhase('error')
        setErrorMsg(errorMessage(error))
      })

    return () => {
      cancelled = true
      window.clearTimeout(timer)
    }
  }, [refreshKey, apply])

  useEffect(() => {
    const tick = () => {
      const left = Math.max(0, Math.ceil((expiresAt - Date.now()) / 1000))
      setSecondsLeft(left)
      if (left === 0) {
        setPhase((current) =>
          current === 'waiting' || current === 'scanned' ? 'expired' : current,
        )
      }
    }
    tick()
    const timer = window.setInterval(tick, 500)
    return () => window.clearInterval(timer)
  }, [expiresAt])

  const refresh = () => {
    setPhase('loading')
    setErrorMsg('')
    setQrSrc('')
    setExpiresAt(nowMs() + 60_000)
    setSecondsLeft(60)
    // Drop the existing server flow first so a locally expired QR (possibly
    // due to clock skew) is replaced instead of being returned idempotently.
    void api
      .qrCancel()
      .catch(() => undefined)
      .finally(() => setRefreshKey((value) => value + 1))
  }
  const copy = QR_COPY[phase]
  const showQr = phase !== 'loading' && qrSrc.length > 0 && phase !== 'error'

  return (
    <div className="flex flex-col items-center gap-4 py-1">
      <div className="relative rounded-xl border border-border bg-card p-2.5 shadow-xs">
        <div className="size-[188px] rounded-lg bg-white p-2.5 ring-1 ring-black/5">
          {showQr ? (
            <img
              src={qrSrc}
              alt={t('connect.qrAlt')}
              width="168"
              height="168"
              className={`block size-full rounded-sm object-contain ${phase === 'expired' ? 'opacity-20' : ''}`}
            />
          ) : (
            <div className="flex size-full items-center justify-center bg-white">
              {phase === 'error' ? (
                <QrCode className="size-10 text-muted-foreground" aria-hidden="true" />
              ) : (
                <Spinner className="size-5" />
              )}
            </div>
          )}
        </div>
        {phase === 'expired' && (
          <div className="absolute inset-2.5 flex flex-col items-center justify-center gap-2 rounded-lg bg-white/90 backdrop-blur-[1px]">
            <p className="m-0 text-[13px] font-medium text-foreground">{t('connect.qrExpired')}</p>
            <Button variant="brand" size="sm" iconLeft={<RefreshCw />} onClick={refresh}>
              {t('connect.refreshQr')}
            </Button>
          </div>
        )}
      </div>

      <div className="flex flex-col items-center gap-1 text-center">
        <p aria-live="polite" className="m-0 flex items-center gap-2 text-sm font-medium text-foreground">
          <span className={`size-1.5 rounded-full ${copy.tone}`} aria-hidden="true" />
          {t(copy.labelKey)}
        </p>
        {(phase === 'waiting' || phase === 'scanned') && (
          <p className="m-0 text-[13px] text-muted-foreground">
            {t('connect.qrExpiresIn', { seconds: secondsLeft })}
          </p>
        )}
        {phase === 'error' && errorMsg && (
          <p className="m-0 max-w-72 text-[13px] text-muted-foreground">{errorMsg}</p>
        )}
      </div>

      {phase === 'error' ? (
        <Button variant="secondary" size="sm" iconLeft={<RefreshCw />} onClick={refresh}>
          {t('connect.reload')}
        </Button>
      ) : (
        <ol className="m-0 flex w-full max-w-[330px] list-none flex-col gap-1.5 rounded-xl border border-border bg-muted/40 px-3 py-2.5 text-[13px] text-secondary-foreground">
          <li className="flex items-center gap-2">
            <span className="inline-flex size-[18px] shrink-0 items-center justify-center rounded-full bg-muted text-[12px] font-medium text-secondary-foreground">
              1
            </span>
            {t('connect.step1')}
          </li>
          <li className="flex items-center gap-2">
            <span className="inline-flex size-[18px] shrink-0 items-center justify-center rounded-full bg-muted text-[12px] font-medium text-secondary-foreground">
              2
            </span>
            {t('connect.step2')}
          </li>
          <li className="flex items-center gap-2">
            <span className="inline-flex size-[18px] shrink-0 items-center justify-center rounded-full bg-muted text-[12px] font-medium text-secondary-foreground">
              3
            </span>
            {t('connect.step3')}
          </li>
        </ol>
      )}
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/*  Password login                                                            */
/* -------------------------------------------------------------------------- */

function RealPasswordLogin({ onAuth }: { onAuth: (account: DouyinAccount) => void }) {
  const { t } = useI18n()
  const [account, setAccount] = useState('')
  const [password, setPassword] = useState('')
  const [shown, setShown] = useState(false)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)

  const onSubmit = async (event: FormEvent) => {
    event.preventDefault()
    if (busy) return
    if (!account.trim()) {
      setError(t('connect.errAccountRequired'))
      return
    }
    if (password.length < 6) {
      setError(t('connect.errPasswordMin'))
      return
    }
    setError('')
    setBusy(true)
    try {
      const workspace = await api.passwordLogin({ account: account.trim(), password })
      if (!workspace.douyin) throw new Error(t('connect.errBridge'))
      onAuth(workspace.douyin)
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <form className="flex flex-col gap-4 py-1" onSubmit={onSubmit} noValidate>
      <TextField
        label={t('connect.accountLabel')}
        placeholder={t('connect.accountPlaceholder')}
        autoComplete="username"
        value={account}
        onChange={(event) => {
          setAccount(event.target.value)
          if (error) setError('')
        }}
        leading={<UserRound aria-hidden="true" />}
        error={error && !account.trim() ? error : undefined}
      />
      <TextField
        label={t('connect.passwordLabel')}
        placeholder={t('connect.passwordPlaceholder')}
        type={shown ? 'text' : 'password'}
        autoComplete="current-password"
        value={password}
        onChange={(event) => {
          setPassword(event.target.value)
          if (error) setError('')
        }}
        leading={<LockKeyhole aria-hidden="true" />}
        trailing={<PasswordToggle shown={shown} onToggle={() => setShown((value) => !value)} />}
        error={error && account.trim() && password.length < 6 ? error : undefined}
      />
      {error && account.trim() && password.length >= 6 && <InlineError message={error} />}
      <Button variant="brand" size="lg" type="submit" loading={busy} className="w-full">
        {busy ? t('connect.connecting') : t('connect.loginConnect')}
      </Button>
      <p className="m-0 flex items-start gap-1.5 text-[13px] text-muted-foreground">
        <ShieldCheck className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
        {t('connect.passwordNote')}
      </p>
    </form>
  )
}

/* -------------------------------------------------------------------------- */
/*  SMS login                                                                 */
/* -------------------------------------------------------------------------- */

function RealSmsLogin() {
  const { t } = useI18n()
  return (
    <div className="flex flex-col gap-3 py-1">
      <InlineError message={t('connect.smsUnavailable')} />
      <p className="m-0 flex items-start gap-1.5 text-[13px] text-muted-foreground">
        <ShieldCheck className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
        {t('connect.smsNote')}
      </p>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/*  Connect panel                                                             */
/* -------------------------------------------------------------------------- */

export function ConnectPanel({
  onComplete,
  ctaLabel,
}: {
  onComplete: (account: DouyinAccount) => void
  ctaLabel?: string
}) {
  const { t } = useI18n()
  const { mode, recheck } = useConnectMode()
  const [method, setMethod] = useState<DouyinLoginMethod>('qr')
  const [result, setResult] = useState<DouyinAccount | null>(null)
  const tabRefs = useRef<Array<HTMLButtonElement | null>>([])
  const successRef = useRef<HTMLDivElement>(null)

  // The form is replaced in place on success, so explicitly move focus to the
  // primary next step and let assistive tech announce the completed connection.
  useEffect(() => {
    if (!result) return
    successRef.current?.querySelector<HTMLElement>('[data-autofocus]')?.focus()
  }, [result])

  const handleTabKey = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    if (event.key !== 'ArrowRight' && event.key !== 'ArrowLeft' && event.key !== 'Home' && event.key !== 'End') {
      return
    }
    event.preventDefault()
    let nextIndex = index
    if (event.key === 'ArrowRight') nextIndex = (index + 1) % METHOD_TABS.length
    if (event.key === 'ArrowLeft') nextIndex = (index - 1 + METHOD_TABS.length) % METHOD_TABS.length
    if (event.key === 'Home') nextIndex = 0
    if (event.key === 'End') nextIndex = METHOD_TABS.length - 1
    const next = METHOD_TABS[nextIndex]
    setMethod(next.id)
    tabRefs.current[nextIndex]?.focus()
  }

  if (result) {
    return (
      <div ref={successRef} className="flex flex-col items-center gap-4 py-4 text-center">
        <p role="alert" className="sr-only">
          {t('connect.successSr')}
        </p>
        <span className="flex size-14 items-center justify-center rounded-full bg-success/10 text-success">
          <Check className="size-7" strokeWidth={2} aria-hidden="true" />
        </span>
        <div>
          <h3 className="m-0 text-lg font-semibold tracking-tight text-foreground">{t('connect.successTitle')}</h3>
          <p className="mx-auto mt-1 max-w-[36ch] text-sm text-secondary-foreground">
            {t('connect.successDesc')}
          </p>
        </div>
        <div className="flex w-full items-center gap-3 rounded-lg bg-muted/50 p-3 text-left shadow-xs">
          <Avatar name={result.nickname} src={result.avatar} tone="sky" size={40} />
          <div className="min-w-0 flex-1">
            <p className="m-0 truncate text-sm font-medium text-foreground">{result.nickname}</p>
            <p className="m-0 truncate text-[13px] text-muted-foreground">{result.douyinId}</p>
          </div>
          <Badge tone="success" dot>
            {t('common.connected')}
          </Badge>
        </div>
        <Button
          variant="brand"
          size="lg"
          className="mt-1 w-full"
          onClick={() => onComplete(result)}
          data-autofocus
        >
          {ctaLabel ?? t('onboarding.cta')}
        </Button>
      </div>
    )
  }

  if (mode === 'checking') {
    return (
      <div className="flex flex-col items-center justify-center gap-3 py-10" aria-busy="true">
        <Spinner className="size-5 text-muted-foreground" />
        <p className="m-0 text-[13px] text-muted-foreground">{t('connect.qrLoading')}</p>
      </div>
    )
  }

  if (mode === 'offline') {
    return (
      <div className="flex flex-col gap-3 py-2">
        <InlineError message={t('connect.errUnreachable')} />
        <Button variant="secondary" size="sm" iconLeft={<RefreshCw />} onClick={recheck}>
          {t('connect.reload')}
        </Button>
      </div>
    )
  }

  return (
    <div className="flex flex-col gap-4">
      <div
        role="tablist"
        aria-label={t('connect.chooseMethod')}
        className="grid grid-cols-3 gap-px rounded-lg bg-muted p-0.5"
      >
        {METHOD_TABS.map((tab, index) => {
          const active = method === tab.id
          const Icon = tab.icon
          return (
            <button
              key={tab.id}
              ref={(node) => {
                tabRefs.current[index] = node
              }}
              type="button"
              role="tab"
              id={`connect-tab-${tab.id}`}
              aria-selected={active}
              aria-controls={`connect-panel-${tab.id}`}
              tabIndex={active ? 0 : -1}
              onClick={() => setMethod(tab.id)}
              onKeyDown={(event) => handleTabKey(event, index)}
              className={`inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-md px-1.5 text-[13px] font-medium transition-colors duration-150 ease-out outline-none focus-visible:ring-2 focus-visible:ring-ring/35 ${
                active
                  ? 'bg-card text-foreground shadow-xs'
                  : 'text-muted-foreground hover:text-secondary-foreground'
              }`}
            >
              <Icon className="hidden size-3.5 sm:block" aria-hidden="true" />
              {t(tab.labelKey)}
            </button>
          )
        })}
      </div>

      <div
        role="tabpanel"
        id={`connect-panel-${method}`}
        aria-labelledby={`connect-tab-${method}`}
      >
        {method === 'qr' && <RealQrLogin onAuth={setResult} />}
        {method === 'password' && <RealPasswordLogin onAuth={setResult} />}
        {method === 'sms' && <RealSmsLogin />}
      </div>
    </div>
  )
}
