import { ArrowRight, CalendarClock, Languages, MessageSquareText, Moon, Sun, UsersRound } from 'lucide-react'
import type { LucideIcon } from 'lucide-react'
import { Link } from 'react-router-dom'
import { motion } from 'motion/react'
import type { Theme } from '../lib/hooks'
import { useI18n } from '../lib/i18n'
import type { TranslationKey } from '../lib/i18n'
import { SPRING_POP, fadeUpItem, listItem, staggerContainer } from '../lib/motion'
import { buttonStyles } from '../lib/styles'
import { Avatar, BrandMark, SparkGlyph } from '../components/ui'

const FEATURES: Array<{ icon: LucideIcon; title: TranslationKey; body: TranslationKey }> = [
  { icon: CalendarClock, title: 'cover.f1Title', body: 'cover.f1Body' },
  { icon: MessageSquareText, title: 'cover.f2Title', body: 'cover.f2Body' },
  { icon: UsersRound, title: 'cover.f3Title', body: 'cover.f3Body' },
]

const STEPS: Array<{ title: TranslationKey; body: TranslationKey }> = [
  { title: 'cover.s1Title', body: 'cover.s1Body' },
  { title: 'cover.s2Title', body: 'cover.s2Body' },
  { title: 'cover.s3Title', body: 'cover.s3Body' },
]

const ICON_BUTTON =
  'inline-flex size-8 cursor-pointer items-center justify-center rounded-lg text-muted-foreground outline-none transition-colors hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-4'

/**
 * Root landing page. Signed-out visitors are sent to /login; signed-in users
 * go straight to the dashboard, or to the Douyin page if no account is linked yet.
 */
