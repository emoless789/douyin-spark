import { useEffect, useState } from 'react'
import type { FormEvent, ReactNode } from 'react'
import { useLocation } from 'react-router-dom'
import { cn } from '../lib/utils'
import {
  BellRing,
  Check,
  KeyRound,
  Languages,
  LogOut,
  Mail,
  MonitorSmartphone,
  Moon,
  ShieldCheck,
  Sun,
  SunMoon,
  Trash2,
  UserRound,
} from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import type { AppState, ToastFn } from '../lib/types'
import type { ThemePreference } from '../lib/hooks'
import { api, errorMessage } from '../lib/api'
import { useI18n } from '../lib/i18n'
import { fadeUpItem, staggerContainer } from '../lib/motion'
import {
  Button,
  Card,
  PageHeader,
  Switch,
  TextField,
} from '../components/ui'
import { Modal } from '../components/Modal'

const EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/

export function SettingsPage({
  state,
  theme,
  onSetTheme,
  updateUser,
  setPref,
  logout,
  changePassword,
  deleteAccount,
  toast,
}: {
  state: AppState
  theme: ThemePreference
  onSetTheme: (theme: ThemePreference) => void
  updateUser: (user: { name: string; email: string; code?: string }) => Promise<boolean>
  setPref: (key: 'notifyFailure' | 'notifySummary', value: boolean) => Promise<boolean>
  logout: () => void
  changePassword: (payload: { currentPassword: string; newPassword: string }) => Promise<void>
  deleteAccount: (password: string) => Promise<void>
  toast: ToastFn
}) {
  const { locale, setLocale, t } = useI18n()
  const { hash } = useLocation()
  const user = state.user!
  const [name, setName] = useState(user.name)
  const [email, setEmail] = useState(user.email)
  const [code, setCode] = useState('')
  // Address the current code was sent to; editing the email resets the code.
  const [codeSentTo, setCodeSentTo] = useState<string | null>(null)
  const [cooldown, setCooldown] = useState(0)
  const [sendingCode, setSendingCode] = useState(false)
  const [saving, setSaving] = useState(false)
  const [errors, setErrors] = useState<{ name?: string; email?: string; code?: string }>({})

  const emailChanged = email.trim().toLowerCase() !== user.email.toLowerCase()
  const dirty = name.trim() !== user.name || emailChanged

  useEffect(() => {
    if (cooldown <= 0) return
    const timer = window.setTimeout(() => setCooldown((value) => value - 1), 1000)
    return () => window.clearTimeout(timer)
  }, [cooldown])

  useEffect(() => {
    if (!hash) return
    const id = hash.slice(1)
    const scrollToSection = () => {
      document.getElementById(id)?.scrollIntoView({ block: 'start' })
    }
    // Retry once the route transition (exit + fade-in) has settled, so the
    // target is not scrolled back to the top by a competing layout pass.
    const frame = window.requestAnimationFrame(scrollToSection)
    const timer = window.setTimeout(scrollToSection, 420)
    return () => {
      window.cancelAnimationFrame(frame)
      window.clearTimeout(timer)
    }
  }, [hash])

  const handleSendCode = async () => {
    const address = email.trim()
    if (!EMAIL_RE.test(address)) {
      setErrors((prev) => ({ ...prev, email: t('settings.errEmailInvalid') }))
      return
    }
    setSendingCode(true)
    try {
      await api.sendEmailChangeCode(address)
      setCodeSentTo(address.toLowerCase())
      setCooldown(60)
      setErrors((prev) => ({ ...prev, code: undefined }))
      toast(t('settings.codeSent'))
    } catch (error) {
      toast(errorMessage(error), { tone: 'error' })
    } finally {
      setSendingCode(false)
    }
  }

  const handleSaveProfile = async (event: FormEvent) => {
    event.preventDefault()
    if (saving) return
    const nextErrors: { name?: string; email?: string; code?: string } = {}
    if (!name.trim()) nextErrors.name = t('settings.errName')
    if (!email.trim()) nextErrors.email = t('settings.errEmailRequired')
    else if (!EMAIL_RE.test(email.trim())) nextErrors.email = t('settings.errEmailInvalid')
    if (emailChanged && !/^\d{6}$/.test(code.trim())) nextErrors.code = t('settings.errCode')
    setErrors(nextErrors)
    if (Object.keys(nextErrors).length > 0) return
    setSaving(true)
    try {
      const saved = await updateUser({
        name: name.trim(),
        email: email.trim(),
        code: emailChanged ? code.trim() : undefined,
      })
      if (saved) {
        setCode('')
        setCodeSentTo(null)
        setCooldown(0)
        toast(t('settings.toastProfileSaved'))
      }
    } finally {
      setSaving(false)
    }
  }

  return (
    <motion.div initial="hidden" animate="show" variants={staggerContainer(0.06)}>
      <motion.div variants={fadeUpItem}>
        <PageHeader title={t('settings.title')} />
      </motion.div>

      <div className="grid items-start gap-5 xl:grid-cols-2">
      <motion.div variants={staggerContainer(0.06)} className="flex flex-col gap-5">
        <motion.div id="spark-account" variants={fadeUpItem} className="scroll-mt-6">
        <Card className="p-5">
          <div className="mb-4">
            <h2 className="m-0 text-base font-semibold tracking-tight text-foreground">
              {t('settings.profileTitle')}
            </h2>
            <p className="m-0 mt-1 text-sm text-secondary-foreground">
              {t('settings.profileDesc')}
            </p>
          </div>
          <form onSubmit={handleSaveProfile} noValidate>
            <div className="grid gap-4 sm:grid-cols-2">
              <TextField
                label={t('settings.nameLabel')}
                value={name}
                maxLength={20}
                autoComplete="nickname"
                leading={<UserRound aria-hidden="true" />}
                error={errors.name}
                onChange={(event) => {
                  setName(event.target.value)
                  if (errors.name) setErrors((prev) => ({ ...prev, name: undefined }))
                }}
              />
              <TextField
                label={t('settings.emailLabel')}
                type="email"
                value={email}
                autoComplete="email"
                leading={<Mail aria-hidden="true" />}
                error={errors.email}
                onChange={(event) => {
                  const value = event.target.value
                  setEmail(value)
                  if (errors.email) setErrors((prev) => ({ ...prev, email: undefined }))
                  // A code only proves the address it was sent to.
                  if (codeSentTo && value.trim().toLowerCase() !== codeSentTo) {
                    setCode('')
                    setCodeSentTo(null)
                    setCooldown(0)
                    if (errors.code) setErrors((prev) => ({ ...prev, code: undefined }))
                  }
                }}
              />
              {emailChanged && (
                <TextField
                  containerClassName="sm:col-start-2"
                  label={t('settings.codeLabel')}
                  labelAccessory={
                    <button
                      type="button"
                      onClick={handleSendCode}
                      disabled={sendingCode || cooldown > 0 || saving}
                      className="cursor-pointer text-[13px] font-medium text-brand-strong underline-offset-4 transition-colors hover:underline disabled:cursor-not-allowed disabled:text-muted-foreground disabled:no-underline"
                    >
                      {cooldown > 0
                        ? t('settings.resendIn', { count: cooldown })
                        : t('settings.sendCode')}
                    </button>
                  }
                  inputMode="numeric"
                  autoComplete="one-time-code"
                  placeholder={t('settings.codePlaceholder')}
                  maxLength={6}
                  leading={<ShieldCheck aria-hidden="true" />}
                  value={code}
                  error={errors.code}
                  hint={t('settings.codeHint')}
                  onChange={(event) => {
                    setCode(event.target.value.replace(/\D/g, ''))
                    if (errors.code) setErrors((prev) => ({ ...prev, code: undefined }))
                  }}
                />
              )}
            </div>
            <div className="mt-4 flex flex-wrap items-center justify-between gap-3">
              <p className="m-0 text-[13px] text-muted-foreground">
                {t('settings.nameHint')}
              </p>
              <Button
                variant="brand"
                type="submit"
                disabled={!dirty}
                loading={saving}
                className="border border-input disabled:bg-muted disabled:text-muted-foreground disabled:opacity-100"
              >
                {t('settings.saveChanges')}
              </Button>
            </div>
          </form>
        </Card>
        </motion.div>

        <motion.div variants={fadeUpItem}>
          <PasswordCard changePassword={changePassword} toast={toast} />
        </motion.div>

        <motion.div variants={fadeUpItem}>
        <Card className="flex justify-end p-4">
          <Button
            variant="secondary"
            iconLeft={<LogOut aria-hidden="true" />}
            onClick={logout}
          >
            {t('settings.logout')}
          </Button>
        </Card>
        </motion.div>
      </motion.div>

      <motion.div variants={staggerContainer(0.06)} className="flex flex-col gap-5">
        <motion.div variants={fadeUpItem}>
        <Card className="p-5">
          <div className="mb-2">
            <h2 className="m-0 text-base font-semibold tracking-tight text-foreground">
              {t('settings.prefsTitle')}
            </h2>
            <p className="m-0 mt-1 text-sm text-secondary-foreground">
              {t('settings.prefsDesc')}
            </p>
          </div>
          <div className="divide-y divide-border">
            <SettingRow
              icon={<BellRing aria-hidden="true" />}
              title={t('settings.prefFailure')}
              description={t('settings.prefFailureDesc')}
              control={
                <Switch
                  checked={state.prefs.notifyFailure}
                  onChange={(next) => setPref('notifyFailure', next)}
                  label={t('settings.prefFailure')}
                />
              }
            />
            <SettingRow
              icon={<ShieldCheck aria-hidden="true" />}
              title={t('settings.prefSummary')}
              description={t('settings.prefSummaryDesc')}
              control={
                <Switch
                  checked={state.prefs.notifySummary}
                  onChange={(next) => setPref('notifySummary', next)}
                  label={t('settings.prefSummary')}
                />
              }
            />
            <SettingRow
              icon={<Languages aria-hidden="true" />}
              title={t('settings.language')}
              description={t('settings.languageDesc')}
              control={
                <div
                  role="group"
                  aria-label={t('settings.language')}
                  className="inline-flex gap-px rounded-lg bg-muted p-0.5"
                >
                  {(
                    [
                      { id: 'zh', label: '中文' },
                      { id: 'en', label: 'English' },
                    ] as const
                  ).map((option) => {
                    const active = locale === option.id
                    return (
                      <button
                        key={option.id}
                        type="button"
                        aria-pressed={active}
                        onClick={() => setLocale(option.id)}
                        className={`relative inline-flex h-7 cursor-pointer items-center rounded-md px-2.5 text-[13px] font-medium transition-colors duration-200 ease-out outline-none focus-visible:ring-2 focus-visible:ring-ring/35 ${
                          active
                            ? 'text-foreground'
                            : 'text-secondary-foreground hover:text-foreground'
                        }`}
                      >
                        {active && (
                          <motion.span
                            layoutId="settings-locale-pill"
                            className="absolute inset-0 -z-10 rounded-md bg-card shadow-xs"
                            transition={{ type: 'spring', duration: 0.35, bounce: 0.2 }}
                            aria-hidden="true"
                          />
                        )}
                        {option.label}
                      </button>
                    )
                  })}
                </div>
              }
            />
            <AppearancePicker theme={theme} onSelect={onSetTheme} />
          </div>
        </Card>
        </motion.div>

        <motion.div variants={fadeUpItem}>
          <DeleteAccountCard deleteAccount={deleteAccount} />
        </motion.div>
      </motion.div>
      </div>

    </motion.div>
  )
}

