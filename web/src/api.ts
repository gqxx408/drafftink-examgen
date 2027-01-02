/**
 * sharing 服务端 API 客户端。
 *
 * 鉴权：浏览器登录调用 drafftink-id 的 `/api/id/token`（username/password + aud=sharing）
 * 换取短 token；也保留粘贴既有 token 的兜底。401 统一清会话并广播 unauthorized 事件。
 * 稳定错误码沿用后端 E_ITEM_* / E_CONTRACT_*。
 * 类型严格对齐 item-ports DTO（serde camelCase；枚举 snake_case）。
 */

export const TOKEN_KEY = 'drafftink-sharing-token'
export const TOKEN_EXP_KEY = 'drafftink-sharing-token-exp'
export const ACTOR_KEY = 'drafftink-sharing-actor'

export interface ActorScope {
  schoolId: string
  classIds?: string[]
  subjectIds?: string[]
  studentId?: string | null
}

export interface Actor {
  id: string
  role: string
  scope: ActorScope
}

export function getToken(): string {
  return localStorage.getItem(TOKEN_KEY) ?? ''
}
export function setToken(token: string): void {
  localStorage.setItem(TOKEN_KEY, token)
}
/** 记录 token 过期时间（epoch 毫秒）；expiresInSeconds 缺省视为会话级。 */
export function setTokenExpiry(expiresInSeconds?: number): void {
  if (expiresInSeconds && expiresInSeconds > 0) {
    localStorage.setItem(TOKEN_EXP_KEY, String(Date.now() + expiresInSeconds * 1000))
  } else {
    localStorage.removeItem(TOKEN_EXP_KEY)
  }
}
export function getTokenExpiry(): number | null {
  const raw = localStorage.getItem(TOKEN_EXP_KEY)
  const n = raw ? Number(raw) : NaN
  return Number.isFinite(n) ? n : null
}
export function getActor(): Actor | null {
  try {
    const raw = localStorage.getItem(ACTOR_KEY)
    return raw ? (JSON.parse(raw) as Actor) : null
  } catch {
    return null
  }
}
export function setActor(actor: Actor | null): void {
  if (actor) localStorage.setItem(ACTOR_KEY, JSON.stringify(actor))
  else localStorage.removeItem(ACTOR_KEY)
}
export function clearToken(): void {
  localStorage.removeItem(TOKEN_KEY)
  localStorage.removeItem(TOKEN_EXP_KEY)
  localStorage.removeItem(ACTOR_KEY)
}

/** 401 时广播，App 监听后回到登录页（避免循环依赖）。 */
export const UNAUTHORIZED_EVENT = 'sharing:unauthorized'

export class ApiError extends Error {
  constructor(
    public code: string,
    message: string,
    public status: number,
  ) {
    super(message)
  }
}

/**
 * 桌面端与浏览器共用本客户端：
 * - 浏览器（Vite dev）：走相对 /api，由 vite proxy 转发到 gateway。
 * - Tauri 打包后：没有 vite proxy，通过 invoke('server_url') 读取教师配置的
 *   学校服务器地址（如 http://10.0.0.5:8080），拼出完整 URL。
 */
function inTauri(): boolean {
  return '__TAURI_INTERNALS__' in window
}

let serverBase: string | null = null

export async function getServerBase(): Promise<string> {
  if (!inTauri()) return ''
  if (serverBase !== null) return serverBase
  const { invoke } = await import('@tauri-apps/api/core')
  const url = await invoke<string>('server_url')
  serverBase = url.replace(/\/+$/, '')
  return serverBase
}

export async function setServerUrl(url: string): Promise<void> {
  const { invoke } = await import('@tauri-apps/api/core')
  await invoke('set_server_url', { url })
  serverBase = null // 下次请求重新读取
}

async function request<T>(path: string, init?: RequestInit, raw = false): Promise<T> {
  const token = getToken()
  const headers = new Headers(init?.headers)
  if (token) headers.set('Authorization', `Bearer ${token}`)
  if (init?.body) headers.set('Content-Type', 'application/json')
  const base = await getServerBase()
  const url = raw ? `${base}${path}` : `${base}/api${path}`
  const response = await fetch(url, { ...init, headers })
  if (!response.ok) {
    let code = 'E_ITEM_INTERNAL'
    let message = `请求失败（${response.status}）`
    try {
      const body = await response.json()
      code = body?.error?.code ?? code
      message = body?.error?.message ?? message
    } catch {
      // 非 JSON 错误体，保留默认消息
    }
    // token 过期/无效：清会话并通知界面回登录页（登录接口本身的 401 不触发）。
    if (response.status === 401 && !path.startsWith('/id/token')) {
      clearToken()
      window.dispatchEvent(new CustomEvent(UNAUTHORIZED_EVENT))
    }
    throw new ApiError(code, message, response.status)
  }
  return (await response.json()) as T
}