export function CoverPage({
  signedIn,
  hasDouyin,
  theme,
  onToggleTheme,
}: {
  signedIn: boolean
  hasDouyin: boolean
  theme: Theme
  onToggleTheme: () => void
}) {
  const { locale, toggleLocale, t } = useI18n()
  const appHref = hasDouyin ? '/today' : '/douyin'
  const primaryHref = signedIn ? appHref : '/login'
  const primaryLabel = signedIn ? t('cover.enter') : t('cover.start')

  return (
    <main className="min-h-dvh bg-background text-foreground">
      <header className="mx-auto flex h-16 w-full max-w-5xl items-center justify-between px-5 sm:px-8">
        <Link
          to="/"
          className="flex items-center gap-2.5 rounded-md no-underline outline-none focus-visible:ring-2 focus-visible:ring-ring/35"
        >
          <BrandMark size={26} />
          <span className="text-[15px] font-semibold tracking-[-0.01em] text-foreground">
            {t('brand.name')}
          </span>
        </Link>

        <div className="flex items-center gap-1">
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
            className={ICON_BUTTON}
          >
            {theme === 'dark' ? <Sun aria-hidden="true" /> : <Moon aria-hidden="true" />}
          </button>
          <Link
            to={primaryHref}
            className={`${buttonStyles('ghost', 'sm')} ml-1 no-underline`}
          >
            {signedIn ? t('cover.enter') : t('cover.signIn')}
          </Link>
        </div>
      </header>

      <section className="mx-auto grid w-full max-w-5xl gap-12 px-5 pt-12 pb-20 sm:px-8 sm:pt-20 lg:grid-cols-[minmax(0,1fr)_400px] lg:items-center lg:gap-16">
        <motion.div initial="hidden" animate="show" variants={staggerContainer(0.07)}>
          <motion.p
            variants={fadeUpItem}
            className="inline-flex items-center gap-1.5 rounded-full border border-border bg-card px-2.5 py-1 text-[12.5px] font-medium text-secondary-foreground shadow-xs"
          >
            <SparkGlyph className="size-3.5 text-ember" />
            {t('cover.eyebrow')}
          </motion.p>
          <motion.h1
            variants={fadeUpItem}
            className="mt-5 text-[32px] leading-[1.15] font-semibold tracking-[-0.02em] text-foreground sm:text-[44px]"
          >
            {t('cover.heroTitle')}
          </motion.h1>
          <motion.p
            variants={fadeUpItem}
            className="mt-4 max-w-[52ch] text-[15px] leading-7 text-muted-foreground"
          >
            {t('cover.heroLead')}
          </motion.p>
          <motion.div variants={fadeUpItem} className="mt-8 flex flex-wrap items-center gap-2.5">
            <Link
              to={primaryHref}
              className={`${buttonStyles('brand', 'lg')} no-underline`}
            >
              {primaryLabel}
              <ArrowRight aria-hidden="true" />
            </Link>
            <a href="#how" className={`${buttonStyles('secondary', 'lg')} no-underline`}>
              {t('cover.learn')}
            </a>
          </motion.div>
        </motion.div>

        <motion.div
          initial={{ opacity: 0, y: 16 }}
          animate={{ opacity: 1, y: 0 }}
          transition={SPRING_POP}
          className="rounded-2xl border border-border bg-card p-5 shadow-xs"
          aria-hidden="true"
        >
          <div className="flex items-center justify-between">
            <span className="text-[12.5px] font-medium text-muted-foreground">
              {t('cover.previewLabel')}
            </span>
            <span className="rounded-full bg-success/10 px-2 py-0.5 text-[12px] font-medium text-success">
              {t('cover.previewStatus')}
            </span>
          </div>
          <p className="mt-2 text-[28px] leading-none font-semibold tracking-tight tabular-nums text-foreground">
            09:00
          </p>
          <p className="mt-1.5 text-[13px] text-muted-foreground">{t('cover.previewTime')}</p>

          <div className="mt-5 flex items-center gap-3 border-t border-border pt-4">
            <Avatar name={t('cover.previewFriend')} tone="moss" size={36} />
            <div className="min-w-0 flex-1">
              <p className="m-0 truncate text-[14px] font-medium text-foreground">
                {t('cover.previewFriend')}
              </p>
              <p className="m-0 flex items-center gap-1 text-[12.5px] text-ember">
                <SparkGlyph className="size-3" />
                {t('cover.previewStreak')}
              </p>
            </div>
          </div>
          <div className="mt-4 rounded-xl bg-muted px-3.5 py-3 text-[13.5px] leading-6 text-secondary-foreground">
            {t('cover.previewCopy')}
          </div>
        </motion.div>
      </section>

      <section className="border-t border-border">
        <div className="mx-auto w-full max-w-5xl px-5 py-16 sm:px-8">
          <h2 className="m-0 text-[22px] font-semibold tracking-tight text-foreground">
            {t('cover.featuresTitle')}
          </h2>
          <motion.ul
            className="mt-8 grid list-none gap-4 p-0 md:grid-cols-3"
            initial="hidden"
            whileInView="show"
            viewport={{ once: true, amount: 0.3 }}
            variants={staggerContainer(0.08)}
          >
            {FEATURES.map(({ icon: Icon, title, body }) => (
              <motion.li
                key={title}
                variants={listItem}
                className="rounded-xl border border-border bg-card p-5 shadow-xs"
              >
                <span className="flex size-9 items-center justify-center rounded-lg bg-accent text-brand-strong">
                  <Icon aria-hidden="true" className="size-[18px]" />
                </span>
                <h3 className="mt-4 mb-0 text-[15px] font-semibold text-foreground">{t(title)}</h3>
                <p className="mt-1.5 mb-0 text-[13.5px] leading-6 text-muted-foreground">{t(body)}</p>
              </motion.li>
            ))}
          </motion.ul>
        </div>
      </section>

      <section id="how" className="scroll-mt-6 border-t border-border">
        <div className="mx-auto w-full max-w-5xl px-5 py-16 sm:px-8">
          <h2 className="m-0 text-[22px] font-semibold tracking-tight text-foreground">
            {t('cover.howTitle')}
          </h2>
          <motion.ol
            className="mt-8 grid list-none gap-4 p-0 md:grid-cols-3"
            initial="hidden"
            whileInView="show"
            viewport={{ once: true, amount: 0.3 }}
            variants={staggerContainer(0.08)}
          >
            {STEPS.map((step, index) => (
              <motion.li key={step.title} variants={listItem} className="flex gap-4 md:flex-col md:gap-3">
                <span className="text-[13px] font-medium tabular-nums text-muted-foreground">
                  {String(index + 1).padStart(2, '0')}
                </span>
                <div>
                  <h3 className="m-0 text-[15px] font-semibold text-foreground">{t(step.title)}</h3>
                  <p className="mt-1.5 mb-0 text-[13.5px] leading-6 text-muted-foreground">{t(step.body)}</p>
                </div>
              </motion.li>
            ))}
          </motion.ol>
        </div>
      </section>

      <footer className="border-t border-border">
        <div className="mx-auto flex w-full max-w-5xl flex-col gap-2 px-5 py-8 text-[12.5px] text-muted-foreground sm:flex-row sm:items-center sm:justify-between sm:px-8">
          <span>
            {t('brand.name')} · {t('brand.tagline')}
          </span>
          <span className="tabular-nums">© {new Date().getFullYear()}</span>
        </div>
      </footer>
    </main>
  )
}
