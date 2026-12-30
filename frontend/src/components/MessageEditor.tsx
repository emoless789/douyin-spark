import { useEffect, useId, useState } from 'react'
import { Image as ImageIcon, MessageSquareText, RefreshCw, Smile } from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import type { SparkMessage, StickerMessage } from '../lib/types'
import { errorMessage } from '../lib/api'
import { isStickerMessage } from '../lib/format'
import { loadStickerLibrary } from '../lib/stickers'
import type { StickerLibrary } from '../lib/stickers'
import { useI18n } from '../lib/i18n'
import { EASE_OUT, SPRING_POP } from '../lib/motion'
import { Button, Spinner } from './ui'
import { cn } from '../lib/utils'

const PANEL_TRANSITION = { duration: 0.18, ease: EASE_OUT }
const PANEL_MOTION = {
  initial: { opacity: 0, y: 6, scale: 0.99 },
  animate: { opacity: 1, y: 0, scale: 1 },
  exit: { opacity: 0, y: -6, scale: 0.99 },
}

type Mode = 'text' | 'sticker'
type PickerTab = 'sticker' | 'emoji'

function tabButtonClass(active: boolean): string {
  return cn(
    'relative inline-flex h-7 cursor-pointer items-center gap-1 rounded-sm px-2 text-[12.5px] font-medium transition-colors duration-200 ease-out outline-none focus-visible:ring-2 focus-visible:ring-ring/35',
    active
      ? 'text-foreground'
      : 'text-muted-foreground hover:text-foreground',
  )
}

function TabPill({ layoutId }: { layoutId: string }) {
  return (
    <motion.span
      layoutId={layoutId}
      className="absolute inset-0 -z-10 rounded-sm bg-card shadow-xs"
      transition={SPRING_POP}
      aria-hidden="true"
    />
  )
}

function ModeSwitch({
  mode,
  onChange,
}: {
  mode: Mode
  onChange: (next: Mode) => void
}) {
  const { t } = useI18n()
  const kindPillId = useId()
  return (
    <div className="flex items-center justify-between gap-2">
      <div
        role="tablist"
        aria-label={t('message.kindLabel')}
        className="inline-flex rounded-md bg-muted p-0.5"
      >
        <button
          type="button"
          role="tab"
          aria-selected={mode === 'text'}
          onClick={() => onChange('text')}
          className={tabButtonClass(mode === 'text')}
        >
          {mode === 'text' && <TabPill layoutId={kindPillId} />}
          <MessageSquareText className="size-3.5" aria-hidden="true" />
          {t('message.kindText')}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={mode === 'sticker'}
          onClick={() => onChange('sticker')}
          className={tabButtonClass(mode === 'sticker')}
        >
          {mode === 'sticker' && <TabPill layoutId={kindPillId} />}
          <Smile className="size-3.5" aria-hidden="true" />
          {t('message.kindSticker')}
        </button>
      </div>
    </div>
  )
}

