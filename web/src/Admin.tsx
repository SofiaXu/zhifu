import { useState } from 'react'
import { Activity, ArrowUpRight, CirclePause, CirclePlay, Database, KeyRound, RefreshCw, Save, Settings2, UserPlus, Users } from 'lucide-react'
import { useApp, useResource, useTask } from './api'
import { Badge, bytes, Copy, date, Dialog, Empty, ErrorText, PageTitle, Resource } from './ui'
import { JobList } from './Team'
import type { Audit, Settings, Stats, Submission, User } from './types'

const tabs = {
  overview: ['运行概览', Overview],
  members: ['成员管理', Members],
  jobs: ['整理队列', Jobs],
  model: ['模型设置', Models],
  storage: ['存储与恢复', Storage],
  audit: ['操作审计', Events],
} as const

export default function Admin({ tab }: { tab?: string }) {
  const current = tab && Object.hasOwn(tabs, tab) ? tab as keyof typeof tabs : 'overview'
  const Content = tabs[current][1]
  const [version, setVersion] = useState(0)
  return <main className="page admin" key={current}>
    <PageTitle overline="ADMINISTRATION" title="管理面板" actions={
      <button className="secondary" onClick={() => setVersion(v => v + 1)}><RefreshCw size={15}/>刷新</button>
    }/>
    <nav className="tabs" aria-label="管理栏目">
      {Object.entries(tabs).map(([key, [label]]) =>
        <a key={key} href={'#/admin/' + key} aria-current={current === key ? 'page' : undefined}>{label}</a>)}
    </nav>
    <Content key={version}/>
  </main>
}

function Overview() {
  const stats = useResource<Stats>('/admin/stats', 15000)
  const settings = useResource<Settings>('/admin/settings', 15000)
  return <>
    <Resource result={stats}>{s => <>
      <div className="status-line">
        <span className="row"><Activity size={17}/>{s.db_ok ? '数据库连接正常' : '数据库异常'}</span>
        <small>每 15 秒更新</small>
      </div>
      <div className="metrics">{[
        ['团队条目', s.entries, '/team'], ['成员', s.users, '/admin/members'],
        ['等待整理', s.queued, '/admin/jobs'], ['正在整理', s.running, '/admin/jobs'],
        ['失败任务', s.failed, '/admin/jobs'], ['数据库', bytes(s.storage_bytes), '/admin/storage'],
      ].map(([label, value, to]) => <a key={label} className="metric" href={'#' + to}>
        <div className="split">{label}<ArrowUpRight size={15}/></div>
        <strong>{value.toLocaleString()}</strong>
      </a>)}</div>
      <Resource result={settings}>{config => <div className="panel stack">
        <div className="split"><h2>模型用量</h2><a className="text-btn" href="#/admin/model">设置<Settings2 size={15}/></a></div>
        <div className="split">
          <span>{config.model}</span><span>{s.tokens_today.toLocaleString()} / {config.daily_tokens.toLocaleString()} Token</span>
        </div>
        <progress aria-label="当日模型用量" value={s.tokens_today} max={config.daily_tokens}/>
        <div className="split subtle">
          <span>{config.configured ? '已配置模型' : '未配置模型密钥'} · {config.paused ? '队列暂停' : '队列开放'}</span>
          <span>按 UTC 自然日统计</span>
        </div>
      </div>}</Resource>
    </>}</Resource>
    <a href="#/team" className="guide">
      <Users size={20}/><div><h3>团队知识维护</h3><p>进入条目可提交纠错，在历史版本中选取旧版并回滚。</p></div><ArrowUpRight size={16}/>
    </a>
  </>
}

type Invite = { invite: string; expires_at: string }

function Members() {
  const users = useResource<User[]>('/admin/users')
  const { api, user } = useApp()
  const [editing, edit] = useState<User>()
  const [invite, show] = useState<Invite>()
  const [filter, setFilter] = useState('')
  const task = useTask()

  return <>
    <div className="toolbar">
      <input type="search" aria-label="筛选成员" placeholder="按用户名查找" value={filter} onChange={e => setFilter(e.target.value)}/>
      <button className="primary" disabled={task.pending} onClick={() => task.run(async () => show(await api.post<Invite>('/admin/invites')))}>
        <UserPlus size={16}/>邀请成员
      </button>
    </div>
    <ErrorText error={task.error}/>
    <Resource result={users}>{accounts => {
      const filtered = accounts.filter(u => u.username.toLowerCase().includes(filter.trim().toLowerCase()))
      return filtered.length ? <div className="table-wrap">
        <table>
          <thead><tr><th>用户名</th><th>角色</th><th>状态</th><th>私人用量 / 配额</th><th>操作</th></tr></thead>
          <tbody>{filtered.map(item => <tr key={item.id}>
            <td><b>{item.username}</b>{item.id === user.id && '（你）'}</td>
            <td>{item.role === 'admin' ? '管理员' : '成员'}</td>
            <td><Badge status={item.disabled ? '停用' : '正常'}/></td>
            <td>{bytes(item.usage_bytes)} / {bytes(item.quota_bytes)}</td>
            <td><button className="text-btn" aria-label={'管理 ' + item.username} onClick={() => edit(item)}>管理</button></td>
          </tr>)}</tbody>
        </table>
      </div> : <Empty title="未找到成员"/>
    }}</Resource>
    <p className="caption">这里只显示存储用量，不提供他人的私人知识。</p>
    {editing && <EditMember item={editing} close={() => edit(undefined)} reload={users.reload}/>}
    {invite && <Dialog title="一次性邀请码" close={() => show(undefined)}>
      <div className="stack">
        <p>有效至 {date(invite.expires_at, true)}。请通过可信渠道交给受邀者，关闭后无法再次查看。</p>
        <code className="token">{invite.invite}</code>
        <div className="actions"><Copy value={invite.invite} label="复制邀请码"/></div>
      </div>
    </Dialog>}
  </>
}

