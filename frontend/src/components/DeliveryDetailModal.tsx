import type { ReactNode } from 'react'
import { CircleAlert, CircleCheck } from 'lucide-react'
import type { Delivery, Schedule, Spark } from '../lib/types'
import { formatFullDateTime, isStickerMessage } from '../lib/format'
import { useI18n } from '../lib/i18n'
import { MessagePreview } from './MessagePreview'
import { Modal } from './Modal'
import { Avatar, Badge } from './ui'

function Row({ label, children }: { label: ReactNode; children: ReactNode }) {
  return (
    <div className="grid grid-cols-[96px_minmax(0,1fr)] items-start gap-3 border-t border-border py-2.5 text-[13px] leading-5 first:border-t-0">
      <dt className="m-0 text-muted-foreground">{label}</dt>
      <dd className="m-0 min-w-0 break-words text-foreground">{children}</dd>
    </div>
  )
}

export function DeliveryDetailModal({
  delivery,
  spark,
  schedule,
  onClose,
}: {
  delivery: Delivery | null
  spark?: Spark
  schedule?: Schedule
  onClose: () => void
}) {
  const { locale, t } = useI18n()
  const sent = delivery?.status === 'sent'
  const placeholder = t('history.detailNone')

  return (
    <Modal
      open={delivery !== null}
      onClose={onClose}
      title={t('history.detailTitle')}
      description={delivery ? formatFullDateTime(delivery.sentAt, locale) : undefined}
      size="md"
    >
      {delivery && (
        <dl className="m-0">
          <Row label={t('history.detailStatus')}>
            <Badge tone={sent ? 'success' : 'danger'} className="[&_svg]:size-3.5">
              {sent ? <CircleCheck aria-hidden="true" /> : <CircleAlert aria-hidden="true" />}
              {sent ? t('common.sent') : t('history.statusFailed')}
            </Badge>
          </Row>

          <Row label={t('history.detailRemark')}>
            {!sent && delivery.error ? (
              <span className="text-destructive">{delivery.error}</span>
            ) : (
              <span className="text-muted-foreground">{placeholder}</span>
            )}
          </Row>

          <Row label={t('history.detailFriend')}>
            {spark ? (
              <span className="flex min-w-0 items-center gap-2">
                <Avatar name={spark.name} tone={spark.tone} size={24} src={spark.avatar} />
                <span className="min-w-0">
                  <span className="block truncate font-medium">{spark.name}</span>
                  {spark.douyinId && (
                    <span className="block truncate text-xs text-muted-foreground">
                      {t('history.detailDouyinId')}: {spark.douyinId}
                    </span>
                  )}
                </span>
              </span>
            ) : (
              <span className="text-muted-foreground">{delivery.sparkId || placeholder}</span>
            )}
          </Row>

          <Row label={t('history.detailMessage')}>
            <span className="inline-flex min-w-0 items-center">
              <MessagePreview message={delivery.message} className="break-words" />
            </span>
          </Row>

          <Row label={t('history.detailType')}>
            {isStickerMessage(delivery.message)
              ? t('history.detailTypeSticker')
              : t('history.detailTypeText')}
          </Row>

          <Row label={t('history.detailTime')}>
            <span className="tabular-nums">{formatFullDateTime(delivery.sentAt, locale)}</span>
          </Row>

          <Row label={t('history.detailScheduledFor')}>
            <span className="tabular-nums">
              {delivery.scheduledFor
                ? formatFullDateTime(delivery.scheduledFor, locale)
                : placeholder}
            </span>
          </Row>

          <Row label={t('history.detailSchedule')}>
            {schedule
              ? t('history.detailScheduleDaily', { time: schedule.time })
              : delivery.scheduleId || placeholder}
          </Row>

          <Row label={t('history.detailId')}>
            <span className="font-mono text-xs text-secondary-foreground">{delivery.id}</span>
          </Row>
        </dl>
      )}
    </Modal>
  )
}
