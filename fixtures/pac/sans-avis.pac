// Une fonction qui oublie de répondre, ou répond par rien : la connexion est directe.
//= http://vide.exemple.org/ -> DIRECT
//~ http://null.exemple.org/ -> DIRECT
//~ http://oubli.exemple.org/ -> DIRECT
//= http://autre.exemple.org/ -> PROXY p.test:1
function FindProxyForURL(url, host) {
  if (host == 'vide.exemple.org') return ''
  if (host == 'null.exemple.org') return null
  if (host != 'oubli.exemple.org') return 'PROXY p.test:1'
}
