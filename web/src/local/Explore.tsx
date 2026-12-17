import { useMemo, useState } from 'react'
import { ArrowUpRight, Clock4, Network, RefreshCw } from 'lucide-react'
import { date, Dialog, Empty, PageTitle, Pager, Resource } from '../ui'
import { RecordPanel, RecordStatus, Suggestions } from './Record'
import { kinds, useLocalData, type Overview, type ResearchRecord } from './session'

type Mode = 'timeline' | 'graph'
const failed = new Set(['失败', '失败计算', '未通过', 'failed', 'error', '已否定', '反例'])

export function Explore({ id, mode }: { id: string; mode: Mode }) {
  const result = useLocalData<Overview>({ op: 'research' })
  const graph = mode === 'graph'
  return <main className="page exploration">
    <PageTitle overline={graph ? 'EVIDENCE GRAPH' : 'RESEARCH TIMELINE'} title={graph ? '关联图谱' : '研究时间线'}
      actions={<div className="row"><button className="icon-btn" aria-label="刷新研究记录" onClick={result.reload}><RefreshCw size={16}/></button>
        <a className="secondary" href={graph ? '#/timeline' : '#/graph'}>
          {graph ? <><Clock4 size={16}/>时间线</> : <><Network size={16}/>图谱</>}
        </a>
      </div>}/>
    <Resource result={result}>{data => data.records.length ?
      <Data key={id} data={data} mode={mode} id={id}/> :
      <Empty title="还没有研究记录">使用 Agent 从实验、笔记或历史资料整理出有依据的研究记录。</Empty>
    }</Resource>
  </main>
}

function Data({ data, mode, id }: { data: Overview; mode: Mode; id: string }) {
  const [project, setProject] = useState('')
  const [condition, filter] = useState('')
  const [offset, setOffset] = useState(0)
  const [opened, open] = useState<ResearchRecord>()
  const rows = useMemo(() => [...data.records].reverse(), [data])
  const labels = useMemo(() => new Map(rows.map(r => [r.id, r.title])), [rows])
  const review = useMemo(() => new Set(data.review), [data])
  const superseded = useMemo(() => new Set(data.superseded), [data])
  const projects = [...new Set(rows.map(r => r.project))]
  const visible = rows.filter(r => (!project || project === r.project)
    && (!condition || (condition === 'review' && review.has(r.id)) || (condition === 'fail' && failed.has(r.status) && r.kind !== 'feedback') || condition === r.kind))
  const first = visible.find(r => r.id === id) || visible[0]
  return <>
    <div className="brief-counts">
      <span><b>{data.counts.records}</b> 条记录</span><span><b>{data.counts.experiments}</b> 次实验</span>
      <span><b>{data.counts.failures}</b> 次失败</span><span><b>{review.size}</b> 待复核</span>
    </div>
    <div className="toolbar">
      <select aria-label="按项目筛选" value={project} onChange={e => { setProject(e.target.value); setOffset(0) }}>
        <option value="">所有项目</option>{projects.map(p => <option key={p}>{p}</option>)}
      </select>
      <select aria-label="按类型筛选" value={condition} onChange={e => { filter(e.target.value); setOffset(0) }}>
        <option value="">全部类型</option><option value="fail">失败与反例</option><option value="review">待复核</option>
        {[...new Set(rows.map(r => r.kind))].map(k => <option key={k} value={k}>{kinds.get(k) || k}</option>)}
      </select>
      {mode === 'graph' && first && <select className="focus-entry" aria-label="中心记录" value={first.id} onChange={e => { location.hash = '/graph/' + e.target.value }}>
        {visible.map(row => <option key={row.id} value={row.id}>{row.title}</option>)}
      </select>}
    </div>
    {!first ? <Empty title="当前筛选下没有记录"/> :
      mode === 'graph' ? <>
        {id && !labels.has(id) && <p className="hint">原记录在本机不可用，已显示其他研究记录。</p>}
        <Graph key={first.id} row={first} data={data} labels={labels}/>
        <RecordPanel row={first} labels={labels} review={review} superseded={superseded}/>
      </> : <>
        {data.opportunities.length > 0 && <details className="notice">
          <summary>研究机会与复核建议 · {data.opportunities.length}</summary><Suggestions items={data.opportunities}/>
        </details>}
        <div className="timeline">
          {visible.slice(offset, offset + 30).map(row => <article key={row.id}>
            <time>{row.observed ? date(row.observed) : '时间未记录'}</time>
            <div className="event">
              <div className="paper-meta">
                <span>{kinds.get(row.kind) || row.kind}</span><span>{row.project}</span>
                <RecordStatus row={row} review={review} superseded={superseded}/>
              </div>
              <button className="event-title" onClick={() => open(row)}>{row.title}</button>
              <p>{row.summary}</p>
              <div className="split">
                <button className="text-btn" onClick={() => open(row)}>查看详情<ArrowUpRight size={13}/></button>
                <a className="text-btn" href={'#/graph/' + row.id}><Network size={14}/>查看关联</a>
              </div>
            </div>
          </article>)}
        </div>
        <Pager offset={offset} limit={30} total={visible.length} change={setOffset}/>
      </>}
    {opened && <Dialog title="研究记录" close={() => open(undefined)}>
      <RecordPanel row={opened} labels={labels} review={review} superseded={superseded}/>
    </Dialog>}
  </>
}

