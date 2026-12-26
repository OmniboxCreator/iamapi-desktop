// Des réponses que rien ne sait lire.
//! http://nu.exemple.org/ -> net.proxy_script_answer
//! http://nombre.exemple.org/ -> net.proxy_script_answer
//! http://objet.exemple.org/ -> net.proxy_script_answer
//! http://inconnu.exemple.org/ -> net.proxy_script_answer
//! http://exception.exemple.org/ -> net.proxy_script_failed
//! http://symbole.exemple.org/ -> net.proxy_script_failed
//= http://bon.exemple.org/ -> PROXY p.test:1
function FindProxyForURL(url, host) {
  if (host == 'nu.exemple.org') return 'p.test:8080'
  if (host == 'nombre.exemple.org') return 42
  if (host == 'objet.exemple.org') return {}
  if (host == 'inconnu.exemple.org') return 'QUIC q.test:443'
  if (host == 'exception.exemple.org') return inexistante(host)
  if (host == 'symbole.exemple.org') return Symbol('p')
  return 'PROXY p.test:1'
}
