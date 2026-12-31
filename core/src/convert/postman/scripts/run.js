// pm.execution.runRequest : `path` est le chemin de la requête dans la collection, 'dossier/requete'. `null` si elle s'est sautée.
const pmRunRequest = async (path, { variables = {} } = {}) => {
  const before = Object.keys(variables).map((name) => [name, bru.hasVar(name), bru.getVar(name)]);
  for (const [name, value] of Object.entries(variables)) bru.setVar(name, value);
  try {
    const answer = await bru.runRequest(path);
    return answer.status === 'skipped' ? null : pmResponse(answer);
  } finally {
    for (const [name, had, value] of before) had ? bru.setVar(name, value) : bru.deleteVar(name);
  }
};
