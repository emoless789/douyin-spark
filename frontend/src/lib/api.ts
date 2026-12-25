import axios, { AxiosError } from 'axios'
import { getActiveLocale, translate } from './i18n'
import type { TranslationKey } from './i18n'
import type { AppState, DouyinAccount, SparkMessage, SparkStatus, User } from './types'

const configuredBase = (__API_BASE_URL__ ?? '').trim()
const BASE_URL = (configuredBase || '/api').replace(/\/+$/, '') || '/api'

function t(key: TranslationKey, vars?: Record<string, string | number>): string {
  return translate(getActiveLocale(), key, vars)
}

export class ApiError extends Error {
  status?: number

  constructor(message: string, status?: number) {
    super(message)
    this.name = 'ApiError'
    this.status = status
  }
}

export const http = axios.create({
  baseURL: BASE_URL,
  withCredentials: true,
  timeout: 30_000,
  headers: { Accept: 'application/json' },
})

// Tell the backend which language to use for error messages.
http.interceptors.request.use((config) => {
  config.headers.set('Accept-Language', getActiveLocale() === 'en' ? 'en' : 'zh-CN')
  return config
})

http.interceptors.response.use(
  (response) => response,
  (error: AxiosError<{ error?: string }>) => {
    const status = error.response?.status
    const payload = error.response?.data
    const serverMessage =
      payload && typeof payload === 'object' && typeof payload.error === 'string'
        ? payload.error
        : undefined
    let message = serverMessage
    if (!message) {
      if (error.code === 'ECONNABORTED') message = t('error.timeout')
      else if (!error.response) message = t('error.network')
      else message = t('error.http', { status: status ?? '?' })
    }
    return Promise.reject(new ApiError(message, status))
  },
)

export function errorMessage(error: unknown): string {
  if (error instanceof ApiError) return error.message
  if (error instanceof Error) return error.message
  return t('error.generic')
}

export function isUnauthorized(error: unknown): boolean {
  return error instanceof ApiError && error.status === 401
}

export interface Health {
  ok: boolean
  service: string
  version: string
  signer: boolean
  signer_bdms?: string | null
}

export interface QrStatus {
  status: 'new' | 'scanned' | 'confirmed' | 'done' | 'expired' | 'error' | 'timeout' | string
  description: string
  /** Unix seconds. */
  expires_at: number
  qr_serial: number
  account?: DouyinAccount
}

export interface AddSparkPayload {
  name: string
  douyinId: string
  tone: string
  time: string
  days: number[]
  messages: SparkMessage[]
  enabled?: boolean
  conversationId?: string
  conversationShortId?: string
  conversationType?: number
  streak?: number
  sparkStatus?: SparkStatus
  sparkStatusText?: string
  sparkStatusUntil?: number
  avatar?: string
}

export interface SaveSchedulePayload {
  time: string
  days: number[]
  messages: SparkMessage[]
  enabled: boolean
}

export interface DouyinSticker {
  id: string
  name: string
  url: string
  width: number
  height: number
  animated: boolean
}

export interface DouyinEmoji {
  id: string
  name: string
  url: string
}

export interface DouyinStickersResponse {
  stickers: DouyinSticker[]
  emojis: DouyinEmoji[]
  stickersError?: string
}

export interface DouyinChat {
  conversationId: string
  /** 1 = direct chat, 2 = group chat. */
  conversationType: number
  conversationShortId: string
  name: string
  avatar?: string
  isGroup: boolean
  peerUid?: string
  peerSecUid?: string
  lastMessage?: string
  lastMessageTime: number
  lastMessageIndex?: string
  unreadCount: number
  inboxType?: number
  /** Current 火花 days; 0 when there is none. During 重燃中 / 待重燃 this is the streak being recovered. */
  streakDays: number
  /** Unix ms when the live streak lapses unless both sides chat again. */
  streakExpiresAt?: number
  /** 火花 lifecycle: `lit` (today lit), `unlit` (today not yet lit), `rekindling`, `pending` or `none`. */
  sparkStatus: SparkStatus
  /** Douyin's own status copy, e.g. `重燃中 1/3` or `2 天后消失`. */
  sparkStatusText?: string
  /** Unix ms when the current status window ends (typically next local midnight). */
  sparkStatusUntil?: number
}

