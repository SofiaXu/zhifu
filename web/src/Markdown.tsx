import { Children, Component, isValidElement, type ReactNode } from 'react'
import ReactMarkdown from 'react-markdown'
import remarkGfm from 'remark-gfm'
import remarkMath from 'remark-math'
import rehypeKatex from 'rehype-katex'
import 'katex/dist/katex.min.css'
import { Copy } from './ui'

function CodeBox({ children }: { children?: ReactNode }) {
  const first = Children.toArray(children)[0]
  const code = isValidElement<{ className?: string; children?: string }>(first) ? first.props : undefined
  const language = code?.className?.match(/\blanguage-([\w+#.-]{1,24})/)?.[1]
  return <div className="code-box">
    <div className="code-label">
      <span>{language || 'CODE'}</span>
      {typeof code?.children === 'string' && <Copy value={code.children} label="复制代码"/>}
    </div>
    <pre>{children}</pre>
  </div>
}

class ReadBoundary extends Component<{ text: string; children: ReactNode }, { failed: boolean }> {
  state = { failed: false }
  static getDerivedStateFromError() { return { failed: true } }
  render() {
    if (this.state.failed) return <><p>格式解析失败，已切换到原文。</p><Copy value={this.props.text}/><pre>{this.props.text}</pre></>
    return this.props.children
  }
}

export default function Markdown({ text }: { text: string }) {
  return <div className="prose">
    <ReadBoundary key={text} text={text}>
      <ReactMarkdown
        skipHtml
        remarkPlugins={[remarkGfm, remarkMath]}
        rehypePlugins={[[rehypeKatex, { trust: false, maxSize: 20, maxExpand: 300, strict: 'error' }]]}
        components={{
          a: ({ href, children }) => /^https?:\/\//i.test(href || '')
            ? <a href={href} target="_blank" rel="noopener noreferrer nofollow">{children} ↗</a>
            : <span>{children}</span>,
          img: ({ alt }) => <span className="subtle">[图片{alt ? ' · ' + alt : ''}]</span>,
          pre: ({ children }) => <CodeBox>{children}</CodeBox>,
          table: ({ children }) => <div className="table-wrap"><table>{children}</table></div>,
        }}
      >{text}</ReactMarkdown>
    </ReadBoundary>
  </div>
}
