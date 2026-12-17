export interface User {
  id: string
  username: string
  role: 'admin' | 'member'
  disabled: boolean
  quota_bytes: number
  usage_bytes: number
  created_at: string
}

export interface Session {
  token: string
  user: User
}

export interface Attachment {
  name: string
  sha256: string
  size: number
}

export interface Revision {
  revision: number
  created_at: string
  note: {
    id: string
    title: string
    body: string
    project: string
    kind: string
    aliases: string[]
    status: string
    tags: string[]
    links: { rel: string; target: string }[]
    attachments: Attachment[]
    updated: string
    deleted: boolean
  }
}

export interface Page<T> {
  items: T[]
  total: number
}

export interface Entry {
  id: string
  title: string
  body: string
  status: string
  tags: string[]
  revision: number
  updated_at: string
  sources: { submission_id: string; title: string; source: string }[]
  related: string[]
}

export interface TeamEntry extends Entry {
  history: Entry[]
}

export interface Submission {
  id: string
  title: string
  source: string
  status: 'queued' | 'running' | 'retrying' | 'published' | 'failed' | 'cancelled' | 'withdrawn'
  entry_id: string | null
  created_at: string
  updated_at: string
  attempts: number
  error: string | null
}

export interface Evidence {
  id: string
  title: string
  body: string
  source: string
  created_at: string
}

export interface Reply {
  answer: string
  citations: { id: string; title: string; revision: number; excerpt: string }[]
  fallback: boolean
}

export interface Settings {
  model: string
  paused: boolean
  concurrency: number
  daily_tokens: number
  offline_hours: number
  review_days: number
  configured: boolean
}

export interface Stats {
  users: number
  entries: number
  queued: number
  running: number
  failed: number
  tokens_today: number
  storage_bytes: number
  private_bytes: number
  db_ok: boolean
}

export interface Audit {
  id: string
  actor: string
  action: string
  target: string
  created_at: string
}

export type Scope = 'private' | 'team'
export type Section = Scope | 'ask' | 'submissions' | 'admin' | 'account'
