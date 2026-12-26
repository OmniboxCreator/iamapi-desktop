// Repérage des `{{nom}}`, pour les colorer. La substitution se fait dans Rust.

export type Placeholder = { start: number; end: number; name: string }

/** Même longueur que toute valeur masquée du cœur : elle ne dit rien du secret. */
export const DOTS = '••••••••••••'

/** Ce que Rust écrit à la place d'un passage secret. */
export const MASK = '•••'

const PATTERN = /\{\{([^{}]*)\}\}/g

export function placeholders(text: string): Array<Placeholder> {
  return [...text.matchAll(PATTERN)].map((m) => ({ start: m.index, end: m.index + m[0].length, name: m[1]!.trim() }))
}

/** Morceaux du texte dans l'ordre ; `name` vaut `null` hors d'une variable. */
export function pieces(text: string): Array<{ text: string; name: string | null }> {
  const out: Array<{ text: string; name: string | null }> = []
  let at = 0
  for (const { start, end, name } of placeholders(text)) {
    if (start > at) out.push({ text: text.slice(at, start), name: null })
    out.push({ text: text.slice(start, end), name })
    at = end
  }
  if (at < text.length) out.push({ text: text.slice(at), name: null })
  return out
}

/**
 * Passages de l'adresse réelle qui viennent d'une variable, retrouvés entre les textes fixes de l'adresse saisie.
 * Affichage seulement : au moindre doute, rien n'est mis en valeur.
 */
export function fromVariables(written: string, real: string): Array<{ text: string; isVariable: boolean }> {
  const plain = [{ text: real, isVariable: false }]
  const parts = pieces(written)
  const out: Array<{ text: string; isVariable: boolean }> = []
  let at = 0
  for (const [i, part] of parts.entries()) {
    if (part.name !== null) continue
    const found = i === parts.length - 1 ? real.length - part.text.length : real.indexOf(part.text, at)
    if (found < at || !real.startsWith(part.text, found)) return plain
    if (found > at) out.push({ text: real.slice(at, found), isVariable: i > 0 })
    out.push({ text: part.text, isVariable: false })
    at = found + part.text.length
  }
  if (at < real.length) out.push({ text: real.slice(at), isVariable: true })
  return out
}

/** Nom si le champ ne contient qu'une référence. */
export function onlyReference(text: string): string | null {
  const [only] = placeholders(text)
  return only && only.end - only.start === text.trim().length ? only.name : null
}

/** Variable qui porte le schéma de l'adresse : en écrire un devant le doublerait. `null` : aucune. */
export function schemeOwner(url: string, valueOf: (name: string) => string | null | undefined): string | null {
  const [first] = placeholders(url)
  if (!first || url.slice(0, first.start).trim()) return null
  const value = valueOf(first.name)
  // Secrète : sa valeur est inconnue ici, dans le doute elle est complète.
  return value === null || /^[a-z][\w+.-]*:\/\//i.test(value ?? '') ? first.name : null
}

const SCHEME = /^\s*(?:Basic|Bearer|Digest|Token)(?=\s|$)/i

/**
 * Reste-t-il une valeur écrite en clair, variables et type d'authentification mis à part ? Même règle que Rust, qui
 * seul décide ce qui s'enregistre.
 */
export const hasPlainText = (text: string) => text.replace(PATTERN, '').replace(SCHEME, '').trim() !== ''
