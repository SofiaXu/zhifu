import { useCallback, useEffect, useRef, useState } from 'react'
import { ArrowLeft, ArrowUpRight, BookOpenText, CircleAlert, History, Laptop, Link2, Network, Paperclip, RefreshCw, Search, SlidersHorizontal } from 'lucide-react'
import type { Attachment, Revision } from '../types'
import { AttachmentView } from '../Library'
import { Badge, bytes, Copy, date, Dialog, Empty, Landscape, Resource } from '../ui'
import { kinds, type ResearchRecord, useLocal, useLocalData } from './session'
import { Body, Metadata, Suggestions } from './Record'

type Hit = ResearchRecord & {
  space: 'local' | 'research' | 'team'
  updated: string
  body: string
  excerpt: string
  review: boolean
  superseded: boolean
  sources?: { title: string; source: string }[]
}
type Results = { items: Hit[]; total: number; warnings: string[]; team_error?: string; semantic: string }
const spaces = { local: '本地笔记', research: '研究记录', team: '团队索引' }

export function Find() {
  const [form, setForm] = useState({ query: '', project: '', tag: '', team: true })
  const [selected, select] = useState<Hit>()
  const [version, refresh] = useState(0)
  const search = useRef<HTMLInputElement>(null)
  const result = useLocalData<Results>({
    op: 'recall', query: form.query, local_only: !form.team, project: form.project || undefined, tag: form.tag || undefined,
  })
  const items = result.data?.items || []
  const first = selected || items[0]
  function reload() { select(undefined); refresh(v => v + 1); result.reload() }
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key === 'k' && !document.querySelector('dialog[open]')) {
        event.preventDefault(); select(undefined); setTimeout(() => search.current?.focus(), 30)
      }
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [])

  return <main className={'library' + (selected ? ' reading' : '')}>
    <section className="catalog">
      <form className="catalog-head" onSubmit={event => {
        event.preventDefault()
        const data = new FormData(event.currentTarget)
        setForm({ query: String(data.get('query')).trim(), project: String(data.get('project')).trim(),
          tag: String(data.get('tag')).trim(), team: data.has('team') })
        reload()
      }}>
        <div className="split"><h1>统一检索</h1>
          <button className="icon-btn" aria-label="刷新知识库" type="button" onClick={reload}><RefreshCw size={16}/></button></div>
        <div className="search">
          <input ref={search} name="query" type="search" placeholder="检索笔记、实验与证据…" aria-label="统一检索关键词"/>
          <button className="icon-btn" aria-label="搜索"><Search size={17}/></button>
        </div>
        <details className="filters">
          <summary><SlidersHorizontal size={14}/>筛选范围{(form.project || form.tag || !form.team) && ' · 已应用'}</summary>
          <div className="stack">
            <input name="project" aria-label="项目名称" placeholder="精确项目名"/>
            <input name="tag" aria-label="标签" placeholder="精确标签"/>
            <label className="check"><input name="team" type="checkbox" defaultChecked/>包含已授权的团队索引</label>
            <p className="caption">登录后拉取团队索引，检索词只在本机匹配。</p>
            <button className="primary wide">应用筛选</button>
          </div>
        </details>
        <div className="catalog-sub"><span>{form.team ? '本机与团队' : '仅本机'}{form.project && ' · ' + form.project}</span>
          {result.data && <span>{items.length < result.data.total && items.length + ' / '}{result.data.total} 条</span>}</div>
      </form>
      <div className="catalog-scroll" key={JSON.stringify(form)}>
        <Resource result={result}>{data => <>
          {data.team_error && <div className="hint">{data.team_error}</div>}
          {data.semantic === 'unavailable' && <div className="hint">语义检索不可用，已保留文本结果。</div>}
          {data.items.map(hit => <button className="catalog-item" key={hit.id} aria-current={first?.id === hit.id ? 'page' : undefined}
            onClick={() => select(hit)}>
            <h3>{hit.title}</h3><p>{hit.excerpt}</p>
            <div className="catalog-info">
              <span>{spaces[hit.space]}</span><span>{kinds.get(hit.kind) || hit.kind}</span>
              <Badge status={hit.superseded ? '过时' : hit.review ? '待复核' : hit.status}/>
            </div>
          </button>)}
          {!data.items.length && <Empty title="没有匹配的知识">试试其他关键词，或进入<a href="#/imports">历史资料</a>盘点已授权的项目。</Empty>}
          {data.total > data.items.length && <p className="caption">展示最相关的 120 条结果。请缩小检索范围。</p>}
        </>}</Resource>
      </div>
    </section>
    <section className="reader" key={(first?.id || '') + version}>
      <header className="reader-head">
        <button className="mobile-only text-btn" onClick={() => select(undefined)}><ArrowLeft size={16}/>返回</button>
        <span className="row"><Laptop size={15}/>{first ? spaces[first.space] : '本机'}{result.data?.semantic === 'enabled' && ' · 语义检索'}</span>
      </header>
      {first ? <Detail hit={first} results={items} warnings={result.data?.warnings || []} select={select}/> :
        <div className="welcome"><Landscape/><h2>查找研究线索</h2><p>搜索曾经的尝试、证据和结论，或按项目与标签缩小范围。</p>
          <a className="secondary" href="#/imports">盘点历史资料<ArrowUpRight size={16}/></a>
        </div>}
    </section>
  </main>
}

