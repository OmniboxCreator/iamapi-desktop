// Ce script a ses propres fonctions, sous les noms habituels, et calcule sur des adresses. Windows n'a pas convert_addr.
//~ http://192.168.5.9/ -> PROXY calcul.test:5
//~ http://192.168.6.9/ -> DIRECT
//= http://hors.exemple.org/ -> PROXY remplace.test:1
function isPlainHostName(host) { return host.indexOf('hors.') == 0 }
function reseau(adresse, base, masque) { return (convert_addr(adresse) & convert_addr(masque)) == convert_addr(base) }
function FindProxyForURL(url, host) {
  if (isPlainHostName(host)) return 'PROXY remplace.test:1'
  if (reseau(host, '192.168.5.0', '255.255.255.0')) return 'PROXY calcul.test:5'
  return 'DIRECT'
}
