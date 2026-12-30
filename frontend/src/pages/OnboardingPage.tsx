import { Languages, LogOut, Moon, ShieldCheck, Sun } from 'lucide-react'
import { motion } from 'motion/react'
import type { Theme } from '../lib/hooks'
import type { DouyinAccount, User } from '../lib/types'
import { useI18n } from '../lib/i18n'
import { useToasts } from '../lib/useToasts'
import { SPRING_POP, fadeUpItem, listItem, staggerContainer } from '../lib/motion'
import { ConnectPanel } from '../components/ConnectPanel'
import { ToastViewport } from '../components/Toast'
import { BrandMark, Button, Card } from '../components/ui'

const STEPS = [
  {
    titleKey: 'onboarding.step1Title',
    descriptionKey: 'onboarding.step1Desc',
  },
  {
    titleKey: 'onboarding.step2Title',
    descriptionKey: 'onboarding.step2Desc',
  },
  {
    titleKey: 'onboarding.step3Title',
    descriptionKey: 'onboarding.step3Desc',
  },
] as const

export function OnboardingPage({
  user,
  theme,
  onToggleTheme,
  onConnect,
  onLogout,
}: {
  user: User
  theme: Theme
  onToggleTheme: () => void
  onConnect: (account: DouyinAccount) => void
  onLogout: () => void
}) {
  const { locale, toggleLocale, t } = useI18n()
  const { toasts, toast, dismissToast } = useToasts()
  return (
    <div className="flex min-h-dvh flex-col bg-background">
      <header className="flex items-center justify-between gap-4 px-5 py-4 sm:px-8">
        <div className="flex items-center gap-2.5">
          <BrandMark size={30} />
          <div>
            <p className="m-0 text-[15px] font-semibold leading-5 text-foreground">{t('brand.name')}</p>
            <p className="m-0 text-[12px] leading-4 text-muted-foreground">{t('brand.tagline')}</p>
          </div>
        </div>
        <div className="flex items-center gap-1">
          <Button
            variant="ghost"
            size="sm"
            iconLeft={<Languages aria-hidden="true" />}
            aria-label={t('common.switchLanguage')}
            onClick={toggleLocale}
          >
            {locale === 'zh' ? 'English' : '中文'}
          </Button>
          <Button
            variant="ghost"
            square
            aria-label={theme === 'dark' ? t('common.switchThemeLight') : t('common.switchThemeDark')}
            onClick={onToggleTheme}
          >
            {theme === 'dark' ? <Sun aria-hidden="true" /> : <Moon aria-hidden="true" />}
          </Button>
          <Button variant="ghost" size="sm" iconLeft={<LogOut />} onClick={onLogout}>
            {t('nav.logout')}
          </Button>
        </div>
      </header>

      <main className="mx-auto grid w-full max-w-[1160px] flex-1 items-center gap-10 px-5 py-8 sm:px-8 lg:grid-cols-[minmax(0,1fr)_minmax(0,470px)] lg:gap-16 lg:py-12">
        <motion.section
          className="min-w-0"
          initial="hidden"
          animate="show"
          variants={staggerContainer(0.07)}
        >
          <motion.p variants={fadeUpItem} className="m-0 text-sm font-medium text-brand-strong">{t('onboarding.welcome', { name: user.name })}</motion.p>
          <motion.h1 variants={fadeUpItem} className="mt-3 font-semibold tracking-tight text-[34px] leading-[1.28] text-foreground sm:text-[42px]">
            {t('onboarding.headline1')}
            <br />
            {t('onboarding.headline2')}
          </motion.h1>
          <motion.p variants={fadeUpItem} className="mt-4 max-w-[46ch] text-[15px] leading-7 text-secondary-foreground">
            {t('onboarding.desc')}
          </motion.p>

          <motion.ol
            variants={staggerContainer(0.08, 0.1)}
            className="m-0 mt-9 flex list-none flex-col gap-0 p-0"
          >
            {STEPS.map((step, index) => {
              const active = index === 0
              return (
                <motion.li key={step.titleKey} variants={listItem} className="relative flex gap-4 pb-6 last:pb-0">
                  {index < STEPS.length - 1 && (
                    <span
                      className="absolute left-[15px] top-8 h-[calc(100%-24px)] w-px bg-border"
                      aria-hidden="true"
                    />
                  )}
                  <motion.span
                    initial={{ scale: 0.5, opacity: 0 }}
                    animate={{ scale: 1, opacity: 1 }}
                    transition={{ ...SPRING_POP, delay: 0.12 + index * 0.08 }}
                    className={`relative z-10 flex size-8 shrink-0 items-center justify-center rounded-full text-[12px] font-medium tabular-nums ${
                      active
                        ? 'bg-primary text-primary-foreground shadow-xs'
                        : 'bg-muted/50 text-muted-foreground shadow-xs'
                    }`}
                  >
                    {String(index + 1).padStart(2, '0')}
                  </motion.span>
                  <div className="pt-0.5">
                    <p
                      className={`m-0 text-[15px] font-medium ${
                        active ? 'text-foreground' : 'text-secondary-foreground'
                      }`}
                    >
                      {t(step.titleKey)}
                    </p>
                    <p className="mt-1 max-w-[44ch] text-sm text-secondary-foreground">
                      {t(step.descriptionKey)}
                    </p>
                  </div>
                </motion.li>
              )
            })}
          </motion.ol>

          <motion.div variants={fadeUpItem} className="mt-8 flex max-w-[460px] items-start gap-2.5 rounded-lg bg-muted/50 px-3.5 py-3 text-[13px] text-secondary-foreground shadow-xs">
            <ShieldCheck className="mt-0.5 size-4 shrink-0 text-brand-strong" aria-hidden="true" />
            <span>
              {t('onboarding.note')}
            </span>
          </motion.div>
        </motion.section>

        <motion.div
          initial={{ opacity: 0, y: 22, scale: 0.98 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          transition={{ type: 'spring', duration: 0.6, bounce: 0.18, delay: 0.15 }}
        >
        <Card className="p-5 sm:p-6">
          <div className="mb-5">
            <h2 className="m-0 font-semibold tracking-tight text-[24px] leading-8 text-foreground">
              {t('onboarding.cardTitle')}
            </h2>
            <p className="mt-1 text-sm text-secondary-foreground">
              {t('onboarding.cardDesc')}
            </p>
          </div>
          <ConnectPanel onComplete={onConnect} ctaLabel={t('onboarding.cta')} toast={toast} />
        </Card>
        </motion.div>
      </main>

      <footer className="px-5 pb-5 text-center text-[13px] text-muted-foreground">
        {t('onboarding.footer')}
      </footer>
      <ToastViewport toasts={toasts} onDismiss={dismissToast} />
    </div>
  )
}
