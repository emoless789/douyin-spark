import axios, { AxiosError } from 'axios'
import { getActiveLocale, translate } from './i18n'
import type { TranslationKey } from './i18n'
import type {
  AppState,
  DouyinAccount,
  DouyinLoginMethod,
  SparkMessage,
  SparkStatus,
} from './types'

const configuredBase = (__API_BASE_URL__ ?? '').trim()
const BASE_URL = (configuredBase || '/api').replace(/\/+$/, '') || '/api'

/** URL of the Server-Sent Events stream (`/api/events` by default). */
export function eventsUrl(): string {
  return `${BASE_URL}/events`
}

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
  /** Which sign-in methods the connect panel should offer (admin-tunable). */
  loginMethods?: Partial<Record<DouyinLoginMethod, boolean>>
  /** Optional Playwright login worker state; IM sending is protocol-only. */
  playwright?: {
    ready: boolean
    worker: boolean
    browser?: string | null
    error?: string | null
  }
}

/** Snapshot of a Playwright browser sign-in (`/douyin/playwright`). */
export interface PlaywrightLoginSnapshot {
  /** starting | waiting | done | error | cancelled | timeout | replaced */
  status: string
  description: string
  account?: DouyinAccount
}

export interface QrStatus {
  status: 'new' | 'scanned' | 'verify' | 'confirmed' | 'done' | 'expired' | 'error' | 'timeout' | string
  description: string
  /** True while Douyin is throttling login attempts for this flow (error_code=7). */
  rate_limited?: boolean
  /** Unix seconds (Douyin's clock). */
  expires_at: number
  /** Seconds left on this QR image, measured on the server. */
  expires_in_secs?: number
  qr_serial: number
  account?: DouyinAccount
  /** Present while Douyin's 2046 second verification can be completed via SMS. */
  verify?: {
    ways: string[]
    sms_mobile?: string
    sms_available: boolean
    /** True when Douyin offers `qr_code_verify` (scan with the original logged-in device). */
    qr_available?: boolean
    /** State of the original-device verification QR once it has been started. */
    qr?: QrVerifyCode
  }
}

export interface QrVerifyCode {
  status: 'new' | 'scanned' | 'confirmed' | 'refused' | 'expired' | 'error' | string
  description: string
  image_serial?: number
}

export interface QrSendCodeResult {
  ok: boolean
  mobile?: string
  retry_after: number
  verify_way: string
  message: string
}

export interface QrValidateResult {
  ok: boolean
  wrong_code: boolean
  message: string
}

export interface SmsSendResult {
  ok: boolean
  /** Seconds to wait before another send request is allowed. */
  retry_after: number
  message: string
}

/** Result of a primary SMS login (`/douyin/sms/login`) or its status poll. */
export interface SmsLoginSnapshot {
  /** `verify` when Douyin answered 2046 and needs second-step verification. */
  status: 'verify' | 'done' | 'error' | 'sent' | string
  description: string
  verify?: QrStatus['verify']
  account?: DouyinAccount
}


export interface AddSparkPayload {
  name: string
  douyinId: string
  tone: string
  time: string
  message: SparkMessage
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
  message: SparkMessage
  enabled: boolean
}

export interface BatchSendResult {
  scheduleId: string
  sparkId: string
  name: string
  /** `sent`, `failed`, or `skipped` when the plan/message was missing. */
  status: 'sent' | 'failed' | 'skipped'
  error?: string
}

