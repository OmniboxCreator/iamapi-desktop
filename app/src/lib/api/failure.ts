import type { Failure } from './types'

export const isFailure = (reason: unknown): reason is Failure =>
  typeof reason === 'object' && reason !== null && typeof (reason as Failure).code === 'string' && typeof (reason as Failure).params === 'object'

/**
 * Rejet d'une promesse, sous la seule forme que les écrans savent montrer. Tauri rejette avec un simple texte une
 * commande inconnue, non permise ou mal appelée ; notre propre code peut lever une `Error`.
 */
export const failureOf = (reason: unknown): Failure =>
  isFailure(reason) ? reason : { code: 'ui.internal', params: { message: String(reason) }, field: null }
