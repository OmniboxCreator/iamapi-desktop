// Fonctions offertes à un script de configuration du proxy (PAC) : celles de Netscape, et les versions « Ex » de Microsoft, qui lisent
// aussi l'IPv6. Écrites d'après leur documentation. Ce sont de simples globales : beaucoup de scripts en remplacent une par la leur.

const DAYS = ['SUN', 'MON', 'TUE', 'WED', 'THU', 'FRI', 'SAT']
const MONTHS = ['JAN', 'FEB', 'MAR', 'APR', 'MAY', 'JUN', 'JUL', 'AUG', 'SEP', 'OCT', 'NOV', 'DEC']

/** Dernier argument « GMT » : l'heure universelle, sinon celle de ce poste. */
const split = (values) => (values.at(-1) === 'GMT' ? [values.slice(0, -1), 'UTC'] : [values, ''])
/** Un intervalle qui finit avant de commencer passe par la fin de la semaine, de l'année ou du jour. */
const isWithin = (from, now, to) => (from <= to ? from <= now && now <= to : from <= now || now <= to)

function weekdayRange(...values) {
  const [days, zone] = split(values)
  const [from, to = from] = days.map((day) => DAYS.indexOf(day))
  return from >= 0 && to >= 0 && isWithin(from, new Date()[`get${zone}Day`](), to)
}

const kindOf = (value) => (typeof value === 'string' ? 'month' : value > 31 ? 'year' : 'day')

function dateRange(...values) {
  const [parts, zone] = split(values)
  const date = new Date()
  const now = { year: date[`get${zone}FullYear`](), month: date[`get${zone}Month`](), day: date[`get${zone}Date`]() }
  const kinds = parts.map(kindOf)
  const half = kinds.length / 2
  // Deux dates si la seconde moitié nomme les mêmes choses que la première : `(1, 15)`, mais pas `(24, 'DEC')`.
  const isRange = kinds.length > 0 && Number.isInteger(half) && kinds.slice(0, half).sort().join() === kinds.slice(half).sort().join()
  const count = isRange ? half : kinds.length
  const rank = (read) => ['year', 'month', 'day'].filter((kind) => kinds.includes(kind)).reduce((sum, kind) => sum * 32 + read(kind), 0)
  const at = (start) => rank((kind) => {
    const value = parts[start + kinds.slice(start, start + count).indexOf(kind)]
    return kind === 'month' ? MONTHS.indexOf(value) : value
  })
  if (!parts.length || parts.some((part) => typeof part === 'string' && !MONTHS.includes(part))) return false
  return isWithin(at(0), rank((kind) => now[kind]), at(isRange ? half : 0))
}

function timeRange(...values) {
  const [parts, zone] = split(values)
  const date = new Date()
  const half = Math.max(1, parts.length / 2)
  const seconds = (h, m, s) => h * 3600 + m * 60 + s
  const [from, to] = [parts.slice(0, half), parts.length > 1 ? parts.slice(half) : parts]
  // Comme dans les navigateurs, `(8, 18)` comprend 18 h 59, et `(22, 6)`, sans minutes, ne passe pas minuit.
  if (parts.length === 2 && from[0] > to[0]) return false
  const now = seconds(date[`get${zone}Hours`](), date[`get${zone}Minutes`](), date[`get${zone}Seconds`]())
  return isWithin(seconds(from[0], from[1] ?? 0, from[2] ?? 0), now, seconds(to[0], to[1] ?? 59, to[2] ?? 59))
}

const text = (value) => (typeof value === 'string' ? value : '')

/** `*.exemple.org`, de loin le motif le plus courant, se lit sur la fin du texte. De grands scripts en essaient des milliers. */
const ENDING = /^\*[^*?|()[\]{}^$+\\]*$/
/** Un navigateur lit un motif comme une expression régulière où seuls `.`, `*` et `?` changent de sens. Des scripts en profitent pour écrire
 *  `(*.exemple.org|exemple.org)`. Windows, lui, n'y voit que des caractères ordinaires. */
const SPECIAL = /[|()[\]{}^$+\\]/
const MEANINGS = { '.': '\\.', '*': '.*', '?': '.' }
const expression = (pattern) => new RegExp(`^${pattern.replace(/[.*?]/g, (one) => MEANINGS[one])}$`)

export default (native) => {
  delete globalThis.performance
  Object.assign(globalThis, {
    isPlainHostName: (host) => !/[.:]/.test(host),
    dnsDomainIs: (host, domain) => String(host).endsWith(domain),
    localHostOrDomainIs: (host, full) => host === full || String(full).startsWith(`${host}.`),
    isResolvable: (host) => native.resolve(text(host), false).length > 0,
    isInNet: (host, network, mask) => native.isMasked(text(host), String(network), String(mask)),
    dnsResolve: (host) => native.resolve(text(host), false)[0] ?? null,
    myIpAddress: () => native.own(false)[0] ?? '127.0.0.1',
    dnsDomainLevels: (host) => String(host).split('.').length - 1,
    shExpMatch: (value, pattern) => {
      const shown = String(value)
      const wanted = String(pattern)
      if (ENDING.test(wanted)) return shown.endsWith(wanted.slice(1))
      return SPECIAL.test(wanted) ? expression(wanted).test(shown) : native.isLike(shown, wanted)
    },
    weekdayRange,
    dateRange,
    timeRange,
    // Signé, comme dans les navigateurs : `convert_addr(ip) & masque` l'est aussi, et les scripts les comparent.
    convert_addr: (address) => text(address).split('.').concat(0, 0, 0).slice(0, 4).reduce((sum, one) => (sum << 8) | (one & 255), 0),
    alert: () => {},
    isResolvableEx: (host) => native.resolve(text(host), true).length > 0,
    isInNetEx: (address, network) => native.isInside(text(address), text(network)),
    dnsResolveEx: (host) => native.resolve(text(host), true).join(';'),
    myIpAddressEx: () => native.own(true).join(';'),
    sortIpAddressList: (list) => native.sorted(text(list)) ?? false,
    getClientVersion: () => '1.0',
  })
}
