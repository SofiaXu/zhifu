import { expect, test, type Page, type TestInfo } from '@playwright/test'

const stamp = '2026-10-12T01:20:00Z'
const member = { id: 'member', username: '林青', created_at: stamp, role: 'member', quota_bytes: 1073741824, usage_bytes: 760123, disabled: false }
const admin = { ...member, id: 'admin', username: '明川', role: 'admin' }
const note = {
  id: 'note', title: '分块矩阵乘法的缓存优化', project: '线性代数', kind: 'knowledge', status: '实验支持',
  body: [
    '对比朴素实现与不同分块大小下的内存访问模式。以下结果仅适用于本轮基准中的数据规模与硬件。',
    '## 访存开销',
    '设矩阵边长为 $n$，块边长为 $b$。每轮参与计算的三个方块需要同时保留在缓存中。',
    '$$\n3b^2 \\cdot 8 \\leq C_{L1}\n$$',
    '## 测试记录',
    '| 块大小 | 平均耗时 | 观察结果 |\n| --- | --- | --- |\n| 64 | 182 ms | 缓存竞争明显 |\n| 32 | 128 ms | 本组最快 |',
    '```python\nfor k in range(0, n, b):\n    accumulate_block(k, b)\n```',
    '<script>window.unsafe = 1</script>\n\n![像素](https://example.invalid/pixel) [危险](javascript:confirm(1))',
    '$\\href{javascript:alert(1)}{evil}$',
  ].join('\n\n'),
  tags: ['矩阵乘法', '性能分析', '缓存'], aliases: [], links: [{ target: 'draft', rel: 'derived_from' }],
  attachments: [{ name: '记录.txt', sha256: 'abc', size: 7 }, { name: '未上传.txt', sha256: 'missing', size: 8 }],
  updated: stamp, deleted: false,
}
const items = [
  { revision: 7, created_at: stamp, note },
  ...[
    ['关于收敛速度的一则猜想', '将步长改为分段常数，边界条件下尚缺少最后一个不等式。', '假设'],
    ['向量化实现与朴素基准的差异', '初次对比没有出现预期提速。复查汇编后发现自动向量化已经启用。', '已否定'],
    ['论文研读 · 分层采样', '记录第二节的采样过程与算法假设，保留原文对方差的约束。', '待验证'],
    ['稀疏矩阵存储格式对照', '按行压缩和分块压缩的空间开销、适用场景，以及两组失败案例。', '实验支持'],
  ].map(([title, body, status], i) => ({
    revision: 6 - i, created_at: stamp,
    note: { ...note, title, body, status, id: i === 0 ? 'draft' : 'other' + i, links: [], attachments: [] },
  })),
]
const previous = { ...items[0], revision: 1, note: { ...note, body: '旧测试条件' } }
const entry = { id: 'public', title: '团队实验结论', body: '边界条件来源于实验 12。', status: '实验支持', tags: ['基准'],
  revision: 2, updated_at: stamp, sources: [{ submission_id: 'source', title: '实验 12', source: '实验记录' }], related: [] }
const job = { id: 'job', title: '新的实验', source: '实验 2', status: 'queued', attempts: 0, updated_at: stamp }
const config = { model: 'deepseek-flash', configured: true, daily_tokens: 200000, concurrency: 2, review_days: 0, paused: false, offline_hours: 24 }
const stats = { users: 2, entries: 5, queued: 1, running: 0, failed: 0, tokens_today: 56040, storage_bytes: 20345678, private_bytes: 809856, db_ok: true }

