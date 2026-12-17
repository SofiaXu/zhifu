import { useState } from 'react'
import { ArrowUpRight, CirclePause, CirclePlay, Database, KeyRound, RefreshCw, ScanSearch, SlidersHorizontal } from 'lucide-react'
import { useTask } from '../api'
import { Badge, bytes, Copy, date, Dialog, Empty, ErrorText, PageTitle, Pager, Resource } from '../ui'
import { type Action, useLocal, useLocalData } from './session'

type Budget = { items: number; seconds: number; bytes: number; tokens: number }
export type Source = {
  project: string
  state: 'active' | 'paused' | 'revoked'
  host: string
  git: boolean
  codex: boolean
  remote: boolean
  budget: Budget
  pending: number
  running: number
  done: number
  total: number
  skipped: number
  failed: number
  scan_complete: boolean
  last_scan: string
  estimated_tokens: number
  scan_failures: number
}
export type Progress = { projects: Source[] }
type Candidate = {
  id: string
  kind: string
  title: string
  status: 'pending' | 'running' | 'done' | 'failed' | 'skipped'
  locator: string
  bytes: number
  chars: number
  selected: number
  score: number
  record?: string
}

const states = { active: '已授权', paused: '暂停', revoked: '已撤销' }
const stage = { pending: '待处理', running: '分析中', done: '已完成', failed: '失败', skipped: '已跳过' }
const command = 'zhifu imports allow --project NAME --path DIR'

export function Imports() {
  const result = useLocalData<Progress>({ op: 'imports' }, 12000)
  const [selected, select] = useState('')
  return <main className="page">
    <PageTitle title="历史资料" overline="HISTORY IMPORT" actions={
      <button className="secondary" onClick={result.reload}><RefreshCw size={15}/>刷新进度</button>
    }/>
    <Resource result={result}>{data => {
      const current = data.projects.find(p => p.project === selected) || data.projects[0]
      return <>
        {current ? <>
          <div className="toolbar">
            <select aria-label="历史项目" value={current.project} onChange={e => select(e.target.value)}>
              {data.projects.map(p => <option key={p.project} value={p.project}>{p.project} · {states[p.state]}</option>)}
            </select>
            <span className="subtle">{data.projects.length} 个项目 · 进度自动更新</span>
          </div>
          <SourcePanel key={current.project} item={current} reload={result.reload}/>
        </> : <Empty title="还没有授权的历史来源">在终端授予具体目录的盘点权限，再刷新此页。</Empty>}
        <details className="local-help" open={!current}>
          <summary>如何新增历史来源</summary>
          <p>将 NAME 和 DIR 替换为项目标签和已获授权的目录。按需追加 <code>--git</code> 盘点提交，或 <code>--codex</code> 盘点该项目的 Codex 历史。</p>
          <code className="token">{command}</code><Copy value={command} label="复制命令模板"/>
          <p>首次仅允许本地盘点。网页展示脱敏定位信息，无权读取会话原文。宿主分析、私人同步及团队分享分别授权。</p>
        </details>
      </>
    }}</Resource>
  </main>
}

