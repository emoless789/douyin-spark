import { useEffect, useState } from 'react'
import type { FormEvent } from 'react'
import { Languages, Moon, Sun } from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import type { Theme } from '../lib/hooks'
import { useI18n } from '../lib/i18n'
import { EASE_IN, EASE_OUT, SPRING_POP, fadeUpItem, staggerContainer } from '../lib/motion'
import { api, errorMessage } from '../lib/api'
import type { AuthInput } from '../lib/useWorkspace'
import { BrandMark, Button, PasswordToggle } from '../components/ui'
import { Input } from '../components/ui/input'
import { Label } from '../components/ui/label'

type Mode = 'login' | 'register'

interface FieldErrors {
  name?: string
  email?: string
  password?: string
  code?: string
}

const EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/

export function AuthPage({
  onLogin,
  theme,
  onToggleTheme,
}: {
  onLogin: (input: AuthInput) => Promise<void>
  theme: Theme
  onToggleTheme: () => void
}) {
  const { locale, toggleLocale, t } = useI18n()
  const [mode, setMode] = useState<Mode>('login')
  const [name, setName] = useState('')
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [shown, setShown] = useState(false)
  const [errors, setErrors] = useState<FieldErrors>({})
  const [notice, setNotice] = useState('')
  const [noticeIsError, setNoticeIsError] = useState(false)
  const [busy, setBusy] = useState<'form' | null>(null)
  const [code, setCode] = useState('')
  const [codeRequired, setCodeRequired] = useState(false)
  const [cooldown, setCooldown] = useState(0)
  const [sendingCode, setSendingCode] = useState(false)
  const needsCode = mode === 'register' && codeRequired

  useEffect(() => {
    let cancelled = false
    api
      .health()
      .then((health) => {
        if (!cancelled) setCodeRequired(Boolean(health.emailCodeRequired))
      })
      .catch(() => {
        // Without health info the form simply does not ask for a code.
      })
    return () => {
      cancelled = true
    }
  }, [])

  useEffect(() => {
    if (cooldown <= 0) return
    const timer = window.setTimeout(() => setCooldown((value) => value - 1), 1000)
    return () => window.clearTimeout(timer)
  }, [cooldown])

  const sendCode = async () => {
    const address = email.trim()
    if (!EMAIL_RE.test(address)) {
      setErrors((prev) => ({ ...prev, email: t('auth.errEmailInvalid') }))
      return
    }
    setSendingCode(true)
    setNotice('')
    setNoticeIsError(false)
    try {
      await api.sendEmailCode(address)
      setCooldown(60)
      setNotice(t('auth.codeSent'))
    } catch (error) {
      setNotice(errorMessage(error))
      setNoticeIsError(true)
    } finally {
      setSendingCode(false)
    }
  }

  const clearNotice = () => {
    if (notice) {
      setNotice('')
      setNoticeIsError(false)
    }
  }

  const switchMode = (next: Mode) => {
    if (next === mode || busy) return
    setMode(next)
    setErrors({})
    setNotice('')
    setNoticeIsError(false)
    setPassword('')
    setShown(false)
  }

  const canSubmit =
    mode === 'login'
      ? email.trim().length > 0 && password.length > 0
      : name.trim().length > 0 &&
        email.trim().length > 0 &&
        password.length > 0 &&
        (!needsCode || code.trim().length === 6)

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault()
    if (busy) return
    const nextErrors: FieldErrors = {}
    const trimmedEmail = email.trim()
    if (mode === 'register' && !name.trim()) nextErrors.name = t('auth.errName')
    if (!trimmedEmail) nextErrors.email = t('auth.errEmailRequired')
    else if (!EMAIL_RE.test(trimmedEmail)) nextErrors.email = t('auth.errEmailInvalid')
    if (!password) nextErrors.password = t('auth.errPasswordRequired')
    else if (password.length < 6) nextErrors.password = t('auth.errPasswordShort')
    if (needsCode && !/^\d{6}$/.test(code.trim())) nextErrors.code = t('auth.errCode')
    setErrors(nextErrors)
    if (Object.keys(nextErrors).length > 0) return

    setNotice('')
    setNoticeIsError(false)
    setBusy('form')
    try {
      await onLogin({
        mode,
        name: mode === 'register' ? name.trim() : undefined,
        email: trimmedEmail,
        password,
        code: needsCode ? code.trim() : undefined,
      })
    } catch (error) {
      setNotice(errorMessage(error))
      setNoticeIsError(true)
    } finally {
      setBusy(null)
    }
  }

  return (
    <main className="relative flex min-h-dvh flex-col items-center bg-background px-5 pt-[clamp(56px,15vh,140px)] pb-12">
      <div className="fixed top-4 right-4 flex items-center gap-1">
        <button
          type="button"
          onClick={toggleLocale}
          aria-label={t('common.switchLanguage')}
          className="inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-lg px-2.5 text-[13px] font-medium text-muted-foreground outline-none transition-colors hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-4"
        >
          <Languages aria-hidden="true" />
          {locale === 'zh' ? 'English' : '中文'}
        </button>
        <button
          type="button"
          onClick={onToggleTheme}
          aria-label={theme === 'dark' ? t('common.switchThemeLight') : t('common.switchThemeDark')}
          className="inline-flex size-8 cursor-pointer items-center justify-center rounded-lg text-muted-foreground outline-none transition-colors hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-4"
        >
          {theme === 'dark' ? <Sun aria-hidden="true" /> : <Moon aria-hidden="true" />}
        </button>
      </div>

      <motion.div
        className="flex w-full max-w-[386px] flex-col"
        initial="hidden"
        animate="show"
        variants={staggerContainer(0.06)}
      >
        <motion.div
          className="flex justify-center"
          initial={{ opacity: 0, scale: 0.72, rotate: -10 }}
          animate={{ opacity: 1, scale: 1, rotate: 0 }}
          transition={SPRING_POP}
        >
          <BrandMark size={32} />
        </motion.div>

        <motion.h1 variants={fadeUpItem} className="mt-5 text-center text-[17px] leading-6 font-semibold tracking-[-0.01em] text-foreground">
          {mode === 'login' ? t('auth.titleLogin') : t('auth.titleRegister')}
        </motion.h1>
        <motion.p variants={fadeUpItem} className="mt-1 text-center text-[13px] text-muted-foreground">
          {mode === 'login' ? t('auth.noAccount') : t('auth.haveAccount')}
          <button
            type="button"
            onClick={() => switchMode(mode === 'login' ? 'register' : 'login')}
            className="cursor-pointer rounded-sm font-medium text-foreground underline underline-offset-[3px] transition-colors hover:text-brand-strong focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/35"
          >
            {mode === 'login' ? t('auth.registerNow') : t('auth.loginNow')}
          </button>
        </motion.p>

        <motion.form variants={fadeUpItem} className="mt-6 flex flex-col gap-3.5" onSubmit={handleSubmit} noValidate>
          <AnimatePresence initial={false}>
          {mode === 'register' && (
            <motion.div
              key="auth-name-field"
              className="flex flex-col gap-1.5 overflow-hidden"
              initial={{ opacity: 0, height: 0 }}
              animate={{ opacity: 1, height: 'auto', transition: { duration: 0.3, ease: EASE_OUT } }}
              exit={{ opacity: 0, height: 0, transition: { duration: 0.2, ease: EASE_IN } }}
            >
              <Label htmlFor="auth-name">{t('auth.nameLabel')}</Label>
              <Input
                id="auth-name"
                name="nickname"
                placeholder={t('auth.namePlaceholder')}
                autoComplete="nickname"
                maxLength={20}
                value={name}
                disabled={busy !== null}
                aria-invalid={errors.name ? true : undefined}
                className="px-3"
                onChange={(event) => {
                  setName(event.target.value)
                  if (errors.name) setErrors((prev) => ({ ...prev, name: undefined }))
                }}
              />
              {errors.name && (
                <p role="alert" className="m-0 text-[12.5px] text-destructive">
                  {errors.name}
                </p>
              )}
            </motion.div>
          )}
          </AnimatePresence>

          <div className="flex flex-col gap-1.5">
            <Label htmlFor="auth-email">{t('auth.emailLabel')}</Label>
              <Input
              id="auth-email"
              name="email"
              type="email"
              placeholder={t('auth.emailPlaceholder')}
              autoComplete="email"
              value={email}
              disabled={busy !== null}
              aria-invalid={errors.email ? true : undefined}
              className="px-3 placeholder:text-muted-foreground/70"
              onChange={(event) => {
                setEmail(event.target.value)
                if (errors.email) setErrors((prev) => ({ ...prev, email: undefined }))
                clearNotice()
              }}
            />
            {errors.email && (
              <p role="alert" className="m-0 text-[12.5px] text-destructive">
                {errors.email}
              </p>
            )}
          </div>

          {needsCode && (
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="auth-code">{t('auth.codeLabel')}</Label>
              <div className="flex gap-2">
                <Input
                  id="auth-code"
                  name="code"
                  inputMode="numeric"
                  autoComplete="one-time-code"
                  placeholder={t('auth.codePlaceholder')}
                  maxLength={6}
                  value={code}
                  disabled={busy !== null}
                  aria-invalid={errors.code ? true : undefined}
                  className="px-3"
                  onChange={(event) => {
                    setCode(event.target.value.replace(/\D/g, ''))
                    if (errors.code) setErrors((prev) => ({ ...prev, code: undefined }))
                  }}
                />
                <button
                  type="button"
                  onClick={sendCode}
                  disabled={sendingCode || cooldown > 0 || busy !== null}
                  className="h-9 shrink-0 cursor-pointer rounded-lg border border-border bg-card px-3 text-[13px] font-medium whitespace-nowrap text-foreground transition-colors hover:bg-accent disabled:cursor-not-allowed disabled:opacity-50"
                >
                  {cooldown > 0 ? t('auth.resendIn', { count: cooldown }) : t('auth.getCode')}
                </button>
              </div>
              {errors.code && (
                <p role="alert" className="m-0 text-[12.5px] text-destructive">
                  {errors.code}
                </p>
              )}
            </div>
          )}

          <div className="flex flex-col gap-1.5">
            <div className="flex items-center justify-between gap-2">
              <Label htmlFor="auth-password">{t('auth.passwordLabel')}</Label>
              <button
                type="button"
                onClick={() => {
                  setNotice(t('auth.forgotNotice'))
                  setNoticeIsError(false)
                }}
                className="cursor-pointer rounded-sm text-[13px] text-foreground/80 underline-offset-4 transition-colors hover:text-foreground hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/35"
              >
                {t('auth.forgot')}
              </button>
            </div>
            <div className="relative">
              <Input
                id="auth-password"
                name="password"
                type={shown ? 'text' : 'password'}
                placeholder={
                  mode === 'login'
                    ? t('auth.passwordPlaceholderLogin')
                    : t('auth.passwordPlaceholderRegister')
                }
                autoComplete={mode === 'login' ? 'current-password' : 'new-password'}
                value={password}
                disabled={busy !== null}
                aria-invalid={errors.password ? true : undefined}
                className="px-3 pe-10 placeholder:text-muted-foreground/70"
                onChange={(event) => {
                  setPassword(event.target.value)
                  if (errors.password) setErrors((prev) => ({ ...prev, password: undefined }))
                  clearNotice()
                }}
              />
              <span className="absolute inset-y-0 end-1.5 flex items-center">
                <PasswordToggle shown={shown} onToggle={() => setShown((value) => !value)} />
              </span>
            </div>
            {errors.password && (
              <p role="alert" className="m-0 text-[12.5px] text-destructive">
                {errors.password}
              </p>
            )}
          </div>

          <AnimatePresence initial={false}>
            {notice && (
              <motion.p
                key="auth-notice"
                role={noticeIsError ? 'alert' : 'status'}
                className={`m-0 rounded-lg px-3 py-2 text-[13px] leading-5 ${
                  noticeIsError
                    ? 'bg-destructive/10 text-destructive'
                    : 'bg-accent text-accent-foreground'
                }`}
                initial={{ opacity: 0, y: -6, height: 0 }}
                animate={{ opacity: 1, y: 0, height: 'auto' }}
                exit={{ opacity: 0, y: -4, height: 0 }}
                transition={{ duration: 0.22, ease: EASE_OUT }}
              >
                {notice}
              </motion.p>
            )}
          </AnimatePresence>

          <Button
            variant="brand"
            type="submit"
            loading={busy === 'form'}
            disabled={!canSubmit}
            className="mt-1 w-full text-sm shadow-xs disabled:bg-neutral-400 disabled:text-white disabled:opacity-100 disabled:shadow-none"
          >
            {mode === 'login' ? t('auth.submitLogin') : t('auth.submitRegister')}
          </Button>
        </motion.form>

        <motion.p variants={fadeUpItem} className="mt-4 text-center text-[12.5px] leading-[1.6] text-muted-foreground">
          {t('auth.termsPrefix')}
          <span className="mx-0.5 text-foreground/80 underline underline-offset-2">{t('auth.termsLink')}</span>
          {t('auth.termsAnd')}
          <span className="mx-0.5 text-foreground/80 underline underline-offset-2">{t('auth.privacyLink')}</span>
          {t('auth.termsSuffix')}
        </motion.p>

        <motion.p variants={fadeUpItem} className="mt-6 text-center text-[12.5px] text-muted-foreground">
          {t('auth.help')}
          <a
            href="mailto:support@spark.app"
            className="rounded-sm text-foreground/90 underline underline-offset-[3px] hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/35"
          >
            {t('auth.contact')}
          </a>
        </motion.p>
      </motion.div>
    </main>
  )
}
