// Le poste choisit d'après sa propre adresse, relevée une fois.
//~ http://a.exemple.org/ -> PROXY ici.test:1
//~ http://nom.exemple.org/ -> PROXY nom.test:127
var ici = myIpAddress()
var estAdresse = /^\d+\.\d+\.\d+\.\d+$/.test(ici)
var adresses = myIpAddressEx().split(';')
var estConnue = adresses.indexOf(ici) >= 0 || ici == '127.0.0.1'
function FindProxyForURL(url, host) {
  if (host == 'nom.exemple.org') return 'PROXY nom.test:' + dnsResolve('serveur.test').split('.')[0]
  return estAdresse && estConnue && !isInNet(ici, '0.0.0.0', '255.0.0.0') ? 'PROXY ici.test:1' : 'DIRECT'
}
