// Suite de prelude.js : `bru.sendRequest`, axios et node-fetch, sur le même relais.
/** Sous-ensemble d'axios. L'hôte garde le contrôle de chaque envoi. */
function makeAxios(native, later, absent, defaults = {}) {
  const merge = (config) => {
    const headers = new Map();
    for (const source of [defaults.headers, config.headers]) {
      for (const [name, value] of Object.entries(source ?? {})) {
        headers.set(name.toLowerCase(), [name, value]);
      }
    }
    return { ...defaults, ...config, headers: Object.fromEntries(headers.values()) };
  };
  const request = async (input, config = {}) => {
    const options = typeof input === 'string' ? { ...config, url: input } : input;
    if (!options?.url) throw new TypeError('axios: missing URL');
    const { baseURL, validateStatus, ...wanted } = merge(options);
    for (const name of Object.keys(wanted)) if (!SENT.includes(name)) absent(`axios({ ${name} })`)();
    if (validateStatus != null && typeof validateStatus !== 'function') throw new TypeError('axios: invalid validateStatus');
    if (baseURL && !/^([a-z][a-z\d+.-]*:)?\/\//i.test(wanted.url)) {
      wanted.url = String(baseURL).replace(/\/+$/, '') + '/' + String(wanted.url).replace(/^\/+/, '');
    }
    try {
      return await send(native, later, wanted, absent, validateStatus);
    } catch (error) {
      if (error.code) Object.assign(error, { isAxiosError: true, name: 'AxiosError' });
      throw error;
    }
  };
  for (const method of ['get', 'delete', 'head', 'options']) {
    request[method] = (url, config) => request({ ...config, url, method });
  }
  for (const method of ['post', 'put', 'patch']) {
    request[method] = (url, data, config) => request({ ...config, url, data, method });
  }
  request.create = (config = {}) => makeAxios(native, later, absent, merge(config));
  request.all = Promise.all.bind(Promise);
  request.spread = callback => values => callback(...values);
  for (const name of ['defaults', 'interceptors', 'CancelToken', 'getUri', 'postForm', 'putForm', 'patchForm', 'toFormData']) {
    define(request, name, absent(`axios.${name}`));
  }
  request.isAxiosError = error => error?.isAxiosError === true;
  request.request = request.default = request;
  return request;
}

async function exchange(native, later, request, site) {
  try {
    return parse(await later(typeof request === 'string' ? native.runRequest(request) : native.send(pack(request))));
  } catch (error) {
    if (error.code) error.code = nodeCode(error.code);
    throw located(error, site);
  }
}

