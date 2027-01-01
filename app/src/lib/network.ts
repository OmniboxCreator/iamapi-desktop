// Ce que des fichiers écrivent du réseau : proxy de la collection, certificats client. Fonctions pures.

import type { ClientCertificate, DocKind, ParentFile, ProxyOfCollection } from './api'
import { readAt, writeList, writeOrDrop } from './places'

export const PROXY = '/config/proxy'
export const proxyOf = (file: unknown) => readAt(file, PROXY) as ProxyOfCollection | undefined

/** `inherit` : celui de l'application. `off` : aucun. */
export type ProxyChoice = 'inherit' | 'off' | 'own'
export const proxyChoice = (proxy: ProxyOfCollection | undefined): ProxyChoice => (proxy?.disabled === true ? 'off' : proxy?.inherit === false ? 'own' : 'inherit')

/** Ce qui est saisi reste dans le fichier d'un choix à l'autre ; rien de saisi, rien n'y reste. */
export function withProxy(file: ParentFile, choice: ProxyChoice): ParentFile {
  const { disabled: _, inherit, ...rest } = proxyOf(file) ?? {}
  const { config, ...others } = rest
  const isTyped = config !== undefined && String(config.hostname ?? '') !== ''
  const kept = isTyped ? rest : others
  const next: ProxyOfCollection | undefined = {
    off: { ...(isTyped && inherit !== undefined && { inherit }), ...kept, disabled: true },
    own: { inherit: false, ...rest, config: config ?? { protocol: 'http', hostname: '' } },
    inherit: Object.keys(kept).length ? { inherit: true, ...kept } : undefined,
  }[choice]
  return writeOrDrop(file, PROXY, next)
}

/** Vide : cette sorte de document n'en déclare pas. */
export const certificatesPlace = (kind: DocKind) => ({ collection: '/config/clientCertificates', environment: '/clientCertificates', folder: '', request: '' })[kind]
export const certificatesOf = (kind: DocKind, file: unknown) => (readAt(file, certificatesPlace(kind)) ?? []) as Array<ClientCertificate>
export const withCertificates = <File extends object>(kind: DocKind, file: File, rows: Array<ClientCertificate>): File => writeList(file, certificatesPlace(kind), rows)
export const certificateKind = ({ type, pkcs12FilePath }: ClientCertificate) => type ?? (pkcs12FilePath === undefined ? 'pem' : 'pkcs12')