function Detail({ hit, results, warnings, select }: { hit: Hit; results: Hit[]; warnings: string[]; select: (item: Hit) => void }) {
  const [tab, change] = useState('正文')
  const [revision, setRevision] = useState<string>()
  const [file, preview] = useState<Attachment>()
  const { api } = useLocal()
  const local = hit.space === 'local'
  const research = hit.space === 'research'
  const result = useLocalData<{ note: Revision['note']; history: string[] }>(local ? { op: 'note', id: hit.id, revision } : null)
  const load = useCallback((signal: AbortSignal) => api.blob({ op: 'attachment', id: hit.id, hash: file?.sha256, revision }, signal), [api, file, hit.id, revision])
  const note = result.data?.note || hit
  const files = result.data?.note.attachments || []
  const tabs = ['正文', '关联', ...(local ? ['附件', '历史版本'] : [])]

  return <article className="paper">
    {!!warnings.length && <details className="notice"><summary><CircleAlert size={15}/>相似失败与复核提示 · {warnings.length}</summary>
      <Suggestions items={warnings}/></details>}
    {revision && <div className="hint split">正在阅读历史版本 <button className="text-btn" onClick={() => setRevision(undefined)}>返回最新版本</button></div>}
    <div className="paper-meta">
      <Badge status={note.status}/>
      {hit.review && <Badge status="待复核"/>}
      {hit.superseded && <Badge status="过时"/>}
      <span>{note.project}</span>{note.updated && <span>{date(note.updated)}</span>}
    </div>
    <h1>{note.title}</h1>
    <div className="tags">{note.tags?.map((tag, i) => <span key={i}># {tag}</span>)}</div>
    <div className="tabs">{tabs.map((title, i) =>
      <button key={title} aria-pressed={tab === title} onClick={() => change(title)}>
        {i === 0 ? <BookOpenText/> : i === 1 ? <Link2/> : i === 2 ? <Paperclip/> : <History/>}
        {title}{i === 2 && ' ' + files.length}
      </button>)}</div>
    {local && !result.data ? <Resource result={result}>{() => null}</Resource> :
      <>
        {tab === '正文' && <>
          {research && <Metadata row={hit}/>}
          <Body text={note.body}/>
          {research && <a className="text-btn" href={'#/graph/' + hit.id}><Network size={15}/>查看关系图谱</a>}
        </>}
        {tab === '关联' && <>
          {hit.sources?.map((s, i) => <div className="record" key={i}><div><b>{s.title}</b><span>{s.source}</span></div></div>)}
          {note.links?.map(({ target, rel }, i) => {
            const related = results.find(r => r.id === target && r.space === hit.space)
            const label = <><Link2/><div><b>{related?.title || target}</b><span>{rel}</span></div></>
            if (related) return <button className="record" key={i} onClick={() => select(related)}>{label}<ArrowUpRight/></button>
            if (research) return <a className="record" key={i} href={'#/graph/' + target}>{label}<Network/></a>
            return <div className="record" key={i}>{label}</div>
          })}
          {!note.links?.length && !hit.sources?.length && <Empty title="暂无关联资料"/>}
        </>}
        {tab === '附件' && (files.length ? files.map((f, i) =>
          <button key={i} className="record" onClick={() => preview(f)}><Paperclip/><div><b>{f.name}</b><span>{bytes(f.size)}</span></div><ArrowUpRight/></button>
        ) : <Empty title="暂无附件"/>)}
        {tab === '历史版本' && result.data?.history.map((line, i) => {
          const [rev, stamp, ...title] = line.split(' ')
          return <button key={rev} className="record" onClick={() => { setRevision(i ? rev : undefined); change('正文') }}>
            <History/><div><b>{title.join(' ')}{i === 0 && ' · 当前'}</b><span>{date(stamp, true)} · {rev.slice(0, 10)}</span></div><ArrowUpRight/>
          </button>
        })}
        <footer className="paper-foot"><Copy value={note.body} label="复制 Markdown"/><Copy value={hit.id} label="复制记录 ID"/></footer>
      </>}
    {file && <Dialog title={file.name} close={() => preview(undefined)}><AttachmentView file={file} load={load}/></Dialog>}
  </article>
}
