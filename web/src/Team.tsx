import { lazy, useState } from 'react'
import { ArrowUpRight, BookMarked, FileUp, LoaderCircle, MessagesSquare, Plus, RefreshCw, Send, ShieldCheck } from 'lucide-react'
import { useApp, useResource, useTask } from './api'
import { Badge, date, Dialog, Empty, ErrorText, PageTitle, Resource } from './ui'
import type { Entry, Reply, Submission } from './types'

const Markdown = lazy(() => import('./Markdown'))

export function Ask() {
  const { api } = useApp()
  const [question, setQuestion] = useState('')
  const [result, setResult] = useState<{ question: string; reply: Reply }>()
  const task = useTask()

  return <main className="page narrow">
    <PageTitle overline="TEAM INQUIRY" title="团队问答"/>
    <form className="ask-box" onSubmit={event => {
      event.preventDefault()
      const text = question.trim()
      if (!text) return
      setResult(undefined)
      void task.run(async () => setResult({ question: text, reply: await api.post<Reply>('/team/ask', { question: text }) }))
    }}>
      <textarea aria-label="问题" rows={4} placeholder="想从团队积累中了解什么？" value={question}
        onChange={e => setQuestion(e.target.value)}
        onKeyDown={e => { if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') e.currentTarget.form?.requestSubmit() }}
        required/>
      <div className="split">
        <span className="subtle row"><ShieldCheck size={15}/>仅检索已发布的团队知识</span>
        <button className="primary" disabled={task.pending || !question.trim()}><Send size={15}/>提问</button>
      </div>
    </form>
    <p className="caption">问题会发送到团队问答服务。请勿输入个人笔记、密钥或未获授权的内容。</p>
    <ErrorText error={task.error}/>
    {task.pending ? <div className="loading"><LoaderCircle className="spin" size={18}/>正在查找团队证据…</div>
      : result ? <article className="answer">
        <h2>{result.question}</h2>
        {result.reply.fallback && <div className="hint">本次使用检索结果，请核对下方原始依据。</div>}
        <Markdown text={result.reply.answer}/>
        <h3 className="row"><BookMarked size={17}/>引用依据 · {result.reply.citations.length}</h3>
        {result.reply.citations.map((c, i) => (
          <a className="record" key={i} href={`#/team/${c.id}/${c.revision}`}>
            <strong>{String(i + 1).padStart(2, '0')}</strong><div><b>{c.title} · v{c.revision}</b><span>{c.excerpt}</span></div><ArrowUpRight/>
          </a>
        ))}
        {!result.reply.citations.length && <p className="subtle">没有可引用的条目。已有团队证据不足以确定答案。</p>}
      </article> : !task.error && <div className="guide">
        <MessagesSquare size={23}/><div><h3>从一个具体问题开始</h3>
          <p>提供算法名称、实验条件或论文关键词，方便查找支持结论的原文。</p></div>
      </div>}
  </main>
}

export function Submissions({ route }: { route?: string }) {
  const result = useResource<Submission[]>('/team/submissions', 8000)
  return <main className="page">
    <PageTitle overline="CONTRIBUTIONS" title="我的投稿" actions={<div className="row">
      <button className="icon-btn" aria-label="刷新进度" onClick={result.reload}><RefreshCw size={16}/></button>
      <a className="primary" href="#/submissions/new"><Plus size={17}/>新增投稿</a>
    </div>}/>
    <p className="subtle">投稿进入队列后自动整理，发布后团队成员可查阅原始资料与整理结果。进度自动刷新。</p>
    <Resource result={result}>{items => <JobList items={items} reload={result.reload}/>}</Resource>
    {route && <SubmitForm key={route} corrects={route === 'new' ? undefined : route} close={() => { location.hash = '/submissions' }} reload={result.reload}/>}
  </main>
}

function newKey() {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), b => b.toString(16).padStart(2, '0')).join('')
}

