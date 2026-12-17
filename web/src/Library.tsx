import { lazy, useCallback, useEffect, useRef, useState } from 'react'
import {
  ArrowLeft, ArrowUpRight, BookText, Clock3, Download, ExternalLink, FileText, History,
  Link2, LockKeyhole, NotebookText, Paperclip, PencilLine, RefreshCw, Search, Users, X,
} from 'lucide-react'
import { messageOf, RequestError, useApp, useResource, useTask } from './api'
import { Badge, bytes, Copy, date, Dialog, Empty, ErrorText, Landscape, Loading, Pager, Resource } from './ui'
import type { Attachment, Entry, Evidence, Page, Revision, Scope, TeamEntry } from './types'

const Markdown = lazy(() => import('./Markdown'))
const limit = 24
const kindLabels: Record<string, string> = { source: '来源', inbox: '收件箱', knowledge: '知识', topic: '主题' }
const linkLabels: Record<string, string> = {
  supports: '支持', contradicts: '反驳', derived_from: '源自', supersedes: '替代', related: '相关', depends_on: '依赖',
}

type Item = Entry & { note?: Revision['note'] }
function fromPrivate(row: Revision): Item {
  return {
    ...row.note, revision: row.revision, updated_at: row.note.updated, note: row.note,
    sources: [], related: [],
  }
}

function excerpt(body: string, q: string) {
  const index = q ? body.toLocaleLowerCase().indexOf(q.toLocaleLowerCase()) : 0
  const start = Math.max(0, index - 30)
  return (start ? '…' : '') + body.slice(start, start + 180).replace(/[#>*$`_\[\]]/g, '').replace(/\s+/g, ' ').trim()
}

type Route = { scope: Scope; id?: string; revision?: number }

export function Library({ scope, id, revision }: Route) {
  const own = scope === 'private'
  const [query, setQuery] = useState('')
  const [q, setQ] = useState('')
  const [offset, setOffset] = useState(0)
  const [refresh, setRefresh] = useState(0)
  const search = useRef<HTMLInputElement>(null)
  useEffect(() => {
    const timer = setTimeout(() => { setQ(query.trim()); setOffset(0) }, 280)
    return () => clearTimeout(timer)
  }, [query])
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key === 'k' && !document.querySelector('dialog[open]')) {
        event.preventDefault()
        if (window.matchMedia('(max-width: 800px)').matches) location.hash = '/' + scope
        setTimeout(() => search.current?.focus(), 50)
      }
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [scope])
  const result = useResource<Page<Revision> | Entry[]>(own
    ? `/private/notes?q=${encodeURIComponent(q)}&limit=${limit}&offset=${offset}`
    : `/team/entries?q=${encodeURIComponent(q)}&limit=${limit + 1}&offset=${offset}`)
  const data = result.data
  const items: Item[] = Array.isArray(data) ? data.slice(0, limit) : data?.items.map(fromPrivate) || []
  const count = Array.isArray(data) ? undefined : data?.total
  const more = Array.isArray(data) && data.length > limit
  const selected = id || items[0]?.id
  function reload() { result.reload(); setRefresh(n => n + 1) }
  return <main className={'library' + (id ? ' reading' : '')}>
    <section className="catalog">
      <div className="catalog-head">
        <div className="split"><h1>{own ? '私人知识' : '团队知识'}</h1>
          <button className="icon-btn" aria-label="刷新知识库" onClick={reload}><RefreshCw className={result.loading ? 'spin' : ''} size={16}/></button>
        </div>
        <div className="search">
          <Search size={17}/>
          <input type="search" ref={search} placeholder={own ? '搜索私人笔记、附件…' : '搜索团队知识…'} aria-label="全文搜索"
            value={query} onChange={event => {
              setQuery(event.target.value)
              if (id) location.hash = '/' + scope
            }}/>
          {query ? <button className="icon-btn" aria-label="清空搜索" onClick={() => { setQuery(''); location.hash = '/' + scope; search.current?.focus() }}><X size={15}/></button> : <kbd>Ctrl K</kbd>}
        </div>
        <div className="catalog-sub"><span>{q ? '搜索结果' : '最近更新'}</span>{data && <span>{count ?? (offset + items.length + (more ? '+' : ''))} 篇</span>}</div>
      </div>
      <div className="catalog-scroll" key={q + offset}>
        <Resource result={result}>{() => items.length ? items.map(item => (
          <a className="catalog-item" key={item.id} href={`#/${scope}/${item.id}`} aria-current={selected === item.id ? 'page' : undefined}>
            <h3>{item.title}</h3>
            <p>{excerpt(item.body, q) || '暂无正文'}</p>
            <div className="catalog-info">
              <span>{date(item.updated_at)}</span>
              {item.note && <span>{kindLabels[item.note.kind] || item.note.kind}</span>}
              {!!item.note?.attachments.length && <span><Paperclip size={12}/>{item.note.attachments.length}</span>}
              <Badge status={item.status}/>
            </div>
          </a>
        )) : <Empty title={q ? '未找到匹配的知识' : '暂无知识条目'}>
          {q ? '试试更短的词或项目名称。' : <Welcome own={own} compact/>}
        </Empty>}</Resource>
      </div>
      <Pager offset={offset} limit={limit} total={count} more={more} change={n => { setOffset(n); location.hash = '/' + scope }}/>
    </section>
    <section className="reader" key={`${selected}-${revision}-${refresh}`}>
      <header className="reader-head">
        <a className="mobile-only text-btn" href={'#/' + scope}><ArrowLeft size={16}/>返回</a>
        <span className="row">{own ? <LockKeyhole size={14}/> : <Users size={15}/>}{own ? '私人空间' : '团队成员可见'}</span>
        {selected && <button className="icon-btn mobile-only" onClick={reload} aria-label="刷新条目"><RefreshCw size={16}/></button>}
      </header>
      {selected ? <Reader scope={scope} id={selected} revision={revision} reload={reload} items={items}/>
        : !data ? null
        : q ? <Empty title="没有匹配的内容">修改关键词后再试。</Empty>
        : <Welcome own={own}/>}
    </section>
  </main>
}