function SourcePanel({ item, reload }: { item: Source; reload: () => void }) {
  const { api, notify } = useLocal()
  const [dialog, setDialog] = useState<'budget' | 'host' | 'revoke' | ''>('')
  const [stamp, refresh] = useState(0)
  const task = useTask()
  const active = item.state === 'active'
  const revoked = item.state === 'revoked'
  const run = (payload: Action, message: string) => task.run(async () => {
    await api.call({ ...payload, project: item.project })
    setDialog(''); reload(); refresh(n => n + 1); notify(message)
  })
  const close = () => { task.clear(); setDialog('') }
  const show = (which: typeof dialog) => { task.clear(); setDialog(which) }
  return <>
    <section className="panel stack">
      <div className="split">
        <div className="row"><Database size={17}/><h2>{item.project}</h2><Badge status={states[item.state]}/></div>
        {!revoked && <div className="actions">
          <button className="secondary" disabled={task.pending}
            onClick={() => run({ op: 'control', state: active ? 'pause' : 'resume' }, active ? '已暂停项目' : '已恢复项目')}>
            {active ? <><CirclePause size={15}/>暂停</> : <><CirclePlay size={15}/>恢复</>}
          </button>
          <button className="primary" disabled={!active || task.pending}
            onClick={() => run({ op: 'discover' }, '已更新项目清单')}>
            <ScanSearch size={16}/>{item.last_scan && !item.scan_complete ? '继续盘点' : '盘点资料'}
          </button>
        </div>}
      </div>
      {revoked ? <p className="subtle">来源授权已撤销。要恢复访问，请在终端重新授权目录。</p> :
        <>
          <div className="progress-caption">
            <span>文件{item.git && ' · Git'}{item.codex && ' · Codex'}</span>
            <span>{item.last_scan ? '上次盘点 ' + date(item.last_scan, true) : '尚未盘点'}</span>
          </div>
          <div>
            <div className="split"><b>{item.done} / {item.total} 已完成</b><span className="subtle">估算用量 {item.estimated_tokens.toLocaleString()} Token</span></div>
            <progress max={item.total || 1} value={item.done} aria-label="项目完成进度"/>
            <div className="progress-caption">
              <span>待处理 {item.pending}</span><span>分析中 {item.running}</span><span>失败 {item.failed}</span><span>跳过 {item.skipped}</span>
              {(item.failed > 0 || item.scan_failures > 0) && <button className="text-btn" disabled={task.pending}
                onClick={() => run({ op: 'control', state: 'retry' }, '失败项已重置，请继续盘点或运行宿主整理任务')}>重试失败项</button>}
            </div>
          </div>
          <div className="config-line">
            <div><b>每轮预算</b><p>{item.budget.items} 条 · {item.budget.seconds} 秒 · {bytes(item.budget.bytes)} · {item.budget.tokens.toLocaleString()} Token</p></div>
            <button className="text-btn" disabled={task.pending} onClick={() => show('budget')}><SlidersHorizontal size={14}/>调整预算</button>
          </div>
          <div className="config-line">
            <div><b>分析宿主</b><p>{item.host ? item.host + (item.remote ? ' · 允许远程模型' : ' · 仅限本地分析') : '尚未授权宿主，仅在本机盘点'}</p></div>
            <button className="text-btn" disabled={task.pending} onClick={() => show('host')}><KeyRound size={14}/>宿主授权</button>
          </div>
        </>}
      {!dialog && <ErrorText error={task.error}/>}
      {!revoked && <button className="text-btn warn" disabled={task.pending} onClick={() => show('revoke')}>撤销来源授权</button>}
    </section>
    {!revoked && <Candidates key={stamp} project={item.project} reload={reload}/>}
    {dialog && <Dialog busy={task.pending} title={{ budget: '调整每轮预算', host: '宿主分析授权', revoke: '撤销来源授权' }[dialog]} close={close}>
      {dialog === 'budget' && <form className="stack" onSubmit={e => {
        e.preventDefault()
        const values = new FormData(e.currentTarget)
        const numeric = Object.fromEntries([...values].map(([k, v]) => [k, Number(v)]))
        void run({ op: 'budget', ...numeric }, '已更新预算')
      }}>
        <label>条目数（1–1,000）<input type="number" min="1" max="1000" name="items" required defaultValue={item.budget.items}/></label>
        <label>最长耗时（秒）<input type="number" min="1" max="86400" name="seconds" required defaultValue={item.budget.seconds}/></label>
        <label>读取字节上限（最多 256 MiB）<input type="number" min="1" max="268435456" name="bytes" required defaultValue={item.budget.bytes}/></label>
        <label>Token 上限（1–1,000,000）<input type="number" min="1" max="1000000" name="tokens" required defaultValue={item.budget.tokens}/></label>
        <div className="actions"><button disabled={task.pending} className="primary">保存预算</button></div>
      </form>}
      {dialog === 'host' && <form className="stack" onSubmit={e => {
        e.preventDefault()
        const data = new FormData(e.currentTarget)
        void run({ op: 'host', host: data.get('host'), remote: data.has('remote') }, '宿主授权已更新')
      }}>
        <p>允许所选宿主分析「{item.project}」中经过筛选的资料片段。授权后，仍需在该宿主中运行整理任务。</p>
        <label>宿主标签<input name="host" placeholder="例如 codex" pattern={'[A-Za-z0-9._\\-]{1,64}'} required defaultValue={item.host}/></label>
        <label className="check"><input type="checkbox" name="remote" defaultChecked={item.remote}/>允许此宿主使用远程模型</label>
        <p className="hint">选中后，脱敏片段可以发送到宿主的模型服务。请先确认服务范围以及资料授权。</p>
        <div className="split">
          {item.host && <button type="button" className="text-btn warn" disabled={task.pending} onClick={() => run({ op: 'host', remote: false }, '已关闭宿主访问')}>关闭宿主访问</button>}
          <button disabled={task.pending} className="primary">授权分析</button>
        </div>
      </form>}
      {dialog === 'revoke' && <>
        <p>停止对「{item.project}」的盘点和分析，保留已整理的研究记录。若需再次盘点，须从 CLI 重新授权。</p>
        <div className="actions"><button className="secondary" disabled={task.pending} onClick={close}>返回</button>
          <button className="primary destructive" disabled={task.pending} onClick={() => run({ op: 'control', state: 'revoke' }, '已撤销来源授权')}>确认撤销</button>
        </div>
      </>}
      <ErrorText error={task.error}/>
    </Dialog>}
  </>
}

