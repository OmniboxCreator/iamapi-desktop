import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { Revealed } from './revealed.svelte'

beforeEach(() => void vi.useFakeTimers())
afterEach(() => void vi.useRealTimers())

test('une valeur montrée se remasque après 30 s', async () => {
  const shown = new Revealed<string>()
  await shown.toggle(async () => 'secret')
  expect(shown.value).toBe('secret')
  await vi.advanceTimersByTimeAsync(30_000)
  expect(shown.value).toBeNull()
})

test('masquée pendant l’attente, elle n’apparaît jamais', async () => {
  const shown = new Revealed<string>()
  const { promise, resolve } = Promise.withResolvers<string>()
  const asking = shown.toggle(() => promise)
  shown.hide()
  resolve('secret')
  await asking
  expect(shown.value).toBeNull()
})
