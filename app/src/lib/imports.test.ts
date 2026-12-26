import { expect, test } from 'vitest'
import type { ImportLine, ImportStatus } from './api'
import { countRequests, linesOf } from './imports'

const line = (status: ImportStatus, request = true): ImportLine => ({ source: 'a', request, status, target: null, renamed: false, reasons: [] })

test('chaque requête compte une fois, les autres éléments à part', () => {
  const lines = [line('converted'), line('converted'), line('degraded'), line('ignored'), line('converted', false), line('ignored', false)]
  expect(countRequests(lines)).toEqual({ converted: 2, degraded: 1, ignored: 1, all: 4, others: 2 })
})

test('un filtre garde l’ordre du fichier', () => {
  const lines = [line('ignored'), line('converted'), line('ignored', false)]
  expect(linesOf(lines, 'ignored')).toEqual([lines[0], lines[2]])
  expect(linesOf(lines, 'all')).toBe(lines)
})
