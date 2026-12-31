// Le corps reçu, tel quel. Bruno n'en donne parfois que la valeur lue.
const pmText = () => {
  const text = res.getBody({ raw: true }) ?? '';
  return typeof text === 'string' ? text : JSON.stringify(text);
};
