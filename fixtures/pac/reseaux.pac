/* Plan d'adressage : chaque site a son proxy, les adresses privées se joignent directement. */
//= http://10.1.2.3/ -> DIRECT
//= http://172.16.0.1/ -> DIRECT
//= http://172.31.255.254/ -> DIRECT
//= http://172.32.0.1/ -> PROXY 192.0.2.10:3128
//= https://192.168.7.200/ -> PROXY 192.168.7.1:3128
//= https://192.168.8.200/ -> DIRECT
//= http://192.169.0.1/ -> PROXY 192.0.2.10:3128
//= http://203.0.113.77/a/b -> PROXY 203.0.113.1:8080; DIRECT
//= http://203.0.113.200/a/b -> PROXY 192.0.2.10:3128
//= http://198.51.100.7/ -> PROXY zeros.test:1
//= http://198.18.3.4/ -> PROXY court.test:1
//= http://8.8.3.4/ -> PROXY octal.test:1
//= http://198.19.3.4/ -> PROXY hexa.test:1
//~ http://interne.test/ -> DIRECT
//~ http://absent.test/ -> PROXY 192.0.2.10:3128
//~ http://vide.test/ -> PROXY 192.0.2.10:3128
function FindProxyForURL(url, host) {
  if (isInNet(host, '192.168.7.0', '255.255.255.0')) return 'PROXY 192.168.7.1:3128'
  if (isInNet(host, '10.0.0.0', '255.0.0.0') || isInNet(host, '172.16.0.0', '255.240.0.0') || isInNet(host, '192.168.0.0', '255.255.0.0')) return 'DIRECT'
  if (isInNet(host, '127.0.0.0', '255.0.0.0')) return 'DIRECT'
  if (isInNet(host, '203.0.113.0', '255.255.255.128')) return 'PROXY 203.0.113.1:8080; DIRECT'
  // Écrits comme on ne le devrait pas : un zéro en tête veut dire octal, et le dernier nombre remplit la fin.
  if (isInNet(host, '198.51.100.0', '255.255.255.000')) return 'PROXY zeros.test:1'
  if (isInNet(host, '198.18.0.0', '255.255.0')) return 'PROXY court.test:1'
  if (isInNet(host, '010.8.0.0', '255.255.000.000')) return 'PROXY octal.test:1'
  if (isInNet(host, '0xc6.19.0.0', '255.255.0.0')) return 'PROXY hexa.test:1'
  return 'PROXY 192.0.2.10:3128'
}
