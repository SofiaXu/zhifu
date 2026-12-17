import { createRoot } from 'react-dom/client'
import { Suspense, lazy, useCallback, useEffect, useMemo, useState } from 'react'
import {
  ArrowUpRight, BookOpenText, ChevronRight, FileUp, LibraryBig, LogOut, Menu,
  MessagesSquare, Settings2, ShieldCheck, UserRound, X, type LucideIcon,
} from 'lucide-react'
import { AppContext, client, messageOf, useApp, useResource } from './api'
import { Auth } from './Auth'
import { bytes, date, ErrorText, Loading, Logo, PageTitle, Resource } from './ui'
import { Library } from './Library'
import { Ask, Submissions } from './Team'
import type { Section, Session, User } from './types'
import './style.css'

const Admin = lazy(() => import('./Admin'))
const key = 'zhifu.session'
const labels: Record<Section, [string, LucideIcon]> = {
  private: ['私人知识', BookOpenText],
  team: ['团队知识', LibraryBig],
  ask: ['团队问答', MessagesSquare],
  submissions: ['我的投稿', FileUp],
  admin: ['管理面板', Settings2],
  account: ['账号信息', UserRound],
}

function Account({ logout }: { logout: () => void }) {
  const { user } = useApp()
  const me = useResource<User>('/me')
  return <main className="page narrow">
    <PageTitle overline="ACCOUNT" title="账号信息"/>
    <Resource result={me}>{profile => <div className="panel stack">
      <div className="row"><span className="avatar">{user.username.slice(0, 1).toUpperCase()}</span><h2>{user.username}</h2></div>
      <dl className="facts">
        <dt>权限</dt><dd>{profile.role === 'admin' ? '管理员' : '成员'}</dd>
        <dt>注册于</dt><dd>{date(profile.created_at)}</dd>
        <dt>私人存储</dt><dd>{bytes(profile.usage_bytes)} / {bytes(profile.quota_bytes)}</dd>
      </dl>
      <progress value={profile.usage_bytes} max={Math.max(1, profile.quota_bytes)} aria-label="私人存储用量"/>
      <p className="subtle">私人知识由你的设备同步。团队整理与问答只能使用团队区域的资料。</p>
      <div><button className="secondary" onClick={logout}><LogOut size={16}/>退出登录</button></div>
    </div>}</Resource>
  </main>
}

function parseRoute() {
  const [, key, id, revision] = window.location.hash.split('/')
  const section = Object.hasOwn(labels, key) ? key as Section : 'private'
  const safe = id && /^[a-zA-Z0-9_-]{1,128}$/.test(id) ? id : undefined
  return { section, id: safe, revision: /^\d+$/.test(revision) ? +revision : undefined }
}

function Workspace({ logout }: { logout: () => void }) {
  const { user } = useApp()
  const [route, setRoute] = useState(parseRoute)
  const [open, setOpen] = useState(false)
  const { section, id, revision } = route
  const admin = user.role === 'admin'

  useEffect(() => {
    const onHash = () => { setRoute(parseRoute()); setOpen(false) }
    const onKey = (e: KeyboardEvent) => { if (e.key === 'Escape') setOpen(false) }
    window.addEventListener('hashchange', onHash)
    window.addEventListener('keydown', onKey)
    return () => {
      window.removeEventListener('hashchange', onHash)
      window.removeEventListener('keydown', onKey)
    }
  }, [])
  useEffect(() => { document.title = labels[section][0] + ' · 知府' }, [section])

  function link(to: Section) {
    const [label, Icon] = labels[to]
    return <a href={'#/' + to} aria-current={to === section ? 'page' : undefined} onClick={() => setOpen(false)}>
      <Icon size={18}/>{label}
    </a>
  }
  return <div className="workspace">
    <header className="mobile-bar"><a href="#/private"><Logo/></a>
      <button className="icon-btn" aria-expanded={open} onClick={() => setOpen(true)} aria-label="展开菜单"><Menu size={22}/></button>
    </header>
    {open && <button className="scrim" onClick={() => setOpen(false)} aria-label="收起菜单"/>}
    <aside className={'rail' + (open ? ' open' : '')}>
      <div className="rail-brand"><a href="#/private" onClick={() => setOpen(false)}><Logo/></a>
        <button className="icon-btn mobile-only" onClick={() => setOpen(false)} aria-label="关闭菜单"><X size={20}/></button>
      </div>
      <nav aria-label="工作区">
        <div className="nav-label">知识库</div>
        {link('private')}{link('team')}
        <div className="nav-label">协作</div>
        {link('ask')}{link('submissions')}
        {admin && <><div className="nav-label">系统</div>{link('admin')}</>}
      </nav>
      <div className="rail-tail">
        <a className="contribute" href="#/submissions/new" onClick={() => setOpen(false)}>
          <FileUp size={16}/>提交团队知识<ArrowUpRight size={15}/>
        </a>
        <a className="profile" href="#/account" onClick={() => setOpen(false)} aria-current={section === 'account' ? 'page' : undefined}>
          <span className="avatar">{user.username.slice(0, 1).toUpperCase()}</span>
          <div><b>{user.username}</b><small>{admin ? <><ShieldCheck size={12}/>管理员</> : '成员'}</small></div><ChevronRight size={16}/>
        </a>
      </div>
    </aside>
    <div className="content">
      <Suspense fallback={<Loading/>}>
        {(section === 'private' || section === 'team') && <Library key={section} scope={section} id={id} revision={revision}/>}
        {section === 'ask' && <Ask/>}
        {section === 'submissions' && <Submissions route={id}/>}
        {section === 'account' && <Account logout={logout}/>}
        {section === 'admin' && (admin ? <Admin tab={id}/> : <ErrorText error="管理员才能访问该页面。"/>)}
      </Suspense>
    </div>
  </div>
}

