import { useCallback, useEffect, useMemo, useState } from 'react'
import {
  BookOpenText, Boxes, Clock4, Database, FlaskConical, KeyRound, Laptop, Menu, Network,
  Power, ShieldCheck, X,
} from 'lucide-react'
import { useTask } from '../api'
import { Dialog, ErrorText, Landscape, Logo } from '../ui'
import { LocalContext, session } from './session'
import { Find } from './Find'
import { Explore } from './Explore'
import { Imports } from './Imports'
import { Permissions, Recipes } from './Manage'
import './local.css'

const pages = {
  local: ['统一检索', BookOpenText], graph: ['关联图谱', Network],
  timeline: ['研究时间线', Clock4], imports: ['历史资料', Database],
  recipes: ['实验复现', FlaskConical], permissions: ['权限与缓存', KeyRound],
} as const
type Page = keyof typeof pages

function parse() {
  const [, page, id] = location.hash.split('/')
  return {
    page: (Object.hasOwn(pages, page) ? page : 'local') as Page,
    id: id && /^[a-f0-9-]{32,64}$/.test(id) ? id : '',
  }
}

export default function LocalApp({ bearer }: { bearer: string | null }) {
  const [closed, close] = useState(!bearer || !/^[a-f0-9]{64}$/.test(bearer))
  const [confirm, ask] = useState(false)
  const [route, setRoute] = useState(parse)
  const [menu, show] = useState(false)
  const [toast, setToast] = useState('')
  const notify = useCallback((text: string) => setToast(text), [])
  const api = useMemo(() => session(bearer || '', () => close(true)), [bearer])
  const task = useTask()
  const { page, id } = route
  useEffect(() => {
    const navigate = () => { setRoute(parse()); show(false); setToast('') }
    const key = (e: KeyboardEvent) => { if (e.key === 'Escape') show(false) }
    window.addEventListener('hashchange', navigate)
    window.addEventListener('keydown', key)
    return () => {
      window.removeEventListener('hashchange', navigate)
      window.removeEventListener('keydown', key)
    }
  }, [])
  useEffect(() => { document.title = (closed ? '本地会话' : pages[page][0]) + ' · 知府' }, [page, closed])
  useEffect(() => {
    if (!toast) return
    const timer = setTimeout(() => setToast(''), 3500)
    return () => clearTimeout(timer)
  }, [toast])

  function nav(to: Page) {
    const [label, Icon] = pages[to]
    return <a href={'#/' + to} aria-current={page === to ? 'page' : undefined} onClick={() => show(false)}><Icon size={18}/>{label}</a>
  }
  if (closed) return <main className="local-closed">
    <Logo/><section><Landscape/><h1>本地工作台未连接</h1>
      <p>请使用终端中的完整临时链接打开工作台。服务已停止时，在本机重新运行 <code>zhifu serve</code>。</p>
      <p className="subtle">链接仅供本人使用，请勿转发。</p></section>
  </main>

  return <LocalContext.Provider value={{ api, notify }}>
    <div className="workspace local">
      <header className="mobile-bar"><a href="#/local"><Logo/></a>
        <span><Laptop size={14}/> 本机</span>
        <button className="icon-btn" aria-label="展开菜单" aria-expanded={menu} onClick={() => show(true)}><Menu size={21}/></button>
      </header>
      {menu && <button className="scrim" onClick={() => show(false)} aria-label="收起菜单"/>}
      <aside className={'rail' + (menu ? ' open' : '')}>
        <div className="rail-brand"><a href="#/local" onClick={() => show(false)}><Logo/></a>
          <button className="icon-btn mobile-only" onClick={() => show(false)} aria-label="关闭菜单"><X size={20}/></button>
        </div>
        <nav aria-label="本机工作区">
          <div className="nav-label">研究库</div>
          {nav('local')}{nav('graph')}{nav('timeline')}
          <div className="nav-label">管理</div>
          {nav('imports')}{nav('recipes')}{nav('permissions')}
        </nav>
        <div className="rail-tail">
          <div className="local-machine"><Laptop size={18}/><div>本地工作台<small><ShieldCheck size={12}/>限本机会话</small></div></div>
          <button className="contribute" onClick={() => ask(true)}><Power size={15}/>断开并停止服务</button>
        </div>
      </aside>
      <div className="content" key={page}>
        {page === 'local' && <Find/>}
        {(page === 'timeline' || page === 'graph') && <Explore mode={page} id={id}/>}
        {page === 'imports' && <Imports/>}
        {page === 'recipes' && <Recipes/>}
        {page === 'permissions' && <Permissions/>}
      </div>
      {toast && <div className="toast" role="status">{toast}</div>}
      {confirm && <Dialog title="停止本地工作台" close={() => ask(false)} busy={task.pending}>
        <p className="row"><Boxes size={18}/>所有使用此链接的窗口都将断开。已启动的任务会继续完成。</p>
        <ErrorText error={task.error}/>
        <div className="actions">
          <button className="secondary" disabled={task.pending} onClick={() => ask(false)}>返回</button>
          <button className="primary destructive" disabled={task.pending} onClick={() => task.run(async () => {
            await api.call({ op: 'stop' }); close(true)
          })}>确认停止</button>
        </div>
      </Dialog>}
    </div>
  </LocalContext.Provider>
}