function EditMember({ item, close, reload }: { item: User; close: () => void; reload: () => void }) {
  const { api, user, notify } = useApp()
  const task = useTask()
  const self = item.id === user.id
  const [role, setRole] = useState(item.role)
  const [disabled, disable] = useState(item.disabled)
  const [revoke, confirmRevoke] = useState(false)
  const mib = 1024 ** 2
  const [quota, setQuota] = useState(String(item.quota_bytes / mib))
  const changes = {
    ...(role !== item.role && { role }),
    ...(disabled !== item.disabled && { disabled }),
    ...(Number(quota) * mib !== item.quota_bytes && { quota_bytes: Math.round(Number(quota) * mib) }),
  }
  return <Dialog title={'管理成员 · ' + item.username} close={close} busy={task.pending}>
    {revoke ? <>
      <p>撤销 {item.username} 在网页和所有设备上的全部登录令牌。该成员需要重新登录。</p>
      <div className="actions">
        <button className="secondary" disabled={task.pending} onClick={() => confirmRevoke(false)}>返回</button>
        <button className="primary destructive" disabled={task.pending} onClick={() => task.run(async () => {
          await api.post(`/admin/users/${item.id}/revoke`); close(); reload(); notify('已撤销登录令牌')
        })}>确认撤销</button>
      </div>
    </> : <form className="stack" onSubmit={event => {
      event.preventDefault()
      void task.run(async () => {
        await api.patch('/admin/users/' + item.id, changes)
        close(); reload(); notify('已更新成员')
      })
    }}>
      <label>角色<select value={role} disabled={self} onChange={e => setRole(e.target.value as User['role'])}>
        <option value="member">成员</option><option value="admin">管理员</option>
      </select></label>
      <label>私人存储配额（MiB）<input type="number" value={quota} required min={0} max={8589934591} step="any" onChange={e => setQuota(e.target.value)}/></label>
      <label className="check"><input type="checkbox" checked={disabled} disabled={self} onChange={e => disable(e.target.checked)}/>停用账号</label>
      {(role !== item.role || (disabled && !item.disabled)) && <p className="hint">更改角色或停用账号后，该用户当前的登录令牌会失效。</p>}
      <div className="split">
        <button type="button" className="text-btn warn" onClick={() => { task.clear(); confirmRevoke(true) }} disabled={task.pending}><KeyRound size={15}/>撤销全部令牌</button>
        <button className="primary" disabled={task.pending || !Object.keys(changes).length}>保存更改</button>
      </div>
    </form>}
    <ErrorText error={task.error}/>
  </Dialog>
}

function Jobs() {
  const jobs = useResource<(Submission & { username: string })[]>('/admin/jobs', 8000)
  const config = useResource<Settings>('/admin/settings', 8000)
  const { api, notify } = useApp()
  const [filter, setFilter] = useState('')
  const [state, setState] = useState('')
  const task = useTask()
  return <>
    <div className="toolbar">
      <input type="search" placeholder="按标题或成员查找" aria-label="筛选任务" value={filter} onChange={e => setFilter(e.target.value)}/>
      <select aria-label="任务状态" value={state} onChange={e => setState(e.target.value)}>
        <option value="">全部状态</option><option value="queued">排队中</option><option value="running">整理中</option>
        <option value="retrying">等待重试</option><option value="failed">失败</option>
        <option value="published">已发布</option><option value="cancelled">已取消</option><option value="withdrawn">已撤回</option>
      </select>
      <Resource result={config}>{settings =>
        <button className="secondary" disabled={task.pending} onClick={() => task.run(async () => {
          await api.patch('/admin/settings', { paused: !settings.paused })
          config.reload(); notify(settings.paused ? '已恢复领取任务' : '已暂停领取新任务')
        })}>{settings.paused ? <><CirclePlay size={15}/>恢复队列</> : <><CirclePause size={15}/>暂停队列</>}</button>
      }</Resource>
    </div>
    {config.data?.paused && <p className="hint">队列已暂停。正在执行的任务会继续完成。</p>}
    <ErrorText error={task.error}/>
    <Resource result={jobs}>{items => <JobList admin reload={jobs.reload} items={items.filter(job =>
      (!state || job.status === state) && (job.title + ' ' + job.username).toLowerCase().includes(filter.trim().toLowerCase())
    )}/>}</Resource>
  </>
}