export interface DouyinChatsResponse {
  chats: DouyinChat[]
}

export interface DouyinMessage {
  serverMessageId: string
  index: string
  senderUid: string
  senderSecUid?: string
  messageType: number
  text: string
  time: number
  isMine: boolean
}

export interface DouyinMessagePage {
  messages: DouyinMessage[]
  nextCursor: string
  hasMore: boolean
}

export interface DouyinMessagesParams {
  conversationId: string
  conversationType: number
  conversationShortId: string
  cursor?: string
  limit?: number
}

const data = <T>(request: Promise<{ data: T }>): Promise<T> => request.then((response) => response.data)

export const api = {
  health: () => data<Health>(http.get('/health')),

  workspace: () => data<AppState>(http.get('/workspace')),
  register: (payload: { name: string; email: string; password: string; code?: string }) =>
    data<AppState>(http.post('/auth/register', payload)),
  sendEmailCode: (email: string) =>
    data<{ ok: boolean; expiresInSeconds: number }>(http.post('/auth/email-code', { email })),
  login: (payload: { email: string; password: string }) =>
    data<AppState>(http.post('/auth/login', payload)),
  logout: () => data<{ ok: boolean }>(http.post('/auth/logout')),
  changePassword: (payload: { currentPassword: string; newPassword: string }) =>
    data<{ ok: boolean }>(http.post('/auth/password', payload)),
  deleteAccount: (password: string) =>
    data<{ ok: boolean }>(http.delete('/auth/account', { data: { password } })),

  updateProfile: (payload: User) => data<AppState>(http.patch('/workspace/profile', payload)),
  updatePrefs: (payload: Partial<{ notifyFailure: boolean; notifySummary: boolean }>) =>
    data<AppState>(http.patch('/workspace/prefs', payload)),

  addSpark: (payload: AddSparkPayload) => data<AppState>(http.post('/sparks', payload)),
  addSparks: (sparks: AddSparkPayload[]) =>
    data<AppState>(http.post('/sparks/batch', { sparks })),
  saveSchedule: (id: string, payload: SaveSchedulePayload) =>
    data<AppState>(http.put(`/schedules/${encodeURIComponent(id)}`, payload)),
  toggleSchedule: (id: string, enabled?: boolean) =>
    data<AppState>(
      http.post(`/schedules/${encodeURIComponent(id)}/toggle`, { enabled }),
    ),
  sendNow: (id: string) =>
    data<AppState>(http.post(`/schedules/${encodeURIComponent(id)}/send`)),
  retryDelivery: (id: string) =>
    data<AppState>(http.post(`/deliveries/${encodeURIComponent(id)}/retry`)),

  disconnectDouyin: () => data<AppState>(http.delete('/douyin')),
  passwordLogin: (payload: { account: string; password: string }) =>
    data<AppState>(http.post('/douyin/password', payload)),
  qrStart: () => data<QrStatus>(http.post('/douyin/qr')),
  qrStatus: () => data<QrStatus>(http.get('/douyin/qr/status')),
  qrCancel: () => data<{ ok: boolean }>(http.delete('/douyin/qr')),
  qrImageUrl: (serial: number) => `${BASE_URL}/douyin/qr/image?serial=${serial}`,

  douyinChats: (limit = 100) =>
    data<DouyinChatsResponse>(http.get('/douyin/chats', { params: { limit } })),
  douyinStickers: () => data<DouyinStickersResponse>(http.get('/douyin/stickers')),
  douyinMessages: (params: DouyinMessagesParams) =>
    data<DouyinMessagePage>(http.get('/douyin/chats/messages', { params })),
  markDouyinChatRead: (payload: {
    conversationId: string
    conversationType: number
    conversationShortId: string
    readIndex: string
  }) => data<{ ok: boolean }>(http.post('/douyin/chats/read', payload)),
}