function Welcome({ own, compact }: { own: boolean; compact?: boolean }) {
  return <div className={compact ? 'compact-welcome' : 'welcome'}>
    {!compact && <><Landscape/><h2>{own ? '开始积累研究笔记' : '一起创建团队知识库'}</h2></>}
    {own ? <p>在本地让 Agent 使用知府技能整理笔记，再同步到此账号。这里将显示正文、附件与历史版本。</p>
      : <><p>提交已获授权的研究资料，整理完成后团队成员就能检索和引用。</p>
        <a className="primary" href="#/submissions/new">提交资料<ArrowUpRight size={16}/></a></>}
  </div>
}

function Reader({ scope, id, revision, reload, items }: Route & { id: string; reload: () => void; items: Item[] }) {
  const own = scope === 'private'
  const result = useResource<Revision | TeamEntry>(own ? '/private/notes/' + id : '/team/entries/' + id)
  const old = useResource<Revision>(own && revision ? `/private/notes/${id}/history/${revision}` : null)
  const [tab, setTab] = useState('正文')
  const [evidence, openEvidence] = useState('')
  const [attachment, preview] = useState<Attachment>()
  const [rollback, setRollback] = useState(false)
  const { user, api, notify } = useApp()
  const task = useTask()
  if (result.error || old.error) return <ErrorText error={result.error || old.error} retry={reload}/>
  if (!result.data || (own && revision && !old.data)) return <Loading/>
  const current = result.data
  const history = 'history' in current ? current.history : []
  const row: Item | undefined = 'note' in current ? fromPrivate(old.data || current)
    : revision ? history.find(v => v.revision === revision) : current
  const href = `#/${scope}/${id}`
  if (!row) return <Empty title="该版本已不可用"><a href={href}>返回最新版本</a></Empty>
  const historical = row.revision !== current.revision
  const links = row.note?.links || row.related.map(target => ({ rel: 'related', target }))
  const files = row.note?.attachments || []
  const sources = row.sources
  const tabs = ['正文', '来源与关联', ...(own ? ['附件'] : []), '历史版本']
  return <article className="paper">
    {historical && <div className="hint split">正在阅读历史版本 <a href={href}>返回最新版本</a></div>}
    {row.note?.deleted && <div className="hint">该笔记已删除，可在历史版本查看旧内容。</div>}
    <div className="paper-meta">
      <Badge status={row.status}/>
      {row.note?.project && <span>{row.note.project}</span>}
      <span><Clock3 size={14}/>{date(row.updated_at, true)}</span>
      <span>v{row.revision}</span>
    </div>
    <h1>{row.title}</h1>
    {!!row.tags.length && <div className="tags">{row.tags.map((tag, i) => <span key={i}># {tag}</span>)}</div>}
    <div className="tabs">{tabs.map((t, i) =>
      <button key={t} aria-pressed={tab === t} onClick={() => setTab(t)}>
        {i === 0 ? <BookText/> : i === 1 ? <Link2/> : t === '附件' ? <Paperclip/> : <History/>}
        {t}{i === 1 ? ' ' + (sources.length + links.length) : t === '附件' ? ' ' + files.length : ''}
      </button>)}</div>
    {tab === '正文' && (row.body ? <Markdown text={row.body}/> : <Empty title="此版本没有正文"/>)}
    {tab === '来源与关联' && <div className="line-list">
      {sources.map(source => <button className="record" key={source.submission_id} onClick={() => openEvidence(source.submission_id)}>
        <NotebookText/><div><b>{source.title}</b><span>{source.source}</span></div><ExternalLink/>
      </button>)}
      {links.map(({ target, rel }, i) => <a className="record" href={`#/${scope}/${target}`} key={i}>
        <Link2/><div><b>{items.find(item => item.id === target)?.title || target}</b><span>{Object.hasOwn(linkLabels, rel) ? linkLabels[rel] : rel}</span></div><ArrowUpRight/>
      </a>)}
      {links.length + sources.length === 0 && <Empty title="暂无关联资料"/>}
    </div>}
    {tab === '附件' && <div className="line-list">{files.length ? files.map((file, i) => (
      <button className="record" key={i} onClick={() => preview(file)}>
        <FileText/><div><b>{file.name}</b><span>{bytes(file.size)}</span></div><ArrowUpRight/>
      </button>
    )) : <Empty title="暂无附件"/>}</div>}
    {tab === '历史版本' && <Versions scope={scope} id={id} current={current.revision} history={history} read={() => setTab('正文')}/>}
    <footer className="paper-foot">
      <Copy value={row.body} label="复制 Markdown"/>
      {!own && !historical && <a className="text-btn" href={'#/submissions/' + id}><PencilLine size={15}/>提交纠错</a>}
      {!own && user.role === 'admin' && historical &&
        <button className="text-btn" onClick={() => setRollback(true)}><History size={15}/>回滚到此版</button>}
    </footer>
    {evidence && <Dialog title="原始投稿" close={() => openEvidence('')}><Source id={evidence}/></Dialog>}
    {attachment && <Dialog title={attachment.name} close={() => preview(undefined)}><FilePreview file={attachment}/></Dialog>}
    {rollback && <Dialog title="回滚团队条目" busy={task.pending} close={() => setRollback(false)}>
      <p>将《{row.title}》的 v{row.revision} 追加为最新版本。现有历史记录会保留。</p>
      <ErrorText error={task.error}/>
      <div className="actions"><button className="primary" disabled={task.pending} onClick={() => task.run(async () => {
        await api.post('/admin/entries/' + id + '/rollback', { revision: row.revision })
        location.hash = href; notify('已追加回滚版本'); reload()
      })}>确认回滚</button></div>
    </Dialog>}
  </article>
}

function Versions({ scope, id, current, history, read }: {
  scope: Scope; id: string; current: number; history: Entry[]; read: () => void
}) {
  const [offset, setOffset] = useState(0)
  const result = useResource<Page<Revision>>(scope === 'private' ? `/private/notes/${id}/history?limit=${limit}&offset=${offset}` : null)
  const items = result.data ? result.data.items.map(fromPrivate) : history
  if (result.loading) return <Loading/>
  if (result.error) return <ErrorText error={result.error} retry={result.reload}/>
  return <div className="line-list">{items.map(row =>
    <a className="record" href={`#/${scope}/${id}` + (row.revision === current ? '' : '/' + row.revision)} key={row.revision} onClick={read}>
      <strong>v{row.revision}</strong>
      <div><b>{row.title}{row.revision === current && ' · 当前'}</b><span>{date(row.updated_at, true)}</span></div><ArrowUpRight/>
    </a>)}
    <Pager offset={offset} limit={limit} total={result.data?.total || 0} change={setOffset}/>
  </div>
}

function Source({ id }: { id: string }) {
  const source = useResource<Evidence>('/team/sources/' + id)
  return <Resource result={source}>{item => <>
    <h2>{item.title}</h2><p className="subtle">{item.source} · {date(item.created_at, true)}</p>
    <Markdown text={item.body}/>
  </>}</Resource>
}

function FilePreview({ file }: { file: Attachment }) {
  const { api } = useApp()
  const load = useCallback((signal: AbortSignal) =>
    api.blob('/private/objects/' + file.sha256, signal), [api, file.sha256])
  return <AttachmentView file={file} load={load}/>
}

export function AttachmentView({ file, load }: {
  file: Attachment; load: (signal: AbortSignal) => Promise<Blob>
}) {
  const [error, setError] = useState('')
  const [data, setData] = useState<{ url: string; image: boolean; text?: string }>()
  useEffect(() => {
    const ctrl = new AbortController()
    let url = ''
    load(ctrl.signal).then(async blob => {
      const ext = file.name.split('.').pop()?.toLowerCase() || ''
      const image = ['jpg', 'jpeg', 'png', 'gif', 'webp'].includes(ext)
      const text = !image && blob.size <= 1024 * 1024 && /^(txt|md|log|json|csv|tex|py|rs|js|ts|c|h|cpp|yaml|toml)$/.test(ext)
        ? await blob.text() : undefined
      if (ctrl.signal.aborted) return
      const type = image ? 'image/' + (ext === 'jpg' ? 'jpeg' : ext) : 'application/octet-stream'
      url = URL.createObjectURL(blob.slice(0, blob.size, type))
      setData({ url, image, text })
    }).catch(e => {
      if (!ctrl.signal.aborted) setError(e instanceof RequestError && e.status === 404
        ? '附件尚未同步到服务器，请在原设备查看。' : messageOf(e))
    })
    return () => { ctrl.abort(); if (url) URL.revokeObjectURL(url) }
  }, [load, file])
  if (error) return <ErrorText error={error}/>
  if (!data) return <Loading/>
  return <div className="stack">
    {data.image ? <img className="preview-image" alt={file.name} src={data.url}/> : data.text !== undefined
      ? <pre className="text-preview">{data.text}</pre> : <p>该附件可下载到本机查看。</p>}
    <small className="subtle">SHA-256 · {file.sha256}</small>
    <div><a className="secondary" href={data.url} download={file.name}><Download size={16}/>下载 · {bytes(file.size)}</a></div>
  </div>
}