function PasswordCard({
  changePassword,
  toast,
}: {
  changePassword: (payload: { currentPassword: string; newPassword: string }) => Promise<void>
  toast: ToastFn
}) {
  const { t } = useI18n()
  const [current, setCurrent] = useState('')
  const [next, setNext] = useState('')
  const [confirm, setConfirm] = useState('')
  const [saving, setSaving] = useState(false)
  const [errors, setErrors] = useState<{
    current?: string
    next?: string
    confirm?: string
    form?: string
  }>({})

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault()
    const nextErrors: typeof errors = {}
    if (!current) nextErrors.current = t('settings.errPasswordRequired')
    if (next.length < 6) nextErrors.next = t('settings.errPasswordShort')
    if (confirm !== next) nextErrors.confirm = t('settings.errPasswordMismatch')
    setErrors(nextErrors)
    if (Object.keys(nextErrors).length > 0) return
    setSaving(true)
    try {
      await changePassword({ currentPassword: current, newPassword: next })
      setCurrent('')
      setNext('')
      setConfirm('')
      toast(t('settings.toastPasswordChanged'))
    } catch (error) {
      setErrors({ form: errorMessage(error) })
    } finally {
      setSaving(false)
    }
  }

  return (
    <Card className="p-5">
      <div className="mb-4">
        <h2 className="m-0 text-base font-semibold tracking-tight text-foreground">
          {t('settings.securityTitle')}
        </h2>
        <p className="m-0 mt-1 text-sm text-secondary-foreground">
          {t('settings.securityDesc')}
        </p>
      </div>
      <form onSubmit={handleSubmit} noValidate className="max-w-md">
        <div className="grid gap-4">
          <TextField
            label={t('settings.currentPassword')}
            type="password"
            value={current}
            autoComplete="current-password"
            leading={<KeyRound aria-hidden="true" />}
            error={errors.current}
            onChange={(event) => {
              setCurrent(event.target.value)
              if (errors.current) setErrors((prev) => ({ ...prev, current: undefined }))
            }}
          />
          <TextField
            label={t('settings.newPassword')}
            type="password"
            value={next}
            hint={t('settings.passwordHint')}
            autoComplete="new-password"
            leading={<KeyRound aria-hidden="true" />}
            error={errors.next}
            onChange={(event) => {
              setNext(event.target.value)
              if (errors.next) setErrors((prev) => ({ ...prev, next: undefined }))
            }}
          />
          <TextField
            label={t('settings.confirmPassword')}
            type="password"
            value={confirm}
            autoComplete="new-password"
            leading={<KeyRound aria-hidden="true" />}
            error={errors.confirm}
            onChange={(event) => {
              setConfirm(event.target.value)
              if (errors.confirm) setErrors((prev) => ({ ...prev, confirm: undefined }))
            }}
          />
        </div>
        {errors.form && (
          <p role="alert" className="m-0 mt-3 text-[13px] text-destructive">
            {errors.form}
          </p>
        )}
        <div className="mt-4 flex justify-end">
          <Button
            variant="brand"
            type="submit"
            disabled={saving}
            className="border border-input disabled:bg-muted disabled:text-muted-foreground disabled:opacity-100"
          >
            {t('settings.changePassword')}
          </Button>
        </div>
      </form>
    </Card>
  )
}

