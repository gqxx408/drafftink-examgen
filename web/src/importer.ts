/**
 * 题库 CSV / TSV 导入解析器（纯函数，无外部依赖）。
 *
 * 支持表头：题干,答案,选项A,选项B,选项C,选项D,解析,知识点,难度,题型,分值,stableId
 * 其中只有「题干」「答案」必填；列名兼容中文与 camelCase。
 * 知识点多个用 / 或 ; 分隔（与知识点树 path 一致）。
 */
import type { Difficulty, ItemContent, ItemType } from './api'

export interface ImportRow {
  stableId?: string
  content: ItemContent
  errors: string[]
}

const HEADER_ALIASES: Record<string, string> = {
  '题干': 'stem', stem: 'stem',
  '答案': 'answer', answer: 'answer',
  '解析': 'analysis', analysis: 'analysis',
  '选项a': 'A', 'a': 'A', optiona: 'A',
  '选项b': 'B', 'b': 'B', optionb: 'B',
  '选项c': 'C', 'c': 'C', optionc: 'C',
  '选项d': 'D', 'd': 'D', optiond: 'D',
  '知识点': 'knowledgePoints', knowledgepoints: 'knowledgePoints', '知识点路径': 'knowledgePoints',
  '难度': 'difficulty', difficulty: 'difficulty',
  '题型': 'itemType', itemtype: 'itemType',
  '分值': 'score', score: 'score',
  '来源': 'source', source: 'source',
  'stableid': 'stableId', id: 'stableId', '题号': 'stableId',
}

const DIFFICULTY: Record<string, Difficulty> = {
  easy: 'easy', '基础': 'easy', '易': 'easy',
  medium: 'medium', '中档': 'medium', '中等': 'medium', '中': 'medium',
  hard: 'hard', '较难': 'hard', '难': 'hard', '压轴': 'hard',
}

const ITEM_TYPE: Record<string, ItemType> = {
  choice: 'choice', '单选': 'choice', '选择题': 'choice', '单选（四选一）': 'choice',
  fill: 'fill', '填空': 'fill', '填空题': 'fill',
  essay: 'essay', '解答': 'essay', '解答题': 'essay',
  judgment: 'judgment', '判断': 'judgment', '判断题': 'judgment',
  short_answer: 'short_answer', '简答': 'short_answer', '简答题': 'short_answer',
}

/** 按 delimiter 拆行，支持双引号包裹字段与引号转义（""）。 */
function splitRow(line: string, delimiter: string): string[] {
  const out: string[] = []
  let cur = ''
  let quoted = false
  for (let i = 0; i < line.length; i++) {
    const ch = line[i]!
    if (quoted) {
      if (ch === '"' && line[i + 1] === '"') { cur += '"'; i++ }
      else if (ch === '"') quoted = false
      else cur += ch
    } else if (ch === '"') quoted = true
    else if (ch === delimiter) { out.push(cur.trim()); cur = '' }
    else cur += ch
  }
  out.push(cur.trim())
  return out
}

function detectDelimiter(firstLine: string): string {
  return (firstLine.match(/\t/g)?.length ?? 0) > (firstLine.match(/,/g)?.length ?? 0) ? '\t' : ','
}

export function parseImportText(text: string): ImportRow[] {
  const lines = text.replace(/^\uFEFF/, '').split(/\r?\n/).filter(l => l.trim().length > 0)
  if (lines.length < 2) return []

  const delim = detectDelimiter(lines[0]!)
  const header = splitRow(lines[0]!, delim).map(h => HEADER_ALIASES[h.trim().toLowerCase()] ?? h.trim())
  if (!header.includes('stem')) {
    throw new Error('表头缺少「题干」列；支持列名：题干,答案,选项A..D,解析,知识点,难度,题型,分值')
  }

  return lines.slice(1).map((line, lineNo) => {
    const cols = splitRow(line, delim)
    const raw: Record<string, string> = {}
    header.forEach((h, i) => { if (h && cols[i]) raw[h] = cols[i]! })

    const errors: string[] = []
    if (!raw.stem) errors.push(`第 ${lineNo + 2} 行：题干为空`)
    const answer = raw.answer ?? ''
    if (!answer) errors.push(`第 ${lineNo + 2} 行：答案为空`)

    const options = (['A', 'B', 'C', 'D'] as const)
      .filter(k => raw[k])
      .map(k => ({ id: k, text: raw[k]! }))

    const difficulty = DIFFICULTY[(raw.difficulty ?? '').trim().toLowerCase()] ?? 'medium'
    const itemType = ITEM_TYPE[(raw.itemType ?? '').trim().toLowerCase()] ?? (options.length ? 'choice' : 'fill')
    const score = Number.parseInt(raw.score ?? '', 10)
    const knowledgePoints = (raw.knowledgePoints ?? '')
      .split(/[\/;；|]/)
      .map(s => s.trim())
      .filter(Boolean)

    const content: ItemContent = {
      stem: raw.stem ?? '',
      options,
      answer,
      analysis: raw.analysis ?? '',
      knowledgePoints,
      difficulty,
      itemType,
      score: Number.isFinite(score) && score > 0 ? score : 3,
      source: raw.source || null,
    }
    return { stableId: raw.stableId?.trim() || undefined, content, errors }
  })
}

export const IMPORT_TEMPLATE = '题干,答案,选项A,选项B,选项C,选项D,解析,知识点,难度,题型,分值\n方程 x^2-5x+6=0 的两根之和为,5,5,-5,6,-6,由韦达定理,数学/一元二次方程,基础,单选,3\n'
