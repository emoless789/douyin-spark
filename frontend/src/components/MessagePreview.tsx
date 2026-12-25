import type { SparkMessage } from '../lib/types'
import { isStickerMessage } from '../lib/format'
import { cn } from '../lib/utils'

/** Renders a scheduled/sent message: quoted text, or a sticker thumbnail + name. */
export function MessagePreview({
  message,
  className,
}: {
  message: SparkMessage
  className?: string
}) {
  if (isStickerMessage(message)) {
    return (
      <span className={cn('inline-flex max-w-full items-center gap-1.5 align-middle', className)}>
        <img
          src={message.url}
          alt=""
          loading="lazy"
          referrerPolicy="no-referrer"
          className="size-6 shrink-0 rounded-sm object-contain"
        />
        <span className="truncate">{message.name || '[表情]'}</span>
      </span>
    )
  }
  return <span className={className}>“{message}”</span>
}