type Node = { id: string; rel: string }

function Graph({ row, data, labels }: { row: ResearchRecord; data: Overview; labels: Map<string, string> }) {
  const [offset, setOffset] = useState(0)
  const [relation, setRelation] = useState('')
  const edges = data.edges.filter(e => e.from === row.id || e.to === row.id)
  const types = [...new Set(edges.map(e => e.rel))]
  const matches = edges.filter(e => !relation || e.rel === relation)
  const left = matches.filter(e => e.to === row.id).map(e => ({ id: e.from, rel: e.rel }))
  const right = matches.filter(e => e.from === row.id).map(e => ({ id: e.to, rel: e.rel }))
  const pageSize = 5
  const total = Math.max(left.length, right.length)
  const height = Math.max(225, Math.min(total, pageSize) * 96)
  const middle = height / 2
  function column(nodes: Node[], incoming: boolean) {
    const page = nodes.slice(offset, offset + pageSize)
    return page.map((link, i) => {
      const y = (i + .5) * height / page.length
      const x = incoming ? 16 : 588
      const a = incoming ? [212, y] : [498, middle]
      const b = incoming ? [302, middle] : [588, y]
      const mid = (a[0] + b[0]) / 2
      const title = labels.get(link.id)
      return <g key={link.id + link.rel}>
        <path d={`M${a.join(' ')} C${mid} ${a[1]},${mid} ${b[1]},${b.join(' ')}`} stroke="#70998d" strokeWidth="1.3" markerEnd="url(#arrow)" fill="none"/>
        <foreignObject x={x} y={y - 36} width={196} height={72}>
          <button type="button" className="graph-node" disabled={!title} onClick={() => { location.hash = '/graph/' + link.id }}>
            <span>{incoming ? link.rel + ' →' : '→ ' + link.rel}</span>
            <b>{title || '暂缺记录 · ' + link.id.slice(0, 10)}</b>
          </button>
        </foreignObject>
      </g>
    })
  }
  return <section className="graph-panel">
    <div className="split">
      <span>指向本条 {left.length} · 本条指向 {right.length}</span>
      {!!types.length && <select value={relation} aria-label="筛选关系" onChange={e => { setRelation(e.target.value); setOffset(0) }}>
        <option value="">所有关系</option>{types.map(t => <option key={t}>{t}</option>)}
      </select>}
    </div>
    {!edges.length ? <Empty title="该记录暂时没有关联"/> : <>
      <div className="graph-scroll" ref={el => { if (el && el.clientWidth < 720) el.scrollLeft = (el.scrollWidth - el.clientWidth) / 2 }}>
        <svg viewBox={`0 0 800 ${height}`} aria-label="研究记录及其直接关联">
          <defs><marker id="arrow" markerWidth="6" markerHeight="6" refX="6" refY="3" orient="auto"><path d="M0 0L6 3L0 6" fill="#70998d"/></marker></defs>
          {column(left, true)}{column(right, false)}
          <foreignObject x={302} y={middle - 40} width={196} height={80}>
            <div className="graph-node focus"><span>{kinds.get(row.kind)} · {row.project}</span><b>{row.title}</b></div>
          </foreignObject>
        </svg>
      </div>
      <p className="caption">沿箭头查看关系方向。点击关联记录可切换中心，窄屏可左右滑动。</p>
      <Pager offset={offset} limit={pageSize} total={total} change={setOffset}/>
    </>}
  </section>
}
