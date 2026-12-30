import { useEffect, useRef, useState } from 'react'
import type { ReactNode, RefObject } from 'react'
import { Link } from 'react-router-dom'
import { AnimatePresence, motion } from 'motion/react'
import { EASE_IN, EASE_OUT, SPRING_POP, SPRING_SOFT, pageVariants } from '../lib/motion'
import {
  ChevronRight,
  Clock3,
  History,
  Languages,
  LogOut,
  Menu,
  MonitorSmartphone,
  Moon,
  Settings2,
  Sun,
  UserCog,
  UsersRound,
  X,
} from 'lucide-react'
import type { ThemePreference } from '../lib/hooks'
import { useI18n } from '../lib/i18n'
import type { TranslationKey } from '../lib/i18n'
import type { DouyinAccount, User, View } from '../lib/types'
import { Avatar, BrandMark } from './ui'
import { DropdownMenu } from './ui/dropdown'

const NAV_ITEMS: Array<{
  id: View
  labelKey: TranslationKey
  icon: typeof Clock3
  group: 'work' | 'system'
}> = [
  { id: 'today', labelKey: 'nav.today', icon: Clock3, group: 'work' },
  { id: 'sparks', labelKey: 'nav.sparks', icon: UsersRound, group: 'work' },
  { id: 'history', labelKey: 'nav.history', icon: History, group: 'work' },
  { id: 'settings', labelKey: 'nav.settings', icon: Settings2, group: 'system' },
]

const FOCUSABLE =
  'a[href], button:not([disabled]), textarea:not([disabled]), input:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex="-1"])'

function ThemeMenu({
  preference,
  onSetTheme,
  triggerClassName,
  side = 'bottom',
  align = 'end',
}: {
  preference: ThemePreference
  onSetTheme: (preference: ThemePreference) => void
  triggerClassName: string
  side?: 'top' | 'bottom'
  align?: 'start' | 'end'
}) {
  const { t } = useI18n()
  const options = [
    {
      value: 'system' as const,
      label: t('settings.appearanceSystem'),
      icon: <MonitorSmartphone aria-hidden="true" />,
    },
    { value: 'light' as const, label: t('settings.appearanceLight'), icon: <Sun aria-hidden="true" /> },
    { value: 'dark' as const, label: t('settings.appearanceDark'), icon: <Moon aria-hidden="true" /> },
  ]
  const current = options.find((option) => option.value === preference) ?? options[0]
  return (
    <DropdownMenu
      options={options}
      value={preference}
      onSelect={onSetTheme}
      triggerLabel={current.label}
      triggerIcon={current.icon}
      ariaLabel={t('settings.appearance')}
      triggerClassName={triggerClassName}
      side={side}
      align={align}
    />
  )
}

function LanguageMenu({
  triggerClassName,
  side = 'bottom',
  align = 'end',
}: {
  triggerClassName: string
  side?: 'top' | 'bottom'
  align?: 'start' | 'end'
}) {
  const { locale, setLocale, t } = useI18n()
  const options = [
    { value: 'zh' as const, label: '中文', icon: <Languages aria-hidden="true" /> },
    { value: 'en' as const, label: 'English', icon: <Languages aria-hidden="true" /> },
  ]
  const current = options.find((option) => option.value === locale) ?? options[0]
  return (
    <DropdownMenu
      options={options}
      value={locale}
      onSelect={setLocale}
      triggerLabel={current.label}
      triggerIcon={current.icon}
      ariaLabel={t('settings.language')}
      triggerClassName={triggerClassName}
      side={side}
      align={align}
    />
  )
}

function AccountFooter({
  user,
  preference,
  onSetTheme,
  onLogout,
}: {
  user: User
  preference: ThemePreference
  onSetTheme: (preference: ThemePreference) => void
  onLogout: () => void
}) {
  const { t } = useI18n()
  const rowClass =
    'flex min-h-8 w-full cursor-pointer items-center gap-2.5 rounded-md px-2.5 py-1.5 text-[13px] font-medium text-secondary-foreground transition-colors hover:bg-accent hover:text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-4 [&_svg]:text-muted-foreground'
  return (
    <div className="mt-3 flex flex-col gap-2 border-t border-border pt-3">
      <ThemeMenu
        preference={preference}
        onSetTheme={onSetTheme}
        triggerClassName={rowClass}
        side="top"
        align="start"
      />
      <LanguageMenu triggerClassName={rowClass} side="top" align="start" />
      <div className="flex items-center gap-2.5 px-1.5">
        <Avatar name={user.name} tone="moss" size={32} />
        <div className="min-w-0 flex-1">
          <p className="m-0 truncate text-[13px] font-medium text-foreground">{user.name}</p>
          <p className="m-0 truncate text-[12px] leading-4 text-secondary-foreground">{user.email}</p>
        </div>
        <button
          type="button"
          aria-label={t('nav.logout')}
          title={t('nav.logout')}
          onClick={onLogout}
          className="inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-4"
        >
          <LogOut aria-hidden="true" />
        </button>
      </div>
    </div>
  )
}

