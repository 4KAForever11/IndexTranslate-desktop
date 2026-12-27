import { visit, type ParseError } from 'jsonc-parser'
import Papa from 'papaparse'

export interface Unit {
  index: number
  text: string
  label: string
  result: string
  status: string
  warn: string
  error: string
  meta: { offset: number; length: number; thumb?: string }
}
export interface Job {
  id: string
  title: string
  kind: string
  total: number
  done: number
  failed: number
  model: string
  status: string
  source: string
  target: string
}
export interface Snapshot {
  id: string
  jobs: Job[]
  items: Unit[]
  original: string
}
export function decode(data: ArrayBuffer) {
  const b = new Uint8Array(data)
  const enc = b[0] === 255 && b[1] === 254 ? 'utf-16le' : b[0] === 254 && b[1] === 255 ? 'utf-16be' : 'utf-8'
  try {
    return new TextDecoder(enc, { fatal: true }).decode(data)
  } catch {
    return new TextDecoder('gbk', { fatal: true }).decode(data)
  }
}
export function parseDocument(original: string, kind: string, long: boolean) {
  const items: { text: string; label: string; meta: { offset: number; length: number } }[] = []
  const push = (text: string, label: string, offset: number, length = text.length) => {
    if (text.trim()) items.push({ text, label, meta: { offset, length } })
  }
  if (kind === 'json') {
    const errors: ParseError[] = []
    visit(
      original,
      {
        onLiteralValue(value, offset, length, _line, _column, path) {
          if (typeof value === 'string' && !/^(?:https?:\/\/|data:|mailto:)/i.test(value.trim()))
            push(value, path().join('.') || '$', offset, length)
        },
        onError(error, offset, length) {
          errors.push({ error, offset, length })
        },
      },
      { disallowComments: true },
    )
    if (errors.length) throw new Error('JSON 格式无效')
    return items
  }
  if (kind === 'srt' || kind === 'vtt') {
    for (const match of original.matchAll(/[^\r\n]+-->[^\r\n]*\r?\n([^\r\n]+(?:\r?\n[^\r\n]+)*)/g)) {
      push(match[1], match[0].split(/\r?\n/)[0], match.index! + match[0].length - match[1].length)
    }
    return items
  }
  const limit = kind === 'pdf' ? (long ? 12000 : 2400) : long ? 48000 : 2400
  function segment(start: number, end: number, label: string) {
    while (start < end) {
      while (start < end && /\s/.test(original[start])) start++
      if (start >= end) break
      let stop = Math.min(start + limit, end)
      if (stop < end) {
        const slice = original.slice(start, stop)
        const boundary = Math.max(...['\n', '。', '！', '？', '. ', ' '].map((d) => slice.lastIndexOf(d)))
        if (boundary > limit * 0.55) stop = start + boundary + 1
        if (/[\uD800-\uDBFF]/.test(original[stop - 1])) stop--
      }
      const text = original.slice(start, stop).trimEnd()
      push(text, label || '段落 ' + (items.length + 1), start)
      start = stop
    }
  }
  if (kind === 'pdf') {
    let start = 0
    original.split('\f').forEach((page, i) => {
      segment(start, start + page.length, '第 ' + (i + 1) + ' 页')
      start += page.length + 1
    })
    return items
  }
  let start = 0,
    fence = '',
    front = false
  for (const line of original.matchAll(/^.*(?:\r?\n|$)/gm)) {
    const pos = line.index!,
      text = line[0].trim()
    const mark = kind === 'md' && /^(\x60{3,}|~{3,})/.exec(text)
    if (pos === 0 && kind === 'md' && text === '---') {
      front = true
    }
    if (front || fence || mark || !text) {
      segment(start, pos, '')
      start = pos + line[0].length
      if (front) {
        if (pos > 0 && /^(---|\.\.\.)$/.test(text)) front = false
      } else if (fence) {
        if (text.startsWith(fence)) fence = ''
      } else if (mark) fence = mark[1]
    }
  }
  segment(start, original.length, '')
  return items
}

