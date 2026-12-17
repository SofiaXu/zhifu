import { expect, test } from '@playwright/test'
import { readFileSync } from 'node:fs'

// Account and approved-recipe interactions only. A separate test:local run
// exercises the real CLI, loopback transport and an isolated offline vault.
test('local cache, explicit grants and approved recipe confirmation', async ({ page }, info) => {
  const token = 'a'.repeat(64)
  const html = readFileSync('dist/index.html', 'utf8').replace('<head>', '<head><meta name="zhifu-mode" content="local">')
  const requests: Record<string, unknown>[] = []
  const errors: string[] = []
  const project = '线性代数'
  const name = 'blocked-matrix'
  let hours = 0
  let granted = false
  let ran = false
  page.on('pageerror', err => errors.push(err.message))
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== 'http://127.0.0.1:18301') return route.abort()
    if (url.pathname === '/') return route.fulfill({ body: html, contentType: 'text/html; charset=utf-8' })
    if (url.pathname.startsWith('/assets/') || url.pathname === '/seal.svg') return route.continue()
    if (url.pathname !== '/local/v1' || req.method() !== 'POST' || req.headers().authorization !== 'Bearer ' + token) {
      errors.push('unexpected request')
      return route.abort()
    }
    const body = req.postDataJSON()
    requests.push(body)
    const send = (json: unknown) => route.fulfill({ json })
    switch (body.op) {
      case 'recall': return send({ items: [], total: 0, warnings: [] })
      case 'exchange': return send({
        logged_in: true, account_matches: true, projects: granted ? [{ project, cursor: 0 }] : [],
        cache: { requested_hours: hours, effective_hours: Math.min(12, hours), entries: hours ? 6 : 0, expires_at: hours ? 1800000000 : null },
      })
      case 'cache': hours = body.hours; return send({})
      case 'grant': granted = body.allow; return send({})
      case 'imports': return send({ projects: [{ project, state: 'active' }] })
      case 'research': return send({ records: [] })
      case 'recipes': return send({
        recipes: [{ name, project, image: 'benchmark:1', command: ['bench', 'matrix'], minutes: 5, inputs: 2, digest: token, image_id: 'sha256:' + token }],
        runs: ran ? [{ id: 'b'.repeat(64), name, status: 'passed', observed: '2026-10-12T01:20:00Z', summary: '基准通过' }] : [],
      })
      case 'reproduce': ran = true; return send({ status: 'passed' })
      default: errors.push('unexpected operation'); return route.abort()
    }
  })
  await page.goto('/#/local?token=' + token)
  await expect(page.getByText('没有匹配的知识')).toBeVisible()
  expect(requests[0]).toEqual({ op: 'recall', query: '', local_only: false })
  await page.getByRole('link', { name: '权限与缓存' }).click()
  const cache = page.getByLabel('允许在本机保存团队索引')
  await cache.check()
  await page.getByLabel(/申请离线时长/).fill('36')
  await page.getByText('保存并刷新索引').click()
  await expect(page.getByText('12 小时')).toBeVisible()
  await page.getByText('授权摘要同步').click()
  expect(granted).toBe(false)
  await page.getByText('确认授权').click()
  await expect(page.getByText('已授权 · 上次游标 0')).toBeVisible()
  await page.screenshot({ path: info.outputPath('local-permissions.png'), animations: 'disabled' })
  await page.getByText('撤销同步').click()
  await page.getByText('确认撤销').click()
  await expect(page.getByText('未授权', { exact: true })).toBeVisible()
  await cache.uncheck()
  await page.getByText('关闭并清除缓存').click()
  await expect(page.getByText('无有效缓存')).toBeVisible()
  await page.getByRole('link', { name: '实验复现' }).click()
  await page.getByText('运行配方', { exact: true }).click()
  expect(ran).toBe(false)
  await expect(page.getByRole('dialog')).toContainText('断网容器')
  await page.getByText('确认运行').click()
  await expect(page.getByText(/基准通过/)).toBeVisible()
  expect(requests.filter(r => ['reproduce', 'cache', 'grant'].includes(String(r.op)))).toEqual([
    { op: 'cache', hours: 36 }, { op: 'grant', project, allow: true }, { op: 'grant', project, allow: false },
    { op: 'cache', hours: 0 }, { op: 'reproduce', name },
  ])
  await page.reload()
  await expect(page.getByText('本地工作台未连接')).toBeVisible()
  expect(errors).toEqual([])
})
