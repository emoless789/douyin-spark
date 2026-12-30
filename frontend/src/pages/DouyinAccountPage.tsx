import { useState } from 'react'
import {
  Plug,
  RefreshCw,
  ShieldCheck,
  Unplug,
} from 'lucide-react'
import { motion } from 'motion/react'
import type { AppState, DouyinAccount, ToastFn } from '../lib/types'
import { useI18n } from '../lib/i18n'
import type { TranslationKey } from '../lib/i18n'
import { fadeUpItem, staggerContainer } from '../lib/motion'
import { formatShortDate, maskDouyinId } from '../lib/format'
import { ConnectPanel } from '../components/ConnectPanel'
import { Modal } from '../components/Modal'
import { Avatar, Badge, Button, Card, PageHeader } from '../components/ui'

const METHOD_LABEL_KEYS: Record<DouyinAccount['method'], TranslationKey> = {
  qr: 'settings.methodQr',
  password: 'settings.methodPassword',
  sms: 'settings.methodSms',
  playwright: 'settings.methodPlaywright',
}

export function DouyinAccountPage({
  state,
  connectDouyin,
  disconnectDouyin,
  toast,
}: {
  state: AppState
  connectDouyin: (account: DouyinAccount) => Promise<boolean>
  disconnectDouyin: () => Promise<boolean>
  toast: ToastFn
}) {
  const { locale, t } = useI18n()
  const douyin = state.douyin
  const [connectOpen, setConnectOpen] = useState(false)
  const [disconnectOpen, setDisconnectOpen] = useState(false)

  const activeCount = state.schedules.filter((schedule) => schedule.enabled).length

  const handleConnect = async (account: DouyinAccount) => {
    if (!(await connectDouyin(account))) return
    setConnectOpen(false)
    toast(
      douyin ? t('settings.toastReconnected') : t('douyin.toastConnected'),
      { description: account.nickname },
    )
  }

  const handleDisconnect = async () => {
    if (!(await disconnectDouyin())) return
    setDisconnectOpen(false)
    window.scrollTo({ top: 0, behavior: 'auto' })
    toast(t('settings.toastDisconnected'), { description: t('settings.toastDisconnectedDesc') })
  }

  const connectModal = (
    <Modal
      open={connectOpen}
      onClose={() => setConnectOpen(false)}
      title={t('settings.modalConnectTitle')}
      description={t('settings.modalConnectDesc')}
      size="md"
    >
      <ConnectPanel
        onComplete={handleConnect}
        ctaLabel={douyin ? t('settings.modalConnectCta') : t('douyin.connectCta')}
        toast={toast}
      />
    </Modal>
  )

  if (!douyin) {
    // No account connected (new user, or just disconnected): stay in the
    // dashboard and offer the connect flow here instead of a separate screen.
    return (
      <motion.div initial="hidden" animate="show" variants={staggerContainer(0.06)}>
        <motion.div variants={fadeUpItem}>
          <PageHeader title={t('douyin.title')} subtitle={t('douyin.subtitle')} />
        </motion.div>

        <motion.div variants={fadeUpItem}>
          <Card className="p-5">
            <div className="flex flex-col gap-5 lg:flex-row lg:items-center lg:justify-between">
              <div className="min-w-0 max-w-[68ch]">
                <Badge tone="warning">{t('douyin.notConnectedBadge')}</Badge>
                <h2 className="m-0 mt-4 text-[17px] font-semibold tracking-tight text-foreground">
                  {t('douyin.emptyTitle')}
                </h2>
                <p className="m-0 mt-1.5 text-[13px] leading-5 text-muted-foreground">
                  {t('douyin.emptyDesc')}
                </p>
              </div>
              <Button
                variant="primary"
                iconLeft={<Plug aria-hidden="true" />}
                className="shrink-0 self-start lg:self-center"
                onClick={() => setConnectOpen(true)}
              >
                {t('douyin.connectCta')}
              </Button>
            </div>
          </Card>
        </motion.div>

        {connectModal}
      </motion.div>
    )
  }

  const douyinIdLabel = douyin.douyinId.startsWith('dy_')
    ? maskDouyinId(douyin.douyinId)
    : douyin.douyinId

  return (
    <motion.div initial="hidden" animate="show" variants={staggerContainer(0.06)}>
      <motion.div variants={fadeUpItem}>
        <PageHeader title={t('douyin.title')} subtitle={t('douyin.subtitle')} />
      </motion.div>

      <div className="grid items-start gap-5 xl:grid-cols-2">
        <motion.div variants={fadeUpItem}>
          <Card className="p-5">
            <div className="mb-4 flex flex-wrap items-center justify-between gap-2">
              <h2 className="m-0 text-base font-semibold tracking-tight text-foreground">
                {t('douyin.accountCardTitle')}
              </h2>
              <Badge tone="info">{t('settings.douyinBadge')}</Badge>
            </div>

            <div className="flex flex-wrap items-center gap-3 rounded-lg bg-muted/50 p-3 shadow-xs sm:flex-nowrap">
              <Avatar name={douyin.nickname} src={douyin.avatar} tone="sky" size={48} />
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-2">
                  <p className="m-0 truncate text-[15px] font-medium text-foreground">{douyin.nickname}</p>
                  <Badge tone="success" dot>
                    {t('common.connected')}
                  </Badge>
                </div>
                <p className="m-0 mt-0.5 truncate text-[13px] text-muted-foreground">
                  {t('settings.douyinMeta', {
                    id: douyinIdLabel,
                    method: t(METHOD_LABEL_KEYS[douyin.method]),
                  })}
                </p>
              </div>
              <span className="inline-flex items-center gap-1.5 text-[13px] text-secondary-foreground">
                <ShieldCheck className="size-4 text-brand-strong" aria-hidden="true" />
                {t('settings.activeSchedules', { count: activeCount })}
              </span>
            </div>

            <p className="m-0 mt-3 text-[13px] leading-5 text-muted-foreground">
              {t('settings.reconnectHint', {
                date: formatShortDate(new Date(douyin.connectedAt), locale),
              })}
            </p>
          </Card>
        </motion.div>

        <motion.div variants={fadeUpItem}>
          <Card className="p-5">
            <div className="mb-4">
              <h2 className="m-0 text-base font-semibold tracking-tight text-foreground">
                {t('douyin.actionsCardTitle')}
              </h2>
              <p className="m-0 mt-1 text-sm text-secondary-foreground">
                {t('douyin.actionsCardDesc')}
              </p>
            </div>
            <div className="grid gap-3 sm:grid-cols-2">
              <Button
                variant="secondary"
                iconLeft={<RefreshCw aria-hidden="true" />}
                onClick={() => setConnectOpen(true)}
              >
                {t('settings.reconnect')}
              </Button>
              <Button
                variant="destructive"
                iconLeft={<Unplug aria-hidden="true" />}
                onClick={() => setDisconnectOpen(true)}
              >
                {t('settings.disconnect')}
              </Button>
            </div>
          </Card>
        </motion.div>
      </div>

      {connectModal}

      <Modal
        open={disconnectOpen}
        onClose={() => setDisconnectOpen(false)}
        title={t('settings.modalDisconnectTitle')}
        description={t('settings.modalDisconnectDesc')}
        size="sm"
        footer={
          <>
            <Button variant="secondary" onClick={() => setDisconnectOpen(false)}>
              {t('common.cancel')}
            </Button>
            <Button variant="destructive" onClick={handleDisconnect}>
              {t('settings.disconnect')}
            </Button>
          </>
        }
      >
        {activeCount > 0 && (
          <div className="flex items-start gap-2.5 rounded-lg bg-warning/10 px-3 py-2.5 text-[13px] leading-5 text-warning">
            <Unplug className="mt-0.5 size-4 shrink-0" aria-hidden="true" />
            <p className="m-0">
              {t('settings.modalDisconnectWarning', { count: activeCount })}
            </p>
          </div>
        )}
      </Modal>
    </motion.div>
  )
}
