// Les deux imports Node privés de jsonwebtoken. Les clés et les messages restent dans l’enfant.
export default function makeJwt(native, Buffer) {
  const library = loadJwt(Buffer, () => {
    class KeyObject {
      constructor(type, text, isBase64 = false) {
        Object.assign(this, { type, text, isBase64 });
      }
    }
    const pem = (type, given) => {
      const text = Buffer.isBuffer(given) ? given.toString() : given;
      if (typeof text !== 'string' || !text.includes('-----BEGIN')) throw new TypeError('expected PEM');
      const key = new KeyObject(type, text);
      if (type === 'public') key.asymmetricKeyType = native.jwtIsEc(text) ? 'ec' : 'rsa';
      return key;
    };
    const crypto = {
      KeyObject,
      createPrivateKey: text => pem('private', text),
      createPublicKey: text => pem('public', text),
      createSecretKey(bytes) {
        if (!Buffer.isBuffer(bytes)) throw new TypeError('expected a string');
        const text = bytes.toString();
        return Buffer.from(text).equals(bytes) ? new KeyObject('secret', text) : new KeyObject('secret', bytes.toString('base64'), true);
      },
    };
    const encode = (value, encoding) => Buffer.from(typeof value === 'string' ? value : JSON.stringify(value), encoding)
      .toString('base64').replace(/=/g, '').replace(/\+/g, '-').replace(/\//g, '_');
    const jws = {
      sign({ header, payload, secret, encoding }) {
        const input = encode(header, 'binary') + '.' + encode(payload, encoding);
        return input + '.' + native.jwtSign(header.alg, secret.text, secret.isBase64, input);
      },
      verify(token, alg, key) {
        if (!key) return false;
        const dot = token.lastIndexOf('.');
        return native.jwtVerify(alg, key.text, key.isBase64, token.slice(0, dot), token.slice(dot + 1));
      },
      decode(token, options) {
        if (typeof token !== 'string' || !/^[\w-]+\.[\w-]+\.[\w-]*$/.test(token)) return null;
        const [head, body, signature] = token.split('.');
        let header;
        try { header = JSON.parse(Buffer.from(head, 'base64').toString('binary')); } catch { return null; }
        if (!header || typeof header !== 'object') return null;
        const text = Buffer.from(body, 'base64').toString();
        return { header, payload: header.typ === 'JWT' || options.json ? JSON.parse(text, options.encoding) : text, signature };
      },
    };
    return name => {
      if (name === 'crypto') return crypto;
      if (name === 'jws') return jws;
      throw new Error('unknown dependency');
    };
  });
  const { sign } = library;
  library.sign = (payload, key, options, done) => {
    if (typeof options === 'function') return library.sign(payload, key, {}, options);
    if (typeof done !== 'function') return sign(payload, key, options);
    const signed = (async () => sign(payload, key, options))();
    signed.then(token => done(null, token), done);
  };
  return library;
}
