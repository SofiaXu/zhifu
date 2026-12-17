import { useState } from 'react'
import { ArrowRight, Eye, EyeOff } from 'lucide-react'
import { client, useTask } from './api'
import { ErrorText, Landscape, Logo } from './ui'
import type { Session } from './types'

export function Auth({ onLogin, notice }: { onLogin: (session: Session) => void; notice: string }) {
  const [register, setRegister] = useState(false)
  const [show, setShow] = useState(false)
  const task = useTask()

  return <main className="auth">
    <section className="auth-art">
      <Logo/>
      <div className="auth-caption">
        <p className="eyebrow">RESEARCH LIBRARY</p>
        <h1>研究手记，<br/>有迹可循。</h1>
        <p>从最初的猜想到最后一次验证，<br/>把论文、推导与实验留在同一处。</p>
      </div>
      <Landscape/>
    </section>
    <section className="auth-panel">
      <div className="auth-box">
        <Logo/>
        <h2>{register ? '加入知识库' : '登录知府'}</h2>
        <p className="subtle">{register ? '使用管理员发放的一次性邀请码注册。' : '访问你的私人笔记与团队知识。'}</p>
        <form key={String(register)} className="stack" method="post" onSubmit={event => {
          event.preventDefault()
          const data = new FormData(event.currentTarget)
          void task.run(async () => {
            const session = await client().post<Session>(register ? '/auth/register' : '/auth/login', {
              username: String(data.get('username')).trim(),
              password: data.get('password'),
              ...(register && { invite: String(data.get('invite')).trim() }),
            })
            onLogin(session)
          })
        }}>
          {register && <label>邀请码<input name="invite" placeholder="填写收到的邀请码" required autoComplete="off"/></label>}
          <label>用户名<input name="username" required minLength={2} maxLength={64} autoComplete="username" placeholder="输入用户名"/></label>
          <label>密码<span className="password">
            <input name="password" required type={show ? 'text' : 'password'} minLength={register ? 12 : 1} autoComplete={register ? 'new-password' : 'current-password'} placeholder={register ? '至少 12 个字符' : '输入登录密码'}/>
            <button type="button" className="icon-btn" aria-label={show ? '隐藏密码' : '显示密码'} onClick={() => setShow(!show)}>{show ? <EyeOff size={18}/> : <Eye size={18}/>}</button>
          </span></label>
          <ErrorText error={task.error || notice}/>
          <button className="primary wide" disabled={task.pending}>{task.pending ? '正在连接…' : register ? '注册并登录' : '登录'}<ArrowRight size={18}/></button>
        </form>
        <footer>{register ? '已有账号？' : '已收到邀请？'}<button className="text-btn" disabled={task.pending} onClick={() => {
          setRegister(!register); setShow(false); task.clear()
        }}>{register ? '返回登录' : '使用邀请码注册'}</button></footer>
      </div>
    </section>
  </main>
}
