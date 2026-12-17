import { lazy, Suspense } from 'react'
import { ArrowUpRight, Link2 } from 'lucide-react'
import { Badge, Copy, date, Loading } from '../ui'
import { kinds, type ResearchRecord } from './session'

const Markdown = lazy(() => import('../Markdown'))
export function Body({ text }: { text: string }) {
  return <Suspense fallback={<Loading/>}><Markdown text={text}/></Suspense>
}

export function Metadata({ row }: { row: ResearchRecord }) {
  const fields = [
    ['适用条件', row.conditions], ['来源位置', row.locator],
    ['运行标识', row.run], ['代码版本', row.commit], ...Object.entries(row.params || {}),
  ].filter(([, value]) => value)
  if (!fields.length) return null
  return <dl className="record-info">{fields.map(([name, value], i) => <div key={i}><dt>{name}</dt><dd>{value}</dd></div>)}</dl>
}

type RecordState = { row: ResearchRecord; review: Set<string>; superseded: Set<string> }

export function RecordStatus({ row, review, superseded }: RecordState) {
  return <>
    <Badge status={row.status}/>
    {review.has(row.id) && <Badge status="待复核"/>}
    {superseded.has(row.id) && <Badge status="过时"/>}
  </>
}

export function RecordPanel({ row, labels, review, superseded }: RecordState & { labels: Map<string, string> }) {
  return <section className="panel research-info">
    <div className="paper-meta">
      <RecordStatus row={row} review={review} superseded={superseded}/>
      <span>{row.project}</span><span>{kinds.get(row.kind) || row.kind}</span>
      {row.observed && <span>{date(row.observed, true)}</span>}
    </div>
    <h2>{row.title}</h2>
    {superseded.has(row.id) ? <p className="hint">后续记录已更新此结论。请先查看关联的纠正或替代记录。</p> :
      review.has(row.id) && <p className="hint">此记录仍需复核。引用前请核对相关证据和适用条件。</p>}
    <Body text={row.summary}/>
    <Metadata row={row}/>
    {row.links?.map((link, i) => <a className="record" key={i} href={'#/graph/' + link.target}>
      <Link2/><div><b>{labels.get(link.target) || link.target.slice(0, 12)}</b><span>{link.rel}</span></div><ArrowUpRight/>
    </a>)}
    <div className="paper-foot"><Copy value={row.id} label="复制记录 ID"/><Copy value={row.summary} label="复制摘要"/></div>
  </section>
}

export function Suggestions({ items }: { items: string[] }) {
  return <div className="suggestions">{items.map((raw, i) => {
    const id = raw.match(/\[([a-f0-9]{64})\]$/)?.[1]
    return id ? <a key={i} href={'#/graph/' + id}>{raw.slice(0, -66)}<ArrowUpRight size={14}/></a> : <span key={i}>{raw}</span>
  })}</div>
}
