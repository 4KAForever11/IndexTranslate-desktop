import test from 'node:test'
import assert from 'node:assert/strict'
import { parseDocument, rebuild, decode } from '../src/documents.ts'

test('JSON replacement preserves layout, numbers, URLs and untranslated values', () => {
  const source = '{\n  "name": "hello", "nested": ["https://example.org", 1.00, "world"]\n}'
  const units = parseDocument(source, 'json', false)
  assert.deepEqual(
    units.map((u) => u.label),
    ['name', 'nested.2'],
  )
  const result = 'a"b\n中'
  Object.assign(units[0], { status: 'done', result })
  const doc = rebuild('json', source, units, false)
  assert.equal(doc, source.replace('"hello"', JSON.stringify(result)))
  assert.equal(JSON.parse(doc).name, result)
  assert.throws(() => parseDocument('{"text":}', 'json', false))
})

test('VTT and SRT preserve CRLF timing lines and multiline cues', () => {
  for (const kind of ['srt', 'vtt']) {
    const source =
      (kind === 'vtt' ? 'WEBVTT\r\n\r\n' : '') +
      '1\r\n00:01:00,000 --> 00:01:01,000\r\nabc\r\ndef\r\n\r\n2\r\n00:02:00,000 --> 00:02:01,000\r\nxyz'
    const units = parseDocument(source, kind, false)
    assert.equal(units.length, 2)
    Object.assign(units[0], { status: 'done', result: '甲\n乙' })
    assert.equal(rebuild(kind, source, units, true), source.replace('def', 'def\r\n甲\r\n乙'))
  }
})

test('Markdown skips metadata and code, keeps surrounding whitespace', () => {
  const source = '---\r\ntitle: A\r\n---\r\n  hello\r\n~~~js\r\ncode\r\n~~~\r\nworld\r\n'
  const units = parseDocument(source, 'md', false)
  assert.deepEqual(
    units.map((u) => u.text),
    ['hello', 'world'],
  )
  Object.assign(units[1], { status: 'done', result: '世界' })
  assert.equal(rebuild('md', source, units, false), source.replace('world', '世界'))
})

test('PDF and TXT obey per-model limits and keep surrogate pairs intact', () => {
  for (const [kind, long, limit] of [
    ['pdf', true, 12000],
    ['pdf', false, 2400],
    ['txt', true, 48000],
  ]) {
    const text = '汉'.repeat(limit - 1) + '𠮷野'
    const units = parseDocument(text, kind, long)
    assert.equal(units.length, 2)
    assert.equal(units[1].text, '𠮷野')
    assert.equal(units.map((u) => u.text).join(''), text)
  }
  assert.equal(parseDocument('a\f\fb', 'pdf', false)[1].label, '第 3 页')
})

test('legacy GBK and UTF-16LE BOM documents', () => {
  assert.equal(decode(Uint8Array.of(0xd6, 0xd0, 0xce, 0xc4).buffer), '中文')
  assert.equal(decode(Uint8Array.of(0xff, 0xfe, 0x2d, 0x4e).buffer), '中')
})
