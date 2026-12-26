// Écrit par une machine : une table, des expressions régulières, des globales gardées d'un appel à l'autre.
//= http://un.partenaire.example/ -> PROXY partenaire.test:8081
//= https://partenaire.example/ -> PROXY partenaire.test:8081
//= https://cdn12.images.example/a.png -> DIRECT
//= https://cdn.images.example/a.png -> PROXY defaut.test:8080
//= http://constructor/ -> PROXY defaut.test:8080
//= https://mises-a-jour.example/ -> PROXY lent.test:8080; PROXY defaut.test:8080
var TABLE = { 'partenaire.example': 'PROXY partenaire.test:8081', 'mises-a-jour.example': 'PROXY lent.test:8080; PROXY defaut.test:8080', 'banque.example': 'DIRECT' }
var CDN = /^cdn\d+\.images\.example$/i
var vus = {}, appels = 0
function chercher(host) {
  var parts = host.split('.')
  for (var i = 0; i < parts.length; i++) {
    var suffixe = parts.slice(i).join('.')
    if (Object.prototype.hasOwnProperty.call(TABLE, suffixe)) return TABLE[suffixe]
  }
  return null
}
function FindProxyForURL(url, host) {
  appels++
  if (!vus.hasOwnProperty(host)) vus[host] = CDN.test(host) ? 'DIRECT' : chercher(host) || 'PROXY defaut.test:8080'
  return vus[host]
}
