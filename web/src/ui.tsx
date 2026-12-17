import { useEffect, useRef, useState, type ReactNode } from 'react'
import { AlertCircle, Check, ChevronLeft, ChevronRight, Copy as CopyIcon, LoaderCircle, X } from 'lucide-react'
import type { Submission } from './types'

export function date(value: string, time = false): string {
  const d = new Date(value)
  return Number.isNaN(d.valueOf()) ? value : d.toLocaleString('zh-CN', {
    year: 'numeric', month: '2-digit', day: '2-digit', ...(time && { hour: '2-digit', minute: '2-digit' }),
  })
}

export function bytes(n: number) {
  if (!n) return '0 B'
  const i = Math.min(4, Math.max(0, Math.floor(Math.log(n) / Math.log(1024))))
  return (n / 1024 ** i).toLocaleString('zh-CN', { maximumFractionDigits: 2 }) + ' ' + ['B', 'KiB', 'MiB', 'GiB', 'TiB'][i]
}

export function Logo() {
  return <div className="logo"><img src="/seal.svg" width="36" height="36" alt="" /><b>知府</b><span>ZHIFU</span></div>
}

// Layered contour drawing. The same landscape anchors the sign-in and empty states.
export function Landscape() {
  const layers = [
    [112, 125, 107, 83, 126, 103, 112, 77, 95, 67, 104, 72, 52, 74, 78, 100, 94],
    [98, 117, 113, 146, 149, 134, 145, 151, 156, 133, 149, 139, 110, 124, 105, 115, 94],
    [143, 133, 159, 155, 173, 152, 164, 170, 187, 182, 202, 189, 181, 174, 159, 152, 134],
    [145, 179, 181, 184, 202, 191, 208, 218, 222, 219, 205, 212, 193, 186, 171, 160, 164],
    [180, 196, 188, 211, 223, 215, 235, 242, 235, 230, 242, 220, 224, 211, 178, 177, 154],
    [210, 231, 223, 239, 255, 249, 260, 249, 265, 261, 232, 221, 205, 193, 190, 166, 135],
  ]
  const colors = ['#d2dacb', '#afc3b4', '#82a699', '#5e8d7f', '#38695f', '#16483e']
  return <svg viewBox="0 0 600 290" className="landscape" aria-hidden="true">
    <circle cx="370" cy="70" r="34" fill="#d86846"/>
    {[47, 62, 92, 134].map(r => <circle cx="370" cy="70" key={r} r={r} stroke="#997b52" strokeWidth="0.65" strokeOpacity=".35" fill="none"/>)}
    <path d="M40 68H191M309 70H431M370 9V131M390 43H571M17 36H75M100 49H255M430 54H600" stroke="#997b52" opacity=".5" strokeWidth=".6"/>
    {layers.map((ys, i) => {
      const heights = Array.from({ length: 241 }, (_, j) => {
        const a = Math.min(15, Math.floor(j / 15))
        return ys[a] + (ys[a + 1] - ys[a]) * (j / 15 - a) + 2 * Math.sin(j * .48 + i) + 1.4 * Math.cos(j * 2.7) + .7 * Math.sin(j * 11)
      })
      const level = (n: number) => 'M' + heights.map((h, j) => (j * 2.5) + ',' + (h + n * (4 + Math.sin(j / 22 + i)) + 2 * Math.sin(j / 10 + n / 2)).toFixed(1)).join(' ')
      return <g key={i}>
        <path fill={colors[i]} d={level(0) + 'L600 300H0Z'}/>
        {Array.from({ length: 22 }, (_, n) => <path key={n} d={level(n + 1)} fill="none" stroke="#f5f2da" strokeWidth=".55" opacity=".32"/>)}
      </g>
    })}
  </svg>
}

export function ErrorText({ error, retry }: { error?: string; retry?: () => void }) {
  if (!error) return null
  return <div role="alert" className="error"><AlertCircle size={16}/><span>{error}</span>{retry && <button onClick={retry} type="button" className="text-btn">重试</button>}</div>
}

export function Loading() {
  return <div className="loading" role="status"><LoaderCircle size={18} className="spin"/>正在读取…</div>
}

export function Resource<T>({ result, children }: { result: { data?: T; error?: string; reload: () => void }; children: (value: T) => ReactNode }) {
  if (result.error) return <ErrorText error={result.error} retry={result.reload}/>
  if (result.data === undefined) return <Loading/>
  return children(result.data)
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return <div className="empty"><strong>{title}</strong>{children && <div>{children}</div>}</div>
}

export function PageTitle({ title, overline, actions }: { title: string; overline: string; actions?: ReactNode }) {
  return <header className="page-title"><div><p className="eyebrow">{overline}</p><h1>{title}</h1></div>{actions}</header>
}

export function Copy({ value, label = '复制' }: { value: string; label?: string }) {
  const [status, setStatus] = useState('')
  useEffect(() => {
    if (!status) return
    const id = window.setTimeout(() => setStatus(''), 2800)
    return () => window.clearTimeout(id)
  }, [status])
  return <button type="button" className="text-btn" onClick={async () => {
    try { await navigator.clipboard.writeText(value); setStatus('已复制') } catch { setStatus('请手动复制') }
  }}>{status === '已复制' ? <Check size={15}/> : <CopyIcon size={14}/>}{status || label}</button>
}


export function Dialog({ title, children, close, busy }: { title: string; children: ReactNode; close: () => void; busy?: boolean }) {
  const ref = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    const el = ref.current!
    el.showModal()
    return () => el.close()
  }, [])
  return <dialog ref={ref} onCancel={event => { event.preventDefault(); if (!busy) close() }} aria-label={title}>
    <header className="dialog-head"><h2>{title}</h2><button type="button" className="icon-btn" disabled={busy} onClick={close} aria-label="关闭"><X size={18}/></button></header>
    <div className="dialog-body">{children}</div>
  </dialog>
}

export function Pager({ offset, limit, total, change, more }: { offset: number; limit: number; total?: number; more?: boolean; change: (value: number) => void }) {
  const next = total === undefined ? more : offset + limit < total
  if (!offset && !next) return null
  return <div className="pager">
    <button className="icon-btn" disabled={!offset} onClick={() => change(Math.max(offset - limit, 0))} aria-label="上一页"><ChevronLeft size={17}/></button>
    <span>第 {Math.floor(offset / limit) + 1} 页{total !== undefined && ' / ' + Math.max(1, Math.ceil(total / limit))}</span>
    <button className="icon-btn" disabled={!next} onClick={() => change(offset + limit)} aria-label="下一页"><ChevronRight size={17}/></button>
  </div>
}

const labels: Record<Submission['status'], string> = {
  queued: '排队中', running: '整理中', retrying: '等待重试', published: '已发布',
  failed: '整理失败', cancelled: '已取消', withdrawn: '已撤回',
}

export function Badge({ status }: { status: string }) {
  const label = Object.hasOwn(labels, status) ? labels[status as Submission['status']] : status
  const tone = /失败|已否定|争议|拒绝|停用|超时|反例|failed|error/.test(label) ? 'danger'
    : /假设|待验证|排队|整理中|重试|待配置|待复核|待处理|分析中/.test(label) ? 'amber'
    : /撤回|撤销|取消|过时|未知|无有效|暂停|不可用|跳过|unknown/.test(label) ? 'gray' : 'green'
  return <span className={'badge ' + tone}>{label}</span>
}
