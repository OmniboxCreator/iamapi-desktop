// Réponse d'un envoi de script, sous la forme que Postman lui donne.
const pmResponse = (answer) => {
  const text = answer.text ?? (typeof answer.data === 'string' ? answer.data : JSON.stringify(answer.data));
  const value = (wanted) => {
    const found = Object.keys(answer.headers).find((one) => one.toLowerCase() === wanted.toLowerCase());
    return [answer.headers[found]].flat().at(-1);
  };
  return {
    code: answer.status,
    status: answer.statusText,
    headers: { get: value, has: (wanted) => value(wanted) !== undefined, toObject: () => ({ ...answer.headers }) },
    responseTime: answer.responseTime,
    reason: () => answer.statusText,
    text: () => text,
    json: () => JSON.parse(text),
  };
};