function Models() {
  const settings = useResource<Settings>('/admin/settings')
  const { api, notify } = useApp()
  const task = useTask()
  return <Resource result={settings}>{config =>
    <form className="panel stack" onSubmit={e => {
      e.preventDefault()
      const form = new FormData(e.currentTarget)
      void task.run(async () => {
        const next = { model: form.get('model'), concurrency: Number(form.get('concurrency')),
          daily_tokens: Number(form.get('daily_tokens')), review_days: Number(form.get('review_days')),
          offline_hours: Number(form.get('offline_hours')) }
        await api.patch('/admin/settings', Object.fromEntries(Object.entries(next).filter(([key, value]) => config[key as keyof Settings] !== value)))
        settings.reload(); notify('已保存模型设置')
      })
    }}>
      <div className="split"><h2>团队整理与问答</h2><Badge status={config.configured ? '模型已配置' : '待配置'}/></div>
      <p className="subtle">模型密钥由部署环境提供。整理工作仅限团队投稿和已发布内容。</p>
      <label>模型<select name="model" defaultValue={config.model}>
        <option value="deepseek-flash">deepseek-flash</option><option value="deepseek-v4-pro">deepseek-v4-pro</option>
      </select></label>
      <label>每日预算（Token，UTC）<input required name="daily_tokens" type="number" min={1000} max={1_000_000_000} defaultValue={config.daily_tokens}/></label>
      <label>并发任务数（1–8）<input required name="concurrency" type="number" min={1} max={8} defaultValue={config.concurrency}/></label>
      <label>自动复核间隔（天，设为 0 关闭）<input required name="review_days" type="number" min={0} max={365} defaultValue={config.review_days}/></label>
      <label>团队索引最长离线时间（小时）<input required name="offline_hours" type="number" min={0} max={168} defaultValue={config.offline_hours}/></label>
      <p className="subtle">允许成员在本机自选 1 至 168 小时的缓存时长，实际有效期受此处上限和会话到期时间限制。设置 0 禁用持久缓存。已离线的设备将在重新联网或原授权到期后生效。</p>
      <ErrorText error={task.error}/>
      <div className="actions"><button className="primary" disabled={task.pending}><Save size={16}/>保存设置</button></div>
    </form>
  }</Resource>
}

function Storage() {
  const stats = useResource<Stats>('/admin/stats')
  const health = useResource<{ ok: boolean }>('/health')
  const backup = 'sh scripts/backup.sh /mnt/backup/zhifu'
  const restore = 'sh scripts/restore.sh /mnt/backup/zhifu/快照目录名'
  return <div className="stack">
    <div className="panel stack">
      <h2 className="row"><Database size={19}/>存储检查</h2>
      <Resource result={health}>{s => <p>服务健康检查 · {s.ok ? '正常' : '异常'}</p>}</Resource>
      <Resource result={stats}>{s => <dl className="facts">
        <dt>数据库连接</dt><dd>{s.db_ok ? '正常' : '异常'}</dd>
        <dt>数据库大小</dt><dd>{bytes(s.storage_bytes)}</dd>
        <dt>私人数据总量</dt><dd>{bytes(s.private_bytes)}</dd>
      </dl>}</Resource>
    </div>
    <section className="panel stack">
      <h2>离机备份与恢复</h2>
      <p>在 Linux 部署主机的 Compose 项目根目录操作。将备份路径替换为受控存储位置，保护所有账号的数据。</p>
      <div className="split"><b>创建备份</b><Copy value={backup}/></div><code className="token">{backup}</code>
      <div className="split"><b>恢复到空库</b><Copy value={restore}/></div><code className="token">{restore}</code>
      <p className="subtle">用实际快照目录替换占位名称。先在隔离环境验证恢复，详细步骤见部署包中的 docs/operations.md。</p>
    </section>
  </div>
}

function Events() {
  const audit = useResource<Audit[]>('/admin/audit')
  const [filter, setFilter] = useState('')
  return <>
    <div className="toolbar"><input type="search" aria-label="筛选审计记录" placeholder="搜索人员、操作或对象" value={filter} onChange={e => setFilter(e.target.value)}/>
      <span className="subtle">最近 300 条</span>
    </div>
    <Resource result={audit}>{events => {
      const matches = events.filter(row => [row.actor, row.action, row.target].join(' ').toLowerCase().includes(filter.trim().toLowerCase()))
      return matches.length ? <div className="table-wrap"><table>
        <thead><tr><th>时间</th><th>操作人</th><th>操作</th><th>对象</th></tr></thead>
        <tbody>{matches.map(row => <tr key={row.id}>
          <td>{date(row.created_at, true)}</td><td>{row.actor}</td><td>{row.action}</td><td><code>{row.target}</code></td>
        </tr>)}</tbody>
      </table></div> : <Empty title="暂无匹配的审计记录"/>
    }}</Resource>
  </>
}