function TopbarControls({
  user,
  preference,
  onSetTheme,
  onLogout,
}: {
  user: User
  preference: ThemePreference
  onSetTheme: (preference: ThemePreference) => void
  onLogout: () => void
}) {
  const { t } = useI18n()
  const buttonClass =
    'inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-md px-2.5 text-[13px] font-medium text-secondary-foreground transition-colors hover:bg-accent hover:text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-4 [&_svg]:text-muted-foreground'
  return (
    <>
      <ThemeMenu preference={preference} onSetTheme={onSetTheme} triggerClassName={buttonClass} />
      <LanguageMenu triggerClassName={buttonClass} />
      <span className="mx-1.5 h-5 w-px bg-border" aria-hidden="true" />
      <Link
        to="/settings#spark-account"
        aria-label={t('account.openSpark', { name: user.name })}
        title={user.name}
        className="-mx-1.5 flex items-center gap-2.5 rounded-md px-1.5 py-1 no-underline transition-colors hover:bg-accent outline-none focus-visible:ring-2 focus-visible:ring-ring/35"
      >
        <span className="block max-w-[220px] truncate text-[13px] font-medium text-foreground">{user.name}</span>
      </Link>
      <button
        type="button"
        aria-label={t('nav.logout')}
        title={t('nav.logout')}
        onClick={onLogout}
        className="ml-1 inline-flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-4"
      >
        <LogOut aria-hidden="true" />
      </button>
    </>
  )
}

