// pm.vault : le secret `x` du coffre de Postman est la variable secrète `vault_x` de la collection, au coffre de ce poste.
const pmVault = () => {
  const own = (name) => `vault_${String(name).trim().replace(/[^\w-]/gu, '_')}`;
  return {
    get: async (name) => bru.getSecretVar(own(name)),
    set: (name, value) => bru.setSecretVar(own(name), value),
    unset: (name) => bru.deleteSecretVar(own(name)),
  };
};
