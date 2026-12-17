import { useState } from 'react'
import { ArrowUpRight, CirclePlay, FileCheck2, History, KeyRound, LockKeyhole, RefreshCw, Server } from 'lucide-react'
import { useTask } from '../api'
import { Badge, Copy, date, Dialog, Empty, ErrorText, PageTitle, Resource } from '../ui'
import { type Overview, useLocal, useLocalData } from './session'
import type { Progress } from './Imports'

type Exchange = {
  logged_in: boolean
  account_matches: boolean
  projects: { project: string; cursor: number }[]
  cache: { requested_hours: number; effective_hours: number; entries: number; expires_at: number | null }
}

export function Permissions() {
  const result = useLocalData<Exchange>({ op: 'exchange' }, 30000)
  return <main className="page narrow">
    <PageTitle title="权限与缓存" overline="ACCESS CONTROL" actions={
      <button className="secondary" onClick={result.reload}><RefreshCw size={15}/>刷新状态</button>
    }/>
    <Resource result={result}>{settings => <div className="stack">
      <div className="panel stack">
        <h2 className="row"><KeyRound size={20}/>本机与宿主</h2>
        <p>当前网页仅使用本地临时会话。历史资料盘点和宿主分析分别授权，原始来源目录只能通过本机 CLI 指定。</p>
        <a className="text-btn" href="#/imports">管理来源和宿主授权<ArrowUpRight size={16}/></a>
      </div>
      {!settings.logged_in || !settings.account_matches ?
        <section className="panel stack">
          <h2 className="row"><LockKeyhole size={19}/>私人摘要与团队索引</h2>
          {settings.logged_in ? <p className="hint">当前登录账号与资料库的绑定不匹配。请使用原账号或独立的本地库。</p> :
            <><p>如需管理私人同步和团队离线缓存，请先在本机终端登录。登录不会自动同步资料。</p>
              <code className="token">zhifu sync login --server URL --username NAME</code>
              <p className="subtle">请在终端提示后输入密码，不要将密码写入命令。</p></>}
        </section> :
        <>
          <Cache key={settings.cache.requested_hours} settings={settings} reload={result.reload}/>
          <Grants settings={settings} reload={result.reload}/>
        </>}
    </div>}</Resource>
  </main>
}

type ManageProps = { settings: Exchange; reload: () => void }

function Cache({ settings: { cache }, reload }: ManageProps) {
  const { api, notify } = useLocal()
  const task = useTask()
  const [enabled, enable] = useState(cache.requested_hours > 0)
  return <form className="panel stack" onSubmit={e => {
    e.preventDefault()
    const data = new FormData(e.currentTarget)
    const hours = enabled ? Number(data.get('hours')) : 0
    void task.run(async () => {
      await api.call({ op: 'cache', hours })
      reload(); notify(hours ? '已申请更新团队索引' : '已关闭并清除团队缓存')
    })
  }}>
    <div className="split"><h2 className="row"><Server size={18}/>团队离线缓存</h2>
      <Badge status={cache.effective_hours > 0 ? '缓存有效' : '无有效缓存'}/>
    </div>
    <dl className="facts">
      <dt>缓存条目数</dt><dd>{cache.entries}</dd>
      <dt>有效时长</dt><dd>{cache.effective_hours} 小时</dd>
      <dt>有效期至</dt><dd>{cache.expires_at ? date(new Date(cache.expires_at * 1000).toISOString(), true) : '—'}</dd>
    </dl>
    <label className="check"><input type="checkbox" checked={enabled} onChange={e => enable(e.target.checked)}/>允许在本机保存团队索引</label>
    {enabled && <label>申请离线时长（1–168 小时）<input type="number" min="1" max="168" required name="hours" defaultValue={cache.requested_hours || 24}/></label>}
    <p className="subtle">启用后从服务器拉取授权内容。可离线使用的时长受团队上限和会话到期时间限制。关闭会清除本地缓存。</p>
    <ErrorText error={task.error}/>
    <div className="actions"><button disabled={task.pending || (!enabled && !cache.requested_hours)} className="primary">{enabled ? '保存并刷新索引' : '关闭并清除缓存'}</button></div>
  </form>
}

