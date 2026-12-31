// Suite de prelude.js : chai et ses extensions de Bruno.
/** Ce que Bruno ajoute à chai, et des messages d'échec où le masquage du parent reconnaît un secret : chai coupe un texte à 40 caractères. */
function adapt(chai, library) {
  chai.use(({ Assertion }, utils) => {
    const { flag, getActual } = utils;
    const whole = (show) => (value) => {
      const text = show(value);
      if (!ALTERED.test(text)) return text;
      const all = typeof value === 'string' ? `'${value}'` : inspect(value);
      return all.length > SHOWN ? `…(${all.length})` : all;
    };
    utils.inspect = whole(utils.inspect);
    utils.objDisplay = whole(utils.objDisplay);
    // La sienne garde son propre `objDisplay`.
    utils.getMessage = (assertion, args) => {
      const written = args[flag(assertion, 'negate') ? 2 : 1] ?? '';
      const values = { this: flag(assertion, 'object'), act: getActual(assertion, args), exp: args[3] };
      const text = typeof written === 'function' ? written() : written;
      const message = text.replace(/#\{(this|act|exp)\}/g, (_, name) => utils.objDisplay(values[name]));
      const own = flag(assertion, 'message');
      return own ? `${own}: ${message}` : message;
    };
    Assertion.addProperty('json', function () {
      const value = this._obj;
      const isJson = isObject(value) && (Array.isArray(value) || Object.prototype.toString.call(value) === '[object Object]');
      this.assert(isJson, 'expected #{this} to be JSON', 'expected #{this} not to be JSON');
    });
    Assertion.addMethod('jsonSchema', function (schema, options) {
      const Ajv = library('ajv');
      const ajv = library('ajv-formats')(new Ajv({ allErrors: true, ...options }));
      const validate = ajv.compile(schema);
      if (validate.$async) throw new TypeError('jsonSchema expects a synchronous schema');
      const valid = validate(this._obj);
      this.assert(valid, 'expected #{this} to match JSON schema: ' + ajv.errorsText(validate.errors),
        'expected #{this} not to match JSON schema');
    });
    Assertion.addMethod('jsonBody', function (...args) {
      const [path, expected] = args;
      let value = this._obj;
      if (!args.length) {
        this.assert(isObject(value), 'expected a JSON body', 'expected no JSON body');
      } else if (args.length === 1 && isObject(path)) {
        this.assert(utils.eql(value, path), 'expected #{this} to equal #{exp}', 'expected #{this} not to equal #{exp}', path);
      } else {
        for (const key of library('lodash').toPath(String(path))) {
          if (value == null || !Object.hasOwn(value, key)) {
            this.assert(false, 'missing property #{exp}', '', path);
            return;
          }
          value = value[key];
        }
        this.assert(args.length === 1 || utils.eql(value, expected),
          'unexpected value for #{exp}', 'unexpected match for #{exp}', path);
      }
    });
  });
}
