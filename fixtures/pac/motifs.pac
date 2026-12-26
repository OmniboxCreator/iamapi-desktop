// Motifs de noms, et ce que chaque fonction rend au juste : la réponse porte les résultats dans le nom du proxy.
//= http://www.exemple.org/dir/page.html -> PROXY 1011-0011-110-2:1
//= http://exemple.org/dir/ -> PROXY 1010-0000-000-1:1
//= http://www/dir/page.html -> PROXY 1100-1110-011-0:1
// Windows lit ces caractères tels quels ; Edge et Chromium 159 répondent comme ici.
//~ http://www.reserve.example/ -> PROXY reserve.test:1
//~ http://reserve.example/ -> PROXY reserve.test:1
//~ http://site7.usine.example/ -> PROXY usine.test:1
//= http://sitex.usine.example/ -> PROXY 0000-0000-000-2:1
function bits(valeurs) {
  var texte = ''
  for (var i = 0; i < valeurs.length; i++) texte += valeurs[i] ? '1' : '0'
  return texte
}
function FindProxyForURL(url, host) {
  if (shExpMatch(host, '(*.reserve.example|reserve.example)')) return 'PROXY reserve.test:1'
  if (shExpMatch(host, 'site[0-9].usine.example')) return 'PROXY usine.test:1'
  return 'PROXY ' + [
    bits([shExpMatch(url, '*/dir/*'), isPlainHostName(host), dnsDomainIs(host, 'exemple.org'), shExpMatch(host, 'www.*')]),
    bits([shExpMatch(host, '???'), localHostOrDomainIs(host, 'www.autre.org') , shExpMatch(url, '*page.htm?'), dnsDomainIs(host, '.exemple.org')]),
    bits([shExpMatch(host, 'www.exemple.or?'), localHostOrDomainIs(host, 'www.exemple.org'), host.length == 3]),
    dnsDomainLevels(host),
  ].join('-') + ':1'
}
