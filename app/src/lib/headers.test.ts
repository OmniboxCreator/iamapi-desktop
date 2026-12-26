import { expect, test } from 'vitest'
import { withOmitted } from './headers'

test('retirer un en-tête automatique, puis le remettre, laisse les autres et enlève la clé vide', () => {
  expect(withOmitted([], 'Accept', true)).toEqual(['Accept'])
  expect(withOmitted(['Connection', ' accept '], 'Accept', false)).toEqual(['Connection'])
  expect(withOmitted(['accept'], 'Accept', true)).toEqual(['Accept'])
  expect(withOmitted(['ACCEPT'], 'Accept', false)).toBeUndefined()
})
