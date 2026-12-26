// En-têtes : ceux que l'envoi ajoute de lui-même.

import type { FileText } from './api'

/** Ajoutés par `core::request` et retirables. `Host` ne l'est pas : sans lui, rien n'arrive. */
export const AUTOMATIC = ['User-Agent', 'Accept', 'Accept-Encoding', 'Content-Type', 'Content-Length']

export const sameName = (one: unknown, other: unknown) => String(one ?? '').trim().toLowerCase() === String(other ?? '').trim().toLowerCase()

/** `omitHeaders` avec ou sans ce nom. `undefined` : la clé n'a plus lieu d'être. Les autres noms, même sans effet, restent. */
export function withOmitted(written: Array<FileText>, name: string, isOmitted: boolean): Array<FileText> | undefined {
  const others = written.filter((other) => !sameName(other, name))
  const next = isOmitted ? [...others, name] : others
  return next.length ? next : undefined
}
