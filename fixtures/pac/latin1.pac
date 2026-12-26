// Réseau d'une agence, écrit sous un vieux Windows : « é » y tient sur un octet. Les navigateurs le lisent, Windows non.
//~ http://xn--caf-dma.exemple.org/ -> PROXY relais.test:8
//~ http://a.exemple.org/ -> DIRECT
var société = 'Énergie', relais = 'relais.test:8'
function FindProxyForURL(url, host) {
  if (société.length == 7 && société.charCodeAt(0) == 201 && shExpMatch(host, 'xn--*')) return 'PROXY ' + relais
  return 'DIRECT'
}
