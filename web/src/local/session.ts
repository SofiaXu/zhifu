import { createContext, useCallback, useContext, useEffect, useState } from 'react'
import { messageOf, RequestError } from '../api'

export type Action = { op: string; [key: string]: unknown }

export function session(bearer: string, onClose: () => void) {
  async function request(payload: Action, signal?: AbortSignal) {
    const response = await fetch('/local/v1', {
      method: 'POST', body: JSON.stringify(payload), redirect: 'error', cache: 'no-store',
      credentials: 'omit', mode: 'same-origin', signal,
      headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + bearer },
    })
    if (!response.ok) {
      if (response.status === 401) onClose()
      const data = await response.json().catch(() => ({}))
      throw new RequestError(response.status, data.error || '本地操作未完成。')
    }
    return response
  }
  return {
    call: async <T>(payload: Action, signal?: AbortSignal): Promise<T> => (await request(payload, signal)).json(),
    blob: async (payload: Action, signal: AbortSignal) => (await request(payload, signal)).blob(),
  }
}

export const LocalContext = createContext<{
  api: ReturnType<typeof session>
  notify: (message: string) => void
} | null>(null)

export function useLocal() {
  const ctx = useContext(LocalContext)
  if (!ctx) throw new Error('本地会话未建立')
  return ctx
}

export function useLocalData<T>(payload: Action | null, interval = 0) {
  const { api } = useLocal()
  const key = payload ? JSON.stringify(payload) : ''
  const [state, set] = useState<{ key: string; data?: T; error?: string }>()
  const [revision, setRevision] = useState(0)
  const reload = useCallback(() => setRevision(v => v + 1), [])
  useEffect(() => {
    if (!key) return
    let timer: number | undefined
    const ctrl = new AbortController()
    const read = async () => {
      try {
        const data = await api.call<T>(JSON.parse(key), ctrl.signal)
        if (!ctrl.signal.aborted) set({ key, data })
      } catch (e) {
        if (!ctrl.signal.aborted) set({ key, error: messageOf(e) })
      } finally {
        if (interval && !ctrl.signal.aborted) timer = window.setTimeout(read, interval)
      }
    }
    void read()
    return () => { ctrl.abort(); clearTimeout(timer) }
  }, [api, key, revision, interval])
  const current = state?.key === key ? state : undefined
  return { data: current?.data, error: current?.error, reload }
}

export type Edge = { from: string; to: string; rel: string }
export type ResearchRecord = {
  id: string
  kind: string
  project: string
  title: string
  summary: string
  status: string
  conditions: string
  observed: string
  params: Record<string, string>
  run: string
  locator: string
  commit: string
  tags: string[]
  links: { target: string; rel: string }[]
}
export type Overview = {
  records: ResearchRecord[]
  edges: Edge[]
  review: string[]
  superseded: string[]
  opportunities: string[]
  counts: { records: number; experiments: number; failures: number }
}

export const kinds = new Map(Object.entries({
  evidence: '证据', experiment: '实验', decision: '决策', claim: '结论', route: '研究路线', paper: '论文',
  feedback: '反馈', memory: '记忆', opportunity: '机会', handoff: '交接', verification: '验证',
  knowledge: '知识', topic: '主题', inbox: '收件箱', source: '来源', team: '团队',
}))