function SidebarBody({
  view,
  douyin,
  onNavigate,
  onRequireDouyin,
  onClose,
  closeRef,
  scope,
}: {
  view: View
  douyin: DouyinAccount | null
  onNavigate?: () => void
  onRequireDouyin?: () => void
  onClose?: () => void
  closeRef?: RefObject<HTMLButtonElement | null>
  scope: 'desktop' | 'drawer'
}) {
  const { t } = useI18n()
  const renderItem = (id: View, label: string, Icon: typeof Clock3, requiresDouyin = false) => {
    const active = view === id
    const locked = requiresDouyin && !douyin
    return (
      <Link
        key={id}
        to={`/${id}`}
        aria-current={active ? 'page' : undefined}
        aria-disabled={locked || undefined}
        onClick={(event) => {
          // Guard items are only meaningful with a connected Douyin account: keep the
          // user on the current page and explain why nothing opened.
          if (locked) {
            event.preventDefault()
            onRequireDouyin?.()
            return
          }
          onNavigate?.()
        }}
        className={`relative isolate flex min-h-9 items-center gap-2.5 rounded-md px-2.5 py-2 text-sm font-medium no-underline transition-colors duration-200 ease-out outline-none focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-4 [&_svg]:shrink-0 [&_svg]:transition-transform [&_svg]:duration-300 ${
          active
            ? 'text-foreground [&_svg]:scale-110 [&_svg]:text-brand-strong'
            : 'text-secondary-foreground hover:text-foreground [&_svg]:text-muted-foreground active:[&_svg]:scale-90'
        }`}
      >
        {active && (
          <motion.span
            layoutId={`nav-pill-${scope}`}
            className="absolute inset-0 -z-10 rounded-md bg-card shadow-xs dark:bg-secondary dark:ring-1 dark:ring-white/10"
            transition={SPRING_SOFT}
            aria-hidden="true"
          />
        )}
        <Icon aria-hidden="true" />
        {label}
      </Link>
    )
  }

  return (
    <>
      <div className="flex items-center justify-between gap-2 px-1.5 pb-1">
        <Link
          to="/today"
          onClick={onNavigate}
          className="flex items-center gap-2.5 rounded-md py-1 no-underline outline-none focus-visible:ring-2 focus-visible:ring-ring/35"
        >
          <BrandMark size={30} />
          <span>
            <span className="block text-[15px] font-semibold leading-5 text-foreground">{t('brand.name')}</span>
            <span className="block text-[12px] leading-4 text-secondary-foreground">{t('brand.tagline')}</span>
          </span>
        </Link>
        {onClose && (
          <button
            ref={closeRef}
            type="button"
            aria-label={t('nav.close')}
            onClick={onClose}
            className="inline-flex size-8 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent outline-none focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-4"
          >
            <X aria-hidden="true" />
          </button>
        )}
      </div>

      <Link
        to="/douyin"
        onClick={onNavigate}
        className="group mt-3 block rounded-lg bg-muted/50 p-2.5 no-underline shadow-xs transition-shadow duration-150 hover:shadow-sm outline-none focus-visible:ring-2 focus-visible:ring-ring/35"
      >
        <span className="flex items-center justify-between gap-2">
          <span className="flex items-center gap-1.5 text-[13px] font-medium text-foreground">
            <UserCog className="size-4 shrink-0 text-brand-strong" aria-hidden="true" />
            {t('account.manage')}
          </span>
          <ChevronRight
            className="size-3.5 shrink-0 text-muted-foreground/70 transition-transform duration-150 group-hover:translate-x-0.5"
            aria-hidden="true"
          />
        </span>

        {douyin ? (
          <span className="mt-2.5 flex items-center gap-2.5 rounded-md border border-border bg-card p-2">
            <span className="relative shrink-0">
              <Avatar name={douyin.nickname} src={douyin.avatar} tone="sky" size={32} />
              <span
                className="animate-status-breathe absolute -bottom-0.5 -right-0.5 size-2.5 rounded-full border-2 border-card bg-brand-strong"
                aria-hidden="true"
              />
            </span>
            <span className="min-w-0 flex-1">
              <span className="flex items-center gap-1.5 text-[11px] leading-4">
                <span className="text-muted-foreground">{t('account.douyin')}</span>
                <span className="text-brand-strong">{t('common.connected')}</span>
              </span>
              <span className="block truncate text-[13px] leading-[18px] font-medium text-foreground">
                {douyin.nickname}
              </span>
              <span className="block truncate text-[11px] leading-4 text-muted-foreground">
                {douyin.douyinId}
              </span>
            </span>
          </span>
        ) : (
          <span className="mt-2.5 block rounded-md border border-dashed border-border bg-card p-2 text-[12px] leading-5 text-muted-foreground">
            {t('account.notConnected')}
          </span>
        )}
      </Link>

      <nav aria-label={t('nav.main')} className="mt-5 flex flex-1 flex-col gap-0.5 overflow-y-auto">
        <p className="m-0 px-2.5 pb-1 pt-1 text-[12px] font-medium text-secondary-foreground">{t('nav.groupWork')}</p>
        {NAV_ITEMS.filter((item) => item.group === 'work').map((item) =>
          renderItem(item.id, t(item.labelKey), item.icon, true),
        )}
        <p className="m-0 px-2.5 pb-1 pt-5 text-[12px] font-medium text-secondary-foreground">{t('nav.groupSystem')}</p>
        {NAV_ITEMS.filter((item) => item.group === 'system').map((item) =>
          renderItem(item.id, t(item.labelKey), item.icon),
        )}
      </nav>
    </>
  )
}