async function mock(page: Page, user = admin) {
  const requests: { path: string; body: Record<string, unknown> }[] = []
  const unknown: string[] = []
  const currentJob = { ...job }
  const settings = { ...config }
  const account = { ...member }
  const errors: string[] = []
  page.on('pageerror', e => errors.push(e.message))
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== 'http://127.0.0.1:18301') {
      // Block every off-origin request, including browser extensions. Flag our
      // probe separately to verify that Markdown cannot load external images.
      if (url.hostname === 'example.invalid') unknown.push('remote Markdown image')
      return route.abort()
    }
    if (!url.pathname.startsWith('/api/v1/')) return route.continue()
    const path = url.pathname.slice(7)
    const body = req.postDataJSON() || {}
    const respond = (json: unknown, status = 200) => route.fulfill({ json, status })
    requests.push({ path, body })
    if (path === '/auth/login' || path === '/auth/register') return respond({ user, token: 'mock-session' })
    if (req.headers().authorization !== 'Bearer mock-session') return respond({ error: 'unauthorized' }, 401)
    if (path === '/auth/logout' || path === '/health') return respond({ ok: true })
    if (path === '/me') return respond(user)
    if (path === '/private/notes') {
      const q = url.searchParams.get('q') || ''
      const filtered = items.filter(item => item.note.title.includes(q))
      return respond({ items: filtered, total: filtered.length })
    }
    if (path === '/private/notes/note/history') return respond({ items: [items[0], previous], total: 2 })
    if (path === '/private/notes/note/history/1') return respond(previous)
    if (path === '/private/objects/abc') return route.fulfill({ body: 'preview' })
    if (path === '/private/objects/missing') return respond({ error: 'missing' }, 404)
    if (path.startsWith('/private/notes/')) return respond(items.find(item => item.note.id === path.split('/').pop()))
    if (path === '/team/entries') return respond([entry])
    if (path === '/team/entries/public') return respond({ ...entry, history: [entry, { ...entry, revision: 1, body: '历史结论' }] })
    if (path === '/team/sources/source') return respond({ ...entry, source: '论文原文', created_at: stamp, body: '原始数据' })
    if (path === '/team/ask') return respond({ answer: '有一份已发布的研究。', citations: [{ ...entry, excerpt: entry.body }], fallback: true })
    if (path === '/team/submissions') return respond(req.method() === 'GET' ? [currentJob] : currentJob)
    if (path === '/admin/jobs') return respond([{ ...currentJob, username: user.username }])
    if (path === '/admin/users') return respond([admin, account])
    if (path === '/admin/users/member') return respond(Object.assign(account, body))
    if (path === '/admin/settings') return respond(Object.assign(settings, body))
    if (path === '/admin/stats') return respond(stats)
    if (path === '/admin/invites') return respond({ invite: 'one-time-invite', expires_at: stamp })
    if (path === '/admin/audit') return respond([{ id: 1, actor: 'system', action: 'job.retry', target: 'job', created_at: stamp }])
    if (path === '/admin/jobs/job/cancel') { currentJob.status = 'cancelled'; return respond({ ok: true }) }
    if (path === '/admin/jobs/job/retry') { currentJob.status = 'queued'; return respond({ ok: true }) }
    if (path === '/team/submissions/job/withdraw') { currentJob.status = 'withdrawn'; return respond({ ok: true }) }
    if (path === '/admin/entries/public/rollback' || path === '/admin/users/member/revoke') return respond({ ok: true })
    unknown.push(path)
    return respond({ error: 'unknown' }, 404)
  })
  await page.goto('/')
  return { requests, check() { expect(unknown).toEqual([]); expect(errors).toEqual([]) } }
}

async function shot(page: Page, testInfo: TestInfo, name: string) {
  await page.screenshot({ path: testInfo.outputPath(name + '.png'), animations: 'disabled' })
}

async function enter(page: Page, register = false) {
  if (register) {
    await page.getByText('使用邀请码注册').click()
    await page.getByLabel('邀请码').fill('one-time-invite')
  }
  await page.getByLabel('用户名').fill('researcher')
  await page.locator('input[name=password]').fill('temporary-password')
  await page.getByRole('button', { name: register ? '注册并登录' : '登录', exact: true }).click()
  await expect(page.getByRole('heading', { name: '私人知识' })).toBeVisible()
}

test('private reading, text search, history, attachments and untrusted Markdown', async ({ page }, info) => {
  const api = await mock(page)
  await shot(page, info, 'auth')
  await enter(page)
  await expect(page.locator('.katex-display')).toBeVisible()
  await expect(page.locator('pre code')).toContainText('accumulate_block')
  await expect(page.locator('.code-label')).toContainText('python')
  await expect(page.getByRole('button', { name: '复制代码' })).toBeVisible()
  await expect(page.locator('.prose script, .prose img, .prose a[href*="javascript:"]')).toHaveCount(0)
  await shot(page, info, 'private')
  await page.getByRole('button', { name: '附件 2' }).click()
  await page.getByText('记录.txt').click()
  await expect(page.getByText('preview')).toBeVisible()
  await page.keyboard.press('Escape')
  await page.getByText('未上传.txt').click()
  await expect(page.getByRole('alert')).toContainText('原设备')
  await page.keyboard.press('Escape')
  await page.getByText('历史版本').click()
  await page.getByText('v1', { exact: true }).click()
  await expect(page.getByText('旧测试条件')).toBeVisible()
  await page.getByLabel('全文搜索').fill('稀疏')
  await expect(page.locator('.catalog-item')).toHaveCount(1)
  await expect(page.locator('.paper h1')).toContainText('稀疏矩阵')
  expect(api.requests.every(r => !r.path.startsWith('/team/'))).toBe(true)
  api.check()
})

