import { expect, test } from 'vitest'
import type { ParentFile } from './api'
import { certificateKind, certificatesOf, certificatesPlace, proxyChoice, proxyOf, withCertificates, withProxy } from './network'

const own = { protocol: 'http', hostname: 'proxy.example', port: 3128 }

test('proxy d’une collection : hérité d’office, coupé, ou le sien', () => {
  expect(proxyChoice(undefined)).toBe('inherit')
  expect(proxyChoice({ config: own })).toBe('inherit')
  expect(proxyChoice({ inherit: false, config: own })).toBe('own')
  // Comme le cœur : coupé l'emporte.
  expect(proxyChoice({ inherit: false, config: own, disabled: true })).toBe('off')
})

test('passer d’un choix à l’autre garde ce qui est saisi, et revenir au départ ne laisse rien', () => {
  const file: ParentFile = { info: { name: 'Boutique' } }
  const empty = withProxy(file, 'own')
  expect(proxyOf(empty)).toEqual({ inherit: false, config: { protocol: 'http', hostname: '' } })
  expect(withProxy(empty, 'inherit')).toEqual(file)
  expect(withProxy(withProxy(file, 'off'), 'inherit')).toEqual(file)

  const typed: ParentFile = { ...file, config: { proxy: { inherit: false, config: own, inconnu: 1 }, protobuf: {} } }
  expect(proxyOf(withProxy(typed, 'off'))).toEqual({ inherit: false, config: own, inconnu: 1, disabled: true })
  expect(proxyOf(withProxy(typed, 'inherit'))).toEqual({ inherit: true, config: own, inconnu: 1 })
  expect(withProxy(withProxy(typed, 'off'), 'own')).toEqual(typed)
})

test('certificats client : là où chaque fichier les écrit, et rien ne reste d’une liste vidée', () => {
  const one = { domain: 'a.example', type: 'pem' as const, certificateFilePath: 'certs/a.crt' }
  expect(certificatesPlace('request')).toBe('')
  for (const [kind, file] of [['collection', { config: { clientCertificates: [one] } }], ['environment', { clientCertificates: [one] }]] as const) {
    expect(certificatesOf(kind, file)).toEqual([one])
    expect(withCertificates(kind, {}, [one])).toEqual(file)
    expect(withCertificates(kind, file, [])).toEqual({})
  }
})

test('sans type, un certificat est du genre que dit son fichier, comme dans le cœur', () => {
  expect(certificateKind({})).toBe('pem')
  expect(certificateKind({ pkcs12FilePath: 'a.pfx' })).toBe('pkcs12')
  expect(certificateKind({ type: 'pem', pkcs12FilePath: 'a.pfx' })).toBe('pem')
})
