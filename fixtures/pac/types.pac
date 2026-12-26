// Un proxy de chaque sorte. Windows ignore SOCKS, et « proxy » en minuscules.
//~ http://socks.exemple.org/ -> SOCKS s.test:1080
//= http://sansport.exemple.org/ -> PROXY p.test:80
//~ http://minuscules.exemple.org/ -> PROXY p.test:3128
//~ http://socks4.exemple.org/ -> SOCKS4 s.test:1080
//~ http://socks5.exemple.org/ -> SOCKS5 s.test:1080; DIRECT
//~ http://https.exemple.org/ -> HTTPS p.test:443
//~ http://melange.exemple.org/ -> PROXY p.test:3128; DIRECT
function FindProxyForURL(url, host) {
  switch (host.split('.')[0]) {
    case 'socks': return 'SOCKS s.test:1080'
    case 'socks4': return 'SOCKS4 s.test'
    case 'socks5': return 'SOCKS5 s.test:1080 ; DIRECT'
    case 'https': return 'HTTPS p.test'
    case 'sansport': return 'PROXY p.test'
    case 'minuscules': return 'proxy p.test:3128'
    case 'melange': return 'QUIC q.test:443; PROXY p.test:3128; DIRECT'
  }
  return 'DIRECT'
}
