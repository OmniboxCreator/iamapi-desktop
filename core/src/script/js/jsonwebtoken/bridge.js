// Les deux imports Node privés de jsonwebtoken. Les clés et les messages restent dans l’enfant.
export default function makeJwt(native, Buffer) {
  return loadJwt(Buffer, () => {
    class KeyObject {
      constructor(type, text) {
        this.type = type;
        this.text = text;
      }
    }
    const pem = (type, text) => {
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
        if (!Buffer.from(text).equals(bytes)) throw new TypeError('expected a UTF-8 secret');
        return new KeyObject('secret', text);
      },
    };
    const encode = (value, encoding) => Buffer.from(typeof value === 'string' ? value : JSON.stringify(value), encoding)
      .toString('base64').replace(/=/g, '').replace(/\+/g, '-').replace(/\//g, '_');
    const jws = {
      sign({ header, payload, secret, encoding }) {
        const input = encode(header, 'binary') + '.' + encode(payload, encoding);
        return input + '.' + native.jwtSign(header.alg, secret.text, input);
      },
      verify(token, alg, key) {
        const dot = token.lastIndexOf('.');
        return native.jwtVerify(alg, key.text, token.slice(0, dot), token.slice(dot + 1));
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
}
