// Suite de prelude.js : `bru.cookies`, sur le bocal de la collection, relu à chaque appel.
/** Dernière date que JavaScript sait écrire. */
const LAST_DATE = 8.64e15;

/** Tel que Bruno le montre, avec en plus `hostOnly` et `sameSite`. */
const shownCookie = ({ expires, ...cookie }) => ({ ...cookie, expires: expires === null ? 'Infinity' : new Date(expires).toISOString() });

function writtenCookie(cookie) {
  if (!isObject(cookie)) throw new TypeError('Expected a cookie object');
  const { domain, path, secure, httpOnly, hostOnly, sameSite, expires, maxAge } = cookie;
  const key = cookie.key ?? cookie.name;
  const value = cookie.value ?? '';
  if (typeof key !== 'string' || !key) throw new TypeError('Cookie name is required');
  if (isObject(value)) throw new TypeError('Expected a cookie value as text');
  const text = (one) => (one === undefined || one === null ? undefined : String(one));
  // `maxAge` l'emporte, en secondes. Une date illisible, `Infinity` comprise : jusqu'à la fermeture de l'application.
  const seconds = maxAge === undefined || maxAge === null ? NaN : Number(maxAge);
  const at = Number.isNaN(seconds) ? new Date(expires ?? NaN).getTime() : seconds <= 0 ? 0 : Math.min(Date.now() + seconds * 1000, LAST_DATE);
  return {
    key, value: String(value), domain: text(domain), path: text(path), sameSite: text(sameSite),
    secure: Boolean(secure), httpOnly: Boolean(httpOnly), hostOnly: Boolean(hostOnly),
    expires: Number.isNaN(at) || seconds === Infinity ? undefined : Math.round(at),
  };
}

function cookieList(req, native, isSent) {
  const call = (kind, options) => parse(native.cookies(pack({ [kind]: options }))).map(shownCookie);
  const named = (name) => {
    if (typeof name !== 'string' || !name) throw new TypeError('Cookie name is required');
    return name;
  };
  // Comme chez Bruno et Postman : un rappel reçoit l'erreur ou le résultat ; sans lui, une promesse. Le bocal, lui, a déjà changé.
  const answer = (callback, work) => {
    const isCalled = typeof callback === 'function';
    let result;
    try {
      result = work();
    } catch (error) {
      if (!isCalled) return Promise.reject(error);
      callback(error);
      return undefined;
    }
    if (!isCalled) return Promise.resolve(result);
    callback(null, result);
    return undefined;
  };
  /** Adresse de la requête, avec ses paramètres de chemin : le chemin choisit les cookies. */
  const here = () => {
    const values = new Map(req.getPathParams().map(({ name, value }) => [name, value]));
    const part = (whole, name) => (values.get(name)?.trim() ? `/${native.interpolate(values.get(name))}` : whole);
    const url = native.interpolate(req.getUrl()).replace(/\/:([^/?#]+)/g, part);
    // Sans schéma, elle partira en `http`.
    return url.includes('://') ? url : `http://${url}`;
  };
  const header = () => String(req.getHeader('Cookie') ?? '').trim();
  // Partie, elle est littérale ; avant, elle peut citer des variables.
  const pairs = (text) => (isSent ? text : native.interpolate(text)).split(';').flatMap((pair) => {
    const i = pair.indexOf('=');
    const key = pair.slice(0, i).trim();
    return i > 0 && key ? [{ key, value: pair.slice(i + 1).trim() }] : [];
  });
  const line = ({ key, value }) => `${key}=${value}`;
  // Un en-tête `Cookie` écrit dans la requête part sans ceux du bocal : c'est lui qui se lit, et une écriture doit y aller aussi.
  const all = () => {
    const own = pairs(header());
    if (header() && !isSent) return own;
    const kept = call('list', { url: here() });
    return [...kept, ...own.filter(({ key }) => !kept.some((one) => one.key === key))];
  };
  /** L'en-tête sans ce cookie. Un morceau comme `{{session}}` peut en contenir plusieurs : il ne se déplie que si l'un d'eux change. */
  const without = (name) => header().split(';').flatMap((part) => {
    const inside = pairs(part);
    if (!inside.some(({ key }) => key === name)) return part.trim() ? [part.trim()] : [];
    return inside.filter(({ key }) => key !== name).map(line);
  });
  const change = (next) => {
    if (isSent || !header()) return;
    const parts = next();
    if (parts.length) req.setHeader('Cookie', parts.join('; '));
    else req.deleteHeader('Cookie');
  };
  const upsert = (cookie, callback) => answer(callback, () => {
    const one = writtenCookie(cookie);
    const [kept] = call('save', { url: here(), cookies: [one] });
    const isGone = one.expires <= Date.now();
    change(() => [...without(one.key), ...(isGone ? [] : [line(one)])]);
    return kept;
  });
  const remove = (cookie, callback) => answer(callback, () => {
    const name = named(cookie?.key ?? cookie);
    call('remove', { url: here(), name });
    change(() => without(name));
  });
  return {
    ...propertyList(all, (item, name) => item.key === (name?.key ?? name)),
    toString: () => all().map(line).join('; '),
    add: upsert, append: upsert, upsert, remove, delete: remove,
    clear: (callback) => answer(callback, () => {
      call('empty', { url: here() });
      change(() => []);
    }),
    jar: () => cookieJar(native, call, answer, named),
  };
}

/** Bocal de la collection, à toute adresse. Ses adresses peuvent citer des variables. */
function cookieJar(native, call, answer, named) {
  const place = (url) => {
    if (!url) throw new TypeError('URL is required');
    return native.interpolate(String(url));
  };
  const list = (url) => call('list', { url: place(url) });
  const find = (url, name) => {
    const wanted = named(name);
    return list(url).find(({ key }) => key === wanted);
  };
  const save = (url, cookies) => call('save', { url: place(url), cookies: cookies.map(writtenCookie) });
  return {
    getCookie: (url, name, callback) => answer(callback, () => find(url, name) ?? null),
    getCookies: (url, callback) => answer(callback, () => list(url)),
    hasCookie: (url, name, callback) => answer(callback, () => find(url, name) !== undefined),
    setCookie(url, cookie, value, callback) {
      const isCalled = typeof value === 'function';
      const one = typeof cookie === 'string' ? { key: cookie, value: isCalled ? '' : value } : cookie;
      return answer(isCalled ? value : callback, () => save(url, [one])[0]);
    },
    setCookies: (url, cookies, callback) => answer(callback, () => {
      if (!Array.isArray(cookies)) throw new TypeError('Expected a list of cookies');
      return save(url, cookies);
    }),
    deleteCookie: (url, name, callback) => answer(callback, () => { call('remove', { url: place(url), name: named(name) }); }),
    deleteCookies: (url, callback) => answer(callback, () => { call('empty', { url: place(url) }); }),
    clear: (callback) => answer(callback, () => { call('clear', {}); }),
  };
}
