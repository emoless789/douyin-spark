export type View = 'today' | 'sparks' | 'history' | 'douyin' | 'settings'

export type SparkTone = 'moss' | 'sky' | 'clay' | 'plum' | 'teal' | 'stone'

/** Douyin 火花 lifecycle synced from the chat list. */
export type SparkStatus = 'none' | 'lit' | 'unlit' | 'rekindling' | 'pending'

export type DeliveryStatus = 'sent' | 'failed'

export type DouyinLoginMethod = 'qr' | 'password' | 'sms' | 'playwright'

export interface Spark {
  id: string
  name: string
  douyinId: string
  tone: SparkTone
  streak: number
  /** Latest 火花 status synced from Douyin. Missing until the first sync. */
  sparkStatus?: SparkStatus
  /** Douyin's own status copy, e.g. `重燃中 1/3` or `2 天后消失`. */
  sparkStatusText?: string
  /** Unix ms when the current status window ends (typically the next local midnight). */
  sparkStatusUntil?: number
  /** Douyin profile picture, refreshed from the chat list for real contacts. */
  avatar?: string
  /** Douyin IM conversation id; only set for contacts bound to a real Douyin conversation. */
  conversationId?: string
  /** 64-bit conversation short id (decimal string) needed by the IM API. */
  conversationShortId?: string
  /** 1 = direct chat, 2 = group chat. */
  conversationType?: number
}

/** A Douyin built-in sticker from the chat emoji panel, sent as a rich message. */
export interface StickerMessage {
  kind: 'sticker'
  stickerId: string
  name: string
  url: string
  width?: number
  height?: number
}

/** The message a schedule sends: plain custom text or a Douyin sticker. */
export type SparkMessage = string | StickerMessage

export interface Schedule {
  id: string
  sparkId: string
  /** 24-hour time in HH:mm */
  time: string
  /** The fixed message sent every day this plan fires. */
  message: SparkMessage
  enabled: boolean
  createdAt: number
  /** Schedules only fire for slots after this moment, so re-enabling never sends retroactively. */
  enabledAt: number
}

export interface Delivery {
  id: string
  scheduleId: string
  sparkId: string
  message: SparkMessage
  status: DeliveryStatus
  scheduledFor: number
  sentAt: number
  error?: string
}

export interface User {
  name: string
  email: string
}

export interface DouyinAccount {
  nickname: string
  douyinId: string
  method: DouyinLoginMethod
  connectedAt: number
  /** Douyin profile picture URL, when the login returned one. */
  avatar?: string
}

export interface Prefs {
  notifyFailure: boolean
  notifySummary: boolean
}

export interface AppState {
  user: User | null
  douyin: DouyinAccount | null
  sparks: Spark[]
  schedules: Schedule[]
  history: Delivery[]
  prefs: Prefs
  startedAt: number
  /** Seconds between fallback sync polls; set by the admin console. */
  fallbackPollSecs?: number
}

export interface ToastOptions {
  description?: string
  tone?: 'success' | 'error' | 'info'
}

export type ToastFn = (title: string, options?: ToastOptions) => void