export function AppShell({
  view,
  user,
  douyin,
  themePreference,
  onSetTheme,
  onLogout,
  onRequireDouyin,
  children,
}: {
  view: View
  user: User
  douyin: DouyinAccount | null
  themePreference: ThemePreference
  onSetTheme: (preference: ThemePreference) => void
  onLogout: () => void
  onRequireDouyin: () => void
  children: ReactNode
}) {
  const { t } = useI18n()
  const [drawerOpen, setDrawerOpen] = useState(false)
  const drawerRef = useRef<HTMLDivElement>(null)
  const closeRef = useRef<HTMLButtonElement>(null)
  const menuRef = useRef<HTMLButtonElement>(null)

  useEffect(() => {
    if (!drawerOpen) return
    const menuButton = menuRef.current
    const previousOverflow = document.body.style.overflow
    document.body.style.overflow = 'hidden'
    const focusTimer = window.setTimeout(() => closeRef.current?.focus(), 40)

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setDrawerOpen(false)
        return
      }
      if (event.key !== 'Tab' || !drawerRef.current) return
      const items = Array.from(drawerRef.current.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
        (item) => item.offsetParent !== null,
      )
      if (items.length === 0) return
      const first = items[0]
      const last = items[items.length - 1]
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault()
        last.focus()
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault()
        first.focus()
      }
    }

    document.addEventListener('keydown', onKeyDown)
    return () => {
      window.clearTimeout(focusTimer)
      document.removeEventListener('keydown', onKeyDown)
      document.body.style.overflow = previousOverflow
      menuButton?.focus()
    }
  }, [drawerOpen])

  return (
    <div className="flex min-h-dvh bg-background">
      <a
        href="#main-content"
        onClick={(event) => {
          event.preventDefault()
          const main = document.getElementById('main-content')
          main?.focus()
          main?.scrollIntoView({ block: 'start' })
        }}
        className="sr-only z-[100] rounded-md bg-foreground px-3 py-2 text-sm font-medium text-background focus:not-sr-only focus:fixed focus:left-3 focus:top-3"
      >
        {t('nav.skip')}
      </a>

      <aside className="sticky top-0 hidden h-dvh w-[244px] shrink-0 flex-col border-r border-border bg-sidebar px-3 py-4 lg:flex">
        <SidebarBody view={view} douyin={douyin} onRequireDouyin={onRequireDouyin} scope="desktop" />
      </aside>

      <div className="min-w-0 flex-1">
        <header className="sticky top-0 z-30 hidden h-14 items-center justify-end gap-1 border-b border-border bg-background px-6 lg:flex xl:px-8">
          <TopbarControls
            user={user}
            preference={themePreference}
            onSetTheme={onSetTheme}
            onLogout={onLogout}
          />
        </header>

        <header className="sticky top-0 z-30 flex h-14 items-center justify-between gap-3 border-b border-border bg-background px-4 lg:hidden">
          <button
            ref={menuRef}
            type="button"
            aria-label={t('nav.openMenu')}
            aria-expanded={drawerOpen}
            onClick={() => setDrawerOpen(true)}
            className="inline-flex size-9 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent outline-none focus-visible:ring-2 focus-visible:ring-ring/35 [&_svg]:size-5"
          >
            <Menu aria-hidden="true" />
          </button>
          <Link
            to="/today"
            className="flex items-center gap-2 rounded-md no-underline outline-none focus-visible:ring-2 focus-visible:ring-ring/35"
          >
            <BrandMark size={26} />
            <span className="text-[15px] font-semibold text-foreground">{t('brand.name')}</span>
          </Link>
          <Link
            to="/settings#spark-account"
            aria-label={t('account.openSpark', { name: user.name })}
            className="relative inline-flex rounded-full outline-none focus-visible:ring-2 focus-visible:ring-ring/35"
          >
            <Avatar name={user.name} tone="moss" size={30} />
            <span
              className="absolute -bottom-0.5 -right-0.5 size-2 rounded-full border-2 border-background bg-brand-strong"
              aria-hidden="true"
            />
          </Link>
        </header>

        <main
          id="main-content"
          tabIndex={-1}
          className="mx-auto w-full max-w-[1800px] px-4 pb-14 pt-6 outline-none sm:px-6 lg:px-9 lg:pb-16 lg:pt-8"
        >
          <p role="status" aria-live="polite" className="sr-only">
            {t(`nav.${view}` as TranslationKey)}
          </p>
          <AnimatePresence mode="wait" initial={false}>
            <motion.div
              key={view}
              variants={pageVariants}
              initial="initial"
              animate="animate"
              exit="exit"
            >
              {children}
            </motion.div>
          </AnimatePresence>
        </main>
      </div>

      <AnimatePresence>
        {drawerOpen && (
          <motion.div
            key="drawer-root"
            className="fixed inset-0 z-[70] lg:hidden"
            role="presentation"
            exit={{ opacity: 0, transition: { duration: 0.16, ease: EASE_IN } }}
          >
            <motion.div
              className="absolute inset-0 bg-black/50"
              onClick={() => setDrawerOpen(false)}
              aria-hidden="true"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1, transition: { duration: 0.2, ease: EASE_OUT } }}
              exit={{ opacity: 0, transition: { duration: 0.16, ease: EASE_IN } }}
            />
            <motion.div
              ref={drawerRef}
              role="dialog"
              aria-modal="true"
              aria-label={t('nav.menu')}
              className="absolute inset-y-0 left-0 flex w-[278px] max-w-[86vw] flex-col bg-sidebar px-3 py-4 shadow-lg"
              initial={{ x: '-100%' }}
              animate={{ x: 0, transition: SPRING_POP }}
              exit={{ x: '-100%', transition: { duration: 0.2, ease: EASE_IN } }}
            >
              <SidebarBody
                view={view}
                douyin={douyin}
                onNavigate={() => setDrawerOpen(false)}
                onRequireDouyin={onRequireDouyin}
                onClose={() => setDrawerOpen(false)}
                closeRef={closeRef}
                scope="drawer"
              />
              <AccountFooter
                user={user}
                preference={themePreference}
                onSetTheme={onSetTheme}
                onLogout={onLogout}
              />
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  )
}
