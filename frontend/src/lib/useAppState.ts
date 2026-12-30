import { useCallback, useEffect, useRef, useState } from 'react'
import type { AppState, DouyinAccount, Schedule, Spark } from './types'
import { api, errorMessage, eventsUrl, isUnauthorized } from './api'
import type { BatchSendResult, SaveSchedulePayload } from './api'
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

/**
 * Safety net for environments where the SSE stream is blocked by a proxy:
 * a slow poll while a Douyin account is connected. Live updates arrive via
 * `GET /api/events` instead. The interval is normally supplied by the backend
 * (`fallbackPollSecs`, editable in the admin console); this is the fallback.
 */
const DEFAULT_FALLBACK_POLL_SECS = 60
/** Lower bound matching the backend's validation range. */
const MIN_FALLBACK_POLL_SECS = 5

/**
 * Server-backed user state. Every mutation posts to the axum backend and
 * replaces local state with the canonical state it returns; the backend
 * scheduler performs the actual deliveries, and change events arrive over an
 * SSE stream (`/api/events`), which triggers a quiet refetch.
 *
 * A `version` counter guards against out-of-order responses: a response whose
 * request started before another action (logout, a newer mutation, refresh)
 * is ignored instead of overwriting newer state.
 */
export function useAppState(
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

  /**
   * Background refetch triggered by a push event. Unlike `refresh` it never
   * claims a new version, so a change notice that lands while a user action
   * is still in flight cannot discard that action's response.
   */
  const sync = useCallback(async (): Promise<void> => {
    const startedVersion = version.current
    try {
      const next = await api.state()
      if (startedVersion !== version.current) return
      setState(next)
    } catch (error) {
      if (startedVersion !== version.current) return
      if (isUnauthorized(error)) {
        version.current += 1
        setState(EMPTY_STATE)
      }
    }
  }, [])

  useEffect(() => {
    let alive = true
    const startedVersion = version.current
    api
      .state()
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

  // Live updates: the backend pushes `state` whenever this user's data
  // changes (scheduler delivery, friend sync, admin action, another tab) and
  // `session` when sessions are revoked. EventSource reconnects on its own.
  useEffect(() => {
    if (loading || !hasUser || typeof EventSource === 'undefined') return
    const source = new EventSource(eventsUrl(), { withCredentials: true })
    source.addEventListener('state', () => {
      void sync()
    })
    source.addEventListener('session', () => {
      // Re-check the session; a 401 in `sync` clears the local state, which
      // tears this stream down. If our session survived, EventSource simply
      // reconnects after the server closed the stream.
      void sync()
    })
    return () => {
      source.close()
    }
  }, [loading, hasUser, sync])

  // Safety net: a slow poll in case the SSE stream cannot get through a proxy.
  // The interval comes from the state snapshot so the admin console can
  // retune it without a frontend rebuild.
  const fallbackPollSecs = Math.max(
    MIN_FALLBACK_POLL_SECS,
    state.fallbackPollSecs ?? DEFAULT_FALLBACK_POLL_SECS,
  )
  useEffect(() => {
    if (loading || !hasUser || !hasDouyin) return
    const timer = window.setInterval(() => {
      void sync()
    }, fallbackPollSecs * 1000)
    return () => {
      window.clearInterval(timer)
    }
  }, [loading, hasUser, hasDouyin, fallbackPollSecs, sync])

  // Coming back to the tab catches up immediately instead of waiting for an
  // event that may have been missed while the connection was suspended.
  useEffect(() => {
    if (loading || !hasUser) return
    const onVisibilityChange = () => {
      if (document.visibilityState === 'visible') void sync()
    }
    document.addEventListener('visibilitychange', onVisibilityChange)
    return () => {
      document.removeEventListener('visibilitychange', onVisibilityChange)
    }
  }, [loading, hasUser, sync])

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

  /** Re-reads the state, e.g. after the backend finished a Douyin connect. */
  const refresh = useCallback(async (): Promise<boolean> => {
    const requestVersion = ++version.current
    try {
      const next = await api.state()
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
   * Runs a mutation and applies its state response only if no newer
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

  const toggleSchedules = useCallback(
    (scheduleIds: string[], enabled: boolean) =>
      apply(() => api.toggleSchedules(scheduleIds, enabled)),
    [apply],
  )

  const saveSchedules = useCallback(
    (scheduleIds: string[], payload: SaveSchedulePayload) =>
      apply(() => api.saveSchedules(scheduleIds, payload)),
    [apply],
  )

  /** Returns per-recipient results, or null when the request itself failed. */
  const sendNowBatch = useCallback(
    async (scheduleIds: string[]): Promise<BatchSendResult[] | null> => {
      let results: BatchSendResult[] | null = null
      const ok = await apply(async () => {
        const response = await api.sendNowBatch(scheduleIds)
        results = response.results
        return response.state
      })
      return ok ? results : null
    },
    [apply],
  )

  const deleteSparks = useCallback(
    (sparkIds: string[]) => apply(() => api.deleteSparks(sparkIds)),
    [apply],
  )

  const saveSchedule = useCallback(
    (draft: Schedule) =>
      apply(() =>
        api.saveSchedule(draft.id, {
          time: draft.time,
          message: draft.message,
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
            message: schedule.message,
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
    (user: { name: string; email: string; code?: string }) => apply(() => api.updateProfile(user)),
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
    toggleSchedules,
    saveSchedule,
    saveSchedules,
    sendNowBatch,
    deleteSparks,
    addSparks,
    updateUser,
    setPref,
  }
}
