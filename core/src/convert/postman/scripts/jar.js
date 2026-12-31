// pm.cookies.jar() : les fonctions de Postman, avec un rappel ou une promesse. `clear` y vide une adresse, pas tout le bocal.
const pmCookieJar = () => {
  const jar = bru.cookies.jar();
  const shown = (one) => ({ ...one, name: one.key });
  const answer = (callback, work, isNeeded) => {
    const isCalled = typeof callback === 'function';
    if (isNeeded && callback !== undefined && !isCalled) throw new TypeError('callback needs to be a function');
    const ended = work();
    if (!isCalled) return ended;
    ended.then((result) => callback(null, result), (error) => callback(error));
  };
  // `nom=valeur; Path=/; Secure`, comme un en-tête Set-Cookie.
  const read = (line) => {
    const [pair, ...others] = line.split(';').map((part) => [part.split('=')[0].trim(), part.includes('=') ? part.slice(part.indexOf('=') + 1).trim() : undefined]);
    const { domain, path, expires, 'max-age': maxAge, samesite: sameSite, ...flags } = Object.fromEntries(others.map(([name, value]) => [name.toLowerCase(), value]));
    if (pair[1] === undefined) throw new TypeError('CookieJar.set() requires a valid set cookie arguments');
    return { key: pair[0], value: pair[1], domain, path, expires, maxAge, sameSite, secure: 'secure' in flags, httpOnly: 'httponly' in flags };
  };
  return {
    get: (url, name, callback) => answer(callback, async () => (await jar.getCookie(url, name))?.value ?? null, true),
    getAll(url, options, callback) {
      if (typeof options === 'function') return this.getAll(url, {}, options);
      const { http = true, secure } = options ?? {};
      return answer(callback, async () => {
        const place = secure ? String(url).replace(/^http:/i, 'https:') : url;
        const all = (await jar.getCookies(place)).filter((one) => (http || !one.httpOnly) && (secure !== false || !one.secure)).map(shown);
        const one = (name) => all.find((cookie) => cookie.name === name);
        return Object.assign(all, {
          one, get: (name) => one(name)?.value, has: (name) => one(name) !== undefined, all: () => [...all], count: () => all.length,
          idx: (i) => all[i], each: (work) => all.forEach(work), toObject: () => Object.fromEntries(all.map((cookie) => [cookie.name, cookie.value])),
        });
      }, true);
    },
    set(url, name, value, callback) {
      if (typeof value === 'function') return this.set(url, name, undefined, value);
      return answer(callback, async () => {
        const cookie = name && value ? { key: name, value } : typeof name === 'string' ? read(name) : { ...name, key: name?.name ?? name?.key };
        return shown(await jar.setCookie(url, cookie) ?? cookie);
      });
    },
    unset: (url, name, callback) => answer(callback, async () => jar.deleteCookie(url, name)),
    clear: (url, callback) => answer(callback, async () => jar.deleteCookies(url)),
  };
};