function qs(params: Record<string, string | number | boolean | undefined>): string {
  const p = new URLSearchParams()
  for (const [k, v] of Object.entries(params)) {
    if (v !== undefined && v !== '') p.set(k, String(v))
  }
  const s = p.toString()
  return s ? `?${s}` : ''
}

// ------------------------------------------------------------------ 类型

export type Difficulty = 'easy' | 'medium' | 'hard'
export type ItemType = 'choice' | 'fill' | 'essay' | 'judgment' | 'short_answer'
export type PaperTaskStatus = 'pending' | 'running' | 'completed' | 'cancelled' | 'failed'

export interface Repo {
  repoId: string
  schoolId: string
  name: string
  defaultBranch: string
}

export interface SearchHit {
  stableId: string
  blobHash: string
  stem: string
  knowledgePoints: string[]
  difficulty: Difficulty
  itemType: ItemType
}

export interface OptionEntry {
  id: string
  text: string
}

export interface ItemContent {
  stem: string
  options: OptionEntry[]
  answer: string
  analysis: string
  knowledgePoints: string[]
  difficulty: Difficulty
  itemType: ItemType
  score: number
  source?: string | null
}

export interface ItemDetail {
  stableId: string
  repoId: string
  schoolId: string
  blobHash: string
  content: ItemContent
}

export interface Page<T> {
  total: number
  items: T[]
  offset: number
  limit: number
}

export interface CommitRecord {
  hash: string
  schoolId: string
  repoId: string
  treeHash: string
  parentHashes: string[]
  author: string
  message: string
  createdAt: string
}

export interface KnowledgeQuota {
  path: string
  count: number
}
export interface DifficultyMix {
  easy: number
  medium: number
  hard: number
}
export interface TypeQuota {
  itemType: ItemType
  count: number
}

export interface Blueprint {
  schoolId: string
  repoId: string
  refName: string
  knowledgeQuotas: KnowledgeQuota[]
  difficultyMix: DifficultyMix
  typeQuotas: TypeQuota[]
  totalScore: number
  maxMinutes: number
  exclusions: string[]
  seed: number
}

export interface PlannedItem {
  stableId: string
  blobHash: string
  score: number
  minutes: number
  knowledgePath: string
  difficulty: Difficulty
  itemType: ItemType
  locked: boolean
}

export interface CoverageReport {
  knowledgeHits: Record<string, number>
  difficultyHits: Record<string, number>
  typeHits: Record<string, number>
  totalScore: number
  estimatedMinutes: number
}

export interface PaperPlan {
  items: PlannedItem[]
  coverage: CoverageReport
  seed: number
  fitness: number
}

export interface ExportQuestion {
  stableId: string
  stem: string
  answer: string
  analysis: string
  options: [string, string][]
  score: number
  minutes: number
}

export type PaperEdition = 'student' | 'teacher'

export interface PaperTask {
  taskId: string
  schoolId: string
  status: PaperTaskStatus
  progress: number
  plan: PaperPlan | null
  errorCode: string | null
  createdAt: string
  finishedAt: string | null
}

export interface PaperRecord {
  paperId: string
  schoolId: string
  repoId: string
  commitHash: string
  refName: string
  sid: string
  seed: number
  docHash: string
  objectKey: string
  blueprint: Blueprint
  plan: PaperPlan
  questions: ExportQuestion[]
  createdBy: string
  createdAt: string
}

export interface KnowledgeNode {
  schoolId: string
  nodeId: string
  parentId: string | null
  label: string
  path: string
  textbookTag?: string | null
  sortOrder: number
}

export interface OutboxEvent {
  seq: number
  envelope: {
    eventId: string
    topic: string
    schemaVersion: number
    occurredAt: string
    payload: unknown
  }
  dependsOn: string[]
  ackedAt: string | null
  createdAt: string
}

export interface AuditRecord {
  auditId: string
  schoolId: string
  actor: string
  action: string
  subject: string
  payloadHash: string
  createdAt: string
}

export interface FormulaReview {
  assetId: string
  contentHash: string
  latex: string
  svgRef: string
  sourceMistakeId: string
  reviewedBy: string
}

export interface FormulaAsset {
  assetId: string
  contentHash: string
  latex: string
  svg?: string
  svgRef?: string
  sourceMistakeId: string
  reviewedBy: string
  reviewedAt?: string
}

export interface FormulaSlot {
  slotId: string
  placeholder: string
  sourceImageRef: string
  reviewedAssetId: string | null
}

export type RefineOp =
  | { op: 'lock'; stableId: string; locked: boolean }
  | { op: 'swap'; stableId: string; replacement: string }
  | { op: 'reroll'; stableId: string; seed: number }
  | { op: 'reorder'; order: string[] }
  | { op: 'rescore'; stableId: string; score: number }

