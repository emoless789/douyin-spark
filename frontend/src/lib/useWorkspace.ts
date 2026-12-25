import { useCallback, useEffect, useRef, useState } from 'react'
import type { AppState, DouyinAccount, Schedule, Spark, User } from './types'
import { api, errorMessage, isUnauthorized } from './api'
import type { Locale } from './i18n'

export interface AuthInput {
  mode: 'login' | 'register'
  name?: string
  email: string
  password: string
  code?: string
}

const EMPTY_STATE: AppState = {
  user: null,
  douyin: null,
  sparks: [],
  schedules: [],
  history: [],
  prefs: { notifyFailure: true, notifySummary: true },
  startedAt: 0,
}

const POLL_INTERVAL_MS = 10_000

/**
 * Server-backed workspace. Every mutation posts to the axum backend and
 * replaces local state with the canonical workspace it returns; the backend
 * scheduler performs the actual deliveries, so the UI polls while connected.
 *
 * A `version` counter guards against out-of-order responses: a response whose
 * request started before another action (logout, a newer mutation, refresh)
 * is ignored instead of overwriting newer state.
 */
export function useWorkspace(
  locale: Locale = 'zh',
  options: { onError?: (message: string) => void } = {},
) {
  const [state, setState] = useState<AppState>(EMPTY_STATE)
  const [loading, setLoading] = useState(true)
  const version = useRef(0)
  const onErrorRef = useRef(options.onError)
  const localeRef = useRef(locale)

  useEffect(() => {
    onErrorRef.current = options.onError
  }, [options.onError])

  useEffect(() => {
    localeRef.current = locale
  }, [locale])

  const notify = useCallback((message: string) => {
    onErrorRef.current?.(message)
  }, [])

  const reportError = useCallback(
    (error: unknown) => onErrorRef.current?.(errorMessage(error)),
    [],
  )

  useEffect(() => {
    let alive = true
    const startedVersion = version.current
    api
      .workspace()
      .then((next) => {
        if (!alive || startedVersion !== version.current) return
        version.current += 1
        setState(next)
      })
      .catch((error) => {
        if (!alive || startedVersion !== version.current) return
        if (!isUnauthorized(error)) reportError(error)
      })
      .finally(() => {
        if (alive) setLoading(false)
      })
    return () => {
      alive = false
    }
  }, [reportError])

  const hasUser = Boolean(state.user)
  const hasDouyin = Boolean(state.douyin)

  useEffect(() => {
    if (loading || !hasUser || !hasDouyin) return
    let cancelled = false
    const timer = window.setInterval(async () => {
      const pollVersion = version.current
      try {
        const next = await api.workspace()
        if (!cancelled && pollVersion === version.current) {
          version.current += 1
          setState(next)
        }
      } catch (error) {
        if (!cancelled && pollVersion === version.current && isUnauthorized(error)) {
          version.current += 1
          setState(EMPTY_STATE)
        }
      }
    }, POLL_INTERVAL_MS)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [loading, hasUser, hasDouyin])

  const login = useCallback(async (input: AuthInput) => {
    const requestVersion = ++version.current
    const next =
      input.mode === 'register'
        ? await api.register({
            name: (input.name ?? '').trim(),
            email: input.email.trim(),
            password: input.password,
            code: input.code?.trim() || undefined,
          })
        : await api.login({ email: input.email.trim(), password: input.password })
    if (requestVersion !== version.current) return
    version.current += 1
    setState(next)
  }, [])

  const logout = useCallback(async () => {
    // Invalidate every in-flight request before clearing local state so a
    // late mutation response cannot resurrect the signed-in view.
    version.current += 1
    setState(EMPTY_STATE)
    try {
      await api.logout()
    } catch {
      // The local session is dropped even if the server is unreachable.
    }
    version.current += 1
  }, [])

  /** Errors propagate to the caller so the form can show them inline. */
  const changePassword = useCallback(
    (payload: { currentPassword: string; newPassword: string }) =>
      api.changePassword(payload).then(() => undefined),
    [],
  )

  const deleteAccount = useCallback(async (password: string) => {
    await api.deleteAccount(password)
    // The server already cleared the session cookie; drop the local view too.
    version.current += 1
    setState(EMPTY_STATE)
  }, [])

  /** Re-reads the workspace, e.g. after the backend finished a Douyin connect. */
  const refresh = useCallback(async (): Promise<boolean> => {
    const requestVersion = ++version.current
    try {
      const next = await api.workspace()
      if (requestVersion !== version.current) return false
      version.current += 1
      setState(next)
      return true
    } catch (error) {
      if (requestVersion !== version.current) return false
      version.current += 1
      if (isUnauthorized(error)) setState(EMPTY_STATE)
      else reportError(error)
      return false
    }
  }, [reportError])

  /**
   * Runs a mutation and applies its workspace response only if no newer
   * action started while it was in flight.
   */
  const commit = useCallback(
    async (
      call: () => Promise<AppState>,
    ): Promise<{ ok: boolean; state: AppState | null }> => {
      const requestVersion = ++version.current
      try {
        const next = await call()
        if (requestVersion !== version.current) return { ok: false, state: null }
        version.current += 1
        setState(next)
        return { ok: true, state: next }
      } catch (error) {
        if (requestVersion !== version.current) return { ok: false, state: null }
        version.current += 1
        if (isUnauthorized(error)) setState(EMPTY_STATE)
        else reportError(error)
        return { ok: false, state: null }
      }
    },
    [reportError],
  )

  const apply = useCallback(
    async (call: () => Promise<AppState>): Promise<boolean> => (await commit(call)).ok,
    [commit],
  )

  /** The backend has already persisted the new account (QR or password login). */
  const connectDouyin = useCallback(
    (account: DouyinAccount) => {
      void account
      return refresh()
    },
    [refresh],
  )

  const disconnectDouyin = useCallback(
    () => apply(() => api.disconnectDouyin()),
    [apply],
  )

  const sendNow = useCallback(
    async (scheduleId: string): Promise<boolean> => {
      const { ok, state: next } = await commit(() => api.sendNow(scheduleId))
      if (!ok || !next) return false
      const latest = [...next.history]
        .filter((item) => item.scheduleId === scheduleId)
        .sort((a, b) => b.sentAt - a.sentAt)[0]
      if (latest && latest.status === 'failed') {
        notify(latest.error ?? '发送失败')
        return false
      }
      return true
    },
    [commit, notify],
  )

  const retryDelivery = useCallback(
    async (deliveryId: string): Promise<boolean> => {
      const { ok, state: next } = await commit(() => api.retryDelivery(deliveryId))
      if (!ok || !next) return false
      const updated = next.history.find((item) => item.id === deliveryId)
      if (updated && updated.status === 'failed') {
        notify(updated.error ?? '重试失败')
        return false
      }
      return true
    },
    [commit, notify],
  )

  const toggleSchedule = useCallback(
    (scheduleId: string, enabled?: boolean) =>
      apply(() => api.toggleSchedule(scheduleId, enabled)),
    [apply],
  )

  const saveSchedule = useCallback(
    (draft: Schedule) =>
      apply(() =>
        api.saveSchedule(draft.id, {
          time: draft.time,
          days: draft.days,
          messages: draft.messages,
          enabled: draft.enabled,
        }),
      ),
    [apply],
  )

  const addSparks = useCallback(
    (entries: Array<{ spark: Spark; schedule: Schedule }>) =>
      apply(() =>
        api.addSparks(
          entries.map(({ spark, schedule }) => ({
            name: spark.name,
            douyinId: spark.douyinId,
            tone: spark.tone,
            time: schedule.time,
            days: schedule.days,
            messages: schedule.messages,
            enabled: schedule.enabled,
            conversationId: spark.conversationId,
            conversationShortId: spark.conversationShortId,
            conversationType: spark.conversationType,
            streak: spark.streak,
            sparkStatus: spark.sparkStatus,
            sparkStatusText: spark.sparkStatusText,
            sparkStatusUntil: spark.sparkStatusUntil,
            avatar: spark.avatar,
          })),
        ),
      ),
    [apply],
  )

  const updateUser = useCallback(
    (user: User) => apply(() => api.updateProfile(user)),
    [apply],
  )

  const setPref = useCallback(
    (key: 'notifyFailure' | 'notifySummary', value: boolean) =>
      apply(() => api.updatePrefs({ [key]: value })),
    [apply],
  )

  return {
    state,
    loading,
    login,
    logout,
    changePassword,
    deleteAccount,
    refresh,
    connectDouyin,
    disconnectDouyin,
    sendNow,
    retryDelivery,
    toggleSchedule,
    saveSchedule,
    addSparks,
    updateUser,
    setPref,
  }
}
