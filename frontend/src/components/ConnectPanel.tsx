import { useCallback, useEffect, useRef, useState } from 'react'
import type { FormEvent, KeyboardEvent } from 'react'
import { AnimatePresence, motion, useReducedMotion } from 'motion/react'
import {
  Check,
  CircleAlert,
  KeyRound,
  LockKeyhole,
  MessageSquareText,
  MonitorSmartphone,
  QrCode,
  RefreshCw,
  ShieldCheck,
  Smartphone,
  UserRound,
} from 'lucide-react'
import type { DouyinAccount, DouyinLoginMethod, ToastFn } from '../lib/types'
import { nowMs } from '../lib/format'
import { EASE_IN, EASE_OUT, SPRING_POP } from '../lib/motion'
import { useI18n } from '../lib/i18n'
import type { TranslationKey } from '../lib/i18n'
import { ApiError, api, errorMessage } from '../lib/api'
import type {
  PlaywrightLoginSnapshot,
  QrSendCodeResult,
  QrStatus,
  QrValidateResult,
} from '../lib/api'
import { Avatar, Badge, Button, PasswordToggle, Spinner, TextField } from './ui'
import { Input } from './ui/input'

const METHOD_TABS: Array<{
  id: DouyinLoginMethod
  labelKey: TranslationKey
  icon: typeof QrCode
}> = [
  { id: 'qr', labelKey: 'connect.tabQr', icon: QrCode },
  { id: 'password', labelKey: 'connect.tabPassword', icon: KeyRound },
  { id: 'sms', labelKey: 'connect.tabSms', icon: MessageSquareText },
  { id: 'playwright', labelKey: 'connect.tabPlaywright', icon: MonitorSmartphone },
]

/** Methods enabled when the backend health payload does not list any. */
const ALL_LOGIN_METHODS: Record<DouyinLoginMethod, boolean> = {
  qr: true,
  password: true,
  sms: true,
  playwright: true,
}

type QrPhase =
  | 'loading'
  | 'waiting'
  | 'scanned'
  | 'verify'
  | 'confirming'
  | 'expired'
  | 'error'
  | 'rateLimited'
type ConnectMode = 'checking' | 'real' | 'offline'

const QR_COPY: Record<QrPhase, { labelKey: TranslationKey; tone: string }> = {
  loading: { labelKey: 'connect.qrLoading', tone: 'bg-muted-foreground/70' },
  waiting: { labelKey: 'connect.qrWaiting', tone: 'bg-primary' },
  scanned: { labelKey: 'connect.qrScanned', tone: 'bg-warning' },
  verify: { labelKey: 'connect.qrVerify', tone: 'bg-warning' },
  confirming: { labelKey: 'connect.qrConfirming', tone: 'bg-info' },
  expired: { labelKey: 'connect.qrExpired', tone: 'bg-warning' },
  error: { labelKey: 'connect.qrError', tone: 'bg-destructive' },
  rateLimited: { labelKey: 'connect.rateLimitedTitle', tone: 'bg-warning' },
}

const RATE_LIMIT_PATTERN =
  /限流|太频繁|过于频繁|尝试次数过多|too many (?:requests|attempts|login)|rate.?limit/i

/** True when a failed request was rejected because of throttled login attempts. */
function isRateLimitedError(error: unknown): boolean {
  return (
    (error instanceof ApiError && error.status === 429) ||
    RATE_LIMIT_PATTERN.test(errorMessage(error))
  )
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

/** Persistent explanation shown while login attempts are being rate-limited. */
function RateLimitNotice() {
  const { t } = useI18n()
  return (
    <div
      role="alert"
      aria-live="assertive"
      className="flex w-full flex-col items-center gap-2 rounded-xl border border-warning/25 bg-warning/10 px-4 py-4 text-center"
    >
      <span className="inline-flex size-9 items-center justify-center rounded-full bg-warning/15 text-warning">
        <CircleAlert className="size-5" aria-hidden="true" />
      </span>
      <p className="m-0 text-sm font-semibold text-foreground">{t('connect.rateLimitedTitle')}</p>
      <p className="m-0 text-[13px] leading-5 text-secondary-foreground">
        {t('connect.rateLimitedDesc')}
      </p>
    </div>
  )
}

/** Backend calls used by the in-page second-verification panel. */
interface VerifyActions {
  sendCode: () => Promise<QrSendCodeResult>
  validateCode: (code: string) => Promise<QrValidateResult>
  startQr: () => Promise<{ verify?: QrStatus['verify'] }>
  qrImageUrl: (serial: number) => string
}

/** In-page second verification (Douyin 2046) via an SMS verify_way. */
function SmsVerifyForm({
  mobile,
  toast,
  sendCode: requestCode,
  validateCode: verifyCode,
}: {
  mobile?: string
  toast: ToastFn
  sendCode: () => Promise<QrSendCodeResult>
  validateCode: (code: string) => Promise<QrValidateResult>
}) {
  const { t } = useI18n()
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState<'send' | 'verify' | null>(null)
  const [cooldown, setCooldown] = useState(0)
  const [note, setNote] = useState('')

  useEffect(() => {
    if (cooldown <= 0) return
    const timer = window.setTimeout(() => setCooldown((value) => value - 1), 1000)
    return () => window.clearTimeout(timer)
  }, [cooldown])

  const sendCode = async () => {
    if (busy) return
    setBusy('send')
    try {
      const result = await requestCode()
      if (!result.ok) throw new Error(result.message || t('connect.qrError'))
      setCooldown(Math.max(1, result.retry_after || 60))
      const to = result.mobile || mobile
      setNote(t('connect.smsSent') + (to ? ` (${to})` : ''))
    } catch (err) {
      toast(errorMessage(err), { tone: 'error' })
    } finally {
      setBusy(null)
    }
  }

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (busy) return
    const value = code.trim()
    if (!/^\d{6}$/.test(value)) {
      toast(t('connect.smsInvalid'), { tone: 'error' })
      return
    }
    setBusy('verify')
    try {
      const result = await verifyCode(value)
      if (!result.ok) throw new Error(result.message || t('connect.qrError'))
      setNote(t('connect.smsPassed'))
      setCode('')
    } catch (err) {
      toast(errorMessage(err), { tone: 'error' })
    } finally {
      setBusy(null)
    }
  }

  return (
    <form
      className="flex w-full flex-col gap-2.5 rounded-xl border border-border bg-muted/40 p-3"
      onSubmit={submit}
      noValidate
    >
      <p className="m-0 text-[13px] leading-5 text-secondary-foreground">{t('connect.smsHint')}</p>
      <div className="flex gap-2">
        <Input
          aria-label={t('connect.smsCodePlaceholder')}
          placeholder={t('connect.smsCodePlaceholder')}
          inputMode="numeric"
          autoComplete="one-time-code"
          maxLength={6}
          value={code}
          onChange={(event) => {
            setCode(event.target.value.replace(/\D/g, '').slice(0, 6))
          }}
          className="px-3"
        />
        <Button
          variant="secondary"
          size="base"
          type="button"
          className="px-3 text-[13px]"
          loading={busy === 'send'}
          disabled={busy !== null || cooldown > 0}
          onClick={sendCode}
        >
          {busy === 'send'
            ? t('connect.smsSending')
            : cooldown > 0
              ? `${t('connect.smsResend')} ${cooldown}s`
              : t('connect.smsSend')}
        </Button>
      </div>
      <Button
        variant="brand"
        size="base"
        type="submit"
        className="mt-0.5 w-full"
        loading={busy === 'verify'}
        disabled={busy !== null}
      >
        {busy === 'verify' ? t('connect.smsSubmitting') : t('connect.smsSubmit')}
      </Button>
      <AnimatePresence initial={false}>
        {note && (
          <motion.p
            key="sms-note"
            initial={{ opacity: 0, y: -4, height: 0 }}
            animate={{ opacity: 1, y: 0, height: 'auto' }}
            exit={{ opacity: 0, y: -4, height: 0 }}
            transition={{ duration: 0.22, ease: EASE_OUT }}
            className="m-0 overflow-hidden text-[13px] leading-5 text-success"
          >
            {note}
          </motion.p>
        )}
      </AnimatePresence>
    </form>
  )
}

