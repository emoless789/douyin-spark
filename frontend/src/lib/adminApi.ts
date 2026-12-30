import { http } from './api'
import type { Locale } from './i18n'
import type { SparkMessage } from './types'

export interface Counts {
  sends: number
  sent: number
  failed: number
  /** 0–1, or null when there were no sends in the window. */
  successRate: number | null
}

export interface AdminOverview {
  generatedAt: number
  timezoneOffsetMinutes: number
  note: string
  today: Counts
  last7Days: Counts
  last30Days: Counts
  users: {
    total: number
    douyinConnected: number
    disabled: number
    registeredToday: number
    registeredLast7Days: number
    registeredLast30Days: number
    registeredTotal: number
  }
  sparks: number
  schedules: { total: number; enabled: number }
}

export interface DailyPoint {
  date: string
  sends: number
  sent: number
  failed: number
  successRate: number | null
  registrations: number
}

export interface DailyStats {
  days: number
  timezoneOffsetMinutes: number
  series: DailyPoint[]
}

export interface AdminDouyin {
  nickname: string
  douyinId: string
  method: string
  connectedAt: number
  avatar?: string | null
}

export interface AdminPrefs {
  notifyFailure: boolean
  notifySummary: boolean
}

export interface UserRow {
  id: string
  name: string
  email: string
  disabled: boolean
  createdAt: number
  lastLoginAt: number | null
  startedAt: number
  prefs: AdminPrefs
  hasCookies: boolean
  douyinSessionUpdatedAt: number | null
  douyin: AdminDouyin | null
  sparkCount: number
  scheduleCount: number
  scheduleEnabled: number
  activeSessions: number
  today: Counts
  allTime: Counts
  lastDeliveryAt: number | null
}

export interface UserPage {
  items: UserRow[]
  total: number
  page: number
  pageSize: number
}

export interface AdminSpark {
  id: string
  name: string
  douyinId: string
  tone: string
  streak: number
  avatar?: string | null
  sparkStatus?: string
  sparkStatusText?: string
  sparkStatusUntil?: number
  conversationId?: string
  conversationShortId?: string
  conversationType?: number
}

export interface AdminSchedule {
  id: string
  sparkId: string
  time: string
  message: SparkMessage
  enabled: boolean
  createdAt: number
  enabledAt: number
}

/** One schedule across every user, as returned by the global schedules list. */
export interface AdminScheduleRow {
  id: string
  userId: string
  userName: string
  userEmail: string
  userDisabled: boolean
  douyinNickname: string | null
  douyinId: string | null
  sparkId: string
  sparkName: string | null
  time: string
  message: SparkMessage
  messagePreview: string
  enabled: boolean
  createdAt: number
  enabledAt: number
  delivery: {
    total: number
    sent: number
    failed: number
    lastSentAt: number | null
    lastStatus: string | null
  }
}

export interface AdminSchedulePage {
  items: AdminScheduleRow[]
  total: number
  page: number
  pageSize: number
}

export interface AdminDelivery {
  id: string
  userId?: string
  userName?: string
  userEmail?: string
  scheduleId: string
  sparkId: string
  sparkName?: string | null
  message: SparkMessage
  status: 'sent' | 'failed' | string
  scheduledFor: number
  sentAt: number
  error?: string | null
}

export interface AdminDeliveryPage {
  items: AdminDelivery[]
  total: number
  page: number
  pageSize: number
}

export interface AdminSession {
  createdAt: number
  expiresAt: number
  active: boolean
}

export interface UserDetail {
  user: {
    id: string
    name: string
    email: string
    disabled: boolean
    createdAt: number
    lastLoginAt: number | null
    startedAt: number
    prefs: AdminPrefs
    hasCookies: boolean
  }
  douyin: AdminDouyin | null
  douyinSessionUpdatedAt: number | null
  sessions: AdminSession[]
  stats: { today: Counts; last7Days: Counts; last30Days: Counts; allTime: Counts }
  sparks: AdminSpark[]
  schedules: AdminSchedule[]
  deliveries: AdminDelivery[]
  deliveriesTotal: number
  deliveriesPage: number
  deliveriesPageSize: number
}

export interface EmailSettings {
  enabled: boolean
  provider: 'http' | 'smtp'
  codeTtlMinutes: number
  subject: string
  http: {
    method: string
    url: string
    headers: Record<string, string>
    body: string
  }
  smtp: {
    host: string
    port: number
    tls: 'tls' | 'starttls' | 'none'
    username: string
    password: string
    from: string
  }
}

/** Runtime parameters editable from the admin console (stored in the DB). */
export interface LoginMethods {
  qr: boolean
  password: boolean
  sms: boolean
  playwright: boolean
}

export interface RuntimeSettings {
  schedulerEnabled: boolean
  schedulerIntervalSecs: number
  chatSyncIntervalSecs: number
  chatSyncLimit: number
  sseHeartbeatSecs: number
  sseSessionCheckSecs: number
  fallbackPollSecs: number
  loginMethods: LoginMethods
  playwrightExecutable: string
  playwrightHeadless: boolean
  playwrightTimeoutMinutes: number
}

export interface AuditItem {
  id: number
  at: number
  actor: string
  action: string
  target: string
  detail: string
}