// ------------------------------------------------------------------ API

/** CTT 题目统计与派生质量分（P3 由 quickmark 阅卷经 grade.updated 回流）。 */
export interface ItemStatRecord {
  schoolId: string
  stableId: string
  usedCount: number
  minutes: number
  correctRate: number
  discrimination: number
  qualityScore: number
  updatedAt: string
}

export const api = {
  // 服务端把 /health 注册在根路径（网关也由此提供），不在 /api 前缀下。
  health: () =>
    request<{ status: string; service: string; schemaVersion: number }>('/health', undefined, true),

  // 身份：drafftink-id 的 token 签发与 userinfo（网关已合并 /api/id/* 路由）。
  auth: {
    login: (username: string, password: string, audience = 'sharing') =>
      request<{ accessToken: string; tokenType: string; expiresIn: number }>('/id/token', {
        method: 'POST',
        body: JSON.stringify({ username, password, audience }),
      }),
    userinfo: () => request<Actor>('/id/userinfo'),
  },

  candidates: (repoId: string, schoolId: string, refName = 'main') =>
    request<{
      total: number
      refName: string
      byKnowledge: Record<string, number>
      byDifficulty: Record<string, number>
      byType: Record<string, number>
    }>(`/repos/${encodeURIComponent(repoId)}/candidates${qs({ schoolId, refName })}`),

  repos: {
    list: (schoolId: string) => request<Repo[]>(`/repos${qs({ schoolId })}`),
    create: (body: { schoolId: string; repoId: string; name: string; defaultBranch?: string }) =>
      request<Repo>('/repos', { method: 'POST', body: JSON.stringify(body) }),
  },

  items: {
    list: (
      repoId: string,
      schoolId: string,
      opts: { keyword?: string; knowledgePath?: string; difficulty?: Difficulty; itemType?: ItemType; offset?: number; limit?: number } = {},
    ) =>
      request<Page<SearchHit>>(
        `/repos/${encodeURIComponent(repoId)}/items${qs({ schoolId, ...opts })}`,
      ),
    // 完整题目详情（含选项/答案/解析），检索接口只返回 L2 字段。
    detail: (stableId: string, schoolId: string, repoId: string) =>
      request<ItemDetail>(`/items/${encodeURIComponent(stableId)}${qs({ schoolId, repoId })}`),
    // 单题新增/编辑；省略 stableId 时由服务端生成。
    put: (
      repoId: string,
      body: { schoolId: string; branch: string; stableId?: string; content: ItemContent; message?: string },
    ) =>
      request<{ stableId: string; repoId: string; branch: string; content: ItemContent; commitHash: string }>(
        `/repos/${encodeURIComponent(repoId)}/items`,
        { method: 'POST', body: JSON.stringify(body) },
      ),
    // 批量录题，单次 commit（上限 500）。
    import: (
      repoId: string,
      body: { schoolId: string; branch: string; items: { stableId?: string; content: ItemContent }[]; message?: string },
    ) =>
      request<{ imported: number; stableIds: string[]; commitHash: string }>(
        `/repos/${encodeURIComponent(repoId)}/items/import`,
        { method: 'POST', body: JSON.stringify(body) },
      ),
  },

  commits: {
    list: (repoId: string, schoolId: string, limit = 50) =>
      request<CommitRecord[]>(
        `/repos/${encodeURIComponent(repoId)}/commits${qs({ schoolId, limit })}`,
      ),
  },

  papers: {
    generate: (body: { blueprint: Blueprint; locked?: string[] }) =>
      request<PaperTask>('/papers/generate', { method: 'POST', body: JSON.stringify(body) }),
    task: (taskId: string, schoolId: string) =>
      request<PaperTask>(`/papers/tasks/${encodeURIComponent(taskId)}${qs({ schoolId })}`),
    cancel: (taskId: string, schoolId: string) =>
      request<{ taskId: string; firstCancel: boolean }>(
        `/papers/tasks/${encodeURIComponent(taskId)}/cancel`,
        { method: 'POST', body: JSON.stringify({ schoolId }) },
      ),
    // 蓝图缺口诊断（不写库）。
    diagnose: (blueprint: Blueprint) =>
      request<{ reasons: string[] }>('/papers/diagnose', {
        method: 'POST',
        body: JSON.stringify(blueprint),
      }),
    // 发布前预览完整卷面题干与选项（不写库）。
    preview: (blueprint: Blueprint, plan: PaperPlan) =>
      request<{ questions: ExportQuestion[]; plan: PaperPlan }>('/papers/preview', {
        method: 'POST',
        body: JSON.stringify({ blueprint, plan }),
      }),
    refine: (body: { blueprint: Blueprint; plan: PaperPlan; op: RefineOp }) =>
      request<PaperPlan>('/papers/refine', { method: 'POST', body: JSON.stringify(body) }),
    publish: (body: { schoolId: string; blueprint: Blueprint; plan: PaperPlan; commitHash: string }) =>
      request<PaperRecord>('/papers', { method: 'POST', body: JSON.stringify(body) }),
    exportUrl: async (paperId: string, schoolId: string, edition: PaperEdition = 'student') => {
      const base = await getServerBase()
      return `${base}/api/papers/${encodeURIComponent(paperId)}/export${qs({ schoolId, edition })}`
    },
    snapshotUrl: async (paperId: string, schoolId: string) => {
      const base = await getServerBase()
      return `${base}/api/papers/${encodeURIComponent(paperId)}/export${qs({ schoolId, format: 'snapshot' })}`
    },
    // 试卷卡深链：只接受 capability token（不是 access token），按引用取内容。
    byRef: (paperId: string, commit: string, sid: string) =>
      request<PaperRecord>(`/papers/by-ref${qs({ paperId, commit, sid })}`),
    // 代理 drafftink-id 签发卡券；audience 默认 sharing。
    capability: (body: { schoolId: string; paperId: string; audience?: string; permission?: string; ttlSeconds?: number }) =>
      request<{ capabilityToken: string; jti: string; paperId: string; audience: string; expiresAt: string }>(
        '/capabilities', { method: 'POST', body: JSON.stringify(body) },
      ),
  },

  formula: {
    normalize: (latex: string) =>
      request<{ latex: string }>('/formula/normalize', {
        method: 'POST',
        body: JSON.stringify({ latex }),
      }),
    evaluate: (expectedLatex: string, predictedLatex: string) =>
      request<{
        expected: string
        predicted: string
        exactMatch: boolean
        editDistance: number
        tier: 'auto_filled' | 'needs_review' | 'empty'
      }>('/formula/evaluate', {
        method: 'POST',
        body: JSON.stringify({ expectedLatex, predictedLatex }),
      }),
    // 人工确认后才入库；未校对 / 含 OCR 占位的请求被服务端拒绝。
    createAsset: (schoolId: string, review: FormulaReview) =>
      request<FormulaAsset>('/formula/assets', {
        method: 'POST',
        body: JSON.stringify({ schoolId, review }),
      }),
    getAsset: (assetId: string, schoolId: string) =>
      request<FormulaAsset>(`/formula/assets/${encodeURIComponent(assetId)}${qs({ schoolId })}`),
    list: (schoolId: string) => request<FormulaAsset[]>(`/formula/assets${qs({ schoolId })}`),
    slots: (text: string, sourceImageRef: string) =>
      request<FormulaSlot[]>('/formula/slots', {
        method: 'POST',
        body: JSON.stringify({ text, sourceImageRef }),
      }),
  },

  knowledge: {
    tree: (schoolId: string) => request<KnowledgeNode[]>(`/knowledge/tree${qs({ schoolId })}`),
    put: (node: KnowledgeNode) =>
      request<KnowledgeNode>('/knowledge/tree', { method: 'POST', body: JSON.stringify(node) }),
    subtree: (schoolId: string, path: string) =>
      request<string[]>(`/knowledge/subtree${qs({ schoolId, path })}`),
    ancestors: (schoolId: string, path: string) =>
      request<string[]>(`/knowledge/ancestors${qs({ schoolId, path })}`),
  },

  events: {
    outbox: (schoolId: string, after = 0, limit = 50) =>
      request<OutboxEvent[]>(`/events/outbox${qs({ schoolId, after, limit })}`),
    ack: (schoolId: string, eventId: string) =>
      request<{ eventId: string; firstAck: boolean }>('/events/ack', {
        method: 'POST',
        body: JSON.stringify({ schoolId, eventId }),
      }),
  },

  statsExportUrl: async (schoolId: string, repoId: string) => {
    const base = await getServerBase()
    return `${base}/api/stats/export${qs({ schoolId, repoId })}`
  },

  audit: (schoolId: string, limit = 50) =>
    request<AuditRecord[]>(`/audit${qs({ schoolId, limit })}`),

  itemStats: (schoolId: string) =>
    request<ItemStatRecord[]>(`/item-stats${qs({ schoolId })}`),

  reviews: {
    decide: (operationId: string, schoolId: string, approved: boolean, reason: string) =>
      request<{ operationId: string; status: string }>(
        `/reviews/${encodeURIComponent(operationId)}/decide`,
        { method: 'POST', body: JSON.stringify({ schoolId, approved, reason }) },
      ),
    status: (operationId: string, schoolId: string) =>
      request<{ operationId: string; status: string }>(
        `/reviews/${encodeURIComponent(operationId)}/status${qs({ schoolId })}`,
      ),
  },
}
