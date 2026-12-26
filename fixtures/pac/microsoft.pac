// Les fonctions « Ex » de Microsoft, qui lisent l'IPv6. Windows appelle FindProxyForURLEx si elle existe. Il
// range autrement les adresses de sortIpAddressList que sa propre documentation, suivie ici.
//= http://[2001:db8:7::1]/ -> PROXY six.test:6
//= http://[2001:db8:8::1]/ -> PROXY autre.test:1
//= http://198.51.100.9/ -> PROXY quatre.test:4
//= http://198.51.101.9/ -> PROXY autre.test:1
//~ http://tri.exemple.org/ -> PROXY 1-1-1:3
//= http://version.exemple.org/ -> PROXY v1-0:3
function FindProxyForURL(url, host) { return 'PROXY ancienne.test:1' }
function FindProxyForURLEx(url, host) {
  if (host == 'tri.exemple.org') {
    var trie = sortIpAddressList('10.2.3.9;2001:4898:28:3:201:2ff:feea:fc14;::1;127.0.0.1;::9')
    return 'PROXY ' + [Number(trie == '::1;::9;2001:4898:28:3:201:2ff:feea:fc14;10.2.3.9;127.0.0.1'), Number(isInNetEx('198.95.249.79', '198.95.249.79/32')), Number(!isInNetEx('198.95.6.8', '198.96.0.0/16'))].join('-') + ':3'
  }
  if (host == 'version.exemple.org') return 'PROXY v' + getClientVersion().replace('.', '-') + ':3'
  host = host.replace('[', '').replace(']', '')
  if (isInNetEx(host, '2001:db8:7::/48')) return 'PROXY six.test:6'
  if (isInNetEx(host, '198.51.100.0/24')) return 'PROXY quatre.test:4'
  return 'PROXY autre.test:1'
}
