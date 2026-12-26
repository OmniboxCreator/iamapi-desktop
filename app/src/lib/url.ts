// Accord entre l'adresse et le tableau des paramètres. L'adresse fait foi : seule elle part (docs/06, section 12).

import type { Param, RequestFile } from './api'

/** Découpe hors des `{{…}}`, dont le nom peut contenir `?`, `&` ou `=`. */
function split(text: string, separator: string, limit = Infinity): Array<string> {
  const parts = ['']
  for (const piece of text.split(/(\{\{[^{}]*\}\})/)) {
    if (piece.startsWith('{{')) parts[parts.length - 1] += piece
    else
      for (const [i, part] of piece.split(separator).entries()) {
        if (i === 0) parts[parts.length - 1] += part
        else if (parts.length < limit) parts.push(part)
        else parts[parts.length - 1] += separator + part
      }
  }
  return parts
}

function cut(url: string): { path: string; query: string | null; fragment: string } {
  const [beforeFragment = '', ...rest] = split(url, '#', 2)
  const [path = '', query] = split(beforeFragment, '?', 2)
  return { path, query: query ?? null, fragment: rest.length ? `#${rest[0]}` : '' }
}

const isPath = (param: Param) => param.type === 'path'

/** Lignes du tableau pour cette adresse. Les lignes désactivées et les valeurs des `:nom` ne vivent que dans `current`. */
export function readParams(url: string, current: Array<Param>): Array<Param> {
  const { path, query } = cut(url)
  const active = split(query ?? '', '&')
    .filter(Boolean)
    .map((pair) => split(pair, '=', 2))
  // Une ligne garde ses champs inconnus et sa description tant que son nom et son rang ne changent pas.
  const known = current.filter((param) => !isPath(param) && param.disabled !== true)
  const queryLines = active.map(([name = '', value = ''], i): Param => {
    const old = known[i]
    return { ...(String(old?.name ?? '') === name ? old : {}), name, value, type: 'query' }
  })
  const names = [...new Set(split(path, '/').flatMap((part) => part.match(/^:([\w-]+)$/)?.[1] ?? []))]
  const pathLines = names.map(
    (name): Param => current.find((param) => isPath(param) && param.name === name) ?? { name, value: '', type: 'path' },
  )
  const disabled = current.flatMap((param, i) => (!isPath(param) && param.disabled === true ? [{ param, i }] : []))
  // Chaque ligne désactivée retrouve son rang.
  const lines = [...queryLines]
  for (const { param, i } of disabled) lines.splice(Math.min(i, lines.length), 0, param)
  return [...lines, ...pathLines]
}

/**
 * Lignes à montrer pour un fichier : les siennes si elles disent la même chose que l'adresse, sinon relues de l'adresse.
 * Un fichier retouché à la main, une adresse collée ou une commande cURL n'ont pas toujours `params` à jour.
 */
export function paramsOf(url: string, written: Array<Param>): Array<Param> {
  if (writeParams(url, written) === url && readParams(url, written).filter(isPath).length === written.filter(isPath).length) return written
  const read = readParams(url, written)
  const told = (params: Array<Param>) =>
    JSON.stringify(params.filter((param) => param.disabled !== true && (param.name || param.value)).map((param) => [isPath(param), String(param.name ?? ''), String(param.value ?? '')]))
  return told(read) === told(written) ? written : read
}

type Http = NonNullable<RequestFile['http']>
/** Adresse et tableau, écrits ensemble. Sans ligne, `params` ne s'ajoute pas au fichier : il n'apprendrait rien. */
export function withParams(http: Http, url: string, params: Array<Param>): Http {
  const { params: written, ...bare } = { ...http, url, params }
  return written.length || http.params?.length === 0 ? { ...http, url, params } : bare
}

const escapeValue = (value: string) => value.replace(/&/g, '%26').replace(/#/g, '%23')
const escapeName = (name: string) => escapeValue(name).replace(/=/g, '%3D')
const outsideVariables = (text: string, change: (part: string) => string) =>
  text.replace(/\{\{[^{}]*\}\}|[^{]+|\{/g, (part) => (part.startsWith('{{') ? part : change(part)))

/** Adresse qui porte les lignes actives du tableau. */
export function writeParams(url: string, params: Array<Param>): string {
  const { path, fragment } = cut(url)
  const pairs = params
    .filter((param) => !isPath(param) && param.disabled !== true && (param.name || param.value))
    .map((param) => {
      const name = outsideVariables(String(param.name ?? ''), escapeName)
      const value = String(param.value ?? '')
      return value ? `${name}=${outsideVariables(value, escapeValue)}` : name
    })
  return path + (pairs.length ? `?${pairs.join('&')}` : '') + fragment
}