export interface BatchSendResponse {
  state: AppState
  results: BatchSendResult[]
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

const data = <T>(request: Promise<{ data: T }>): Promise<T> => request.then((response) => response.data)

export const api = {
  health: () => data<Health>(http.get('/health')),

  state: () => data<AppState>(http.get('/state')),
  register: (payload: { name: string; email: string; password: string; code?: string }) =>
    data<AppState>(http.post('/auth/register', payload)),
  sendEmailCode: (email: string) =>
    data<{ ok: boolean; expiresInSeconds: number }>(http.post('/auth/email-code', { email })),
  sendEmailChangeCode: (email: string) =>
    data<{ ok: boolean; expiresInSeconds: number }>(http.post('/auth/email-change-code', { email })),
  login: (payload: { email: string; password: string }) =>
    data<AppState>(http.post('/auth/login', payload)),
  logout: () => data<{ ok: boolean }>(http.post('/auth/logout')),
  changePassword: (payload: { currentPassword: string; newPassword: string }) =>
    data<{ ok: boolean }>(http.post('/auth/password', payload)),
  deleteAccount: (password: string) =>
    data<{ ok: boolean }>(http.delete('/auth/account', { data: { password } })),

  updateProfile: (payload: { name: string; email: string; code?: string }) =>
    data<AppState>(http.patch('/state/profile', payload)),
  updatePrefs: (payload: Partial<{ notifyFailure: boolean; notifySummary: boolean }>) =>
    data<AppState>(http.patch('/state/prefs', payload)),

  addSparks: (sparks: AddSparkPayload[]) =>
    data<AppState>(http.post('/sparks/batch', { sparks })),
  saveSchedule: (id: string, payload: SaveSchedulePayload) =>
    data<AppState>(http.put(`/schedules/${encodeURIComponent(id)}`, payload)),
  toggleSchedule: (id: string, enabled?: boolean) =>
    data<AppState>(
      http.post(`/schedules/${encodeURIComponent(id)}/toggle`, { enabled }),
    ),
  toggleSchedules: (scheduleIds: string[], enabled: boolean) =>
    data<AppState>(http.post('/schedules/batch/toggle', { scheduleIds, enabled })),
  saveSchedules: (scheduleIds: string[], payload: SaveSchedulePayload) =>
    data<AppState>(http.put('/schedules/batch', { scheduleIds, ...payload })),
  sendNow: (id: string) =>
    data<AppState>(http.post(`/schedules/${encodeURIComponent(id)}/send`)),
  sendNowBatch: (scheduleIds: string[]) =>
    data<BatchSendResponse>(
      http.post('/schedules/batch/send', { scheduleIds }, { timeout: 120_000 }),
    ),
  deleteSparks: (sparkIds: string[]) =>
    data<AppState>(http.post('/sparks/batch/delete', { sparkIds })),
  retryDelivery: (id: string) =>
    data<AppState>(http.post(`/deliveries/${encodeURIComponent(id)}/retry`)),

  disconnectDouyin: () => data<AppState>(http.delete('/douyin')),
  passwordLogin: (payload: { account: string; password: string }) =>
    data<AppState>(http.post('/douyin/password', payload)),
  playwrightLoginStart: () =>
    data<PlaywrightLoginSnapshot>(http.post('/douyin/playwright')),
  playwrightLoginStatus: () =>
    data<PlaywrightLoginSnapshot>(http.get('/douyin/playwright/status')),
  playwrightLoginCancel: () =>
    data<{ ok: boolean }>(http.delete('/douyin/playwright')),
  sendDouyinSmsCode: (mobile: string) =>
    data<SmsSendResult>(http.post('/douyin/sms/send_code', { mobile })),
  douyinSmsLogin: (payload: { mobile: string; code: string }) =>
    data<SmsLoginSnapshot>(http.post('/douyin/sms/login', payload)),
  smsLoginStatus: () => data<SmsLoginSnapshot>(http.get('/douyin/sms/login/status')),
  sendDouyinSmsVerifyCode: () =>
    data<QrSendCodeResult>(http.post('/douyin/sms/verify/send_code')),
  validateDouyinSmsVerifyCode: (code: string) =>
    data<QrValidateResult>(http.post('/douyin/sms/verify/validate_code', { code })),
  smsVerifyStart: () => data<SmsLoginSnapshot>(http.post('/douyin/sms/verify/qr/start')),
  smsVerifyImageUrl: (serial: number) =>
    `${BASE_URL}/douyin/sms/verify/qr/image?serial=${serial}`,
  qrStart: () => data<QrStatus>(http.post('/douyin/qr')),
  qrStatus: () => data<QrStatus>(http.get('/douyin/qr/status')),
  qrCancel: () => data<{ ok: boolean }>(http.delete('/douyin/qr')),
  qrSendCode: () => data<QrSendCodeResult>(http.post('/douyin/qr/send_code')),
  qrValidateCode: (code: string) => data<QrValidateResult>(http.post('/douyin/qr/validate_code', { code })),
  qrImageUrl: (serial: number) => `${BASE_URL}/douyin/qr/image?serial=${serial}`,
  qrVerifyStart: () => data<QrStatus>(http.post('/douyin/qr/verify/start')),
  qrVerifyImageUrl: (serial: number) =>
    `${BASE_URL}/douyin/qr/verify/image?serial=${serial}`,

  douyinChats: (limit = 100) =>
    data<DouyinChatsResponse>(http.get('/douyin/chats', { params: { limit } })),
  douyinStickers: () => data<DouyinStickersResponse>(http.get('/douyin/stickers')),
}