function App() {
  const [token, setToken] = useState(() => sessionStorage.getItem(key))
  const [user, setUser] = useState<User>()
  const [notice, setNotice] = useState('')
  const [toast, notify] = useState('')
  const [retry, setRetry] = useState(0)
  const forget = useCallback((message = '') => {
    sessionStorage.removeItem(key)
    setToken(null); setUser(undefined); notify(''); setNotice(message)
    window.history.replaceState(null, '', location.pathname)
    document.title = '知府 · 研究知识库'
  }, [])
  const api = useMemo(() => client(token || undefined, () => {
    if (token && token === sessionStorage.getItem(key)) forget('登录已过期，请重新登录。')
  }), [token, forget])
  useEffect(() => {
    if (user || !token) return
    const ctrl = new AbortController()
    api.get<User>('/me', ctrl.signal).then(u => {
      if (!ctrl.signal.aborted) setUser(u)
    }).catch(e => { if (!ctrl.signal.aborted && sessionStorage.getItem(key)) setNotice(messageOf(e)) })
    return () => ctrl.abort()
  }, [user, token, api, retry])
  useEffect(() => {
    if (!toast) return
    const timer = setTimeout(() => notify(''), 3500)
    return () => clearTimeout(timer)
  }, [toast])

  function login(session: Session) {
    sessionStorage.setItem(key, session.token)
    setToken(session.token); setUser(session.user); setNotice('')
  }
  async function logout() {
    try { await api.post('/auth/logout'); forget() } catch {
      forget('本标签已退出，未能确认服务器令牌已撤销。')
    }
  }

  if (!token) return <Auth onLogin={login} notice={notice}/>
  if (!user) return notice ? <main className="page narrow">
    <ErrorText error={notice} retry={() => { setNotice(''); setRetry(n => n + 1) }}/>
    <button className="text-btn" onClick={() => forget()}>返回登录</button>
  </main> : <Loading/>
  return <AppContext.Provider value={{ user, api, notify }}>
    <Workspace logout={logout}/>
    {toast && <div role="status" className="toast">{toast}</div>}
  </AppContext.Provider>
}

const root = createRoot(document.getElementById('root')!)
// Only zhifu serve adds this marker. A local bearer is never accepted by
// cloud login or persisted in storage, and is stripped before navigation.
if (document.querySelector('meta[name="zhifu-mode"][content="local"]')) {
  const bearer = new URLSearchParams(location.hash.split('?')[1]).get('token')
  history.replaceState(null, '', '/#/local')
  const LocalApp = lazy(() => import('./local/LocalApp'))
  root.render(<Suspense fallback={<Loading/>}><LocalApp bearer={bearer}/></Suspense>)
} else {
  root.render(<App/>)
}
