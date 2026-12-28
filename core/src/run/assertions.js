// Ce fichier seul est exécuté. Les lignes viennent d'une variable littérale
// éphémère. Aucun texte du document ne devient du code.
function read(expression) {
  const query = /^res\((?:'([^']*)'|"([^"]*)")\)$/.exec(expression);
  if (query) return res(query[1] ?? query[2]);
  const match = /^res\.(body|headers|status|statusText|responseTime|url)(?=[.\[]|$)/.exec(expression);
  if (!match) throw new Error('Invalid response path');
  const root = match[1];
  let value = res[root];
  const segment = /\.([\w$-]+)|\[(\d+)\]|\["([^"\\]+)"\]|\['([^'\\]+)'\]/y;
  let offset = match[0].length;
  while (offset < expression.length) {
    segment.lastIndex = offset;
    const part = segment.exec(expression);
    if (!part) throw new Error('Invalid response path');
    let key = part[1] ?? part[2] ?? part[3] ?? part[4];
    if (root === 'headers' && offset === match[0].length) key = key.toLowerCase();
    value = value != null && Object.hasOwn(value, key) ? value[key] : undefined;
    offset = segment.lastIndex;
  }
  return value;
}

function parsed(text) {
  try { return JSON.parse(text); } catch { return text; }
}

function check(actual, op, written) {
  if (written == null && !op.startsWith('is')) throw new Error('Missing assertion value');
  const text = bru.interpolate(written ?? '');
  const expected = parsed(text);
  const items = () => Array.isArray(expected) ? expected : text.split(',').map(s => parsed(s.trim()));
  const empty = () => {
    if (typeof actual === 'string' || Array.isArray(actual)) return actual.length === 0;
    if (actual && typeof actual === 'object') return Object.keys(actual).length === 0;
    throw new Error('Expected a string, array or object');
  };
  switch (op) {
    case 'equals': case 'eq': return expect(actual).to.deep.equal(expected);
    case 'notEquals': case 'neq': return expect(actual).not.to.deep.equal(expected);
    case 'gt': return expect(actual).to.be.above(expected);
    case 'gte': return expect(actual).to.be.at.least(expected);
    case 'lt': return expect(actual).to.be.below(expected);
    case 'lte': return expect(actual).to.be.at.most(expected);
    case 'contains': return expect(actual).to.include(typeof actual === 'string' ? text : expected);
    case 'notContains': return expect(actual).not.to.include(typeof actual === 'string' ? text : expected);
    case 'startsWith': return expect(actual.startsWith(text)).to.equal(true);
    case 'endsWith': return expect(actual.endsWith(text)).to.equal(true);
    case 'matches': return expect(actual).to.match(new RegExp(text));
    case 'notMatches': return expect(actual).not.to.match(new RegExp(text));
    case 'in': return expect(actual).to.be.oneOf(items());
    case 'notIn': return expect(actual).not.to.be.oneOf(items());
    case 'between': {
      const bounds = items();
      expect(bounds).to.have.lengthOf(2);
      return expect(actual).to.be.within(...bounds);
    }
    case 'length': return expect(actual).to.have.lengthOf(expected);
    case 'isNull': return expect(actual).to.equal(null);
    case 'isEmpty': return expect(empty()).to.equal(true);
    case 'isNotEmpty': return expect(empty()).to.equal(false);
    case 'isDefined': return expect(actual).not.to.equal(undefined);
    case 'isUndefined': return expect(actual).to.equal(undefined);
    case 'isTruthy': return expect(Boolean(actual)).to.equal(true);
    case 'isFalsy': return expect(Boolean(actual)).to.equal(false);
    case 'isNumber': return expect(actual).to.be.a('number');
    case 'isString': return expect(actual).to.be.a('string');
    case 'isBoolean': return expect(actual).to.be.a('boolean');
    case 'isArray': return expect(actual).to.be.an('array');
    case 'isJson': {
      if (typeof actual === 'string') JSON.parse(actual);
      else expect(actual).not.to.equal(undefined);
      return;
    }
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