function DeleteAccountCard({
  deleteAccount,
}: {
  deleteAccount: (password: string) => Promise<void>
}) {
  const { t } = useI18n()
  const [open, setOpen] = useState(false)
  const [password, setPassword] = useState('')
  const [error, setError] = useState<string | undefined>()
  const [deleting, setDeleting] = useState(false)

  const close = () => {
    if (deleting) return
    setOpen(false)
    setPassword('')
    setError(undefined)
  }

  const handleDelete = async (event: FormEvent) => {
    event.preventDefault()
    if (!password) {
      setError(t('settings.errPasswordRequired'))
      return
    }
    setDeleting(true)
    try {
      // On success the state is cleared and this page unmounts.
      await deleteAccount(password)
    } catch (err) {
      setError(errorMessage(err))
      setDeleting(false)
    }
  }

  return (
    <>
      <Card className="p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0">
            <h2 className="m-0 text-base font-semibold tracking-tight text-foreground">
              {t('settings.deleteTitle')}
            </h2>
            <p className="m-0 mt-1 text-sm text-secondary-foreground">
              {t('settings.deleteDesc')}
            </p>
          </div>
          <Button
            variant="destructive"
            iconLeft={<Trash2 aria-hidden="true" />}
            onClick={() => setOpen(true)}
          >
            {t('settings.deleteCta')}
          </Button>
        </div>
      </Card>
      <Modal
        open={open}
        onClose={close}
        title={t('settings.deleteConfirmTitle')}
        description={t('settings.deleteConfirmDesc')}
        size="sm"
        dismissible={!deleting}
      >
        <form onSubmit={handleDelete} noValidate className="flex flex-col gap-4">
          <TextField
            label={t('settings.currentPassword')}
            type="password"
            value={password}
            autoComplete="current-password"
            leading={<KeyRound aria-hidden="true" />}
            error={error}
            onChange={(event) => {
              setPassword(event.target.value)
              if (error) setError(undefined)
            }}
          />
          <div className="flex justify-end gap-2">
            <Button variant="secondary" type="button" onClick={close} disabled={deleting}>
              {t('common.cancel')}
            </Button>
            <Button variant="destructive" type="submit" disabled={deleting}>
              {t('settings.deleteConfirm')}
            </Button>
          </div>
        </form>
      </Modal>
    </>
  )
}

