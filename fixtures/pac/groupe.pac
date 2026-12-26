// Grand groupe : noms internes, extranets, services en ligne qui refusent un proxy, proxy par défaut.
//= http://intranet/ -> DIRECT
//= http://portail.groupe.test/accueil -> DIRECT
//= https://api.recette.groupe.test:8443/v1/clients?jeton=s3cr3t -> DIRECT
//= https://groupe.test.pirate.example/ -> PROXY proxy.groupe.test:8080
//= http://www.exemple.org/ -> PROXY proxy.groupe.test:8080
//= https://teams.enligne.example/ -> PROXY nuage.groupe.test:3128; PROXY proxy.groupe.test:8080
//= https://a.b.fournisseur-7.example/ -> PROXY extranet.groupe.test:8080
//= https://fournisseur-12.example/ -> PROXY extranet.groupe.test:8080
//= https://fournisseur-13.example/ -> PROXY proxy.groupe.test:8080
function FindProxyForURL(url, host) {
  var direct = 'DIRECT'
  var normal = 'PROXY proxy.groupe.test:8080'
  host = host.toLowerCase()

  if (isPlainHostName(host) || dnsDomainIs(host, '.groupe.test') || host == 'groupe.test') return direct
  if (shExpMatch(host, '*.groupe-filiale.test') || shExpMatch(host, '*.usine?.test')) return direct

  if (dnsDomainIs(host, '.enligne.example') || dnsDomainIs(host, 'visio.example') || shExpMatch(url, 'https://*.partage.example/*'))
    return 'PROXY nuage.groupe.test:3128; ' + normal

  var fournisseurs = ['fournisseur-1.example', 'fournisseur-2.example', 'fournisseur-3.example', 'fournisseur-4.example', 'fournisseur-5.example', 'fournisseur-6.example', 'fournisseur-7.example', 'fournisseur-8.example', 'fournisseur-9.example', 'fournisseur-10.example', 'fournisseur-11.example', 'fournisseur-12.example']
  for (var i = 0; i < fournisseurs.length; i++) {
    if (host == fournisseurs[i] || dnsDomainIs(host, '.' + fournisseurs[i])) return 'PROXY extranet.groupe.test:8080'
  }
  return normal
}