function Candidates({ project, reload }: { project: string; reload: () => void }) {
  const { api, notify } = useLocal()
  const [offset, setOffset] = useState(0)
  const [checked, choose] = useState<string[]>([])
  const [confirm, ask] = useState(false)
  const task = useTask()
  const result = useLocalData<{ total: number; items: Candidate[] }>({ op: 'preview', project, offset }, 12000)
  const submit = (mode: string) => task.run(async () => {
    await api.call({ op: 'select', project, ids: checked, mode })
    choose([]); ask(false); result.reload(); reload(); notify('已更新本轮选择')
  })
  const disabled = task.pending || !checked.length
  return <section className="candidates">
    <div className="split"><h2>候选资料</h2><span className="subtle">已选 {checked.length} 条</span></div>
    <p className="caption">仅展示本机清单中的类型、定位和大小。已完成、处理中或无可用正文的条目不可重新选择。</p>
    <Resource result={result}>{data => data.items.length ? <>
      <div className="selection-actions">
        <button className="secondary" disabled={disabled} onClick={() => submit('include')}>优先选入</button>
        <button className="secondary" disabled={disabled} onClick={() => ask(true)}>本轮仅选这些</button>
        <button className="secondary" disabled={disabled} onClick={() => submit('exclude')}>排除</button>
        <button className="text-btn" disabled={disabled} onClick={() => choose([])}>清空选择</button>
      </div>
      {!confirm && <ErrorText error={task.error}/>}
      {data.items.map(row => <div className="candidate" key={row.id}>
        <label className="check">
          <input type="checkbox" checked={checked.includes(row.id)}
            disabled={task.pending || !row.chars || row.status === 'done' || row.status === 'running' || (checked.length >= 400 && !checked.includes(row.id))}
            onChange={e => choose(e.target.checked ? [...checked, row.id] : checked.filter(id => id !== row.id))}/>
          <span><b>{row.title}</b><small>{bytes(row.bytes)} · {row.chars.toLocaleString()} 字符 · 优先分 {row.score}{row.selected > 0 && ' · 已优先'}</small></span>
        </label>
        <div className="row">
          <Badge status={stage[row.status]}/>
          {row.record && <a aria-label="查看研究记录" className="icon-btn" href={'#/graph/' + row.record}><ArrowUpRight size={16}/></a>}
        </div>
      </div>)}
      <Pager offset={offset} total={data.total} limit={20} change={setOffset}/>
    </> : <Empty title="暂无候选资料">从上方启动盘点，或查看本机授权范围。</Empty>}</Resource>
    {confirm && <Dialog title="仅处理所选资料" busy={task.pending} close={() => ask(false)}>
      <p>选中 {checked.length} 条，本项目其他页面中未勾选的待处理项与失败项也将跳过。后续可以重新选入。</p>
      <ErrorText error={task.error}/>
      <div className="actions">
        <button className="secondary" disabled={task.pending} onClick={() => ask(false)}>返回</button>
        <button className="primary" disabled={disabled} onClick={() => submit('only')}>确认选择</button>
      </div>
    </Dialog>}
  </section>
}