function AppearancePicker({
  theme,
  onSelect,
}: {
  theme: ThemePreference
  onSelect: (theme: ThemePreference) => void
}) {
  const { t } = useI18n()
  const options = [
    { id: 'system' as const, label: t('settings.appearanceSystem'), icon: MonitorSmartphone },
    { id: 'light' as const, label: t('settings.appearanceLight'), icon: Sun },
    { id: 'dark' as const, label: t('settings.appearanceDark'), icon: Moon },
  ]
  return (
    <div className="py-3.5 last:pb-0">
      <div className="flex min-w-0 items-start gap-3">
        <span className="hidden size-8 shrink-0 items-center justify-center rounded-md bg-muted text-muted-foreground sm:inline-flex [&_svg]:size-4">
          <SunMoon aria-hidden="true" />
        </span>
        <div className="min-w-0">
          <p className="m-0 text-sm font-medium text-foreground">{t('settings.appearance')}</p>
          <p className="m-0 mt-0.5 text-[13px] leading-5 text-secondary-foreground">
            {t('settings.appearanceDesc')}
          </p>
        </div>
      </div>
      <div
        role="radiogroup"
        aria-label={t('settings.appearance')}
        className="mt-3.5 grid grid-cols-3 gap-3 sm:ml-11"
      >
        {options.map(({ id, label, icon: Icon }) => {
          const selected = theme === id
          return (
            <motion.button
              key={id}
              type="button"
              role="radio"
              aria-checked={selected}
              onClick={() => onSelect(id)}
              whileHover={{ y: -2 }}
              whileTap={{ scale: 0.98 }}
              transition={{ type: 'spring', duration: 0.3, bounce: 0.25 }}
              className={cn(
                'cursor-pointer rounded-xl border p-2.5 text-left outline-none transition-colors duration-200 ease-out focus-visible:ring-2 focus-visible:ring-ring/35',
                selected
                  ? 'border-brand-teal bg-accent/60 shadow-xs'
                  : 'border-border bg-card hover:bg-muted/50',
              )}
            >
              <ThemeThumb mode={id} />
              <span className="mt-2 flex items-center gap-1.5 px-0.5 text-[13px] font-medium text-foreground">
                <Icon className="size-3.5 text-muted-foreground" aria-hidden="true" />
                {label}
                <AnimatePresence initial={false}>
                  {selected && (
                    <motion.span
                      className="ml-auto inline-flex"
                      initial={{ opacity: 0, scale: 0.5, rotate: -30 }}
                      animate={{ opacity: 1, scale: 1, rotate: 0 }}
                      exit={{ opacity: 0, scale: 0.5 }}
                      transition={{ type: 'spring', duration: 0.32, bounce: 0.4 }}
                    >
                      <Check className="size-3.5 text-brand-strong" aria-hidden="true" />
                    </motion.span>
                  )}
                </AnimatePresence>
              </span>
            </motion.button>
          )
        })}
      </div>
    </div>
  )
}