function StickerPicker({
  value,
  onChange,
  invalid,
}: {
  value: SparkMessage
  onChange: (next: SparkMessage) => void
  invalid?: boolean
}) {
  const { t } = useI18n()
  const pickerPillId = useId()
  const [tab, setTab] = useState<PickerTab>('sticker')
  const [library, setLibrary] = useState<StickerLibrary | null>(null)
  const [error, setError] = useState('')
  const [reloadKey, setReloadKey] = useState(0)
  const [selectedSticker, setSelectedSticker] = useState<StickerMessage | null>(() =>
    isStickerMessage(value) ? value : null,
  )
  const [selectedEmoji, setSelectedEmoji] = useState('')

  useEffect(() => {
    let alive = true
    loadStickerLibrary(reloadKey > 0)
      .then((next) => {
        if (alive) setLibrary(next)
      })
      .catch((err) => {
        if (!alive) return
        setLibrary(null)
        setError(errorMessage(err))
      })
    return () => {
      alive = false
    }
  }, [reloadKey])

  const loading = !library && !error
  const stickers = library?.stickers ?? []
  const emojis = library?.emojis ?? []
  const stickersError = library?.stickersError ?? ''

  return (
    <div
      className={cn(
        'flex flex-1 flex-col overflow-hidden rounded-md border border-border bg-card shadow-xs',
        invalid && 'border-destructive ring-[3px] ring-destructive/20',
      )}
    >
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border px-2 py-1.5">
        <div role="tablist" className="inline-flex gap-1">
          <button
            type="button"
            role="tab"
            aria-selected={tab === 'sticker'}
            onClick={() => {
              if (tab === 'sticker') return
              setTab('sticker')
              onChange(selectedSticker ?? '')
            }}
            className={tabButtonClass(tab === 'sticker')}
          >
            {tab === 'sticker' && <TabPill layoutId={pickerPillId} />}
            <ImageIcon className="size-3.5" aria-hidden="true" />
            {t('message.stickerTab')}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === 'emoji'}
            onClick={() => {
              if (tab === 'emoji') return
              setTab('emoji')
              onChange(selectedEmoji || '')
            }}
            className={tabButtonClass(tab === 'emoji')}
          >
            {tab === 'emoji' && <TabPill layoutId={pickerPillId} />}
            <Smile className="size-3.5" aria-hidden="true" />
            {t('message.emojiTab')}
          </button>
        </div>
        {tab === 'sticker' && selectedSticker && (
          <span className="inline-flex min-w-0 items-center gap-1 text-[12px] font-medium text-secondary-foreground">
            <img
              src={selectedSticker.url}
              alt=""
              referrerPolicy="no-referrer"
              className="size-4 shrink-0 object-contain"
            />
            <span className="truncate">
              {t('message.selected', { name: selectedSticker.name || '[表情]' })}
            </span>
          </span>
        )}
        {tab === 'emoji' && selectedEmoji && (
          <span className="truncate text-[12px] font-medium text-secondary-foreground">
            {t('message.selected', { name: selectedEmoji })}
          </span>
        )}
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-2">
        {loading ? (
          <div className="flex h-full items-center justify-center gap-2 text-[13px] text-muted-foreground">
            <Spinner className="size-4" />
            {t('message.loading')}
          </div>
        ) : error ? (
          <div
            role="alert"
            className="flex flex-col items-center gap-2 py-5 text-center text-[13px] text-destructive"
          >
            <span>{t('message.loadError', { error })}</span>
            <Button
              type="button"
              variant="secondary"
              size="sm"
              iconLeft={<RefreshCw className="size-3.5" aria-hidden="true" />}
              onClick={() => {
                setError('')
                setLibrary(null)
                setReloadKey((value) => value + 1)
              }}
            >
              {t('common.retry')}
            </Button>
          </div>
        ) : tab === 'sticker' ? (
          <>
            {stickersError && (
              <p
                role="alert"
                className="m-0 mb-2 rounded-sm bg-destructive/10 px-2 py-1.5 text-[12px] leading-4 text-destructive"
              >
                {t('message.stickersUnavailable', { error: stickersError })}
              </p>
            )}
            {stickers.length === 0 ? (
              !stickersError && (
                <p className="m-0 py-5 text-center text-[13px] text-muted-foreground">
                  {t('message.emptyStickers')}
                </p>
              )
            ) : (
              <div
                role="listbox"
                aria-label={t('message.stickerTab')}
                className="grid grid-cols-4 gap-1.5 sm:grid-cols-6"
              >
                {stickers.map((sticker) => {
                  const active = selectedSticker?.stickerId === sticker.id
                  return (
                    <button
                      key={sticker.id}
                      type="button"
                      role="option"
                      aria-selected={active}
                      title={sticker.name}
                      onClick={() => {
                        const next: StickerMessage | null = active
                          ? null
                          : {
                              kind: 'sticker',
                              stickerId: sticker.id,
                              name: sticker.name,
                              url: sticker.url,
                              width: sticker.width,
                              height: sticker.height,
                            }
                        setSelectedSticker(next)
                        onChange(next ?? '')
                      }}
                      className={cn(
                        'flex cursor-pointer flex-col items-center gap-1 rounded-md px-1 py-1.5 outline-none transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring/35',
                        active && 'bg-accent ring-2 ring-ring/45',
                      )}
                    >
                      <img
                        src={sticker.url}
                        alt=""
                        loading="lazy"
                        referrerPolicy="no-referrer"
                        className="size-14 object-contain"
                      />
                      <span className="block max-w-full truncate text-[11px] leading-4 text-muted-foreground">
                        {sticker.name || `#${sticker.id}`}
                      </span>
                    </button>
                  )
                })}
              </div>
            )}
          </>
        ) : (
          <>
            <p className="m-0 mb-2 text-[12px] leading-4 text-muted-foreground">
              {t('message.emojiHint')}
            </p>
            {emojis.length === 0 ? (
              <p className="m-0 py-5 text-center text-[13px] text-muted-foreground">
                {t('message.emptyEmojis')}
              </p>
            ) : (
              <div
                role="listbox"
                aria-label={t('message.emojiTab')}
                className="grid grid-cols-6 gap-1 sm:grid-cols-8"
              >
                {emojis.map((emoji) => {
                  const active = selectedEmoji === emoji.name
                  return (
                    <button
                      key={emoji.id}
                      type="button"
                      role="option"
                      aria-selected={active}
                      title={emoji.name}
                      onClick={() => {
                        const next = active ? '' : emoji.name
                        setSelectedEmoji(next)
                        onChange(next)
                      }}
                      className={cn(
                        'flex cursor-pointer flex-col items-center gap-0.5 rounded-md p-1 outline-none transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring/35',
                        active && 'bg-accent ring-2 ring-ring/45',
                      )}
                    >
                      <img
                        src={emoji.url}
                        alt=""
                        loading="lazy"
                        referrerPolicy="no-referrer"
                        className="size-8 object-contain"
                      />
                      <span className="block max-w-full truncate text-[11px] leading-4 text-muted-foreground">
                        {emoji.name}
                      </span>
                    </button>
                  )
                })}
              </div>
            )}
          </>
        )}
      </div>
    </div>
  )
}

