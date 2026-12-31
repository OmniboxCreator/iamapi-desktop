// pm.sendRequest : même demande et même réponse que Postman, 4xx et 5xx compris.
const pmSendRequest = async (request, callback) => {
  const { url: place, method = 'GET', header, body, name, description, ...others } = typeof request === 'string' ? { url: request } : request;
  const url = place?.raw ?? place;
  const mode = body?.mode;
  const refused = Object.keys(others);
  if (typeof url !== 'string') refused.push('url');
  if (body && !['raw', 'urlencoded', 'formdata'].includes(mode)) refused.push(`body.${mode}`);
  if (mode === 'formdata' && body.formdata.some((row) => row.type === 'file')) refused.push('body.formdata.file');
  if (refused.length) throw new Error(`pm.sendRequest: unsupported option: ${refused.join(', ')}`);
  const pair = (row) => (typeof row === 'string' ? [row.slice(0, row.indexOf(':')), row.slice(row.indexOf(':') + 1).trim()] : [row.key, row.value]);
  const pairs = (rows) => rows.filter((row) => !row.disabled).map(pair);
  const written = typeof header === 'string' ? header.split(/\r?\n/).filter(Boolean) : header ?? {};
  const headers = Array.isArray(written) ? Object.fromEntries(pairs(written)) : { ...written };
  const isTyped = Object.keys(headers).some((one) => one.toLowerCase() === 'content-type');
  let data = body?.[mode];
  let type;
  if (mode === 'urlencoded') {
    if (typeof data !== 'string') data = pairs(data).map((one) => one.map(encodeURIComponent).join('=')).join('&');
    type = 'application/x-www-form-urlencoded';
  } else if (mode === 'formdata') {
    const mark = `iamapi-${Date.now()}-${Math.random().toString(36).slice(2)}`;
    const quoted = (text) => String(text).replaceAll('"', '%22');
    const part = ([key, value]) => `--${mark}\r\nContent-Disposition: form-data; name="${quoted(key)}"\r\n\r\n${value}\r\n`;
    data = `${pairs(data).map(part).join('')}--${mark}--\r\n`;
    type = `multipart/form-data; boundary=${mark}`;
  } else if (mode === 'raw') {
    type = body.options?.raw?.language === 'json' ? 'application/json' : 'text/plain';
  }
  if (type && !isTyped) headers['Content-Type'] = type;
  const send = async () => {
    const answer = await bru.sendRequest({ url, method, headers, responseType: 'text', ...(data !== undefined && { data }) }).catch((error) => {
      if (error?.response) return error.response;
      throw error;
    });
    return pmResponse(answer);
  };
  if (typeof callback !== 'function') return send();
  let response;
  try {
    response = await send();
  } catch (error) {
    return callback(error);
  }
  return callback(null, response);
};
