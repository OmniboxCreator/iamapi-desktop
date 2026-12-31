// Ce fichier seul est exécuté. Les lignes viennent d'une variable littérale
// éphémère. Aucun texte du document ne devient du code.
function read(expression) {
  const query = /^res\((?:'([^']*)'|"([^"]*)")\)$/.exec(expression);
  if (query) return res(query[1] ?? query[2]);
  const match = /^(?:res\.(body|headers|status|statusText|responseTime|url)|req\.(body|headers|method|url))(?=[.\[]|$)/.exec(expression);
  // Bruno y exécute n'importe quel JavaScript. Ici non : le dire, et ce qui marche.
  const refused = () => new Error(`Expected a path such as res.body.items[0].id, not code: ${expression.slice(0, 80)}`);
  if (!match) throw refused();
  const root = match[1] ?? match[2];
  let value = match[1] ? res[root] : req[root];
  const segment = /\.([\p{L}\p{N}_$-]+)|\[(\d+)\]|\["([^"\\]+)"\]|\['([^'\\]+)'\]/uy;
  let offset = match[0].length;
  while (offset < expression.length) {
    segment.lastIndex = offset;
    const part = segment.exec(expression);
    if (!part) throw refused();
    let key = part[1] ?? part[2] ?? part[3] ?? part[4];
    if (root === 'headers' && offset === match[0].length) {
      key = Object.keys(value).find((name) => name.toLowerCase() === key.toLowerCase());
    }
    value = value != null && Object.hasOwn(value, key) ? value[key] : undefined;
    offset = segment.lastIndex;
  }
  return value;
}

/** Le texte entre ses guillemets ou ses apostrophes, s'il en a. */
const bare = (word) => word.length > 1 && /^["']/.test(word) && word.endsWith(word[0]) ? word.slice(1, -1) : word;

// Comme Bruno : un mot du langage, un texte entre guillemets ou apostrophes, un nombre, sinon le texte lui-même. En plus de lui, une liste
// ou un objet JSON, à comparer par leur contenu.
function parsed(text) {
  const word = text.trim();
  if (word === 'undefined') return undefined;
  if (bare(word) !== word) return bare(word);
  // Au-delà, deux entiers voisins se liraient pareil.
  if (word !== '' && !isNaN(word)) return Number(word) > Number.MAX_SAFE_INTEGER ? word : Number(word);
  try { return JSON.parse(word); } catch { return word; }
}

/** Bruno : `007`, `1.0` ou `+33612345678` devient un nombre, jamais égal au même texte reçu. Face à un texte, il reste un texte. */
function meant(text, actual) {
  const [word, value] = [text.trim(), parsed(text)];
  return typeof actual === 'string' && typeof value === 'number' && String(value) !== word ? word : value;
}

const between = (text, open, close) =>
  text.length > 1 && text.startsWith(open) && text.endsWith(close) ? text.slice(1, -1) : text;

/** `/motif/i`, dont Bruno cherche les barres dans le texte, ou le motif seul. */
function matcher(text) {
  const [, source, flags] = /^\/(.+)\/([gims]{0,4})$/s.exec(text.trim()) ?? [null, text, ''];
  return new RegExp(source, flags);
}

function check(actual, op, written) {
  if (written == null && !op.startsWith('is')) throw new Error('Missing assertion value');
  const text = bru.interpolate(written ?? '');
  const word = text.trim();
  const expected = meant(text, Array.isArray(actual) ? actual.find((one) => one === word) : actual);
  // Bruno cherche `7` pour `007`, et `[object Object]` pour un objet.
  const part = bare(word);
  const items = () => {
    const words = between(word, '[', ']').split(',').map((one) => meant(one, actual));
    return Array.isArray(expected) && !words.includes(actual) ? expected : words;
  };
  const empty = () => {
    if (typeof actual === 'string' || Array.isArray(actual)) return actual.length === 0;
    if (actual && typeof actual === 'object') return Object.keys(actual).length === 0;
    throw new Error('Expected a string, array or object');
  };
  // Comparés par leur contenu, 0 et -0 différeraient.
  const same = typeof expected === 'number' ? 'equal' : 'eql';
  switch (op) {
    case 'equals': case 'eq': return expect(actual).to[same](expected);
    case 'notEquals': case 'neq': return expect(actual).not.to[same](expected);
    case 'gt': return expect(actual).to.be.above(expected);
    case 'gte': return expect(actual).to.be.at.least(expected);
    case 'lt': return expect(actual).to.be.below(expected);
    case 'lte': return expect(actual).to.be.at.most(expected);
    case 'contains': return expect(actual).to.include(typeof actual === 'string' ? part : expected);
    case 'notContains': return expect(actual).not.to.include(typeof actual === 'string' ? part : expected);
    case 'startsWith': return expect(actual.startsWith(part)).to.equal(true);
    case 'endsWith': return expect(actual.endsWith(part)).to.equal(true);
    // Chai chercherait le motif dans le texte « undefined ».
    case 'matches': return expect(actual).not.to.equal(undefined) && expect(actual).to.match(matcher(text));
    case 'notMatches': return actual === undefined || expect(actual).not.to.match(matcher(text));
    case 'in': return expect(actual).to.be.oneOf(items());
    case 'notIn': return expect(actual).not.to.be.oneOf(items());
    case 'between': {
      const bounds = items();
      expect(bounds).to.have.lengthOf(2);
      return expect(actual).to.be.within(...bounds);
    }
    case 'length': return expect(actual).to.have.lengthOf(Number(expected));
    case 'isNull': return expect(actual).to.equal(null);
    case 'isEmpty': return expect(empty()).to.equal(true);
    case 'isNotEmpty': return expect(empty()).to.equal(false);
    case 'isDefined': return expect(actual).not.to.equal(undefined);
    case 'isUndefined': return expect(actual).to.equal(undefined);
    // Ce que dit leur nom. Bruno n'admet que `true` et `false`.
    case 'isTruthy': return expect(actual).to.be.ok;
    case 'isFalsy': return expect(actual).not.to.be.ok;
    case 'isNumber': return expect(actual).to.be.a('number');
    case 'isString': return expect(actual).to.be.a('string');
    case 'isBoolean': return expect(actual).to.be.a('boolean');
    case 'isArray': return expect(actual).to.be.an('array');
    case 'isJson': return expect(actual).to.be.json;
    default: throw new Error('Unknown assertion operator');
  }
}

const actions = bru.getVar('$iamapi_rows');
if (actions.extract) {
  // Seul le parent consomme ce résultat. Le corps reçu ne change pas.
  res.setBody(actions.rows.map(expression => {
    const value = read(expression.trim());
    if (value === undefined) throw new Error('Missing response value');
    return value;
  }));
} else for (const [expression, operator, value, description] of actions.rows) {
  await test(description || expression + ' ' + operator, () => check(read(expression.trim()), operator, value));
}
