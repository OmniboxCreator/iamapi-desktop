// Répartition et secours : trois proxys, dans un ordre tiré du nom du serveur.
//= http://a.exemple.org/ -> PROXY p2.test:8080; PROXY p3.test:8080; PROXY p1.test:8080; DIRECT
//= http://b.exemple.org/ -> PROXY p1.test:8080; PROXY p2.test:8080; PROXY p3.test:8080; DIRECT
//= http://c.exemple.org/ -> PROXY p3.test:8080; PROXY p1.test:8080; PROXY p2.test:8080; DIRECT
//= http://www.exemple.org/x.css -> PROXY p3.test:8080; PROXY p1.test:8080; PROXY p2.test:8080; DIRECT
//= http://virgule/ -> PROXY p1.test:8080; PROXY p2.test:8080
//= http://barre/ -> PROXY p1.test:8080; DIRECT
var relais = new Array('p1.test:8080', 'p2.test:8080', 'p3.test:8080')

function rang(nom) {
  var somme = 0
  for (var i = 0; i < nom.length; i++) somme = (somme * 31 + nom.charCodeAt(i)) % 65521
  return somme % relais.length
}

function FindProxyForURL(url, host) {
  if (host == 'virgule') return 'PROXY p1.test:8080, PROXY p2.test:8080'
  if (host == 'barre') return 'PROXY p1.test:8080/; DIRECT'
  var liste = '', premier = rang(host)
  for (var i = 0; i < relais.length; i++) liste += 'PROXY ' + relais[(premier + i) % relais.length] + '; '
  return liste + 'DIRECT'
}
