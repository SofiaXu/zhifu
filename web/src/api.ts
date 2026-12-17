import { createContext, useCallback, useContext, useEffect, useState } from 'react'
import type { User } from './types'

const base = '/api/v1'

export class RequestError extends Error {
  constructor(readonly status: number, message: string) { super(message) }
}

export function messageOf(error: unknown) {
  if (error instanceof RequestError) return error.message
  if (error instanceof DOMException && error.name === 'TimeoutError') return '请求超时，请稍后重试。'
  return '连接失败，请检查网络和服务状态。'
}

export function client(token?: string, onExpired?: () => void) {
  async function execute(path: string, method: string, body?: unknown, signal?: AbortSignal) {
    const headers = new Headers()
    if (token) headers.set('Authorization', 'Bearer ' + token)
    if (body !== undefined) headers.set('Content-Type', 'application/json')
    const timeout = AbortSignal.timeout(method === 'GET' ? 60_000 : 180_000)
    const result = await fetch(base + path, {
      method, headers, cache: 'no-store', redirect: 'error',
      signal: signal ? AbortSignal.any([timeout, signal]) : timeout,
      body: JSON.stringify(body),
    })
    if (!result.ok) {
      if (result.status === 401) onExpired?.()
      const err = await result.json().catch(() => ({}))
      throw new RequestError(result.status, err?.error || `请求未完成（${result.status}）`)
    }
    return result
  }
  return {
    get: async <T>(path: string, signal?: AbortSignal): Promise<T> => (await execute(path, 'GET', undefined, signal)).json(),
    post: async <T>(path: string, data: unknown = {}): Promise<T> => (await execute(path, 'POST', data)).json(),
    patch: async <T>(path: string, data: unknown): Promise<T> => (await execute(path, 'PATCH', data)).json(),
    blob: async (path: string, signal?: AbortSignal): Promise<Blob> => (await execute(path, 'GET', undefined, signal)).blob(),
  }
}

export type Api = ReturnType<typeof client>

export const AppContext = createContext<{
  user: User
  api: Api
  notify: (message: string) => void
} | null>(null)

export function useApp() {
  const ctx = useContext(AppContext)
  if (!ctx) throw new Error('缺少登录状态')
  return ctx
}

// Cache exactly one path for the lifetime of the component. Switching scope or
// search terms immediately hides old data. Refresh failures remain visible.
export function useResource<T>(path: string | null, pollMs = 0) {
  const { api } = useApp()
  const [state, setState] = useState<{ path: string; data?: T; error?: string; loading?: boolean }>()
  const [version, setVersion] = useState(0)
  const reload = useCallback(() => setVersion(value => value + 1), [])
  useEffect(() => {
    if (!path) return
    const ctrl = new AbortController()
    let timer: number | undefined
    async function read(key: string) {
      try {
        const data = await api.get<T>(key, ctrl.signal)
        if (!ctrl.signal.aborted) setState({ path: key, data })
      } catch (error) {
        if (!ctrl.signal.aborted) setState({ path: key, error: messageOf(error) })
      } finally {
        if (pollMs && !ctrl.signal.aborted) timer = window.setTimeout(() => read(key), pollMs)
      }
    }
    setState(prev => ({ path, data: prev?.path === path ? prev.data : undefined, loading: true }))
    void read(path)
    return () => { ctrl.abort(); window.clearTimeout(timer) }
  }, [api, path, version, pollMs])
  const current = state?.path === path ? state : undefined
  return { data: current?.data, error: current?.error, loading: !!path && (!current || !!current.loading), reload }
}

export function useTask() {
  const [pending, setPending] = useState(false)
  const [error, setError] = useState('')
  async function run(action: () => Promise<void>) {
    if (pending) return
    setError('')
    setPending(true)
    try { await action() } catch (e) { setError(messageOf(e)) } finally { setPending(false) }
  }
  return { run, pending, error, clear: () => setError('') }
}
