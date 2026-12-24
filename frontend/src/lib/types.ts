export type View = 'today' | 'sparks' | 'schedules' | 'history' | 'douyin' | 'settings'

export type SparkTone = 'moss' | 'sky' | 'clay' | 'plum' | 'teal' | 'stone'

export type DeliveryStatus = 'sent' | 'failed'

export type DouyinLoginMethod = 'qr' | 'password' | 'sms'

export interface Spark {
  id: string
  name: string
  douyinId: string
  tone: SparkTone
  streak: number
  /** Douyin profile picture, refreshed from the chat list for real contacts. */
  avatar?: string
  /** Douyin IM conversation id; only set for contacts bound to a real Douyin conversation. */
  conversationId?: string
  /** 64-bit conversation short id (decimal string) needed by the IM API. */
  conversationShortId?: string
  /** 1 = direct chat, 2 = group chat. */
  conversationType?: number
}

export interface Schedule {
  id: string
  sparkId: string
  /** 24-hour time in HH:mm */
  time: string
  /** JavaScript day indexes (0 = Sunday) */
  days: number[]
  messages: string[]
  enabled: boolean
  nextIndex: number
  createdAt: number
  /** Schedules only fire for slots after this moment, so re-enabling never sends retroactively. */
  enabledAt: number
}

export interface Delivery {
  id: string
  scheduleId: string
  sparkId: string
  message: string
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
  /** Simulated connection created by the backend's demo mode. */
  isDemo?: boolean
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
}

export interface ToastOptions {
  description?: string
  tone?: 'success' | 'error' | 'info'
}

export type ToastFn = (title: string, options?: ToastOptions) => void