const QR_VERIFY_COPY: Record<string, TranslationKey> = {
  new: 'connect.qrVerifyScan',
  scanned: 'connect.qrVerifyScanned',
  confirmed: 'connect.qrVerifyPassed',
  refused: 'connect.qrVerifyRefused',
  expired: 'connect.qrVerifyExpired',
  error: 'connect.qrVerifyError',
}

/** Second verification via `qr_code_verify`: scan with the original, already signed-in device. */
function QrVerifyForm({
  verify,
  toast,
  onVerify,
  startVerify,
  imageUrl,
}: {
  verify: NonNullable<QrStatus['verify']>
  toast: ToastFn
  onVerify: (verify: NonNullable<QrStatus['verify']> | null) => void
  startVerify: () => Promise<{ verify?: QrStatus['verify'] }>
  imageUrl: (serial: number) => string
}) {
  const { t } = useI18n()
  const prefersReducedMotion = useReducedMotion()
  const [busy, setBusy] = useState(false)
  const qr = verify.qr
  const status = qr?.status ?? ''
  const canStart = !qr || status === 'expired' || status === 'error' || status === 'refused'
  const hasImage = Boolean(qr?.image_serial)
  const autoStartedRef = useRef(false)
  // True once this form has observed a backend-issued verification QR.
  // When the backend drops it (release grace elapsed), a fresh challenge must
  // be fetched automatically instead of leaving the old green check on screen.
  const hadQrRef = useRef(false)

  const start = useCallback(async () => {
    if (busy) return
    setBusy(true)
    try {
      const snapshot = await startVerify()
      onVerify(snapshot.verify ?? null)
    } catch (err) {
      toast(errorMessage(err), { tone: 'error' })
    } finally {
      setBusy(false)
    }
  }, [busy, onVerify, startVerify, toast])

  // Choosing the QR method is the active choice: fetch its QR right away
  // instead of asking the user to press a second button. Errors remain
  // retryable through the button below.
  useEffect(() => {
    if (qr) {
      hadQrRef.current = true
      return
    }
    if (hadQrRef.current) {
      // The previous verification QR was cleared by the backend; start the
      // next challenge once automatically.
      hadQrRef.current = false
      autoStartedRef.current = false
    }
    if (autoStartedRef.current) return
    autoStartedRef.current = true
    void start()
  }, [qr, start])

  let statusText = ''
  if (qr) {
    if (status === 'error') statusText = qr.description || t('connect.qrVerifyError')
    else if (status === 'refused' && qr.description) statusText = qr.description
    else statusText = t(QR_VERIFY_COPY[status] ?? 'connect.qrVerifyError')
  } else if (busy) {
    statusText = t('connect.qrVerifyLoading')
  }

  const statusTone =
    status === 'error'
      ? 'bg-destructive'
      : status === 'confirmed'
        ? 'bg-success'
        : status === 'scanned'
          ? 'animate-status-breathe bg-info'
          : status === 'new'
            ? 'animate-status-breathe bg-warning'
            : 'bg-muted-foreground/60'
  const statusTextTone =
    status === 'error'
      ? 'text-destructive'
      : status === 'confirmed'
        ? 'text-success'
        : 'text-secondary-foreground'
  const dimmedImage =
    status === 'confirmed' || status === 'expired' || status === 'error' || status === 'refused'

  return (
    <div className="flex w-full flex-col gap-2.5 rounded-xl border border-border bg-muted/40 p-3">
      <p className="m-0 text-[13px] leading-5 text-secondary-foreground">{t('connect.qrVerifyHint')}</p>
      <div className="flex justify-center">
        <div className="relative rounded-2xl border border-border bg-white p-2.5 shadow-sm">
          <div className="relative size-[168px] overflow-hidden rounded-lg bg-white">
            <AnimatePresence initial={false}>
              {hasImage && qr?.image_serial ? (
                <motion.img
                  key={qr.image_serial}
                  src={imageUrl(qr.image_serial)}
                  alt={t('connect.qrVerifyAlt')}
                  width="168"
                  height="168"
                  initial={
                    prefersReducedMotion
                      ? { opacity: 0 }
                      : { opacity: 0, scale: 0.92, filter: 'blur(6px)' }
                  }
                  animate={{
                    opacity: dimmedImage ? 0.25 : 1,
                    scale: 1,
                    filter: dimmedImage ? 'blur(1.5px)' : 'blur(0px)',
                  }}
                  exit={{ opacity: 0, scale: 0.94 }}
                  transition={{ duration: 0.28, ease: EASE_OUT }}
                  className="absolute inset-0 block size-full object-contain"
                />
              ) : (
                <motion.div
                  key="verify-qr-placeholder"
                  initial={{ opacity: 0, scale: 0.9 }}
                  animate={
                    prefersReducedMotion
                      ? { opacity: 0.8, scale: 1 }
                      : { opacity: [0.5, 0.95, 0.5], scale: [0.97, 1.03, 0.97] }
                  }
                  exit={{ opacity: 0, scale: 0.94 }}
                  transition={
                    prefersReducedMotion
                      ? { duration: 0.2 }
                      : { duration: 2, repeat: Infinity, ease: 'easeInOut' }
                  }
                  className="pointer-events-none absolute inset-0 flex items-center justify-center"
                >
                  <QrCode className="size-11 text-neutral-400" aria-hidden="true" />
                </motion.div>
              )}
            </AnimatePresence>
            {status === 'new' && !prefersReducedMotion && (
              <motion.span
                aria-hidden="true"
                className="pointer-events-none absolute inset-x-2 top-0 h-9 rounded-full bg-linear-to-b from-transparent via-brand-emerald/30 to-transparent"
                animate={{ y: [0, 132, 0] }}
                transition={{ duration: 3.2, repeat: Infinity, ease: 'easeInOut' }}
              />
            )}
            <AnimatePresence initial={false}>
              {status === 'scanned' && (
                <motion.span
                  key="scanned"
                  initial={{ opacity: 0, scale: 0.5 }}
                  animate={{ opacity: 1, scale: 1 }}
                  exit={{ opacity: 0, scale: 0.8 }}
                  transition={SPRING_POP}
                  className="pointer-events-none absolute right-2 bottom-2 inline-flex size-7 items-center justify-center rounded-full bg-info text-white shadow-md ring-2 ring-white"
                >
                  <Check className="size-4" aria-hidden="true" />
                </motion.span>
              )}
              {status === 'confirmed' && (
                <motion.span
                  key="confirmed"
                  initial={{ opacity: 0, scale: 0.5 }}
                  animate={{ opacity: 1, scale: 1 }}
                  transition={SPRING_POP}
                  className="pointer-events-none absolute inset-0 m-auto inline-flex size-12 items-center justify-center rounded-full bg-success text-white shadow-lg ring-4 ring-white/60"
                >
                  <Check className="size-6" aria-hidden="true" />
                </motion.span>
              )}
              {(status === 'expired' || status === 'error' || status === 'refused') && (
                <motion.span
                  key="stale"
                  initial={{ opacity: 0, scale: 0.7 }}
                  animate={{ opacity: 1, scale: 1 }}
                  exit={{ opacity: 0 }}
                  transition={{ duration: 0.2 }}
                  className="pointer-events-none absolute inset-0 m-auto inline-flex size-10 items-center justify-center rounded-full bg-destructive/10 text-destructive ring-1 ring-destructive/20"
                >
                  <RefreshCw className="size-5" aria-hidden="true" />
                </motion.span>
              )}
            </AnimatePresence>
          </div>
        </div>
      </div>
      <div className="flex min-h-5 items-center justify-center gap-2 text-center text-[13px]">
        {statusText ? (
          <>
            <span className={`size-1.5 shrink-0 rounded-full ${statusTone}`} aria-hidden="true" />
            <AnimatePresence mode="wait" initial={false}>
              <motion.span
                key={statusText}
                role="status"
                aria-live="polite"
                initial={{ opacity: 0, y: 4 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.18, ease: EASE_OUT }}
                className={`leading-5 ${statusTextTone}`}
              >
                {statusText}
              </motion.span>
            </AnimatePresence>
          </>
        ) : null}
      </div>
      {canStart ? (
        <Button
          variant="brand"
          size="base"
          type="button"
          className="w-full"
          loading={busy}
          disabled={busy}
          onClick={() => {
            void start()
          }}
        >
          {busy
            ? t('connect.qrVerifyLoading')
            : qr
              ? t('connect.qrVerifyRefresh')
              : t('connect.qrVerifyGet')}
        </Button>
      ) : null}
    </div>
  )
}

