import { expect, test } from '@playwright/test'
import { execFileSync, spawn } from 'node:child_process'
import { cpSync, mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { basename, join, resolve, sep } from 'node:path'
import { createInterface } from 'node:readline'
import { request } from 'node:http'
import { once } from 'node:events'

test('isolated local CLI, same-origin API and desktop/mobile research tools', async ({ page }, info) => {
  page.setDefaultTimeout(7000)
  const dir = resolve(info.outputPath('isolated-cli'))
  const data = join(dir, 'home')
  const source = join(dir, 'project')
  const program = process.platform === 'win32' ? 'zhifu.exe' : 'zhifu'
  const exe = join(dir, program)
  mkdirSync(source, { recursive: true })
  cpSync(resolve('../target/debug', program), exe)
  cpSync(resolve('dist'), join(dir, 'zhifu-web'), { recursive: true })
  const env = { ...process.env, ZHIFU_HOME: data }
  const cli = (args: string[], input = '') => JSON.parse(execFileSync(exe, ['--home', data, ...args], {
    encoding: 'utf8', windowsHide: true, cwd: dir, input, env,
  }))
  cli(['init'])
  const project = '数值实验'
  const file = join(source, 'result.txt')
  writeFileSync(file, '分块访问逐轮耗时，记录十次预热和三轮基准。')
  writeFileSync(join(source, 'algorithm.md'), '比较朴素与分块实现，保留初次失败的测量数据。')
  cli(['capture', '--project', project, '--title', '本机基准笔记', '--attach', file], '基准代码的时间复杂度为 $O(n^3)$。')
  cli(['imports', 'allow', '--project', project, '--path', source])
  function record(kind: string, title: string, status: string, summary: string, day: number, target?: string, rel = '依赖') {
    const observed = '2026-10-0' + day + 'T08:00:00Z'
    const payload = { kind, project, title, status, summary, observed, links: target ? [{ target, rel }] : [],
      conditions: '固定矩阵规模 2048 × 2048', run: 'run-' + day, params: { seed: '42' }, tags: ['缓存', '矩阵乘法'] }
    return cli(['research', 'add'], JSON.stringify(payload)).id as string
  }
  const paper = record('evidence', '分块矩阵乘法与局部性', '待验证', '论文提出在缓存中同时保留三个矩阵块。', 1)
  const a = record('experiment', '首次分块未能提速', '失败', '64 阶分块触发缓存竞争。', 2, paper)
  const b = record('experiment', '调整数据布局后仍无改善', '失败', '额外的转置成本抵消了收益。', 3, a, '改进')
  const c = record('experiment', '较小分块下的基准实验', '实验支持', '减小分块后用时下降，需复核测量基准。', 4, b, '改进')
  record('claim', '特定条件下的提速结论', '实验支持', '当前基准提示，在本组条件下小分块用时更短。', 5, c, '依据')
  record('evidence', '计时边界存在偏差', '争议', '旧基准没有计入全部初始化开销，需重新测量。', 6, c, '纠正')
  const runner = spawn(exe, ['--home', data, 'serve'], { cwd: dir, env, windowsHide: true, stdio: ['ignore', 'pipe', 'ignore'] })
  const stopped = once(runner, 'exit')
  const reader = createInterface({ input: runner.stdout })
  try {
    const first = await Promise.race([once(reader, 'line'), stopped.then(() => { throw new Error('server exited before startup') })])
    const address = new URL(JSON.parse(first[0]).url)
    const auth = address.hash.split('token=')[1]
    const base = address.origin
    expect(address.hostname).toBe('127.0.0.1')
    expect(auth?.length).toBe(64)
    const call = async (payload: object, origin: string, token: string) => fetch(base + '/local/v1', {
      method: 'POST', headers: { Origin: origin, Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' }, body: JSON.stringify(payload),
    })
    const index = await fetch(base)
    expect(index.headers.get('cache-control')).toBe('no-store')
    expect((await index.text()).includes(auth)).toBe(false)
    expect((await fetch(base + '/state/format')).status).toBe(404)
    expect((await fetch(base + '/api/v1/admin/users')).status).toBe(404)
    expect((await call({ op: 'imports' }, base, 'wrong')).status).toBe(401)
    expect((await call({ op: 'imports' }, 'https://example.invalid', auth)).status).toBe(403)
    expect((await call({ op: 'imports' }, '', auth)).status).toBe(403)
    expect((await call({ op: 'discover', project, path: '..' }, base, auth)).status).toBe(400)
    expect((await call({ op: 'exec', command: 'echo forbidden' }, base, auth)).status).toBe(400)
    expect((await call({ op: 'reproduce', name: '--help' }, base, auth)).status).toBe(422)
    expect((await call({ op: 'note', id: '../config.toml' }, base, auth)).status).toBe(422)
    expect((await call({ op: 'cache', hours: 169 }, base, auth)).status).toBe(422)
    const wrongHost = await new Promise<number | undefined>((resolveStatus, reject) => {
      const req = request(base, { headers: { Host: 'example.invalid' } }, response => {
        response.resume()
        resolveStatus(response.statusCode)
      })
      req.on('error', reject)
      req.end()
    })
    expect(wrongHost).toBe(403)
    cli(['search', '本机基准笔记']) // serve must not hold an exclusive vault lock.
    const errors: string[] = []
    page.on('pageerror', err => errors.push(err.message))
    await page.route('**/*', route => route.request().url().startsWith(base + '/') ? route.continue() : route.abort())
    await page.goto(address.href).catch(() => { throw new Error('local UI could not load') })
    await expect(page.locator('h1').first()).toHaveText('统一检索')
    expect(page.url().includes(auth)).toBe(false)
    expect(await page.evaluate(() => sessionStorage.length + localStorage.length)).toBe(0)
    const shot = (name: string) => page.screenshot({ path: info.outputPath(name + '.png'), animations: 'disabled' })
    await expect(page.locator('.catalog-item').first()).toBeVisible()
    await expect(page.locator('.katex').first()).toBeVisible()
    await shot('search')
    await page.getByLabel('统一检索关键词').fill('本机基准笔记')
    await page.getByRole('button', { name: '搜索', exact: true }).click()
    await page.locator('.catalog-item').filter({ hasText: '本机基准笔记' }).filter({ hasText: '来源' }).first().click()
    await expect(page.locator('.katex').first()).toBeVisible()
    await page.getByRole('button', { name: '附件 1' }).click()
    await page.getByText('result.txt').click()
    await expect(page.getByRole('dialog')).toContainText('逐轮耗时')
    await page.keyboard.press('Escape')
    await page.getByText('研究时间线', { exact: true }).click()
    await expect(page.locator('.event')).toHaveCount(6)
    await shot('timeline')
    await page.locator('.event').filter({ hasText: '较小分块下的基准实验' }).getByText('查看关联').click()
    await expect(page.locator('.focus b')).toHaveText('较小分块下的基准实验')
    await expect(page.locator('.research-info')).toContainText('待复核')
    await expect(page.locator('button.graph-node')).not.toHaveCount(0)
    await shot('graph')
    await page.locator('button.graph-node').filter({ hasText: '计时边界' }).first().click()
    await expect(page.locator('.focus b')).toHaveText('计时边界存在偏差')
    await page.getByRole('link', { name: '历史资料' }).click()
    await page.getByText('盘点资料').click()
    await expect(page.locator('.candidate')).toHaveCount(2)
    await page.locator('.candidate input').first().check()
    await page.getByText('本轮仅选这些').click()
    await page.getByText('确认选择').click()
    await expect(page.getByText('已跳过', { exact: true })).toBeVisible()
    await page.getByText('调整预算').click()
    await page.getByLabel('条目数').fill('6')
    await page.getByText('保存预算').click()
    await expect(page.getByText(/6 条 ·/)).toBeVisible()
    await page.getByText('宿主授权').click()
    await page.getByLabel('宿主标签').fill('codex')
    await page.getByRole('button', { name: '授权分析' }).click()
    await expect(page.getByText('codex · 仅限本地分析')).toBeVisible()
    await page.getByRole('button', { name: '暂停' }).click()
    await expect(page.getByRole('button', { name: '恢复' })).toBeVisible()
    await page.getByRole('button', { name: '恢复' }).click()
    await expect(page.getByRole('button', { name: '暂停' })).toBeVisible()
    await shot('imports')
    await page.getByRole('link', { name: '实验复现' }).click()
    await expect(page.getByText('尚无运行结果')).toBeVisible()
    await page.getByRole('link', { name: '权限与缓存' }).click()
    await expect(page.getByText(/请先在本机终端登录/)).toBeVisible()
    await page.setViewportSize({ width: 390, height: 844 })
    await page.getByLabel('展开菜单').click()
    await page.getByRole('link', { name: '研究时间线' }).click()
    await expect(page.locator('.event')).toHaveCount(6)
    await shot('mobile-timeline')
    await page.locator('.event').first().getByText('查看详情').click()
    await expect(page.getByRole('dialog')).toContainText('计时边界')
    await page.keyboard.press('Escape')
    await page.getByLabel('展开菜单').click()
    await page.getByText('断开并停止服务').click()
    await page.getByText('确认停止').click()
    await expect(page.getByText('本地工作台未连接')).toBeVisible()
    expect((await stopped)[0]).toBe(0)
    expect(errors).toEqual([])
  } finally {
    reader.close()
    if (runner.exitCode === null) runner.kill()
    await stopped
    if (dir.startsWith(resolve('../artifacts/web-local') + sep) && basename(dir) === 'isolated-cli') {
      rmSync(dir, { recursive: true, force: true, maxRetries: 3 })
    }
  }
})