function ThemeThumb({ mode }: { mode: ThemePreference }) {
  const dark = mode === 'dark'
  const split = mode === 'system'
  return (
    <span
      aria-hidden="true"
      className={cn(
        'flex aspect-[16/10] w-full gap-1.5 overflow-hidden rounded-lg border p-2',
        dark
          ? 'border-neutral-800 bg-neutral-900'
          : split
            ? 'border-border bg-linear-to-r from-neutral-100 from-50% to-neutral-900 to-50%'
            : 'border-border bg-neutral-100',
      )}
    >
      <span
        className={cn(
          'flex w-1/5 flex-col gap-1 rounded-md p-1.5',
          dark ? 'bg-neutral-800' : 'bg-white',
        )}
      >
        <span className="block h-1.5 w-3/4 rounded-full bg-brand-emerald" />
        <span className={cn('block h-1 w-full rounded-full', dark ? 'bg-neutral-700' : 'bg-neutral-200')} />
        <span className={cn('block h-1 w-2/3 rounded-full', dark ? 'bg-neutral-700' : 'bg-neutral-200')} />
      </span>
      <span
        className={cn(
          'flex flex-1 flex-col gap-1.5 rounded-md border p-1.5',
          dark
            ? 'border-neutral-800 bg-neutral-800'
            : split
              ? 'border-neutral-800 bg-neutral-800'
              : 'border-neutral-200 bg-white',
        )}
      >
        <span className="block h-1.5 w-1/2 rounded-full bg-brand-teal" />
        <span className={cn('block h-1 w-3/4 rounded-full', dark || split ? 'bg-neutral-700' : 'bg-neutral-200')} />
        <span className={cn('block h-1 w-2/3 rounded-full', dark || split ? 'bg-neutral-700' : 'bg-neutral-200')} />
        <span className={cn('mt-auto block h-2.5 w-1/3 rounded', dark || split ? 'bg-neutral-200' : 'bg-primary')} />
      </span>
    </span>
  )
}

function SettingRow({
  icon,
  title,
  description,
  control,
}: {
  icon: ReactNode
  title: string
  description: string
  control: ReactNode
}) {
  return (
    <div className="flex items-center gap-3 py-3.5 first:pt-2 last:pb-0">
      <span className="hidden size-8 shrink-0 items-center justify-center rounded-md bg-muted text-muted-foreground sm:inline-flex [&_svg]:size-4">
        {icon}
      </span>
      <div className="min-w-0 flex-1">
        <p className="m-0 text-sm font-medium text-foreground">{title}</p>
        <p className="m-0 mt-0.5 text-[13px] leading-5 text-secondary-foreground">{description}</p>
      </div>
      <div className="shrink-0">{control}</div>
    </div>
  )
}