/** node-fetch sur le même relais que bru.sendRequest. */
function makeFetch(native, later, absent) {
  class Headers {
    #values = new Map();
    constructor(init = {}) {
      if (init instanceof Headers) {
        for (const [key, values] of init.#values) this.#values.set(key, [...values]);
        return;
      }
      for (const pair of init[Symbol.iterator] ? init : Object.entries(init)) {
        const parts = [...pair];
        if (parts.length !== 2) throw new TypeError('Expected a header pair');
        this.append(...parts);
      }
    }
    #write(name, value, replace) {
      const key = String(name).toLowerCase();
      const text = String(value);
      if (!/^[!#$%&'*+.^_`|~0-9a-z-]+$/.test(key) || /[\0\r\n]/.test(text)) throw new TypeError('Invalid header');
      if (replace || !this.#values.has(key)) this.#values.set(key, []);
      this.#values.get(key).push(text);
    }
    append(name, value) { this.#write(name, value, false); }
    set(name, value) { this.#write(name, value, true); }
    delete(name) { this.#values.delete(String(name).toLowerCase()); }
    get(name) { return this.#values.get(String(name).toLowerCase())?.join(', ') ?? null; }
    has(name) { return this.#values.has(String(name).toLowerCase()); }
    raw() { return Object.fromEntries([...this.#values].map(([key, values]) => [key, [...values]])); }
    *keys() { yield* [...this.#values.keys()].sort(); }
    *values() { for (const key of this.keys()) yield this.get(key); }
    *entries() { for (const key of this.keys()) yield [key, this.get(key)]; }
    [Symbol.iterator]() { return this.entries(); }
    forEach(fn, ctx) { for (const [k,v] of this) fn.call(ctx, v, k, this); }
  }
  class Response {
    #text;
    #bytes;
    #used = false;
    constructor(body = '', { status = 200, statusText = '', headers, url = '', redirected = false, bytes } = {}) {
      const own = bytesOf(body);
      this.#bytes = own ?? (bytes ? bytesFrom({ bytes }, native) : null);
      this.#text = own ? own.toString() : String(body ?? '');
      Object.assign(this, { status, statusText, url, redirected, headers: new Headers(headers) });
    }
    get ok() { return this.status >= 200 && this.status < 300; }
    get bodyUsed() { return this.#used; }
    clone() {
      if (this.#used) throw new TypeError('Body already used');
      return new Response(this.#text, { ...this, bytes: this.#bytes?.toString('base64') });
    }
    async text() {
      if (this.#used) throw new TypeError('Body already used');
      this.#used = true;
      return this.#text;
    }
    async json() {
      const text = await this.text();
      try { return JSON.parse(text); }
      catch (error) { throw new FetchError(`invalid json response body at ${this.url} reason: ${error.message}`, 'invalid-json'); }
    }
    async buffer() {
      const text = await this.text();
      return this.#bytes ?? bytesFrom({ body: text }, native);
    }
    async arrayBuffer() { return new Uint8Array(await this.buffer()).buffer; }
  }
  class FetchError extends Error {
    constructor(message, type, code) {
      super(message);
      Object.assign(this, { name: 'FetchError', type });
      if (code) Object.assign(this, { code, errno: code });
    }
  }
  async function fetch(input, options = {}) {
    for (const key of Object.keys(options)) {
      if (!['method','headers','body','timeout'].includes(key)) absent(`node-fetch({ ${key} })`)();
    }
    const address = new URL(input);
    if (!['http:', 'https:'].includes(address.protocol) || address.username || address.password)
      throw new TypeError('Expected HTTP(S) URL without credentials');
    address.hash = '';
    const method = String(options.method ?? 'GET').toUpperCase();
    const headers = new Headers(options.headers);
    if (!headers.has('accept')) headers.set('accept', '*/*');
    let body = options.body ?? null;
    let bytes = null;
    if (body !== null) {
      if (method === 'GET' || method === 'HEAD') throw new TypeError('GET/HEAD cannot have a body');
      const form = body instanceof URLSearchParams;
      bytes = bytesOf(body);
      if (!form && !bytes && typeof body !== 'string') throw new TypeError('Expected text, bytes or URLSearchParams');
      if (!bytes && !headers.has('content-type')) headers.set('content-type', (form ? FORM : 'text/plain') + ';charset=UTF-8');
      body = bytes ? bytes.toString('base64') : String(body);
    }
    const url = address.href;
    const timeout = options.timeout > 0 ? Math.ceil(options.timeout) : null;
    const request = { method, url, headers: [...headers], body, is_base64: Boolean(bytes), timeout };
    try {
      const reply = await exchange(native, later, request, new Error());
      return new Response(reply.body, { ...reply, url: reply.moved_to ?? url, redirected: Boolean(reply.moved_to), statusText: reply.reason });
    } catch (error) {
      if (!error.code) throw error;
      const isLate = error.code === 'ECONNABORTED';
      throw new FetchError(isLate ? `network timeout at: ${url}` : `request to ${url} failed, reason: ${error.message}`, isLate ? 'request-timeout' : 'system', error.code);
    }
  }
  for (const name of ['blob', 'body', 'textConverted']) define(Response.prototype, name, absent(`node-fetch.Response.${name}`));
  define(fetch, 'Request', absent('node-fetch.Request'));
  return Object.assign(fetch, { default: fetch, Headers, Response, FetchError });
}

/** Octets d'un `Buffer`, d'un `ArrayBuffer` ou d'une vue ; `null` pour toute autre valeur. */
function bytesOf(data) {
  if (data instanceof ArrayBuffer) return Buffer.from(data);
  return ArrayBuffer.isView(data) ? Buffer.from(data.buffer, data.byteOffset, data.byteLength) : null;
}

/** `URLSearchParams` vient d'une bibliothèque, à ne charger que pour un objet qui n'est pas ordinaire. */
const isForm = (data) =>
  ![Object.prototype, Array.prototype, null].includes(Object.getPrototypeOf(data)) && data instanceof URLSearchParams;

/** Corps reçu, à l'octet près : le parent ne donne `bytes` que si le texte ne les rend pas. Rust les fait : `Buffer.from` d'un long texte
    passe par une liste de nombres, seize fois plus grande. */
const bytesFrom = (answer, native) => Buffer.from(native.bytes(answer.bytes ?? answer.body, Boolean(answer.bytes)));

const READ = { arraybuffer: bytesFrom, text: (answer) => answer.body, json: (answer) => parsed(answer.body) };

/** Mêmes règles qu'axios 1, qu'emploie Bruno. */
function received(answer, duration, absent, data) {
  const response = {
    status: answer.status, statusText: answer.reason, headers: joined(answer.headers), data, duration, responseTime: duration,
  };
  for (const name of ['config', 'request']) define(response, name, absent(`bru.sendRequest(…).${name}`));
  return response;
}

async function send(native, later, options, absent, accepts = status => status >= 200 && status < 300) {
  const wanted = typeof options === 'string' ? { url: options } : options ?? {};
  // Le relais ne rapporte pas la pile du script : elle est relevée ici.
  const site = new Error();
  for (const name of Object.keys(wanted)) if (!SENT.includes(name)) absent(`bru.sendRequest({ ${name} })`)();
  const method = String(wanted.method ?? 'GET').toUpperCase();
  const headers = Object.entries(wanted.headers ?? {}).filter(([, value]) => value !== undefined && value !== null && value !== false);
  const type = (name) => headers.find(([key]) => key.toLowerCase() === name)?.[1];
  const given = String(type('content-type') ?? '');
  const read = READ[wanted.responseType ?? 'json'] ?? absent(`bru.sendRequest({ responseType: '${wanted.responseType}' })`)();
  const { data } = wanted;
  const bytes = bytesOf(data);
  const isPlain = isObject(data) && !bytes && !isForm(data);
  let body = null;
  if (data !== undefined && data !== null) {
    body = bytes ? bytes.toString('base64') : !isPlain ? String(data) : given.includes(FORM) ? encode(data) : stringify(data);
    if (isPlain && !given) headers.push(['Content-Type', 'application/json']);
    else if (!given && ['POST', 'PUT', 'PATCH'].includes(method)) headers.push(['Content-Type', FORM]);
  }
  if (type('accept') === undefined) headers.push(['Accept', 'application/json, text/plain, */*']);
  const params = encode(wanted.params ?? {});
  const address = String(wanted.url ?? '');
  const url = params ? address.replace(/#.*/s, '') + (address.includes('?') ? '&' : '?') + params : address;
  const timeout = Number(wanted.timeout) > 0 ? Math.ceil(Number(wanted.timeout)) : null;
  const started = Date.now();
  const answer = await exchange(native, later, {
    method, url, headers: headers.map(([name, value]) => [name, String(value)]), body, is_base64: Boolean(bytes), timeout,
  }, site);
  const response = received(answer, Date.now() - started, absent, read(answer, native));
  if (accepts === null || accepts(answer.status)) return response;
  const error = new Error(`Request failed with status code ${answer.status}`);
  const code = answer.status >= 400 && answer.status < 500 ? 'ERR_BAD_REQUEST' : 'ERR_BAD_RESPONSE';
  throw located(Object.assign(error, { name: 'AxiosError', code, status: answer.status, response }), site);
}

const located = (error, site) => define(error, 'stack', site.stack);

/** Comme axios : `a[]=1&a[]=2` pour une liste de valeurs simples, sinon `b[c][0]=2`. Rien pour `null`. */
function encode(data) {
  const written = (text) => encodeURIComponent(text).replace(/%20/g, '+');
  const pairs = (value, name, depth) => {
    if (value === undefined || value === null) return [];
    if (!isObject(value) || value instanceof Date) return [`${written(name)}=${written(value instanceof Date ? value.toISOString() : String(value))}`];
    const isPlain = depth === 1 && Array.isArray(value) && !value.some(isObject);
    const inner = (key) => (depth === 0 ? key : isPlain ? `${name.replace(/\[\]$/, '')}[]` : `${name}[${key}]`);
    return Object.entries(value).flatMap(([key, one]) => pairs(one, inner(key), depth + 1));
  };
  return pairs(data, '', 0).join('&');
}

/** Un en-tête répété n'a qu'une valeur, sauf les cookies : leurs dates contiennent des virgules. Bruno les réunit après un envoi de script. */
function joined(headers) {
  const all = {};
  for (const [name, value] of headers) {
    const key = name.toLowerCase();
    if (key === 'set-cookie') (all[key] ??= []).push(value);
    else all[key] = Object.hasOwn(all, key) ? `${all[key]}, ${value}` : value;
  }
  return all;
}