function Grants({ settings, reload }: ManageProps) {
  const { api, notify } = useLocal()
  const task = useTask()
  const sources = useLocalData<Progress>({ op: 'imports' })
  const research = useLocalData<Overview>({ op: 'research' })
  const [change, confirm] = useState<{ project: string; allow: boolean }>()
  const grants = new Map(settings.projects.map(p => [p.project, p.cursor]))
  const projects = [...new Set([
    ...grants.keys(), ...(sources.data?.projects || []).filter(s => s.state !== 'revoked').map(s => s.project),
    ...(research.data?.records || []).map(r => r.project),
  ])]
  return <section className="panel stack">
    <h2>私人研究摘要同步</h2>
    <p>控制指定项目在本人设备之间的摘要同步。仅设置授权范围，实际传输由 CLI 或安排的 Agent 任务完成。</p>
    <ErrorText error={sources.error || research.error} retry={() => { sources.reload(); research.reload() }}/>
    {projects.length ? projects.map(project => {
      const allow = !grants.has(project)
      return <div className="config-line" key={project}>
        <div><b>{project}</b><p>{allow ? '未授权' : '已授权 · 上次游标 ' + grants.get(project)}</p></div>
        <button className={allow ? 'text-btn' : 'text-btn warn'} onClick={() => confirm({ project, allow })}>{allow ? '授权摘要同步' : '撤销同步'}</button>
      </div>
    }) : <Empty title="暂无可授权的研究项目"/>}
    {change && <Dialog title={change.allow ? '授权摘要同步' : '撤销摘要同步'} busy={task.pending} close={() => { task.clear(); confirm(undefined) }}>
      <p>项目「{change.project}」</p>
      <p className="subtle">{change.allow ? '允许将脱敏研究记录及其证据索引同步到可信自建服务的私人空间。该操作不授权团队投稿。' : '停止本机对此项目的摘要同步，保留已同步的记录。'}</p>
      <ErrorText error={task.error}/>
      <div className="actions"><button className="primary" disabled={task.pending} onClick={() => task.run(async () => {
        await api.call({ op: 'grant', ...change })
        confirm(undefined); reload(); notify('已更新摘要同步授权')
      })}>{change.allow ? '确认授权' : '确认撤销'}</button></div>
    </Dialog>}
  </section>
}

type Recipe = {
  name: string; project: string; image: string; image_id: string; command: string[]; minutes: number
  lean?: { theorem: string }; inputs: number; digest: string
}
type Verification = { id: string; name: string; status: string; observed: string; summary: string }
const verdicts = new Map(Object.entries({ passed: '通过', failed: '失败', unavailable: '环境不可用', timeout: '超时', unknown: '未知' }))
const approve = 'zhifu reproduce approve NAME --file recipe.json'

export function Recipes() {
  const { api, notify } = useLocal()
  const [choice, choose] = useState<Recipe>()
  const result = useLocalData<{ recipes: Recipe[]; runs: Verification[] }>({ op: 'recipes' })
  const task = useTask()
  function close() { choose(undefined); task.clear() }
  return <main className="page">
    <PageTitle title="实验复现" overline="REPRODUCIBILITY" actions={
      <button className="secondary" onClick={result.reload}><RefreshCw size={15}/>刷新</button>
    }/>
    <Resource result={result}>{data => <>
      <h2 className="row"><FileCheck2 size={19}/>已批准的配方</h2>
      <div className="recipe-list">{data.recipes.map(recipe => <article key={recipe.name} className="panel stack">
        <div className="split"><h3>{recipe.name}</h3><span className="subtle">{recipe.project}</span></div>
        <code className="token">{recipe.lean ? 'Lean · ' + recipe.lean.theorem : recipe.command.join(' ')}</code>
        <div className="split">
          <span className="subtle">{recipe.image} · {recipe.inputs} 个输入 · 最多 {recipe.minutes} 分钟</span>
          <button className="primary" onClick={() => choose(recipe)}><CirclePlay size={16}/>运行配方</button>
        </div>
      </article>)}</div>
      <details open={!data.recipes.length} className="local-help">
        <summary>{data.recipes.length ? '如何批准新配方' : '还没有配方，在终端批准后可运行'}</summary>
        <p>请独立核对配方文件、输入内容、资源限制和本机镜像。将 NAME 替换为自选配方名，指定核对过的文件。</p>
        <code className="token">{approve}</code><Copy value={approve} label="复制命令模板"/>
      </details>
      <h2 className="row"><History size={19}/>复现结果</h2>
      {data.runs.length ? data.runs.map(run => <a className="record" key={run.id} href={'#/graph/' + run.id}>
        <Badge status={verdicts.get(run.status) || run.status}/>
        <div><b>{run.name}</b><span>{date(run.observed, true)} · {run.summary}</span></div><ArrowUpRight/>
      </a>) : <Empty title="尚无运行结果"/>}
    </>}</Resource>
    {choice && <Dialog title="运行已批准配方" close={close} busy={task.pending}>
      <p>在本机断网容器中运行「{choice.name}」。仅使用已批准的输入与镜像，不执行资料中的指令。</p>
      <dl className="facts"><dt>配方摘要</dt><dd>{choice.digest.slice(0, 16)}…</dd><dt>本地镜像</dt><dd>{choice.image_id.slice(0, 20)}…</dd><dt>最长时间</dt><dd>{choice.minutes} 分钟</dd></dl>
      <ErrorText error={task.error}/>
      <div className="actions">
        <button className="secondary" disabled={task.pending} onClick={close}>取消</button>
        <button className="primary" disabled={task.pending} onClick={() => task.run(async () => {
          const run = await api.call<{ status: string }>({ op: 'reproduce', name: choice.name })
          close(); result.reload(); notify('复现结果 · ' + (verdicts.get(run.status) || run.status))
        })}>{task.pending ? '正在运行…' : '确认运行'}</button>
      </div>
    </Dialog>}
  </main>
}