function SubmitForm({ corrects, close, reload }: { corrects?: string; close: () => void; reload: () => void }) {
  const { api, notify } = useApp()
  const target = useResource<Entry>(corrects ? '/team/entries/' + corrects : null)
  const [key, setKey] = useState(newKey)
  const task = useTask()
  return <Dialog title={corrects ? '提交纠错' : '提交团队知识'} close={close} busy={task.pending}>
    {corrects && <Resource result={target}>{entry => <p className="hint">修订《{entry.title}》 · v{entry.revision}</p>}</Resource>}
    <form method="post" className="stack" onChange={() => { task.clear(); setKey(newKey()) }} onSubmit={e => {
      e.preventDefault()
      const form = new FormData(e.currentTarget)
      void task.run(async () => {
        await api.post('/team/submissions', {
          title: String(form.get('title')).trim(), body: String(form.get('body')).trim(),
          source: String(form.get('source')).trim(), client_id: key, corrects,
        })
        close(); reload(); notify('已提交，等待自动整理')
      })
    }}>
      <label>标题<input name="title" required disabled={task.pending} placeholder="用一句话概括研究问题或结论"/></label>
      <label>来源说明<input name="source" required disabled={task.pending} placeholder="论文与页码、公开链接或实验编号"/></label>
      <label>{corrects ? '更正内容与证据' : '资料正文'}<textarea name="body" rows={8} required disabled={task.pending}
        placeholder={corrects ? '指出问题、适用条件和支持更正的证据。' : '支持 Markdown、代码与数学公式。请保留前提、实验条件和反例。'}/></label>
      <p className="hint">所填文字将送往团队模型处理并供成员查阅。请仅提交已脱敏且有权分享的内容。</p>
      <ErrorText error={task.error}/>
      <div className="actions">
        <button type="button" className="secondary" disabled={task.pending} onClick={close}>取消</button>
        <button className="primary" disabled={task.pending || (!!corrects && !target.data)}><FileUp size={16}/>{task.pending ? '发送中…' : '提交并整理'}</button>
      </div>
    </form>
  </Dialog>
}

const jobActions = {
  retry: ['重试', '重新加入整理队列。'],
  rerun: ['重新整理', '将依据原始投稿重新整理，并消耗团队模型预算。'],
  cancel: ['取消任务', '停止这项整理任务，之后可以重试。'],
  withdraw: ['撤回投稿', '原始投稿将不再可查。依赖该来源的已发布内容也可能被撤下。'],
}

export function JobList({ items, admin, reload }: { items: (Submission & { username?: string })[]; admin?: boolean; reload: () => void }) {
  const { api, notify } = useApp()
  const task = useTask()
  const [confirm, setConfirm] = useState<{ item: Submission; action: keyof typeof jobActions }>()
  if (!items.length) return <Empty title={admin ? '暂无匹配的任务' : '还没有投稿'}>
    {!admin && '提交一份研究资料后，在这里查看整理进度。'}
  </Empty>
  return <div className="job-list">
    {items.map(item => {
      const published = item.status === 'published'
      const retry = item.status === 'failed' || item.status === 'cancelled'
      const action = published ? 'rerun' : retry ? 'retry' : 'cancel'
      return <article className="job" key={item.id}>
        <div className="job-description">
          <div className="row"><Badge status={item.status}/><h3>{item.title}</h3></div>
          <p className="subtle">{item.source}</p>
          <div className="job-meta">
            {admin && <span>{item.username}</span>}
            <span>更新于 {date(item.updated_at, true)}</span><span>尝试 {item.attempts} 次</span>
          </div>
          {item.error && <ErrorText error={item.error}/>}
        </div>
        <div className="job-actions">
          {item.entry_id && published && <a className="text-btn" href={'#/team/' + item.entry_id}>阅读<ArrowUpRight size={14}/></a>}
          {item.status !== 'withdrawn' && <>
            {admin && <button className="text-btn" onClick={() => setConfirm({ item, action })}>{jobActions[action][0]}</button>}
            <button className="text-btn warn" onClick={() => setConfirm({ item, action: 'withdraw' })}>撤回</button>
          </>}
        </div>
      </article>
    })}
    {confirm && <Dialog title={jobActions[confirm.action][0]} busy={task.pending} close={() => { task.clear(); setConfirm(undefined) }}>
      <p>《{confirm.item.title}》</p>
      <p className="subtle">{jobActions[confirm.action][1]}</p>
      <ErrorText error={task.error}/>
      <div className="actions">
        <button className="secondary" disabled={task.pending} onClick={() => { task.clear(); setConfirm(undefined) }}>返回</button>
        <button className={confirm.action === 'withdraw' ? 'primary destructive' : 'primary'} disabled={task.pending}
          onClick={() => task.run(async () => {
            const { item, action } = confirm
            await api.post(action === 'withdraw' ? `/team/submissions/${item.id}/withdraw`
              : `/admin/jobs/${item.id}/${action === 'rerun' ? 'retry' : action}`)
            setConfirm(undefined); reload(); notify('操作成功')
          })}>确认{jobActions[confirm.action][0]}</button>
      </div>
    </Dialog>}
  </div>
}
