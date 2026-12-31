// pm.request.url.query : les paramètres écrits dans l'adresse. En changer un, ou la liste, réécrit l'adresse.
const pmQuery = (() => {
  const isSent = typeof res !== 'undefined';
  let seen;
  let items = [];
  const cut = () => /^((?:\{\{[^{}]*\}\}|[^?#])*)(?:\?([^#]*))?([^]*)$/.exec(req.getUrl());
  // Une fois partie, l'adresse est encodée : ce que l'envoi a encodé se relit comme il était écrit.
  const plain = (text) => !isSent ? text : text.replace(/(?:%(?:20|22|3C|3E|5C|5E|60|7B|7C|7D|[89A-F][0-9A-F]))+/gi, (run) => {
    try { return decodeURIComponent(run); } catch { return run; }
  });
  const escaped = (text, marks) => text.replace(/\{\{[^{}]*\}\}|[&#=]/g, (mark) => (marks.includes(mark) ? encodeURIComponent(mark) : mark));
  const show = ({ key, value }) => escaped(String(key ?? ''), '&#=') + (value === null || value === undefined ? '' : `=${escaped(String(value), '&#')}`);
  const shown = () => items.filter((one) => !one.disabled).map(show).join('&');
  const write = () => {
    const [, base, , end] = cut();
    const text = shown();
    req.setUrl(`${base}${text ? `?${text}` : ''}${end}`);
    seen = req.getUrl();
  };
  const read = (pair) => {
    const at = pair.indexOf('=');
    return at < 0 ? { key: plain(pair), value: null } : { key: plain(pair.slice(0, at)), value: plain(pair.slice(at + 1)) };
  };
  const param = (given) => {
    const kept = new Proxy(typeof given === 'string' ? read(given) : { ...given }, {
      set(one, name, value) {
        one[name] = value;
        if (items.includes(kept)) write();
        return true;
      },
    });
    return kept;
  };
  // La même liste tant que personne d'autre ne change l'adresse : un paramètre gardé de côté reste le sien.
  const list = () => {
    if (req.getUrl() !== seen) {
      seen = req.getUrl();
      const query = cut()[2];
      items = query ? query.split('&').map(param) : [];
    }
    return items;
  };
  const change = (next) => {
    items = next;
    write();
  };
  const many = (given) => (typeof given === 'string' ? given.split('&').filter(Boolean) : given?.all?.() ?? [given ?? []].flat());
  const text = (value) => (value === null || value === undefined ? '' : String(value));
  const by = (rule) => typeof rule === 'function' ? rule : typeof rule === 'string' ? (one) => one[rule] : (one) => Object.entries(rule).every(([name, value]) => one[name] === value);
  const is = (one, item) => (typeof item === 'string' ? one.key === item : one === item);
  // Le dernier de ce nom, comme dans Postman.
  const one = (key) => list().filter((kept) => kept.key === key).at(-1);
  const indexOf = (item) => list().indexOf(typeof item === 'string' ? one(item) : item);
  const insert = (item, before) => {
    if (item === undefined || item === null) return;
    const others = list().filter((kept) => kept !== item);
    const at = others.indexOf(typeof before === 'string' ? one(before) : before);
    const start = at < 0 ? others.length : at;
    change([...others.slice(0, start), items.includes(item) ? item : param(item), ...others.slice(start)]);
  };
  const remove = (rule) => change(list().filter((kept) => !(typeof rule === 'function' ? rule(kept) : is(kept, rule))));
  const populate = (given) => many(given).forEach((item) => insert(item));
  const upsert = (item) => {
    const known = one(item?.key);
    if (known) known.value = item.value;
    else insert(item);
    return !known;
  };
  const api = {
    one, indexOf, insert, remove, populate, upsert, add: (item) => insert(item), append: (item) => insert(item),
    prepend: (item) => insert(item, list()[0]),
    insertAfter: (item, after) => insert(item, list()[indexOf(after) + 1]),
    get: (key) => (one(key) ? text(one(key).value) : undefined),
    has: (item, ...value) => list().some((kept) => is(kept, item) && (!value.length || text(kept.value) === value[0])),
    all: () => [...list()], count: () => list().length, idx: (at) => list()[at],
    each: (work, context) => list().forEach(work, context), map: (rule, context) => list().map(by(rule), context),
    filter: (rule, context) => list().filter(by(rule), context), find: (rule, context) => list().find(by(rule), context),
    reduce: (work, start) => list().reduce(work, start),
    clear: () => change([]),
    repopulate: (given) => {
      const next = many(given);
      change([]);
      populate(next);
    },
    assimilate(source, prune) {
      const next = many(source);
      next.forEach(upsert);
      if (prune) remove((kept) => !next.some(({ key }) => key === kept.key));
    },
    // `removeQueryParams` : un nom, un paramètre, ou leur liste.
    drop: (names) => remove((kept) => [names].flat().some((name) => (name?.key ?? name) === kept.key)),
    toObject: (isEnabledOnly) => list().filter((kept) => !(isEnabledOnly && kept.disabled)).reduce((all, { key, value }) => {
      all[key] = Object.hasOwn(all, key) ? [all[key], text(value)].flat() : text(value);
      return all;
    }, {}),
    toString: () => list() && shown(),
    toJSON: () => list().map((kept) => ({ ...kept })),
  };
  return () => api;
})();