export async function pdfText(file: File) {
  const pdf = await import('pdfjs-dist')
  pdf.GlobalWorkerOptions.workerSrc = (await import('pdfjs-dist/build/pdf.worker.min.mjs?url')).default
  const cMapUrl = new URL(import.meta.env.DEV ? '/node_modules/pdfjs-dist/cmaps/' : '/cmaps/', location.href)
    .href
  const doc = await pdf.getDocument({ data: await file.arrayBuffer(), cMapUrl, cMapPacked: true }).promise
  const pages: string[] = []
  try {
    for (let i = 1; i <= doc.numPages; i++) {
      const page = await doc.getPage(i)
      const content = await page.getTextContent()
      pages.push(
        content.items.map((item) => ('str' in item ? item.str + (item.hasEOL ? '\n' : '') : '')).join(''),
      )
      page.cleanup()
    }
  } finally {
    await doc.destroy()
  }
  return pages.join('\f')
}

export function rebuild(kind: string, original: string, items: Unit[], dual: boolean) {
  const parts: string[] = []
  let cursor = 0
  const newline = original.includes('\r\n') ? '\r\n' : '\n'
  for (const u of items) {
    if (u.status !== 'done' || !u.result) continue
    const { offset, length } = u.meta
    parts.push(original.slice(cursor, offset))
    if (kind === 'json') parts.push(JSON.stringify(u.result))
    else {
      if (dual) parts.push(u.text, newline)
      parts.push(u.result.replace(/\r?\n/g, newline))
    }
    cursor = offset + length
  }
  parts.push(original.slice(cursor))
  return parts.join('')
}
export function download(name: string, data: BlobPart) {
  const link = document.createElement('a')
  link.download = name
  link.href = URL.createObjectURL(new Blob([data]))
  link.click()
  setTimeout(() => URL.revokeObjectURL(link.href), 5000)
}
function comparison(items: Unit[]) {
  return items.map((u) => '### ' + u.label + '\n\n' + u.text + '\n\n' + u.result).join('\n\n')
}
export async function exportJob(job: Job, data: Snapshot, format: string) {
  const { items, original } = data
  const name = job.title.replace(/\.[^.]+$/, '')
  const dual = format === 'dual'
  if (['csv', 'json'].includes(format)) {
    const rows = items.map(({ index, label, result, status }) => ({
      id: job.id,
      index,
      label,
      result,
      status,
    }))
    download(
      name + '.' + format,
      format === 'csv' ? '\ufeff' + Papa.unparse(rows) : JSON.stringify(rows, null, 2),
    )
  } else if (job.kind === 'image')
    download(name + '.md', dual ? comparison(items) : items.map((i) => i.result).join('\n\n'))
  else if (job.kind === 'pdf') download(name + '.pdf', await renderPdf(items, dual))
  else {
    download(name + '.translated.' + job.kind, rebuild(job.kind, original, items, dual))
    if (dual && job.kind === 'json') download(name + '.对照表.md', comparison(items))
  }
}

async function renderPdf(items: Unit[], dual: boolean) {
  const { PDFDocument } = await import('pdf-lib')
  const doc = await PDFDocument.create()
  const canvas = document.createElement('canvas')
  canvas.width = 1240
  canvas.height = 1754
  const ctx = canvas.getContext('2d')!
  const width = dual ? 540 : 1100
  ctx.font = '26px "Microsoft YaHei",sans-serif'
  function lines(text: string) {
    const rows: string[] = []
    for (const para of text.split(/\r?\n/)) {
      let line = '',
        used = 0
      for (const char of para) {
        const w = ctx.measureText(char).width
        if (used + w > width) {
          rows.push(line)
          line = ''
          used = 0
        }
        line += char
        used += w
      }
      rows.push(line)
    }
    return rows
  }
  for (const u of items) {
    const a = lines(dual ? u.text : u.result || u.text),
      b = dual ? lines(u.result) : []
    for (let start = 0; start < Math.max(a.length, b.length); start += 39) {
      ctx.fillStyle = 'white'
      ctx.fillRect(0, 0, 1240, 1754)
      ctx.fillStyle = '#176299'
      ctx.fillText(u.label, 60, 65)
      ctx.fillStyle = '#141414'
      for (let i = 0; i < 39; i++) {
        ctx.fillText(a[start + i] || '', 60, 130 + i * 40)
        ctx.fillText(b[start + i] || '', 640, 130 + i * 40)
      }
      const png = await doc.embedPng(canvas.toDataURL())
      doc.addPage([620, 877]).drawImage(png, { width: 620, height: 877 })
    }
  }
  return (await doc.save()).slice().buffer
}