export interface AuditPage {
  items: AuditItem[]
  total: number
  page: number
  pageSize: number
}

/** One verification-code send attempt. `ip` is empty for admin test sends. */
export interface EmailLogItem {
  id: number
  at: number
  purpose: 'register' | 'test' | string
  recipient: string
  provider: 'http' | 'smtp' | string
  status: 'sent' | 'failed' | string
  error: string | null
  ip: string
}

export interface EmailLogPage {
  items: EmailLogItem[]
  total: number
  page: number
  pageSize: number
}

const get = <T,>(url: string, params?: Record<string, unknown>) =>
  http.get<T>(url, { params }).then((response) => response.data)
const post = <T,>(url: string, body?: unknown) =>
  http.post<T>(url, body ?? {}).then((response) => response.data)
const put = <T,>(url: string, body: unknown) =>
  http.put<T>(url, body).then((response) => response.data)

export const adminApi = {
  me: () => get<{ username: string }>('/admin/me'),
  login: (username: string, password: string) =>
    post<{ username: string }>('/admin/login', { username, password }),
  logout: () => post<{ ok: boolean }>('/admin/logout'),

  overview: () => get<AdminOverview>('/admin/overview'),
  daily: (days: number) => get<DailyStats>('/admin/stats/daily', { days }),

  users: (params: {
    q?: string
    /** Only users with a connected Douyin account. */
    douyin?: boolean
    /** `active`, `disabled`, or omitted for all. */
    status?: 'active' | 'disabled'
    page: number
    pageSize: number
  }) =>
    get<UserPage>('/admin/users', {
      q: params.q,
      douyin: params.douyin ? '1' : undefined,
      status: params.status,
      page: params.page,
      pageSize: params.pageSize,
    }),
  userDetail: (id: string, page = 1, pageSize = 50) =>
    get<UserDetail>(`/admin/users/${encodeURIComponent(id)}`, { page, pageSize }),
  schedules: (params: {
    q?: string
    enabled?: 'enabled' | 'paused'
    page: number
    pageSize: number
  }) =>
    get<AdminSchedulePage>('/admin/schedules', {
      q: params.q,
      enabled: params.enabled,
      page: params.page,
      pageSize: params.pageSize,
    }),
  deliveries: (params: {
    q?: string
    status?: 'sent' | 'failed'
    userId?: string
    from?: number
    to?: number
    page: number
    pageSize: number
  }) =>
    get<AdminDeliveryPage>('/admin/deliveries', {
      q: params.q,
      status: params.status,
      userId: params.userId,
      from: params.from,
      to: params.to,
      page: params.page,
      pageSize: params.pageSize,
    }),
  setDisabled: (id: string, disabled: boolean) =>
    post<{ ok: boolean }>(`/admin/users/${encodeURIComponent(id)}/disabled`, { disabled }),
  resetPassword: (id: string) =>
    post<{ ok: boolean; tempPassword: string; revokedSessions: number }>(
      `/admin/users/${encodeURIComponent(id)}/reset-password`,
    ),
  revokeSessions: (id: string) =>
    post<{ ok: boolean; revokedSessions: number }>(
      `/admin/users/${encodeURIComponent(id)}/revoke-sessions`,
    ),
  toggleSchedule: (userId: string, scheduleId: string, enabled: boolean) =>
    post<{ ok: boolean; enabled: boolean }>(
      `/admin/users/${encodeURIComponent(userId)}/schedules/${encodeURIComponent(scheduleId)}/toggle`,
      { enabled },
    ),

  runtimeSettings: () => get<RuntimeSettings>('/admin/runtime-settings'),
  saveRuntimeSettings: (settings: RuntimeSettings) =>
    put<RuntimeSettings>('/admin/runtime-settings', settings),

  emailSettings: () => get<EmailSettings>('/admin/email-settings'),
  saveEmailSettings: (settings: EmailSettings) =>
    put<EmailSettings>('/admin/email-settings', settings),
  testEmail: (to: string) => post<{ ok: boolean }>('/admin/email-settings/test', { to }),
  emailLogs: (params: { status: 'all' | 'sent' | 'failed'; page: number; pageSize: number }) =>
    get<EmailLogPage>('/admin/email-logs', {
      status: params.status === 'all' ? undefined : params.status,
      page: params.page,
      pageSize: params.pageSize,
    }),

  audit: (page: number, pageSize = 50) => get<AuditPage>('/admin/audit', { page, pageSize }),
}

/** Formats a UTC-ms timestamp in the browser's local time. */
export function fmtTime(ms: number | null | undefined, locale: Locale): string {
  if (!ms) return '—'
  return new Date(ms).toLocaleString(intlLocale(locale), {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  })
}

export function fmtDate(ms: number | null | undefined, locale: Locale): string {
  if (!ms) return '—'
  return new Date(ms).toLocaleDateString(intlLocale(locale), { year: 'numeric', month: '2-digit', day: '2-digit' })
}

function intlLocale(locale: Locale): string {
  return locale === 'en' ? 'en-US' : 'zh-CN'
}

export function fmtRate(rate: number | null | undefined): string {
  if (rate === null || rate === undefined) return '—'
  return `${(rate * 100).toFixed(1)}%`
}
