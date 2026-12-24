import { http } from './api'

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
  isDemo: boolean
  avatar?: string | null
}

export interface UserRow {
  id: string
  name: string
  email: string
  isDemo: boolean
  disabled: boolean
  createdAt: number
  lastLoginAt: number | null
  hasCookies: boolean
  douyin: AdminDouyin | null
  sparkCount: number
  scheduleCount: number
  scheduleEnabled: number
  today: Counts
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
}

export interface AdminSchedule {
  id: string
  sparkId: string
  time: string
  days: number[]
  messages: string[]
  enabled: boolean
  nextIndex: number
}

export interface AdminDelivery {
  id: string
  scheduleId: string
  sparkId: string
  message: string
  status: 'sent' | 'failed' | string
  scheduledFor: number
  sentAt: number
  error?: string | null
}

export interface UserDetail {
  user: {
    id: string
    name: string
    email: string
    isDemo: boolean
    disabled: boolean
    createdAt: number
    lastLoginAt: number | null
    hasCookies: boolean
  }
  douyin: AdminDouyin | null
  stats: { today: Counts; last7Days: Counts; last30Days: Counts }
  sparks: AdminSpark[]
  schedules: AdminSchedule[]
  deliveries: AdminDelivery[]
}

export interface EmailSettings {
  enabled: boolean
  requireCode: boolean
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

  users: (params: { q?: string; scope: 'real' | 'all'; page: number; pageSize: number }) =>
    get<UserPage>('/admin/users', params),
  userDetail: (id: string) => get<UserDetail>(`/admin/users/${encodeURIComponent(id)}`),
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

  emailSettings: () => get<EmailSettings>('/admin/email-settings'),
  saveEmailSettings: (settings: EmailSettings) =>
    put<EmailSettings>('/admin/email-settings', settings),
  testEmail: (to: string) => post<{ ok: boolean }>('/admin/email-settings/test', { to }),

  audit: (page: number, pageSize = 50) => get<AuditPage>('/admin/audit', { page, pageSize }),
}

/** Formats a UTC-ms timestamp in the browser's local time. */
export function fmtTime(ms: number | null | undefined): string {
  if (!ms) return '—'
  return new Date(ms).toLocaleString('zh-CN', {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  })
}

export function fmtDate(ms: number | null | undefined): string {
  if (!ms) return '—'
  return new Date(ms).toLocaleDateString('zh-CN', { year: 'numeric', month: '2-digit', day: '2-digit' })
}

export function fmtRate(rate: number | null | undefined): string {
  if (rate === null || rate === undefined) return '—'
  return `${(rate * 100).toFixed(1)}%`
}