/** Douyin 2046 second verification: SMS code and/or original-device QR scan. */
function SecondVerifyPanel({
  verify,
  toast,
  onVerify,
  actions,
}: {
  verify: NonNullable<QrStatus['verify']>
  toast: ToastFn
  onVerify: (verify: NonNullable<QrStatus['verify']> | null) => void
  actions: VerifyActions
}) {
  const { t } = useI18n()
  const smsOk = verify.sms_available
  // Every 2046 login challenge can request a dedicated verification QR, even
  // when Douyin's `verify_ways` only advertises SMS / face / password.
  const qrOk = true
  const [method, setMethod] = useState<'sms' | 'qr'>(() => (smsOk ? 'sms' : 'qr'))

  if (!smsOk && !qrOk) return null

  const activeKey = method === 'sms' && smsOk ? 'sms' : qrOk ? 'qr' : 'sms'

  return (
    <div className="flex w-full max-w-[400px] flex-col gap-3">
      <p className="m-0 flex items-center justify-center gap-1.5 text-[13px] font-medium text-secondary-foreground">
        <ShieldCheck className="size-3.5 text-brand-strong" aria-hidden="true" />
        {t('connect.verifyTitle')}
      </p>
      {smsOk && qrOk ? (
        <div
          role="tablist"
          aria-label={t('connect.verifyMethods')}
          className="relative flex flex-wrap gap-px rounded-lg bg-muted p-0.5"
        >
          {(['sms', 'qr'] as const).map((id) => {
            const selected = activeKey === id
            const Icon = id === 'sms' ? MessageSquareText : QrCode
            return (
              <motion.button
                key={id}
                type="button"
                role="tab"
                aria-selected={selected}
                whileTap={{ scale: 0.98 }}
                onClick={() => setMethod(id)}
                className={`relative inline-flex h-8 flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-md px-2 text-[13px] font-medium whitespace-nowrap outline-none transition-colors duration-150 ease-out focus-visible:ring-2 focus-visible:ring-ring/35 ${
                  selected ? 'text-foreground' : 'text-muted-foreground hover:text-secondary-foreground'
                }`}
              >
                {selected && (
                  <motion.span
                    layoutId="second-verify-method-pill"
                    className="absolute inset-0 rounded-md bg-card shadow-xs"
                    transition={SPRING_POP}
                  />
                )}
                <span className="relative z-10 inline-flex items-center gap-1.5">
                  <Icon className="size-3.5 shrink-0" aria-hidden="true" />
                  {t(id === 'sms' ? 'connect.smsTab' : 'connect.qrVerifyTab')}
                </span>
              </motion.button>
            )
          })}
        </div>
      ) : null}
      <AnimatePresence mode="wait" initial={false}>
        <motion.div
          key={activeKey}
          role="tabpanel"
          initial={{ opacity: 0, y: 8, scale: 0.985 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          exit={{
            opacity: 0,
            y: -6,
            scale: 0.985,
            transition: { duration: 0.14, ease: EASE_IN },
          }}
          transition={{ duration: 0.22, ease: EASE_OUT }}
        >
          {activeKey === 'sms' ? (
            <SmsVerifyForm
              mobile={verify.sms_mobile}
              toast={toast}
              sendCode={actions.sendCode}
              validateCode={actions.validateCode}
            />
          ) : (
            <QrVerifyForm
              verify={verify}
              toast={toast}
              onVerify={onVerify}
              startVerify={actions.startQr}
              imageUrl={actions.qrImageUrl}
            />
          )}
        </motion.div>
      </AnimatePresence>
    </div>
  )
}

const QR_VERIFY_ACTIONS: VerifyActions = {
  sendCode: api.qrSendCode,
  validateCode: api.qrValidateCode,
  startQr: api.qrVerifyStart,
  qrImageUrl: api.qrVerifyImageUrl,
}

const SMS_VERIFY_ACTIONS: VerifyActions = {
  sendCode: api.sendDouyinSmsVerifyCode,
  validateCode: api.validateDouyinSmsVerifyCode,
  startQr: api.smsVerifyStart,
  qrImageUrl: api.smsVerifyImageUrl,
}

/**
 * Reports whether the signer sidecar is running and which sign-in methods the
 * admin console currently offers. Protocol methods need the signer; the
 * optional Playwright browser login needs its local worker.
 */
function useConnectMode() {
  const [mode, setMode] = useState<ConnectMode>('checking')
  const [loginMethods, setLoginMethods] = useState<Record<DouyinLoginMethod, boolean>>(
    ALL_LOGIN_METHODS,
  )
  const [playwrightReady, setPlaywrightReady] = useState(false)
  const [nonce, setNonce] = useState(0)
  useEffect(() => {
    let alive = true
    api
      .health()
      .then((health) => {
        if (!alive) return
        setMode(health.signer ? 'real' : 'offline')
        setLoginMethods({
          qr: health.loginMethods?.qr ?? true,
          password: health.loginMethods?.password ?? true,
          sms: health.loginMethods?.sms ?? true,
          playwright: health.loginMethods?.playwright ?? true,
        })
        setPlaywrightReady(Boolean(health.playwright?.ready))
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
    loginMethods,
    playwrightReady,
    recheck: () => {
      setMode('checking')
      setNonce((value) => value + 1)
    },
  }
}

/* -------------------------------------------------------------------------- */
/*  QR login — real backend                                                   */
/* -------------------------------------------------------------------------- */

function RealQrLogin({
  onAuth,
  toast,
}: {
  onAuth: (account: DouyinAccount) => void
  toast: ToastFn
}) {
  const { t } = useI18n()
  const tRef = useRef(t)
  useEffect(() => {
    tRef.current = t
  }, [t])
  const toastRef = useRef(toast)
  useEffect(() => {
    toastRef.current = toast
  }, [toast])
  const lastPhaseRef = useRef<QrPhase>('loading')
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
  const [verify, setVerify] = useState<QrStatus['verify'] | null>(null)

  const apply = useCallback((snapshot: QrStatus) => {
    // `expires_at` is on Douyin's clock and doubles as the QR fetch time, so a
    // local clock that runs ahead would make every fresh QR look expired at
    // once. Prefer the server-measured remaining lifetime when available.
    const expiresInSecs =
      typeof snapshot.expires_in_secs === 'number' && Number.isFinite(snapshot.expires_in_secs)
        ? Math.max(0, snapshot.expires_in_secs)
        : null
    const expiresAtMs =
      expiresInSecs !== null
        ? Date.now() + expiresInSecs * 1000
        : typeof snapshot.expires_at === 'number' && snapshot.expires_at > 0
          ? snapshot.expires_at * 1000
          : null
    if (expiresAtMs !== null) setExpiresAt(expiresAtMs)
    if (snapshot.qr_serial) setQrSrc(api.qrImageUrl(snapshot.qr_serial))
    setVerify(snapshot.status === 'verify' ? (snapshot.verify ?? null) : null)
    const prevPhase = lastPhaseRef.current
    // Douyin throttles login attempts after too many tries (error_code=7).
    // Show that explicitly instead of pretending to wait for a scan; the
    // backend keeps polling and hides the flag once the limit clears. A flow
    // that has already confirmed/done must still finish normally.
    if (
      snapshot.rate_limited &&
      snapshot.status !== 'done' &&
      snapshot.status !== 'confirmed'
    ) {
      setPhase('rateLimited')
      setErrorMsg('')
      lastPhaseRef.current = 'rateLimited'
      return
    }
    switch (snapshot.status) {
      case 'new':
      case 'loading':
        setPhase('waiting')
        setErrorMsg('')
        lastPhaseRef.current = 'waiting'
        break
      case 'scanned':
        setPhase('scanned')
        setErrorMsg('')
        lastPhaseRef.current = 'scanned'
        break
      case 'verify':
        // Douyin's second-step (new device) verification: keep the QR on
        // screen and keep polling the same token; the phone completes it.
        setPhase('verify')
        setErrorMsg(snapshot.description || '')
        lastPhaseRef.current = 'verify'
        break
      case 'confirmed':
        setPhase('confirming')
        lastPhaseRef.current = 'confirming'
        break
      case 'done':
        if (snapshot.account) {
          setPhase('confirming')
          onAuthRef.current(snapshot.account)
          lastPhaseRef.current = 'confirming'
        } else {
          const msg = tRef.current('connect.errBridge')
          setPhase('error')
          setErrorMsg(msg)
          if (prevPhase !== 'error') toastRef.current(msg, { tone: 'error' })
          lastPhaseRef.current = 'error'
        }
        break
      case 'expired': {
        const msg = snapshot.description || tRef.current('connect.qrExpired')
        setPhase('expired')
        setErrorMsg(msg)
        if (prevPhase !== 'expired') toastRef.current(msg, { tone: 'error' })
        lastPhaseRef.current = 'expired'
        break
      }
      case 'error':
      case 'timeout': {
        const msg = snapshot.description || tRef.current('connect.errBridge')
        setPhase('error')
        setErrorMsg(msg)
        if (prevPhase !== 'error') toastRef.current(msg, { tone: 'error' })
        lastPhaseRef.current = 'error'
        break
      }
      default:
        setPhase('waiting')
        lastPhaseRef.current = 'waiting'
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
        // Keep polling through `expired`: the backend rotates to a fresh QR
        // on its own (Douyin's code only lives ~60s) and the next snapshot
        // carries the new qr_serial / expiry.
        if (snapshot.status === 'done' || snapshot.status === 'error' || snapshot.status === 'timeout') {
          return
        }
        timer = window.setTimeout(poll, 1200)
      } catch (error) {
        if (cancelled) return
        if (isRateLimitedError(error)) {
          setPhase('rateLimited')
          setErrorMsg('')
          lastPhaseRef.current = 'rateLimited'
          timer = window.setTimeout(() => {
            if (!cancelled) setRefreshKey((value) => value + 1)
          }, 10_000)
          return
        }
        setPhase('error')
        setErrorMsg(errorMessage(error))
        toastRef.current(errorMessage(error), { tone: 'error' })
        // A cancelled/expired flow returns 404 here; re-running the effect
        // calls qrStart again and resumes polling with a fresh flow instead of
        // leaving the page dead on a stale QR image.
        timer = window.setTimeout(() => {
          if (!cancelled) setRefreshKey((value) => value + 1)
        }, 2000)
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
        if (isRateLimitedError(error)) {
          setPhase('rateLimited')
          setErrorMsg('')
          lastPhaseRef.current = 'rateLimited'
          timer = window.setTimeout(() => {
            if (!cancelled) setRefreshKey((value) => value + 1)
          }, 10_000)
          return
        }
        setPhase('error')
        setErrorMsg(errorMessage(error))
        toastRef.current(errorMessage(error), { tone: 'error' })
        timer = window.setTimeout(() => {
          if (!cancelled) setRefreshKey((value) => value + 1)
        }, 2500)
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
        // Wait for the server's refreshed QR rather than declaring the login
        // dead; an explicit `expired` snapshot from the server still shows
        // the refresh overlay. Leave `scanned` alone: its token is already
        // consumed, so the backend (not the local countdown) decides when an
        // unconfirmed scan has expired and needs a manual refresh.
        setPhase((current) => (current === 'waiting' ? 'loading' : current))
      }
    }
    tick()
    const timer = window.setInterval(tick, 500)
    return () => window.clearInterval(timer)
  }, [expiresAt])

  const refresh = () => {
    setPhase('loading')
    lastPhaseRef.current = 'loading'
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
  // After a scan the backend keeps polling the same token (the phone's
  // confirmation can outlive the image's 60s display timer). Once the local
  // countdown reaches zero, still offer a manual refresh instead of leaving
  // the user with a dead-looking scanned state. A late confirmation from the
  // server still wins and removes this overlay.
  const expireOverlay = phase === 'expired' || (phase === 'scanned' && secondsLeft === 0)
  // During second verification the login QR has already been consumed (and
  // scanning it again makes Douyin show "QR code can only be scanned once").
  // Show only the verification QR so there is exactly one code to scan.
  const showLoginQr = phase !== 'verify'

  // Rate-limited: hide the (useless) QR and instructions, explain that login
  // is blocked because of too many attempts, and let the user retry manually
  // while the poll loop keeps checking for automatic recovery.
  if (phase === 'rateLimited') {
    return (
      <div className="flex flex-col items-center gap-4 py-1">
        <RateLimitNotice />
        <Button variant="secondary" size="sm" iconLeft={<RefreshCw />} onClick={refresh}>
          {t('connect.refreshQr')}
        </Button>
      </div>
    )
  }

  return (
    <div className="flex flex-col items-center gap-4 py-1">
      {showLoginQr && (
        <div className="relative rounded-xl border border-border bg-card p-2.5 shadow-xs">
          <div className="size-[188px] rounded-lg bg-white p-2.5 ring-1 ring-black/5">
            {showQr ? (
              <img
                src={qrSrc}
                alt={t('connect.qrAlt')}
                width="168"
                height="168"
                className={`block size-full rounded-sm object-contain ${expireOverlay ? 'opacity-20' : ''}`}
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
          {expireOverlay && (
            <div className="absolute inset-2.5 flex flex-col items-center justify-center gap-2 rounded-lg bg-white/90 backdrop-blur-[1px]">
              <p className="m-0 text-[13px] font-medium text-foreground">{t('connect.qrExpired')}</p>
              <Button variant="brand" size="sm" iconLeft={<RefreshCw />} onClick={refresh}>
                {t('connect.refreshQr')}
              </Button>
            </div>
          )}
        </div>
      )}

      <div className="flex flex-col items-center gap-1 text-center">
        <p aria-live="polite" className="m-0 flex items-center gap-2 text-sm font-medium text-foreground">
          <span className={`size-1.5 rounded-full ${copy.tone}`} aria-hidden="true" />
          {t(copy.labelKey)}
        </p>
        {(phase === 'waiting' || phase === 'scanned') && secondsLeft > 0 && (
          <p className="m-0 text-[13px] text-muted-foreground">
            {t('connect.qrExpiresIn', { seconds: secondsLeft })}
          </p>
        )}
        {(phase === 'error' || phase === 'expired' || phase === 'verify') && errorMsg && (
          <p className="m-0 max-w-72 text-[13px] text-muted-foreground">{errorMsg}</p>
        )}
      </div>

      <AnimatePresence initial={false}>
        {phase === 'verify' && verify ? (
          <motion.div
            key="second-verify"
            className="flex w-full justify-center"
            initial={{ opacity: 0, y: 14, scale: 0.96 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: -8, scale: 0.97 }}
            transition={SPRING_POP}
          >
            <SecondVerifyPanel
              verify={verify}
              toast={toast}
              onVerify={setVerify}
              actions={QR_VERIFY_ACTIONS}
            />
          </motion.div>
        ) : null}
      </AnimatePresence>

      {phase === 'error' ? (
        <Button variant="secondary" size="sm" iconLeft={<RefreshCw />} onClick={refresh}>
          {t('connect.reload')}
        </Button>
      ) : phase === 'verify' && verify ? null : (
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

function RealPasswordLogin({
  onAuth,
  toast,
}: {
  onAuth: (account: DouyinAccount) => void
  toast: ToastFn
}) {
  const { t } = useI18n()
  const [account, setAccount] = useState('')
  const [password, setPassword] = useState('')
  const [shown, setShown] = useState(false)
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState<{ message: string; rateLimited: boolean } | null>(null)

  const onSubmit = async (event: FormEvent) => {
    event.preventDefault()
    if (busy) return
    if (!account.trim()) {
      toast(t('connect.errAccountRequired'), { tone: 'error' })
      return
    }
    if (password.length < 6) {
      toast(t('connect.errPasswordMin'), { tone: 'error' })
      return
    }
    setBusy(true)
    setFailure(null)
    try {
      const nextState = await api.passwordLogin({ account: account.trim(), password })
      if (!nextState.douyin) throw new Error(t('connect.errBridge'))
      onAuth(nextState.douyin)
    } catch (err) {
      if (isRateLimitedError(err)) {
        // Keep the explanation on screen: a toast alone disappears before the
        // user understands why signing in is impossible right now.
        setFailure({ message: '', rateLimited: true })
      } else {
        const message = errorMessage(err)
        setFailure({ message, rateLimited: false })
        toast(message, { tone: 'error' })
      }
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
        }}
        leading={<UserRound aria-hidden="true" />}
      />
      <TextField
        label={t('connect.passwordLabel')}
        placeholder={t('connect.passwordPlaceholder')}
        type={shown ? 'text' : 'password'}
        autoComplete="current-password"
        value={password}
        onChange={(event) => {
          setPassword(event.target.value)
        }}
        leading={<LockKeyhole aria-hidden="true" />}
        trailing={<PasswordToggle shown={shown} onToggle={() => setShown((value) => !value)} />}
      />
      {failure &&
        (failure.rateLimited ? (
          <RateLimitNotice />
        ) : (
          <InlineError message={failure.message} />
        ))}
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

const SMS_MOBILE_STORAGE_KEY = 'douyin.sms_mobile'

/** Digits only; tolerates a pasted +86 / 86 country prefix. */
function normalizePhoneInput(raw: string): string {
  let digits = raw.replace(/\D/g, '')
  if (digits.length > 11 && digits.startsWith('86')) digits = digits.slice(2)
  return digits.slice(0, 11)
}

/** Phone number last used on this device, else the configured prefill. */
function savedSmsMobile(): string {
  let raw = ''
  try {
    raw = window.localStorage.getItem(SMS_MOBILE_STORAGE_KEY) || ''
  } catch {
    // Storage may be unavailable (private mode); fall back to the config value.
  }
  return normalizePhoneInput(raw || __DOUYIN_SMS_MOBILE__)
}

/** 138****8000 — kept on screen so the user can check where the code went. */
function maskMobile(mobile: string): string {
  return mobile.replace(/^(\d{3})\d{4}(\d{4})$/, '$1****$2')
}

/** Primary Douyin sign-in with a phone number and the SMS code Douyin sends. */
function RealSmsLogin({
  onAuth,
  toast,
}: {
  onAuth: (account: DouyinAccount) => void
  toast: ToastFn
}) {
  const { t } = useI18n()
  const tRef = useRef(t)
  useEffect(() => {
    tRef.current = t
  }, [t])
  const toastRef = useRef(toast)
  useEffect(() => {
    toastRef.current = toast
  }, [toast])
  const onAuthRef = useRef(onAuth)
  useEffect(() => {
    onAuthRef.current = onAuth
  }, [onAuth])
  const [mobile, setMobile] = useState(() => savedSmsMobile())
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState<'send' | 'verify' | null>(null)
  const [cooldown, setCooldown] = useState(0)
  const [sentOnce, setSentOnce] = useState(false)
  const [note, setNote] = useState('')
  const [failure, setFailure] = useState<{ message: string; rateLimited: boolean } | null>(null)
  const [verifying, setVerifying] = useState(false)
  const [verify, setVerify] = useState<QrStatus['verify'] | null>(null)
  const [verifyDescription, setVerifyDescription] = useState('')

  useEffect(() => {
    if (cooldown <= 0) return
    const timer = window.setTimeout(() => setCooldown((value) => value - 1), 1000)
    return () => window.clearTimeout(timer)
  }, [cooldown])

  // Once Douyin answered 2046, keep polling the backend: the poll advances
  // the original-device verification QR and replays sms_login as soon as
  // second verification succeeded.
  useEffect(() => {
    if (!verifying) return
    let cancelled = false
    let timer = 0
    const poll = async () => {
      try {
        const snapshot = await api.smsLoginStatus()
        if (cancelled) return
        if (snapshot.status === 'done') {
          if (snapshot.account) {
            onAuthRef.current(snapshot.account)
          } else {
            const message = tRef.current('connect.errBridge')
            setFailure({ message, rateLimited: false })
            toastRef.current(message, { tone: 'error' })
            setVerifying(false)
          }
          return
        }
        if (snapshot.status === 'error') {
          const message = snapshot.description || tRef.current('connect.errBridge')
          const rateLimited = RATE_LIMIT_PATTERN.test(message)
          setFailure({ message: rateLimited ? '' : message, rateLimited })
          if (!rateLimited) toastRef.current(message, { tone: 'error' })
          setVerifying(false)
          setVerify(null)
          return
        }
        if (snapshot.status === 'verify') {
          setVerify(snapshot.verify ?? null)
          setVerifyDescription(snapshot.description || '')
          timer = window.setTimeout(poll, 1500)
          return
        }
        // The flow is gone or in an unexpected state: stop polling quietly.
        setVerifying(false)
      } catch (err) {
        if (cancelled) return
        const message = errorMessage(err)
        setFailure({ message, rateLimited: isRateLimitedError(err) })
        toastRef.current(message, { tone: 'error' })
        setVerifying(false)
        setVerify(null)
      }
    }
    const initial = window.setTimeout(poll, 300)
    return () => {
      cancelled = true
      window.clearTimeout(initial)
      window.clearTimeout(timer)
    }
  }, [verifying])

  const phone = mobile.replace(/\D/g, '')
  const phoneOk = /^1\d{10}$/.test(phone)

  const rememberMobile = () => {
    try {
      window.localStorage.setItem(SMS_MOBILE_STORAGE_KEY, phone)
    } catch {
      // Remembering the number is a convenience only.
    }
  }

  const fail = (err: unknown) => {
    if (isRateLimitedError(err)) {
      // Keep the explanation on screen: a toast alone disappears too quickly.
      setFailure({ message: '', rateLimited: true })
      return
    }
    const message = errorMessage(err)
    setFailure({ message, rateLimited: false })
    toast(message, { tone: 'error' })
  }

  const sendCode = async () => {
    if (busy) return
    if (!phoneOk) {
      toast(t('connect.errPhone'), { tone: 'error' })
      return
    }
    setBusy('send')
    setFailure(null)
    setNote('')
    try {
      const result = await api.sendDouyinSmsCode(phone)
      if (!result.ok) throw new Error(result.message || t('connect.smsSendFailed'))
      rememberMobile()
      setSentOnce(true)
      setCooldown(Math.max(1, Math.min(result.retry_after || 60, 300)))
      setNote(t('connect.smsSentTo', { mobile: maskMobile(phone) }))
    } catch (err) {
      fail(err)
    } finally {
      setBusy(null)
    }
  }

  const onSubmit = async (event: FormEvent) => {
    event.preventDefault()
    if (busy) return
    if (!phoneOk) {
      toast(t('connect.errPhone'), { tone: 'error' })
      return
    }
    if (!/^\d{6}$/.test(code)) {
      toast(t('connect.smsInvalid'), { tone: 'error' })
      return
    }
    setBusy('verify')
    setFailure(null)
    try {
      const snapshot = await api.douyinSmsLogin({ mobile: phone, code })
      if (snapshot.status === 'verify') {
        rememberMobile()
        setVerify(snapshot.verify ?? null)
        setVerifyDescription(snapshot.description || '')
        setVerifying(true)
        return
      }
      if (snapshot.account) {
        rememberMobile()
        onAuth(snapshot.account)
        return
      }
      throw new Error(snapshot.description || t('connect.errBridge'))
    } catch (err) {
      fail(err)
    } finally {
      setBusy(null)
    }
  }

  const resetVerify = () => {
    setVerifying(false)
    setVerify(null)
    setVerifyDescription('')
    setFailure(null)
    setNote('')
    setCode('')
  }

  if (verifying) {
    return (
      <div className="flex flex-col gap-3 py-1">
        {verify ? (
          <SecondVerifyPanel
            verify={verify}
            toast={toast}
            onVerify={setVerify}
            actions={SMS_VERIFY_ACTIONS}
          />
        ) : (
          <div className="flex flex-col items-center gap-2 rounded-xl border border-border bg-muted/40 px-4 py-5 text-center">
            <ShieldCheck className="size-5 text-brand-strong" aria-hidden="true" />
            <p role="status" className="m-0 text-[13px] leading-5 text-secondary-foreground">
              {verifyDescription || t('connect.smsHint')}
            </p>
          </div>
        )}
        {verify && verifyDescription && (
          <p role="status" className="m-0 text-center text-[13px] leading-5 text-muted-foreground">
            {verifyDescription}
          </p>
        )}
        <Button variant="secondary" size="sm" type="button" onClick={resetVerify}>
          {t('connect.smsBack')}
        </Button>
      </div>
    )
  }

  return (
    <form className="flex flex-col gap-4 py-1" onSubmit={onSubmit} noValidate>
      <TextField
        label={t('connect.phoneLabel')}
        placeholder={t('connect.phonePlaceholder')}
        type="tel"
        inputMode="numeric"
        autoComplete="tel-national"
        value={mobile}
        onChange={(event) => {
          setMobile(normalizePhoneInput(event.target.value))
        }}
        leading={<Smartphone aria-hidden="true" />}
      />
      <div className="flex items-end gap-2">
        <TextField
          containerClassName="min-w-0 flex-1"
          label={t('connect.codeLabel')}
          placeholder={t('connect.smsCodePlaceholder')}
          inputMode="numeric"
          autoComplete="one-time-code"
          maxLength={6}
          value={code}
          onChange={(event) => {
            setCode(event.target.value.replace(/\D/g, '').slice(0, 6))
          }}
          leading={<KeyRound aria-hidden="true" />}
        />
        <Button
          variant="secondary"
          size="base"
          type="button"
          className="shrink-0 whitespace-nowrap"
          loading={busy === 'send'}
          disabled={busy !== null || cooldown > 0 || !phoneOk}
          onClick={sendCode}
        >
          {busy === 'send'
            ? t('connect.smsSending')
            : cooldown > 0
              ? t('connect.resendIn', { seconds: cooldown })
              : sentOnce
                ? t('connect.resend')
                : t('connect.getCode')}
        </Button>
      </div>
      <AnimatePresence initial={false}>
        {note && (
          <motion.p
            key="sms-login-note"
            initial={{ opacity: 0, y: -4, height: 0 }}
            animate={{ opacity: 1, y: 0, height: 'auto' }}
            exit={{ opacity: 0, y: -4, height: 0 }}
            transition={{ duration: 0.22, ease: EASE_OUT }}
            role="status"
            className="m-0 overflow-hidden text-[13px] leading-5 text-success"
          >
            {note}
          </motion.p>
        )}
      </AnimatePresence>
      {failure &&
        (failure.rateLimited ? (
          <RateLimitNotice />
        ) : (
          <InlineError message={failure.message} />
        ))}
      <Button variant="brand" size="lg" type="submit" loading={busy === 'verify'} disabled={busy !== null} className="w-full">
        {busy === 'verify' ? t('connect.connecting') : t('connect.verifyConnect')}
      </Button>
      <p className="m-0 flex items-start gap-1.5 text-[13px] text-muted-foreground">
        <ShieldCheck className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
        {t('connect.smsNote')}
      </p>
    </form>
  )
}

/* -------------------------------------------------------------------------- */
/*  Connect panel                                                             */
/* -------------------------------------------------------------------------- */

/* -------------------------------------------------------------------------- */
/*  Playwright browser login                                                  */
/* -------------------------------------------------------------------------- */

const PLAYWRIGHT_WAIT_PHASES = new Set(['starting', 'waiting'])

function RealPlaywrightLogin({
  onAuth,
  toast,
  workerReady,
}: {
  onAuth: (account: DouyinAccount) => void
  toast: ToastFn
  workerReady: boolean
}) {
  const { t } = useI18n()
  const onAuthRef = useRef(onAuth)
  useEffect(() => {
    onAuthRef.current = onAuth
  }, [onAuth])
  const toastRef = useRef(toast)
  useEffect(() => {
    toastRef.current = toast
  }, [toast])
  const [snapshot, setSnapshot] = useState<PlaywrightLoginSnapshot | null>(null)
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const pollTimer = useRef<number>(0)
  const activeRef = useRef(false)

  const stopPolling = useCallback(() => {
    activeRef.current = false
    if (pollTimer.current) {
      window.clearTimeout(pollTimer.current)
      pollTimer.current = 0
    }
  }, [])

  // Leaving the tab (or closing the modal) while the browser window is still
  // waiting cancels the backend flow so no browser window is left behind.
  useEffect(
    () => () => {
      if (activeRef.current) {
        stopPolling()
        void api.playwrightLoginCancel().catch(() => undefined)
      }
    },
    [stopPolling],
  )

  const handleSnapshot = useCallback(
    (next: PlaywrightLoginSnapshot) => {
      setSnapshot(next)
      if (next.status === 'done' && next.account) {
        stopPolling()
        onAuthRef.current(next.account)
        return true
      }
      if (PLAYWRIGHT_WAIT_PHASES.has(next.status)) return false
      stopPolling()
      if (next.status === 'error' || next.status === 'timeout' || next.status === 'replaced') {
        const message = next.description || t('connect.playwrightError')
        setFailure(message)
        toastRef.current(message, { tone: 'error' })
      }
      return true
    },
    [stopPolling, t],
  )

  const poll = useCallback(async () => {
    if (!activeRef.current) return
    try {
      const next = await api.playwrightLoginStatus()
      if (!activeRef.current) return
      if (handleSnapshot(next)) return
      pollTimer.current = window.setTimeout(() => {
        void poll()
      }, 1200)
    } catch (err) {
      if (!activeRef.current) return
      stopPolling()
      const message = errorMessage(err)
      setFailure(message)
      toastRef.current(message, { tone: 'error' })
    }
  }, [handleSnapshot, stopPolling])

  const start = async () => {
    if (busy) return
    setBusy(true)
    setFailure('')
    setSnapshot(null)
    try {
      const next = await api.playwrightLoginStart()
      if (!handleSnapshot(next)) {
        activeRef.current = true
        pollTimer.current = window.setTimeout(() => {
          void poll()
        }, 1200)
      }
    } catch (err) {
      const message = errorMessage(err)
      setFailure(message)
      toastRef.current(message, { tone: 'error' })
    } finally {
      setBusy(false)
    }
  }

  const cancel = async () => {
    stopPolling()
    setSnapshot(null)
    try {
      await api.playwrightLoginCancel()
    } catch {
      // The flow is gone locally either way.
    }
  }

  const waiting = Boolean(snapshot && PLAYWRIGHT_WAIT_PHASES.has(snapshot.status))

  return (
    <div className="flex flex-col gap-4 py-1">
      <p className="m-0 text-[13px] leading-5 text-secondary-foreground">
        {t('connect.playwrightIntro')}
      </p>
      {!workerReady ? (
        <p className="m-0 rounded-lg bg-warning/10 px-3 py-2 text-[12.5px] leading-5 text-warning">
          {t('connect.playwrightWorkerOffline')}
        </p>
      ) : null}
      {waiting ? (
        <div className="flex flex-col items-center gap-3 rounded-xl border border-border bg-muted/40 px-4 py-5 text-center">
          <Spinner className="size-5 text-muted-foreground" />
          <p role="status" aria-live="polite" className="m-0 text-[13px] leading-5 text-secondary-foreground">
            {snapshot?.description || t('connect.playwrightWaiting')}
          </p>
          <p className="m-0 text-[12.5px] leading-5 text-muted-foreground">
            {t('connect.playwrightWaitingHint')}
          </p>
        </div>
      ) : (
        <Button
          variant="brand"
          size="lg"
          type="button"
          className="w-full"
          loading={busy}
          disabled={busy}
          onClick={() => {
            void start()
          }}
        >
          {t('connect.playwrightStart')}
        </Button>
      )}
      {waiting ? (
        <Button variant="secondary" size="sm" type="button" onClick={() => void cancel()}>
          {t('connect.playwrightCancel')}
        </Button>
      ) : null}
      {failure ? <InlineError message={failure} /> : null}
      <p className="m-0 flex items-start gap-1.5 text-[13px] leading-5 text-muted-foreground">
        <ShieldCheck className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
        {t('connect.playwrightNote')}
      </p>
    </div>
  )
}

export function ConnectPanel({
  onComplete,
  ctaLabel,
  toast,
}: {
  onComplete: (account: DouyinAccount) => void
  ctaLabel?: string
  toast: ToastFn
}) {
  const { t } = useI18n()
  const { mode, loginMethods, playwrightReady, recheck } = useConnectMode()
  const [method, setMethod] = useState<DouyinLoginMethod>('qr')
  const [result, setResult] = useState<DouyinAccount | null>(null)
  const tabRefs = useRef<Array<HTMLButtonElement | null>>([])
  const successRef = useRef<HTMLDivElement>(null)

  // Only offer the methods the admin console left enabled.
  const visibleTabs = METHOD_TABS.filter((tab) => loginMethods[tab.id])
  const visibleKey = visibleTabs.map((tab) => tab.id).join(',')
  useEffect(() => {
    if (visibleTabs.length === 0) return
    if (!visibleTabs.some((tab) => tab.id === method)) {
      setMethod(visibleTabs[0].id)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [visibleKey, method])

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
    if (visibleTabs.length === 0) return
    event.preventDefault()
    let nextIndex = index
    if (event.key === 'ArrowRight') nextIndex = (index + 1) % visibleTabs.length
    if (event.key === 'ArrowLeft') nextIndex = (index - 1 + visibleTabs.length) % visibleTabs.length
    if (event.key === 'Home') nextIndex = 0
    if (event.key === 'End') nextIndex = visibleTabs.length - 1
    const next = visibleTabs[nextIndex]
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

  if (visibleTabs.length === 0) {
    return (
      <div className="flex flex-col gap-3 py-2">
        <InlineError message={t('connect.noMethods')} />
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
        className="grid gap-px rounded-lg bg-muted p-0.5"
        style={{ gridTemplateColumns: `repeat(${visibleTabs.length}, minmax(0, 1fr))` }}
      >
        {visibleTabs.map((tab, index) => {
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
        {method === 'qr' && <RealQrLogin onAuth={setResult} toast={toast} />}
        {method === 'password' && <RealPasswordLogin onAuth={setResult} toast={toast} />}
        {method === 'sms' && <RealSmsLogin onAuth={setResult} toast={toast} />}
        {method === 'playwright' && (
          <RealPlaywrightLogin
            onAuth={setResult}
            toast={toast}
            workerReady={playwrightReady}
          />
        )}
      </div>
    </div>
  )
}
