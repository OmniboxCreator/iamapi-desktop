// pm.variables.get : la portée la plus proche gagne, même nulle.
const pmVariable = (name) => [
  bru.getVar(name),
  bru.runner?.iterationData?.get(name),
  bru.getEnvVar(name),
  bru.getCollectionVar(name),
  bru.getGlobalEnvVar(name),
].find((value) => value !== undefined);