/**
 * Editor for one scheduled message. Users choose between custom text and a
 * Douyin built-in sticker/emoji; the emitted value is a `SparkMessage`
 * (a plain string for text/small emoji, a tagged sticker object for stickers).
 */
export function MessageEditor({
  id,
  value,
  onChange,
  ariaLabel,
  ariaInvalid,
  compact = false,
  placeholder,
  hint,
}: {
  id?: string
  value: SparkMessage
  onChange: (next: SparkMessage) => void
  ariaLabel?: string
  ariaInvalid?: boolean
  compact?: boolean
  placeholder?: string
  hint?: string
}) {
  const { t } = useI18n()
  const [mode, setMode] = useState<Mode>(() => (isStickerMessage(value) ? 'sticker' : 'text'))
  const [textDraft, setTextDraft] = useState(typeof value === 'string' ? value : '')
  const [stickerDraft, setStickerDraft] = useState<SparkMessage>(() =>
    isStickerMessage(value) ? value : '',
  )

  const switchMode = (next: Mode) => {
    if (next === mode) return
    setMode(next)
    onChange(next === 'text' ? textDraft : stickerDraft)
  }

  return (
    <div className="flex flex-col gap-2">
      <ModeSwitch mode={mode} onChange={switchMode} />
      <div className="flex h-[259px] flex-col">
        <AnimatePresence mode="wait" initial={false}>
          {mode === 'text' ? (
            <motion.div
              key="text"
              {...PANEL_MOTION}
              transition={PANEL_TRANSITION}
              className="flex min-h-0 flex-1 flex-col gap-2"
            >
              <textarea
                id={id}
                value={textDraft}
                rows={compact ? 2 : 3}
                maxLength={200}
                aria-label={ariaLabel}
                aria-invalid={ariaInvalid ? true : undefined}
                placeholder={placeholder ?? t('schedule.placeholder')}
                onChange={(event) => {
                  setTextDraft(event.target.value)
                  onChange(event.target.value)
                }}
                className={cn(
                  'block w-full flex-1 resize-none rounded-md border-0 bg-muted/50 px-2.5 py-2 text-sm leading-5 text-foreground shadow-xs outline-none transition-shadow duration-150 placeholder:text-muted-foreground hover:bg-accent focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/35',
                  compact ? 'min-h-[60px]' : 'min-h-[84px]',
                  ariaInvalid && 'border-destructive ring-[3px] ring-destructive/20',
                )}
              />
              <div className="flex items-center justify-between gap-2">
                <span className={cn('text-[12px] leading-4', ariaInvalid ? 'text-destructive' : 'text-muted-foreground')}>
                  {ariaInvalid ? t('schedule.emptyItem') : (hint ?? t('schedule.trimHint'))}
                </span>
                <span className="tabular-nums text-[12px] leading-4 text-muted-foreground">
                  {textDraft.length} / 200
                </span>
              </div>
            </motion.div>
          ) : (
            <motion.div
              key="sticker"
              {...PANEL_MOTION}
              transition={PANEL_TRANSITION}
              className="flex min-h-0 flex-1 flex-col gap-2"
            >
              <StickerPicker
                value={stickerDraft}
                invalid={ariaInvalid}
                onChange={(next) => {
                  setStickerDraft(next)
                  onChange(next)
                }}
              />
              {ariaInvalid && (
                <p role="alert" className="m-0 text-[12px] leading-4 text-destructive">
                  {t('message.errSticker')}
                </p>
              )}
            </motion.div>
          )}
        </AnimatePresence>
      </div>
    </div>
  )
}
