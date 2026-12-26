// Une accolade manque.
//! http://a.exemple.org/ -> net.proxy_script_failed
function FindProxyForURL(url, host) {
  if (isPlainHostName(host)) {
    return 'DIRECT'
  return 'PROXY p.test:1'
}