test('cited answers, evidence, correction and moderator rollback', async ({ page }, info) => {
  const api = await mock(page)
  await enter(page)
  await page.getByText('团队问答').click()
  await page.getByLabel('问题').fill('实验结果如何？')
  await page.getByRole('button', { name: '提问' }).click()
  await expect(page.getByText(/本次使用检索结果/)).toBeVisible()
  await shot(page, info, 'answer')
  expect(api.requests.find(r => r.path === '/team/ask')?.body).toEqual({ question: '实验结果如何？' })
  await page.locator('.answer a.record').click()
  await expect(page).toHaveURL(/team\/public\/2$/)
  await page.getByText(/来源与关联/).click()
  await page.getByText('实验 12', { exact: true }).click()
  await expect(page.getByText('原始数据')).toBeVisible()
  await page.keyboard.press('Escape')
  await page.getByText('历史版本').click()
  await page.getByText('v1', { exact: true }).click()
  await page.getByText('回滚到此版').click()
  await page.getByText('确认回滚').click()
  await expect(page.getByText('已追加回滚版本')).toBeVisible()
  expect(api.requests.find(r => r.path.endsWith('/rollback'))?.body).toEqual({ revision: 1 })
  await page.getByText('提交纠错').click()
  await page.getByLabel('标题').fill('更正')
  await page.getByLabel('来源说明').fill('实验 3')
  await page.getByLabel('更正内容与证据').fill('修正适用边界。')
  await page.getByText('提交并整理').click()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  expect(api.requests.find(r => r.body.client_id)?.body).toMatchObject({ corrects: 'public', body: '修正适用边界。' })
  await page.getByText('撤回', { exact: true }).click()
  await page.getByText('确认撤回投稿').click()
  await expect(page.getByText('已撤回')).toBeVisible()
  api.check()
})

test('admin controls and queue management', async ({ page }, info) => {
  const api = await mock(page)
  await enter(page)
  await page.getByText('管理面板').click()
  await expect(page.getByText('数据库连接正常')).toBeVisible()
  await shot(page, info, 'admin')
  await page.getByText('成员管理').click()
  await page.getByText('邀请成员').click()
  await expect(page.getByText('one-time-invite')).toBeVisible()
  await page.keyboard.press('Escape')
  await page.getByRole('button', { name: '管理 林青' }).click()
  await page.getByLabel('私人存储配额').fill('256')
  await page.getByLabel('停用账号').check()
  await page.getByText('保存更改').click()
  await expect(page.getByText('停用', { exact: true })).toBeVisible()
  expect(api.requests.find(r => r.path === '/admin/users/member')?.body).toEqual({ quota_bytes: 268435456, disabled: true })
  await page.getByRole('button', { name: '管理 林青' }).click()
  await page.getByText('撤销全部令牌').click()
  await page.getByText('确认撤销').click()
  await page.getByText('整理队列').click()
  await page.getByText('暂停队列').click()
  await expect(page.getByText('恢复队列')).toBeVisible()
  await page.getByText('取消任务', { exact: true }).click()
  await page.getByText('确认取消任务').click()
  await page.getByRole('button', { name: '重试', exact: true }).click()
  await page.getByText('确认重试').click()
  await expect(page.locator('.job .badge')).toHaveText('排队中')
  await page.getByText('模型设置').click()
  await page.getByLabel('并发任务数').fill('7')
  await page.getByLabel('团队索引最长离线时间').fill('0')
  await page.getByText('保存设置').click()
  await expect(page.getByText('已保存模型设置')).toBeVisible()
  expect(api.requests.find(r => r.path === '/admin/settings' && r.body.concurrency)?.body).toEqual({ concurrency: 7, offline_hours: 0 })
  await page.getByText('操作审计').click()
  await expect(page.getByText('job.retry')).toBeVisible()
  await page.getByText('存储与恢复').click()
  await expect(page.getByText(/服务健康检查/)).toBeVisible()
  api.check()
})

test('mobile navigation, invite, member guard and session expiry', async ({ page }, info) => {
  await page.setViewportSize({ width: 390, height: 844 })
  const api = await mock(page, member)
  await shot(page, info, 'mobile-auth')
  await enter(page, true)
  await page.locator('.catalog-item').first().click()
  await expect(page.locator('.katex-display')).toBeVisible()
  await shot(page, info, 'mobile-reading')
  await page.getByText('返回', { exact: true }).click()
  await page.getByRole('button', { name: '展开菜单' }).click()
  await expect(page.getByRole('link', { name: '管理面板' })).toHaveCount(0)
  await page.getByText('团队知识', { exact: true }).click()
  await page.locator('.catalog-item').first().click()
  await expect(page.locator('.paper h1')).toContainText(entry.title)
  await page.goto('/#/admin')
  await expect(page.getByRole('alert')).toContainText('管理员')
  expect(api.requests.every(r => !r.path.startsWith('/admin/'))).toBe(true)
  await page.route('**/api/v1/me', route => route.fulfill({ status: 401, json: { error: 'expired' } }))
  await page.reload()
  await expect(page.getByRole('alert')).toContainText('登录已过期')
  api.check()
})
